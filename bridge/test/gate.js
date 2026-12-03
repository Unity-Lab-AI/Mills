#!/usr/bin/env node
// The test gates (testing law; bridge/test/README.md):
//   node bridge/test/gate.js [<range>]   the merge gate, before a merge into develop: the suite's --affected blocks in
//                                        both modes (at once) and `cargo test` for the crates the change touched and
//                                        every crate that depends on them. Default range: since the merge base with
//                                        origin/develop, plus what is not committed.
//   node bridge/test/gate.js --dry-run [--full] [<range>]   says what it would run, runs nothing
//   node bridge/test/gate.js --full      the go-live gate (and the nightly run): the whole suite in both modes and
//                                        `cargo test` for every crate.
// Exit code 0 only when every part reports 0 failed. Logs: a folder in the temp dir (VR_GATE_LOGS names another),
// named at the start; VR_TEST_TRACE_DIR=<dir> also writes each mode's trace there (bridge/test/impact-refresh.js).
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn, spawnSync } = require('child_process');
const sel = require('./select.js');

const ROOT = path.join(__dirname, '..', '..');
const argv = process.argv.slice(2);
const FULL = argv.includes('--full');
const range = argv.find((a) => !a.startsWith('--')) || '';
const logs = process.env.VR_GATE_LOGS ? (fs.mkdirSync(process.env.VR_GATE_LOGS, { recursive: true }), process.env.VR_GATE_LOGS) : fs.mkdtempSync(path.join(os.tmpdir(), 'vr-gate-'));
const BUILD_ENV = process.env.VR_BUILD_ENV || '/srv/apps/sharedwork/_agents/build-env.sh';

function suite(mode) {
  const args = [path.join(__dirname, 'regress.js'), '--no-prod', ...(mode === 'rust' ? ['--rust-hub'] : []), ...(FULL ? ['--full'] : ['--affected', ...(range ? [range] : [])])];
  const log = path.join(logs, `suite-${mode}.log`); const out = fs.openSync(log, 'w'); const t0 = Date.now();
  return new Promise((resolve) => {
    // VR_TEST_TRACE_DIR: each mode also writes its trace there (trace-js.json, trace-rust.json) for impact-refresh.js
    const env = { ...process.env }; delete env.VR_TEST_TRACE; if (process.env.VR_TEST_TRACE_DIR) env.VR_TEST_TRACE = path.join(process.env.VR_TEST_TRACE_DIR, `trace-${mode}.json`);
    const p = spawn(process.execPath, args, { cwd: ROOT, env, stdio: ['ignore', out, out] });
    p.on('exit', (code) => {
      const text = fs.readFileSync(log, 'utf8');
      const sum = (/^(\d+ passed, \d+ failed.*)$/m.exec(text) || [, 'no summary (see the log)'])[1];
      const ran = (/^Running (.*)$/m.exec(text) || [, ''])[1];
      resolve({ name: `suite, ${mode === 'rust' ? 'Rust' : 'JavaScript'} mode`, ok: code === 0, code, sum, ran, fails: text.split('\n').filter((l) => /^FAIL /.test(l)), log, s: Math.round((Date.now() - t0) / 1000) });
    });
  });
}

