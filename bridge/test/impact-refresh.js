#!/usr/bin/env node
// Refreshes bridge/test/impact-map.json: for every block of the suite and each mode, the repository files it reads or
// that serve the hub routes it calls, the Rust source files that handle those routes, and the crates of the programs it
// builds or starts. `regress.js --affected` selects blocks with it (bridge/test/select.js). Built from the test audit's
// scripts (team note plans/test-audit.md: the per-check recorder and its route / file / crate mapping).
//
//   node bridge/test/impact-refresh.js --run                    runs the suite in both modes with VR_TEST_TRACE, then maps
//   node bridge/test/impact-refresh.js <js-trace> <rust-trace>  maps two traces made with VR_TEST_TRACE=<file>
//   ... --out <file>                                            writes there instead of bridge/test/impact-map.json
// A block that did not run in a mode keeps what the map had for it (a partial run refreshes only what it ran).
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const ROOT = path.join(__dirname, '..', '..');
const MAP = path.join(__dirname, 'impact-map.json');
const argv = process.argv.slice(2);
const outAt = argv.indexOf('--out'); const OUT = outAt >= 0 ? argv[outAt + 1] : MAP;
const INFRA_ROUTES = new Set(['/api/login', '/api/check', '/api/status', '/', '/api/logout']); // every block uses these: a change there is central
const BIN_CRATE = { 'vr-host': 'vr-host', 'vr-hub': 'vr-hub', 'vr-run': 'vr-run', 'vr-data': 'vr-data', 'pgm-setup': 'vr-setup', interop: 'vr-core', 'vr-desktop': 'vr-desktop' };

function traces() {
  if (argv.includes('--run')) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vr-impact-'));
    const runs = [['js', []], ['rust', ['--rust-hub']]].map(([m, extra]) => {
      const f = path.join(dir, m + '.json');
      console.log(`running the suite (${m} mode) with VR_TEST_TRACE …`);
      const r = spawnSync(process.execPath, [path.join(__dirname, 'regress.js'), '--no-prod', ...extra], { cwd: ROOT, env: { ...process.env, VR_TEST_TRACE: f }, stdio: ['ignore', 'inherit', 'inherit'] });
      if (r.status !== 0) console.log(`(the ${m} run ended with ${r.status}: the map is still made from what ran)`);
      return f;
    });
    return runs;
  }
  const files = argv.filter((a, i) => !a.startsWith('--') && argv[i - 1] !== '--out');
  if (files.length < 1) { console.error('usage: impact-refresh.js --run | <js-trace> [<rust-trace>] [--out <file>]'); process.exit(2); }
  return files;
}

