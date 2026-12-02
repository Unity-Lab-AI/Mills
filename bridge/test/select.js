// Which blocks of the regression suite a run runs (bridge/test/README.md). Used by regress.js, and on its own:
//   node bridge/test/select.js --affected [<range>] [--rust-hub]   prints what --affected would run and why
// The blocks are listed in bridge/test/blocks.js; what each block exercises is in bridge/test/impact-map.json
// (refreshed by bridge/test/impact-refresh.js).
'use strict';
const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');

const ROOT = path.join(__dirname, '..', '..');
// a change to one of these runs everything: the hub's router and build, the JavaScript hub's core, the suite itself
const CENTRAL = [
  'native/crates/vr-hub/src/modules/mod.rs', 'native/crates/vr-hub/src/main.rs', 'native/crates/vr-hub/src/front.rs', 'native/Cargo.toml', 'native/Cargo.lock',
  'bridge/server.js', 'bridge/common.js', 'bridge/run.js', 'bridge/config.json',
  'bridge/test/regress.js', 'bridge/test/blocks.js', 'bridge/test/select.js', 'bridge/test/fake-claude.js', 'bridge/test/fake-jcode.js', 'bridge/test/js-fallback.js',
];
// files that are never read by a check: a change there selects nothing beyond the smoke tier
const INERT = [/^CHANGELOG\.md$/, /^versions\.json$/];

function git(args) { const r = spawnSync('git', args, { cwd: ROOT, encoding: 'utf8' }); return r.status === 0 ? r.stdout : null; }

// the files a range changed. No range: since the merge base with origin/develop, plus what is not committed yet.
// A range is anything `git diff` takes (A..B, A...B); a single commit means that commit's own change.
function changedFiles(range) {
  let out;
  if (!range) {
    const base = (git(['merge-base', 'HEAD', 'origin/develop']) || '').trim();
    if (!base) return { error: 'no merge base with origin/develop (fetch it, or name a range)' };
    out = (git(['diff', '--name-only', base]) || '') + (git(['ls-files', '--others', '--exclude-standard']) || '');
    range = base.slice(0, 10) + '..(working tree)';
  } else if (!range.includes('..')) {
    out = git(['diff', '--name-only', range + '^!']);
  } else out = git(['diff', '--name-only', range]);
  if (out === null) return { error: 'git diff could not read the range ' + range };
  return { range, files: [...new Set(out.split('\n').map((s) => s.trim()).filter(Boolean))] };
}

