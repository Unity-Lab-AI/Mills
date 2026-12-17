// VR_TEST_TRACE=<file>: records, per block of the suite, the hub routes it fetched, the repository files it read and the
// programs it started, and writes them to <file> when the run ends. bridge/test/impact-refresh.js turns one trace per
// mode into bridge/test/impact-map.json. Required by regress.js before anything else, so the hooks see every call.
// (Built from the test audit's recorder, team note plans/test-audit.md.)
'use strict';
const fs = require('fs');
const cp = require('child_process');
const out = process.env.VR_TEST_TRACE;
const t = { on: !!out, cur: null, blocks: {}, info: () => ({}) };
const cur = () => t.cur && (t.blocks[t.cur] = t.blocks[t.cur] || { fetch: new Set(), read: new Set(), spawn: new Set(), ids: [] });
if (out) {
  const rRead = fs.readFileSync;
  fs.readFileSync = function (f, ...a) { try { const c = cur(); if (c && typeof f === 'string') c.read.add(f); } catch { /* never in the way */ } return rRead.call(this, f, ...a); };
  for (const k of ['spawn', 'spawnSync', 'execFileSync', 'execFile', 'execSync', 'exec', 'fork']) {
    const o = cp[k];
    cp[k] = function (cmd, args, ...rest) { try { const c = cur(); if (c) c.spawn.add([String(cmd), ...(Array.isArray(args) ? args.slice(0, 8).map(String) : [])].join(' ').slice(0, 300)); } catch { /* never in the way */ } return o.call(this, cmd, args, ...rest); };
  }
  const of = globalThis.fetch;
  globalThis.fetch = function (u, ...a) { try { const c = cur(); if (c) { const x = new URL(String(u && u.url ? u.url : u)); c.fetch.add(x.port + ' ' + x.pathname); } } catch { /* never in the way */ } return of.call(this, u, ...a); };
  process.on('exit', () => {
    try { fs.writeFileSync(out, JSON.stringify({ ...t.info(), blocks: Object.fromEntries(Object.entries(t.blocks).map(([k, v]) => [k, { fetch: [...v.fetch], read: [...v.read], spawn: [...v.spawn], ids: v.ids }])) })); } catch { /* nothing to write to */ }
  });
}
t.enter = (id) => { t.cur = id; cur(); }; // a block that ran and touched nothing still gets its (empty) entry
t.leave = () => { t.cur = null; };
t.mark = (id) => { const c = cur(); if (c) c.ids.push(id); };
module.exports = t;