function crates() {
  if (FULL) return { all: true, list: [] };
  const ch = sel.changedFiles(range);
  if (ch.error) return { error: ch.error };
  if (ch.files.some((f) => /^native\/Cargo\.(toml|lock)$/.test(f))) return { all: true, list: [], why: 'native/Cargo.toml or Cargo.lock changed' };
  const touched = new Set(ch.files.map((f) => (/^native\/crates\/([^/]+)\//.exec(f) || [])[1]).filter(Boolean));
  return { all: false, list: [...sel.dependents(touched)].sort(), touched: [...touched] };
}

function cargo(c) {
  const log = path.join(logs, 'cargo.log'); const t0 = Date.now();
  if (c.error) return Promise.resolve({ name: 'cargo test', ok: false, sum: c.error, log, fails: [], s: 0 });
  if (!c.all && !c.list.length) return Promise.resolve({ name: 'cargo test', ok: true, sum: 'no crate touched: nothing to run', log: '', fails: [], s: 0 });
  // vr-desktop needs the Tauri sysroot (native/tauri-env.sh); without it the plain run leaves it out (R290 runs its capture tests)
  // the sysroot lives under the account's own home (OWNER_HOME, as the suite's desktop build finds it), not under a
  // service's HOME
  const ownerHome = (() => { try { return os.userInfo().homedir; } catch { return process.env.HOME || ''; } })();
  const tauri = spawnSync('sh', ['-c', '. ./tauri-env.sh >/dev/null 2>&1; [ "$HAVE_TAURI_LINUX" = 1 ]'], { cwd: path.join(ROOT, 'native'), env: { ...process.env, OWNER_HOME: ownerHome } }).status === 0;
  const pkgs = c.all ? ['--workspace', ...(tauri ? [] : ['--exclude', 'vr-desktop'])] : c.list.filter((p) => tauri || p !== 'vr-desktop').flatMap((p) => ['-p', p]);
  // on the team's server: the shared compile cache and a kept target of this worktree's own (build law), swept afterwards
  const project = 'viberoller-gate-' + require('crypto').createHash('sha256').update(path.resolve(ROOT)).digest('hex').slice(0, 8);
  const env = fs.existsSync(BUILD_ENV) && process.platform !== 'win32' ? `BUILD_PROJECT=${project} BUILD_PROFILE=test . "${BUILD_ENV}" && trap 'sh "${path.join(path.dirname(BUILD_ENV), 'build-sweep.sh')}" "$CARGO_TARGET_DIR" >/dev/null 2>&1' EXIT; ` : '';
  const cmd = `${env}${tauri ? `export OWNER_HOME='${ownerHome}'; . ./tauri-env.sh >/dev/null 2>&1; ` : ''}cargo test ${pkgs.map((p) => `'${p}'`).join(' ')}`;
  const out = fs.openSync(log, 'w');
  return new Promise((resolve) => {
    // R820: cargo's tests must not see the live checkout either (pgm-collab-internal's worktree code reads VIBEROLLER_HUB_REPO first)
    const cenv = { ...process.env }; delete cenv.VIBEROLLER_HUB_REPO;
    const p = spawn('sh', ['-c', cmd], { cwd: path.join(ROOT, 'native'), env: cenv, stdio: ['ignore', out, out] });
    p.on('exit', (code) => {
      const text = fs.readFileSync(log, 'utf8');
      const results = [...text.matchAll(/test result: (\w+)\. (\d+) passed; (\d+) failed/g)];
      const passed = results.reduce((n, m) => n + Number(m[2]), 0), failed = results.reduce((n, m) => n + Number(m[3]), 0);
      const what = c.all ? 'every crate' + (c.why ? ` (${c.why})` : '') : `${c.list.join(', ')} (touched: ${c.touched.join(', ')})`;
      resolve({ name: 'cargo test', ok: code === 0, code, sum: `${what}: ${passed} passed, ${failed} failed${!tauri && (c.all || c.list.includes('vr-desktop')) ? ' (vr-desktop left out: no Tauri sysroot)' : ''}`, fails: text.split('\n').filter((l) => /^test .* FAILED$|^error(\[|:)/.test(l)).slice(0, 20), log, s: Math.round((Date.now() - t0) / 1000) });
    });
  });
}

(async () => {
  if (argv.includes('--dry-run')) { // what would run, without running it
    const c = crates();
    console.log(`suite: ${FULL ? '--full' : '--affected ' + (range || '(since the merge base with origin/develop)')} in both modes`);
    for (const m of ['js', 'rust']) { const r = spawnSync(process.execPath, [path.join(__dirname, 'select.js'), ...(FULL ? [] : ['--affected', ...(range ? [range] : [])]), ...(m === 'rust' ? ['--rust-hub'] : [])], { cwd: ROOT, encoding: 'utf8' }); if (!FULL) console.log((r.stdout || r.stderr).split('\n')[0]); }
    console.log('cargo test: ' + (c.error ? c.error : c.all ? 'every crate' + (c.why ? ` (${c.why})` : '') : c.list.length ? `${c.list.join(', ')} (touched: ${c.touched.join(', ')})` : 'nothing (no crate touched)'));
    return;
  }
  console.log(`${FULL ? 'Go-live gate (--full)' : 'Merge gate'}: the suite in both modes and cargo test. Logs in ${logs}`);
  const c = crates();
  const parts = await Promise.all([suite('js'), suite('rust'), cargo(c)]);
  let ok = true;
  for (const p of parts) {
    ok = ok && p.ok;
    console.log(`${p.ok ? 'OK  ' : 'FAIL'} ${p.name}: ${p.sum}${p.ran ? ` [${p.ran}]` : ''} (${p.s} s)${p.log ? ' — ' + p.log : ''}`);
    for (const f of p.fails || []) console.log('       ' + f.slice(0, 300));
  }
  console.log(ok ? 'The gate passes.' : 'The gate does not pass: fix every FAIL above (testing law: a flaky check is fixed the same day, never re-run until green).');
  process.exit(ok ? 0 : 1);
})();