// the Rust module graph of the tree as it is now: which source files a change of one file reaches inside the hub
let rustGraph = null;
function crateMod(p) { const m = /^native\/crates\/([^/]+)\/src\/(?:bin\/)?(modules\/[^/.]+|[^/.]+)/.exec(p); return m ? [m[1], m[2]] : [null, null]; }
function walkRs(dir, acc) { let ents = []; try { ents = fs.readdirSync(dir, { withFileTypes: true }); } catch { return acc; } for (const e of ents) { const p = path.join(dir, e.name); if (e.isDirectory()) walkRs(p, acc); else if (e.name.endsWith('.rs')) acc.push(p); } return acc; }
function loadRustGraph() {
  if (rustGraph) return rustGraph;
  const crates = path.join(ROOT, 'native', 'crates');
  const files = []; for (const c of fs.existsSync(crates) ? fs.readdirSync(crates) : []) walkRs(path.join(crates, c, 'src'), files);
  const intra = new Map(), uses = new Map(), modFiles = new Map();
  for (const f of files) {
    const rp = path.relative(ROOT, f).split(path.sep).join('/'); const [c, m] = crateMod(rp); const t = fs.readFileSync(f, 'utf8');
    const k = c + '/' + m; if (!modFiles.has(k)) modFiles.set(k, []); modFiles.get(k).push(rp);
    for (const x of new Set([...t.matchAll(/\bcrate::(modules::[a-z_0-9]+|[a-z_0-9]+)/g)].map((y) => y[1].replace('::', '/')))) { const key = c + '/' + x; if (!intra.has(key)) intra.set(key, new Set()); intra.get(key).add(k); }
    if (rp.includes('/modules/')) for (const x of new Set([...t.matchAll(/\bsuper::([a-z_0-9]+)/g)].map((y) => y[1]))) { const key = c + '/modules/' + x; if (!intra.has(key)) intra.set(key, new Set()); intra.get(key).add(k); }
    const refs = new Set();
    for (const [, cr, mo] of t.matchAll(/\b(pgm_[a-z_]+_internal|vr_core)::([a-z_0-9]+)/g)) refs.add(cr.replace(/_/g, '-') + '/' + mo);
    for (const [, cr] of t.matchAll(/\b(pgm_[a-z_]+_internal|vr_core)::\{/g)) refs.add(cr.replace(/_/g, '-') + '/*');
    for (const r of refs) { if (!uses.has(r)) uses.set(r, new Set()); uses.get(r).add(k); }
  }
  rustGraph = { intra, uses, modFiles };
  return rustGraph;
}
// the source files (of any crate) whose behaviour a change of `rp` can reach: the module, its users, transitively.
// A crate root (lib.rs, main.rs) or a Cargo.toml reaches the whole crate and everything that uses it (root: true).
function rustReach(rp) {
  const [c, m] = crateMod(rp);
  if (!c) return { files: new Set(), root: /^native\/crates\/[^/]+\/Cargo\.toml$/.test(rp) };
  if ((m === 'lib' || m === 'main') && c !== 'vr-hub') return { files: new Set(), root: true };
  const g = loadRustGraph(); const seen = new Set([c + '/' + m]), stack = [c + '/' + m], files = new Set();
  while (stack.length) {
    const k = stack.pop(); (g.modFiles.get(k) || []).forEach((f) => files.add(f));
    const [kc] = k.split('/');
    for (const u of g.intra.get(k) || []) if (!seen.has(u)) { seen.add(u); stack.push(u); }
    for (const u of [...(g.uses.get(k) || []), ...(g.uses.get(kc + '/*') || [])]) if (!seen.has(u)) { seen.add(u); stack.push(u); }
  }
  return { files, root: false };
}
// cargo workspace: crate -> crates it depends on, and the reverse (who depends on a crate)
let cargoDeps = null;
function workspace() {
  if (cargoDeps) return cargoDeps;
  const r = spawnSync('cargo', ['metadata', '--format-version', '1', '--no-deps', '--offline'], { cwd: path.join(ROOT, 'native'), encoding: 'utf8', maxBuffer: 64 << 20 });
  const deps = new Map();
  try { const meta = JSON.parse(r.stdout); const ws = new Set(meta.packages.map((p) => p.name)); for (const p of meta.packages) deps.set(p.name, new Set(p.dependencies.map((d) => d.name).filter((n) => ws.has(n)))); } catch { /* no cargo here: crate edges unknown */ }
  cargoDeps = deps; return deps;
}
function dependents(crates) { // crates and everything that depends on them (directly or not)
  const deps = workspace(), out = new Set(crates); let grew = true;
  while (grew) { grew = false; for (const [c, ds] of deps) if (!out.has(c) && [...ds].some((d) => out.has(d))) { out.add(c); grew = true; } }
  return out;
}
function onlyModLines(range, f) { // a lib.rs / main.rs change that only adds or removes `mod` / `use` lines and comments
  if (!range || /working tree/.test(range)) return false;
  const d = git(['diff', '-U0', range.includes('..') ? range : range + '^!', '--', f]) || '';
  const ch = d.split('\n').filter((l) => /^[+-]/.test(l) && !/^(\+\+\+|---)/.test(l));
  return ch.length > 0 && ch.every((l) => /^[+-]\s*(\/\/.*|pub (\(crate\) )?(mod|use) .*|mod .*|use .*|)$/.test(l));
}

// blocks whose mapped files a change reaches, in one mode ('js' | 'rust'), with the reason for each
function affected(files, mode, blocks, map, range) {
  const reasons = new Map(); const add = (id, why) => { if (!reasons.has(id)) reasons.set(id, why); };
  const all = (why) => { for (const b of blocks) add(b.id, why); return { reasons, everything: why }; };
  const central = files.filter((f) => CENTRAL.includes(f));
  if (central.length) return all('central file changed: ' + central.join(', '));
  if (!map || !map.blocks) return all('no impact map (bridge/test/impact-map.json): everything');
  const live = files.filter((f) => !INERT.some((r) => r.test(f)));
  const reach = new Set(), crates = new Set(); let hubRoot = '';
  const hubCrates = mode === 'rust' ? (() => { const deps = workspace(), s = new Set(['vr-hub']), st = ['vr-hub']; while (st.length) for (const d of deps.get(st.pop()) || []) if (!s.has(d)) { s.add(d); st.push(d); } return s; })() : new Set();
  for (const f of live) {
    const m = /^native\/crates\/([^/]+)\//.exec(f);
    if (!m) continue;
    if (!/\.rs$|Cargo\.toml$/.test(f) && !f.includes('/src/')) continue; // a crate's README or docs: only who reads them
    crates.add(m[1]);
    if (/\/src\/(lib|main)\.rs$/.test(f) && onlyModLines(range, f)) continue;
    const r = rustReach(f);
    if (r.root && hubCrates.has(m[1])) hubRoot = f;
    r.files.forEach((x) => reach.add(x));
  }
  const crateReach = crates.size ? dependents(crates) : new Set();
  for (const b of blocks) {
    if (b.modes && !b.modes.includes(mode)) continue; // not run in this mode at all
    const e = (map.blocks[b.id] || {})[mode];
    if (!e) { add(b.id, 'not in the impact map yet'); continue; }
    const hit = (e.files || []).filter((f) => live.includes(f));
    if (hit.length) { add(b.id, 'reads or serves ' + hit.slice(0, 3).join(', ')); continue; }
    const rs = (e.rs || []).filter((f) => reach.has(f));
    if (rs.length) { add(b.id, 'Rust module ' + rs.slice(0, 3).map((x) => x.split('/').pop()).join(', ')); continue; }
    if (hubRoot && e.hub) { add(b.id, 'crate root of the hub changed: ' + hubRoot); continue; }
    const cr = (e.crates || []).filter((c) => crateReach.has(c));
    if (cr.length) { add(b.id, 'runs ' + cr.slice(0, 3).join(', ')); continue; }
  }
  return { reasons };
}

module.exports = { CENTRAL, changedFiles, affected, rustReach, dependents, workspace };

if (require.main === module) {
  const argv = process.argv.slice(2); const i = argv.indexOf('--affected');
  const range = i >= 0 && argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[i + 1] : '';
  const mode = argv.includes('--rust-hub') ? 'rust' : 'js';
  const ch = changedFiles(range); if (ch.error) { console.error(ch.error); process.exit(2); }
  const blocks = require('./blocks.js'); let map = null; try { map = JSON.parse(fs.readFileSync(path.join(__dirname, 'impact-map.json'), 'utf8')); } catch {}
  const r = affected(ch.files, mode, blocks.filter((b) => !b.archive), map, ch.range);
  console.log(`${ch.range}: ${ch.files.length} files changed; ${mode} mode: ${r.everything ? 'everything (' + r.everything + ')' : r.reasons.size + ' blocks'}`);
  if (!r.everything) for (const [id, why] of r.reasons) console.log(`  ${id.padEnd(24)} ${why}`);
}