// route literals: Rust handlers (not the router / start-up files) and the JavaScript hub's files
function walk(dir, ext, acc = []) { let es = []; try { es = fs.readdirSync(dir, { withFileTypes: true }); } catch { return acc; } for (const e of es) { const p = path.join(dir, e.name); if (e.isDirectory()) walk(p, ext, acc); else if (e.name.endsWith(ext)) acc.push(p); } return acc; }
const rel = (p) => path.relative(ROOT, p).split(path.sep).join('/');
const rsRoutes = new Map(), jsRoutes = new Map();
for (const f of walk(path.join(ROOT, 'native', 'crates'), '.rs')) {
  const rp = rel(f); if (!/\/src\//.test(rp) || /vr-hub\/src\/(modules\/mod|main|front)\.rs$/.test(rp)) continue;
  const lits = new Set([...fs.readFileSync(f, 'utf8').matchAll(/"(\/(?:api|install|internal|v1|p|mcp|llm|__sync|__pgm|pgm|pub|app-signin|node)[^"\s{}]*)"/g)].map((m) => m[1]));
  if (lits.size) rsRoutes.set(rp, lits);
}
for (const f of fs.readdirSync(path.join(ROOT, 'bridge')).filter((n) => n.endsWith('.js'))) {
  const lits = new Set([...fs.readFileSync(path.join(ROOT, 'bridge', f), 'utf8').matchAll(/['"`](\/(?:api|v1|install|internal|__sync|p|mcp|llm|pub|app-signin|node)[^'"`\s${}?]*)/g)].map((m) => m[1]));
  if (lits.size) jsRoutes.set('bridge/' + f, lits);
}
function matchFiles(route, table) { // the most specific handler(s) of a route
  const best = new Map();
  for (const [f, lits] of table) for (const l of lits) { if (l.length < 5) continue; if (route === l || (l.endsWith('/') && route.startsWith(l)) || route.startsWith(l + '/')) best.set(f, Math.max(best.get(f) || 0, l.length)); }
  if (!best.size) return [];
  const m = Math.max(...best.values()); return [...best].filter(([, v]) => v >= m).map(([f]) => f);
}
// cargo workspace: a crate and the crates it depends on
const meta = require('./select.js').cargoMeta();
if (!meta.packages.length) { console.error('cargo metadata could not run here: the map needs the crates (install the Rust toolchain, or run where the suite builds)'); process.exit(2); }
const ws = new Set(meta.packages.map((p) => p.name));
const deps = new Map(meta.packages.map((p) => [p.name, p.dependencies.map((d) => d.name).filter((n) => ws.has(n))]));
const down = (c) => { const s = new Set([c]), st = [c]; while (st.length) for (const d of deps.get(st.pop()) || []) if (!s.has(d)) { s.add(d); st.push(d); } return s; };
const tracked = new Set((spawnSync('git', ['ls-files'], { cwd: ROOT, encoding: 'utf8' }).stdout || '').split('\n').filter(Boolean));

function mapBlock(b, t) {
  const files = new Set(), rs = new Set(), crates = new Set(); let hub = false;
  const toRepo = (p) => { // a path the suite read: the repository's own file, or the scratch hub's copy of one
    if (typeof p !== 'string') return '';
    let r = '';
    if (t.root && p.startsWith(t.root + path.sep)) r = path.relative(t.root, p);
    else if (t.scratch && p.startsWith(t.scratch + path.sep)) r = path.relative(t.scratch, p);
    r = r.split(path.sep).join('/');
    return tracked.has(r) ? r : '';
  };
  for (const f of b.fetch || []) {
    const [port, route] = f.split(' ');
    if (String(t.port) !== port) continue; // the fakes (Ollama, Forgejo, a second hub) are not the hub
    hub = true; if (INFRA_ROUTES.has(route)) continue;
    const r = t.mode === 'rust' ? matchFiles(route, rsRoutes) : [];
    if (r.length) r.forEach((x) => rs.add(x)); else matchFiles(route, jsRoutes).forEach((x) => files.add(x));
  }
  for (const p of b.read || []) { const r = toRepo(p); if (r) files.add(r); }
  for (const s of b.spawn || []) {
    const w = s.split(' '); const bin = path.basename(w[0]);
    if (BIN_CRATE[bin]) down(BIN_CRATE[bin]).forEach((c) => crates.add(c));
    for (const a of w.slice(1)) { const r = toRepo(a); if (r) files.add(r); } // node --check <file>, sh <script>, a file given to a program
    if (bin === 'cargo') { const i = w.indexOf('-p'); if (i > 0 && ws.has(w[i + 1])) down(w[i + 1]).forEach((c) => crates.add(c)); else if (/^(build|test)$/.test(w[1])) ws.forEach((c) => crates.add(c)); }
  }
  return { files: [...files].sort(), rs: [...rs].sort(), crates: [...crates].sort(), hub };
}

const old = (() => { try { return JSON.parse(fs.readFileSync(OUT, 'utf8')); } catch { return { blocks: {} }; } })();
const blocks = require('./blocks.js');
const out = { about: 'bridge/test/impact-refresh.js made this from traced suite runs; regress.js --affected reads it (bridge/test/README.md)', generated: new Date().toISOString().slice(0, 10), commit: (spawnSync('git', ['rev-parse', '--short', 'HEAD'], { cwd: ROOT, encoding: 'utf8' }).stdout || '').trim(), blocks: {} };
for (const b of blocks) out.blocks[b.id] = { ...(old.blocks[b.id] || {}) };
let n = 0;
const traceFiles = traces();
for (const f of traceFiles) {
  let t; try { t = JSON.parse(fs.readFileSync(f, 'utf8')); } catch (e) { console.error('cannot read ' + f + ': ' + e.message); process.exit(2); }
  for (const [id, b] of Object.entries(t.blocks || {})) { if (!out.blocks[id]) continue; out.blocks[id][t.mode] = mapBlock(b, t); n++; }
}
// a block also depends on what the blocks it needs made (their files, transitively; not core's, which every block
// needs), and a block that reads the page through core's `html` / `indexHtml` (or the csp and static facts core works
// out from it) depends on the page's files
const src = fs.readFileSync(path.join(__dirname, 'regress.js'), 'utf8');
const bodies = new Map(); { const re = /^  await block\('([^']+)', async \(\) => \{$/gm; let m, prev = null; while ((m = re.exec(src))) { if (prev) bodies.set(prev.id, src.slice(prev.at, m.index)); prev = { id: m[1], at: m.index }; } if (prev) bodies.set(prev.id, src.slice(prev.at)); }
const byId = new Map(blocks.map((b) => [b.id, b]));
const needsAll = (id, seen = new Set()) => { for (const n of (byId.get(id) || {}).needs || []) if (!seen.has(n) && n !== 'core') { seen.add(n); needsAll(n, seen); } return seen; };
for (const mode of ['js', 'rust']) {
  const own = new Map(Object.entries(out.blocks).map(([id, m]) => [id, m[mode] ? { files: [...m[mode].files], rs: [...m[mode].rs], crates: [...m[mode].crates] } : null]));
  const page = (own.get('core') || { files: [] }).files.filter((f) => f.startsWith('web/'));
  for (const [id, m] of Object.entries(out.blocks)) {
    const e = m[mode]; if (!e) continue;
    const add = (k, xs) => { e[k] = [...new Set([...e[k], ...xs])].sort(); };
    for (const n of needsAll(id)) { const o = own.get(n); if (o) { add('files', o.files); add('rs', o.rs); add('crates', o.crates); } }
    if (/\b(html|indexHtml|csp|missing66)\b/.test(bodies.get(id) || '')) add('files', page); // core's page text and what it works out from it
  }
}
for (const id of Object.keys(out.blocks)) if (!Object.keys(out.blocks[id]).length) delete out.blocks[id];
// ids the table lists that no trace saw (a stale entry, or an id only one mode reports and only one trace was given)
const seenIds = new Set(); for (const f of traceFiles) { try { for (const b of Object.values(JSON.parse(fs.readFileSync(f, 'utf8')).blocks || {})) b.ids.forEach((x) => seenIds.add(x)); } catch {} }
const never = blocks.filter((b) => !b.archive && b.id !== 'final').flatMap((b) => b.ids).filter((x) => !seenIds.has(x));
if (never.length) console.log(`ids in blocks.js no trace reported (stale, or a mode not traced): ${never.join(' ')}`);
// one line per block and mode, so a refresh's diff shows which block's map changed
const lines = Object.entries(out.blocks).map(([id, m]) => `  ${JSON.stringify(id)}: {\n${Object.entries(m).map(([mode, e]) => `    ${JSON.stringify(mode)}: ${JSON.stringify(e)}`).join(',\n')}\n  }`);
fs.writeFileSync(OUT, `{\n "about": ${JSON.stringify(out.about)},\n "generated": ${JSON.stringify(out.generated)},\n "commit": ${JSON.stringify(out.commit)},\n "blocks": {\n${lines.join(',\n')}\n }\n}\n`);
const changed = JSON.stringify(old.blocks) !== JSON.stringify(out.blocks);
console.log(`${OUT}: ${n} block traces mapped, ${Object.keys(out.blocks).length} blocks in the map${changed ? ' (changed)' : ' (unchanged)'}`);
