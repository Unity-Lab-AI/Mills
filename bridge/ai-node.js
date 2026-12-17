#!/usr/bin/env node
// VibeRoller AI Host: this machine lends its AI to a VibeRoller hub that runs somewhere else (the lab server), so
// nobody's login ever sits on the server. It connects OUT to the hub over HTTPS (no port opens here) and offers:
//   providers  its Claude Code login (and/or an Anthropic key, OpenAI-compatible endpoints such as a local Ollama):
//              Work runs and API answers for the people it allows run HERE, Claude Code in this machine's own worktree
//              of the project, and the hub relays the words back to the person's browser
//   engines    Unity's local engines (Ollama / image / voice / speech), reached by name only
//   pc         direct computer access for its owner's Work runs (pc.folder): the PC tools act on that folder here
//              instead of going through the browser
//
// Config: ai-node.json next to this file (the Download panel hands it out filled in: Settings → My AI hosts).
//   { "hub", "id" (UUID), "token", "user", "nickname", "providers": [...], "engines": {...}, "pc": { "folder" },
//     "work": { "hubRepo", "projectsRoot", "claudeCommand", "claudeArgs" } }   (bridge/ai-node.example.json has it all)
// Run:  node ai-node.js [--config <file>]      Service from boot: host-tools/install-ai-host-service (Windows + Linux).
//
// Protocol (hub side: bridge/ai-nodes.js): POST /node/hello (nonce + what we offer → nickname + the hub's nonce; both
// sides derive the same AES-256-GCM session key from the secret and the nonces, and Work jobs + their events travel
// sealed with it, on top of TLS), GET /node/poll (jobs + cancels), POST /node/reply, POST /node/events.
// The knife (stop-viberoller-ai-host / ai-host.off next to this file) pauses the host: it stops polling, so the hub
// sees it offline; the heart removes the file and it carries on by itself.
'use strict';

const fs = require('fs');
const path = require('path');
const os = require('os');
const crypto = require('crypto');
const { spawn, spawnSync } = require('child_process');

const VERSION = '3.3.0'; // this file's module version (versions.json); the hub shows it under My AI hosts
const CAPS = ['relay', 'update']; // told to the hub in hello: login relays, self-update (older hosts send none)
const SELFTEST = process.argv.includes('--selftest'); // load everything, then exit 0: an update is tried this way first
const CFG_FILE = process.argv.includes('--config') ? process.argv[process.argv.indexOf('--config') + 1] : path.join(__dirname, 'ai-node.json');
const PAUSE_FILE = path.join(__dirname, 'ai-host.off');
const LOCK_FILE = path.join(__dirname, 'ai-node.lock');
const cfg = (() => { try { return JSON.parse(fs.readFileSync(CFG_FILE, 'utf8')); } catch (e) { console.error(`[ai-host] Cannot read ${CFG_FILE}: ${e.message}`); process.exit(1); } })();
const HUB = String(cfg.hub || '').replace(/\/+$/, '');
const ID = String(cfg.id || cfg.name || ''), TOKEN = String(cfg.token || ''), USER = String(cfg.user || '');
const ENGINES = cfg.engines && typeof cfg.engines === 'object' ? cfg.engines : {};
// a provider switched off in the control app ("enabled": false) is not offered at all
const PROVIDERS = Array.isArray(cfg.providers) ? cfg.providers.filter((p) => p && p.id && p.enabled !== false) : [];
const PC_FOLDER = cfg.pc && cfg.pc.folder ? path.resolve(String(cfg.pc.folder)) : '';
const WORK = cfg.work && typeof cfg.work === 'object' ? cfg.work : {};
// Settings the control app (bridge/vr-host.js) edits; every one has a safe default, so an older ai-node.json just works
const SEC = cfg.security && typeof cfg.security === 'object' ? cfg.security : {};
const num = (v, lo, hi, d) => { const n = Number(v); return Number.isFinite(n) && n >= lo && n <= hi ? n : d; };
const RECONNECT_MAX_MS = num(cfg.reconnect && cfg.reconnect.maxDelaySeconds, 1, 60, 5) * 1000; // after the hub went away: 1 s, 2 s … this
const UPDATE_QUIET_MS = num(cfg.update && cfg.update.quietMinutes, 1, 60, 3) * 60000; // an update waits for this long with nothing in flight
const UPDATE_CHECK_MS = num(cfg.update && cfg.update.checkMinutes, 1, 60, 5) * 60000; // how often to ask the hub for an update
if (!/^https?:\/\//.test(HUB) || !ID || !TOKEN) { console.error('[ai-host] ai-node.json needs hub, id (or name) and token.'); process.exit(1); }
// the token and everything this host lends travel to the hub: never over plain http to another machine
if (!/^https:\/\//.test(HUB) && !/^http:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?$/.test(HUB) && SEC.allowInsecureHub !== true) {
  console.error(`[ai-host] ${HUB} is not https: the token would cross the network in the clear. Use the hub's https address (or set security.allowInsecureHub in the control app, on a network you trust).`); process.exit(1);
}
// the config holds the token: only its owner may read it (Linux / macOS; on Windows the control app locks it down)
if (process.platform !== 'win32') { try { if (fs.statSync(CFG_FILE).mode & 0o077) { fs.chmodSync(CFG_FILE, 0o600); console.log('[ai-host] made ai-node.json readable by its owner only (it holds the token)'); } } catch {} }
if (WORK.hubRepo) process.env.VIBEROLLER_HUB_REPO = path.resolve(String(WORK.hubRepo));
const headers = { 'X-VR-Host': ID, 'X-VR-Host-Token': TOKEN, 'X-VR-Node': ID, 'X-VR-Node-Token': TOKEN, 'X-VR-Host-Version': VERSION };
const UPDATE_NOW = path.join(__dirname, '.update-now'); // "node ai-node.js --update": the running host updates at its next quiet moment
// The program a live pid runs (lower case), or '' when that cannot be read (then the pid counts as a host, as before).
// After a power-off Windows hands the old pids to other programs at boot, so "the pid in the lock is alive" has to be
// "it is still node" (the native host's fix of 5.87.0): Windows asks tasklist (no window), Linux reads /proc/<pid>/exe.
function pidImage(pid) {
  try {
    if (process.platform === 'win32') {
      const r = spawnSync('tasklist', ['/FI', `PID eq ${pid}`, '/FO', 'CSV', '/NH'], { encoding: 'utf8', windowsHide: true, timeout: 10000 });
      if (r.status !== 0 || !r.stdout) return '';
      const m = /^"([^"]+)","(\d+)"/m.exec(r.stdout); // "node.exe","1234",... (no such process: an INFO line, no match)
      return m && Number(m[2]) === pid ? m[1].toLowerCase() : '-gone-';
    }
    if (process.platform === 'linux') return path.basename(fs.readlinkSync(`/proc/${pid}/exe`)).toLowerCase();
  } catch {}
  return '';
}
// one host per machine: a lock file with the running pid (exit code 2 = already running, like the hub's run.js)
(function singleInstance() {
  if (SELFTEST) return;
  try {
    const pid = Number(fs.readFileSync(LOCK_FILE, 'utf8').trim());
    if (pid && pid !== process.pid) {
      process.kill(pid, 0);
      const img = pidImage(pid);
      if (img && !img.includes('node')) throw new Error(`the lock's pid ${pid} is ${img}, not a host`); // a stale lock: take it over
      if (process.argv.includes('--update')) { fs.writeFileSync(UPDATE_NOW, new Date().toISOString()); console.log(`[ai-host] asked the running host (pid ${pid}) to update from the hub now; it does so as soon as nothing is in flight.`); process.exit(0); }
      console.log(`[ai-host] already running (pid ${pid}); nothing to do.`); process.exit(2);
    }
  } catch {} // no lock, unreadable, that pid is gone, or it is another program now
  fs.writeFileSync(LOCK_FILE, String(process.pid));
  const bye = () => { try { if (Number(fs.readFileSync(LOCK_FILE, 'utf8').trim()) === process.pid) fs.unlinkSync(LOCK_FILE); } catch {} };
  process.on('exit', bye); for (const s of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(s, () => process.exit(0));
})();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), '[ai-host]', ...a);
let nickname = String(cfg.nickname || ID), key = null, kid = '', pollMs = 25000;

// ---------- e2e envelope (mirror of the hub's) ----------
const derive = (secret, hostNonce, serverNonce) => Buffer.from(crypto.hkdfSync('sha256', Buffer.from(String(secret), 'utf8'), Buffer.from(hostNonce + serverNonce, 'hex'), 'viberoller-ai-host-v1', 32));
const keyId = (k) => 'vr-' + crypto.createHash('sha256').update(k).digest('hex').slice(0, 24);
function seal(obj) { const iv = crypto.randomBytes(12), c = crypto.createCipheriv('aes-256-gcm', key, iv); const ct = Buffer.concat([c.update(JSON.stringify(obj), 'utf8'), c.final(), c.getAuthTag()]); return { iv: iv.toString('base64'), ct: ct.toString('base64') }; }
function open(enc) {
  const iv = Buffer.from(String(enc.iv || ''), 'base64'), ct = Buffer.from(String(enc.ct || ''), 'base64');
  const d = crypto.createDecipheriv('aes-256-gcm', key, iv); d.setAuthTag(ct.subarray(ct.length - 16));
  return JSON.parse(Buffer.concat([d.update(ct.subarray(0, ct.length - 16)), d.final()]).toString('utf8'));
}

// ---------- hello: what this host offers; the hub answers with the nickname and its nonce ----------
async function hello() {
  const nonce = crypto.randomBytes(16).toString('hex');
  // shared with "the group" = the hub's team group ("@group", expanded by the hub), plus any users named one by one
  const providers = PROVIDERS.map((p) => ({ id: p.id, kind: relayKind(p), label: p.label, models: p.models, allowedUsers: [...(Array.isArray(p.allowedUsers) ? p.allowedUsers : []), ...(p.shareWithGroup ? ['@group'] : [])], max5h: p.max5h, max7d: p.max7d }));
  const r = await fetch(HUB + '/node/hello', { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify({ nonce, user: USER, providers, engines: Object.keys(ENGINES), pc: !!PC_FOLDER, version: VERSION, os: process.platform, caps: CAPS }), signal: AbortSignal.timeout(20000) });
  if (r.status === 401) throw Object.assign(new Error('the hub does not know this host (id / token): check ai-node.json, or make the host again in Settings → My AI hosts'), { auth: true });
  if (!r.ok) throw new Error('hello answered ' + r.status);
  const j = await r.json();
  key = derive(TOKEN, nonce, String(j.serverNonce || '')); kid = keyId(key);
  if (kid !== j.kid) { key = null; throw new Error('the key ids differ after the handshake (hub ' + j.kid + ', here ' + kid + '): is the token right?'); }
  nickname = j.nickname || nickname; pollMs = Number(j.pollMs) || pollMs;
  if (cfg.nickname !== nickname) { try { cfg.nickname = nickname; fs.writeFileSync(CFG_FILE, JSON.stringify(cfg, null, 2) + '\n'); if (typeof ownWrite === 'function') ownWrite(); } catch {} }
  log(`connected to ${HUB} as "${nickname}"${USER ? ' (' + USER + ')' : ''}: ${providers.length} provider(s) [${providers.map((p) => p.id).join(', ')}], engines ${Object.keys(ENGINES).join(', ') || 'none'}${PC_FOLDER ? ', computer access to ' + PC_FOLDER : ''}, key ${kid}`);
  setStatus({ connected: true, connectedAt: Date.now(), lastOkAt: Date.now(), nickname, kid, owner: USER, group: Array.isArray(j.group) ? j.group : [], hubVersion: (j.update && j.update.version) || '', lastError: '' });
  if (typeof updateConfirmed === 'function') updateConfirmed(); // reaching the hub is what makes an update good
  if (j.update && j.update.commit && typeof checkUpdate === 'function') setTimeout(checkUpdate, 5000);
}

// ---------- usage caps: this host's own view of its Claude windows, from the events of its runs ----------
const usage = {}; // provider id -> { five_hour: { utilization, resetsAt, status }, seven_day: {...} }
const toMs = (t) => { const n = typeof t === 'number' ? (t < 1e12 ? t * 1000 : t) : Date.parse(t); return Number.isFinite(n) ? n : null; };
function noteUsage(providerId, ev) {
  if (!/rate_limit/.test(String(ev.type || ''))) return;
  const info = ev.rate_limit_info || ev.rateLimitInfo || ev, kind = String(info.rateLimitType || info.rate_limit_type || info.type || '').toLowerCase();
  const w = /^(seven_day|weekly|7d)$/.test(kind) ? 'seven_day' : /^(five_hour|5h|session)$/.test(kind) ? 'five_hour' : null; // only the all-models windows: seven_day_opus / _sonnet / _overage_included are other limits
  if (!w) return;
  const u = usage[providerId] || (usage[providerId] = {}), prev = u[w] || {}, raw = info.utilization ?? info.usage ?? null, n = raw == null || raw === '' ? NaN : Number(raw);
  u[w] = { status: String(info.status || prev.status || ''), utilization: Number.isFinite(n) ? Math.max(0, Math.min(1, n > 1 ? n / 100 : n)) : prev.utilization ?? null, resetsAt: toMs(info.resetsAt || info.resets_at) || prev.resetsAt || null };
}
function overCap(p) {
  const u = usage[p.id] || {}, pc = (w) => (w && Number.isFinite(w.utilization) && (!w.resetsAt || w.resetsAt > Date.now()) ? w.utilization * 100 : 0);
  if (p.max5h && pc(u.five_hour) >= p.max5h) return `this host's 5-hour Claude usage is at its ${p.max5h}% cap`;
  if (p.max7d && pc(u.seven_day) >= p.max7d) return `this host's weekly Claude usage is at its ${p.max7d}% cap`;
  return '';
}

// ---------- engine + provider + pc jobs: one HTTP call here, the answer back whole ----------
async function reply(job, status, headersOut, body) {
  try { await fetch(HUB + '/node/reply', { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify({ id: job.id, status, headers: headersOut, body: body ? Buffer.from(body).toString('base64') : '' }), signal: AbortSignal.timeout(60000) }); }
  catch (e) { log('could not hand back a job:', e.message); }
}
// ---------- login relays: the hub's Claude Code / Codex run ON THE SERVER; only their model calls come here ----------
// This machine adds its own login (Claude: <configDir>/.credentials.json, Codex: <codexHome>/auth.json), forwards the call to
// the provider and streams the answer back. The token never leaves this machine, and nothing here touches a file the
// caller chose: the hub can only reach the two fixed provider addresses below, under /v1/ (Claude) or /responses (Codex).
const relays = require('./host-relay');
const relayKind = relays.relayKind;
const relayOpts = { sandbox: path.join(__dirname, '..', 'Api', 'sandbox'), log: (m) => log(m), claudeCommand: String(WORK.claudeCommand || 'claude') };
async function loginRelay(job, p) {
  const r = await relays.forward(p, { path: job.path, method: job.method, headers: job.headers, body: job.body ? Buffer.from(job.body, 'base64') : undefined }, relayOpts);
  const u = relays.usageFrom(r.headers); if (u) usage[p.id] = { ...(usage[p.id] || {}), ...u };
  const out = relays.passHeaders(r.headers);
  if (r.body && /text\/event-stream/i.test(r.headers.get('content-type') || '')) return streamBack(job, r, out);
  await reply(job, r.status, out, Buffer.from(await r.arrayBuffer()));
}
async function relayJob(job) {
  try {
    let base, extra = {};
    if (String(job.engine).startsWith('relay:')) {
      const p = PROVIDERS.find((x) => x.id === job.engine.slice(6) && relays.isRelay(x));
      if (!p) throw Object.assign(new Error('This host shares no such login.'), { status: 404 });
      const cap = overCap(p); if (cap) throw Object.assign(new Error(`${nickname}: ${cap}.`), { status: 429 });
      return await loginRelay(job, p);
    }
    if (String(job.engine).startsWith('provider:')) {
      const p = PROVIDERS.find((x) => x.id === job.engine.slice(9) && x.kind === 'openai');
      if (!p) throw Object.assign(new Error('This host offers no such endpoint.'), { status: 404 });
      base = String(p.baseUrl || ''); if (p.apiKey) extra = { authorization: 'Bearer ' + p.apiKey };
    } else {
      base = ENGINES[job.engine];
      if (!base) throw Object.assign(new Error('This host does not lend the ' + job.engine + ' engine.'), { status: 404 });
      // the hub may ask the engines for answers, never manage them: no model deletes / pulls / pushes / creates through
      // VibeRoller, only GET and POST (security.engineGuard: false lifts this, for an engine that needs more)
      if (SEC.engineGuard !== false && (!/^(GET|POST)$/i.test(job.method || 'GET') || /^\/api\/(delete|pull|push|create|copy|blobs)\b/i.test(String(job.path || '')))) throw Object.assign(new Error('This host does not let VibeRoller manage its engines (only use them).'), { status: 403 });
    }
    if (!/^\/[^\s]*$/.test(String(job.path || '')) || /(^|\/)\.\.(\/|$)|\/\//.test(String(job.path || '').split('?')[0])) throw Object.assign(new Error('bad path'), { status: 400 });
    const r = await fetch(String(base).replace(/\/+$/, '') + job.path, { method: job.method || 'GET', headers: { ...(job.headers && job.headers['content-type'] ? { 'content-type': job.headers['content-type'] } : {}), ...extra }, body: job.body ? Buffer.from(job.body, 'base64') : undefined, signal: AbortSignal.timeout(290000) });
    const ct = r.headers.get('content-type') || '';
    // a streamed answer (SSE, NDJSON) goes back piece by piece as the engine produces it, so words show up as they are made
    if (r.body && /text\/event-stream|ndjson|text\/plain/i.test(ct)) return streamBack(job, r, { 'content-type': ct });
    await reply(job, r.status, { 'content-type': ct }, Buffer.from(await r.arrayBuffer()));
  } catch (e) { await reply(job, e.status || 502, { 'content-type': 'application/json' }, Buffer.from(JSON.stringify({ error: { type: 'relay_error', message: e.message } }))); }
}
async function streamBack(job, r, hdrs) {
  const post = (b) => fetch(HUB + '/node/stream', { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify({ id: job.id, ...b }), signal: AbortSignal.timeout(60000) }).then((x) => x.status !== 404).catch(() => true);
  if (!(await post({ status: r.status, headers: hdrs }))) return; // the hub no longer waits for this job
  const reader = r.body.getReader(); let held = [], heldBytes = 0, lastSend = Date.now();
  const flush = async () => { if (!held.length) return true; const chunk = Buffer.concat(held); held = []; heldBytes = 0; lastSend = Date.now(); return post({ chunk: chunk.toString('base64') }); };
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      held.push(Buffer.from(value)); heldBytes += value.length;
      if (heldBytes >= 4096 || Date.now() - lastSend >= 60) { if (!(await flush())) { try { reader.cancel(); } catch {} return; } } // a few words at a time, never a flood of tiny requests
    }
    await flush(); await post({ done: true });
  } catch (e) { await post({ done: true, error: e.message }); }
}
// direct computer access: the PC tools on pc.folder, the same five the browser offers, never above the folder
function pcPath(p) {
  const segs = String(p || '').replace(/\\/g, '/').split('/').filter((s) => s && s !== '.');
  if (segs.includes('..')) throw new Error('Paths cannot go above the shared folder.');
  const full = path.join(PC_FOLDER, ...segs);
  if (full !== PC_FOLDER && !full.startsWith(PC_FOLDER + path.sep)) throw new Error('Paths cannot go above the shared folder.');
  return { full, rel: segs.join('/') };
}
const pcOps = {
  list({ path: p = '' }) { const { full } = pcPath(p); const out = fs.readdirSync(full, { withFileTypes: true }).map((e) => (e.isDirectory() ? e.name + '/' : e.name)).sort(); return out.join('\n') || '(empty folder)'; },
  read({ path: p }) { const { full } = pcPath(p); if (fs.statSync(full).size > 5e6) throw new Error('That file is larger than 5 MB.'); return fs.readFileSync(full, 'utf8'); },
  write({ path: p, content = '' }) { const { full, rel } = pcPath(p); if (!rel) throw new Error('Missing file name.'); fs.mkdirSync(path.dirname(full), { recursive: true }); fs.writeFileSync(full, String(content)); return 'Wrote ' + rel + ' (' + String(content).length + ' chars)'; },
  delete({ path: p }) { const { full, rel } = pcPath(p); if (!rel) throw new Error('Refusing to delete the whole folder.'); fs.rmSync(full, { recursive: true, force: true }); return 'Deleted ' + rel; },
  mkdir({ path: p }) { const { full, rel } = pcPath(p); fs.mkdirSync(full, { recursive: true }); return 'Created folder ' + rel; },
};
async function pcJob(job) {
  let out;
  try {
    if (!PC_FOLDER) throw new Error('This host offers no computer access (pc.folder is not set).');
    const name = String(job.path || '').slice(1), args = job.body ? JSON.parse(Buffer.from(job.body, 'base64').toString('utf8')) : {};
    if (!pcOps[name]) throw new Error('Unknown tool ' + name);
    out = { ok: true, result: pcOps[name](args || {}) };
  } catch (e) { out = { ok: false, error: e.message }; }
  await reply(job, 200, { 'content-type': 'application/json' }, Buffer.from(JSON.stringify(out)));
}

// ---------- Work jobs: Claude Code runs here, in this machine's worktree of the project ----------
const runs = new Map(); // job id -> { child, stopped }
// what is in flight right now (relayed answers, engine and PC jobs) and when the last job came: a restart for new code
// or an update waits until nothing is in flight and nothing came for 3 minutes, so it never cuts off an answer someone
// is waiting for (the moment a host restarts is usually the moment its owner is leaving)
let active = 0, lastJobAt = 0;
function track(p) { active++; lastJobAt = Date.now(); return Promise.resolve(p).finally(() => { active--; lastJobAt = Date.now(); }); }
const quiet = (ms = UPDATE_QUIET_MS) => !runs.size && !active && Date.now() - lastJobAt >= ms;

// ---------- status + control: what the heart & knife control app (bridge/vr-host.js) reads and asks ----------
// ai-node.status.json (next to this file, rewritten within a second of every change): running since, connected to which
// hub since when, its last heartbeat, what is in flight, paused, the last update. Requests from the control app are
// files it drops here, picked up within 2 s: .stop-now / .restart-now ("now" = at once, else as soon as nothing is in
// flight), .update-now (asks the hub for an update at once), ai-host.off (paused: the knife).
const STATUS_FILE = path.join(__dirname, 'ai-node.status.json');
const status = { pid: process.pid, version: VERSION, hub: HUB, id: ID, startedAt: Date.now(), connected: false, connectedAt: 0, lastOkAt: 0, downSince: 0, lastError: '', active: 0, runs: 0, lastJobAt: 0, paused: false, lastUpdate: '', lastUpdateAt: 0 };
let statusTimer = null;
function writeStatusNow() { clearTimeout(statusTimer); statusTimer = null; if (SELFTEST) return; try { fs.writeFileSync(STATUS_FILE + '.tmp', JSON.stringify(status, null, 2)); fs.renameSync(STATUS_FILE + '.tmp', STATUS_FILE); } catch {} }
function setStatus(patch) { Object.assign(status, patch, { at: Date.now() }); if (!statusTimer) statusTimer = setTimeout(writeStatusNow, 500); }
const noteUpdate = (text) => { log(text); setStatus({ lastUpdate: text, lastUpdateAt: Date.now() }); };
setInterval(() => setStatus({ active, runs: runs.size, lastJobAt, paused: fs.existsSync(PAUSE_FILE) }), 5000).unref();
const CTL_STOP = path.join(__dirname, '.stop-now'), CTL_RESTART = path.join(__dirname, '.restart-now');
setInterval(() => {
  for (const [file, code, what] of [[CTL_STOP, 0, 'stopping'], [CTL_RESTART, 3, 'restarting']]) {
    if (!fs.existsSync(file)) continue;
    let how = ''; try { how = fs.readFileSync(file, 'utf8').trim(); } catch {}
    if (how !== 'now' && (runs.size || active)) { setStatus({ pending: what + ' once nothing is in flight' }); continue; }
    fs.rmSync(file, { force: true });
    log(`${what}, as asked by the control app`); setStatus({ connected: false, pending: what }); writeStatusNow();
    process.exit(code);
  }
}, 2000).unref();
function stopRun(id, why) { const r = runs.get(id); if (!r || r.stopped) return; r.stopped = true; log(`stopping run ${id} (${why})`); kill(r.child); }
async function postEvents(jobId, batch) {
  try {
    const r = await fetch(HUB + '/node/events', { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify({ job: jobId, enc: seal(batch) }), signal: AbortSignal.timeout(30000) });
    const j = await r.json().catch(() => ({}));
    if (r.status === 404) return 'gone'; // the hub gave the run up: stop it here too
    return j.cancel ? 'cancel' : 'ok';
  } catch (e) { log('could not send events:', e.message); return 'ok'; }
}
function workDirFor(payload) {
  if (payload.sandbox) { const d = path.join(__dirname, '..', 'Api', 'sandbox'); fs.mkdirSync(d, { recursive: true }); return { dir: d, note: 'sandbox' }; }
  const worktree = require('./worktree');
  const tryEnsure = () => worktree.ensure(payload.account, payload.hub ? undefined : payload.project);
  try { return { dir: tryEnsure().dir, note: 'worktree' }; }
  catch (e) {
    if (!payload.repoUrl) throw new Error(`This host has no copy of the project ${payload.project} and the hub gave no address to clone it from (${e.message}).`);
    if (payload.hub) {
      const dest = process.env.VIBEROLLER_HUB_REPO || path.join(worktree.PROJECTS_ROOT, 'VibeRoller', '_repo');
      if (!fs.existsSync(path.join(dest, '.git'))) { log(`cloning VibeRoller from ${payload.repoUrl} into ${dest}`); fs.mkdirSync(path.dirname(dest), { recursive: true }); require('child_process').execFileSync('git', ['clone', '-q', '--', payload.repoUrl, dest], { stdio: 'ignore', windowsHide: true }); require('child_process').execFileSync('git', ['-C', dest, 'checkout', '-q', 'develop'], { stdio: 'ignore', windowsHide: true }); }
      process.env.VIBEROLLER_HUB_REPO = dest; delete require.cache[require.resolve('./worktree')];
      return { dir: require('./worktree').ensure(payload.account).dir, note: 'worktree (fresh clone)' };
    }
    log(`pulling in ${payload.project} from ${payload.repoUrl}`);
    worktree.clone(payload.repoUrl, payload.project, USER || 'host');
    return { dir: tryEnsure().dir, note: 'worktree (fresh clone)' };
  }
}
async function workJob(job) {
  let payload; try { payload = open(job.enc || {}); } catch { log('a Work job arrived in an envelope this key cannot open; saying hello again'); key = null; return; }
  const jobId = job.id, p = PROVIDERS.find((x) => x.id === payload.providerId);
  const events = []; let flushing = null, closed = false;
  const flush = async (final) => {
    if (flushing) await flushing;
    if (!events.length && !final) return;
    const batch = { events: events.splice(0), usage: p ? usage[p.id] || null : null, ...(final || {}) };
    flushing = postEvents(jobId, batch).then((r) => { if (r === 'cancel' || r === 'gone') stopRun(jobId, r === 'gone' ? 'the hub gave it up' : 'stopped by its person'); });
    await flushing;
  };
  const emit = (ev) => { events.push(ev); if (!closed && events.length >= 40) flush(); };
  if (!p || p.kind === 'openai') { emit({ type: 'bridge_error', text: 'This host no longer offers that provider for Work.' }); return flush({ done: true, code: 1 }); }
  const cap = overCap(p); if (cap) { emit({ type: 'bridge_error', text: `${nickname}: ${cap}. Pick another AI or wait for the window to reset.` }); return flush({ done: true, code: 1 }); }
  let wd; try { wd = workDirFor(payload); } catch (e) { emit({ type: 'bridge_error', text: `${nickname} could not prepare the folder: ${e.message}` }); return flush({ done: true, code: 1 }); }
  const mcpFile = path.join(__dirname, `.mcp-host-${jobId.replace(/[^A-Za-z0-9_-]/g, '')}.json`);
  const args = ['-p', '--output-format', 'stream-json', '--verbose', '--permission-mode', payload.sandbox ? 'default' : String(payload.permissionMode || 'acceptEdits')];
  if (payload.sandbox) args.push('--strict-mcp-config');
  else {
    const env = { MILLS_BRIDGE: String(payload.mcpBase || ''), MILLS_INTERNAL: String(payload.token || ''), MILLS_USER: String(payload.display || payload.account), MILLS_ACCOUNT: String(payload.account) };
    fs.writeFileSync(mcpFile, JSON.stringify({ mcpServers: { pc: { command: process.execPath, args: [path.join(__dirname, 'pc-tools-mcp.js')], env }, board: { command: process.execPath, args: [path.join(__dirname, 'board-mcp.js')], env }, team: { command: process.execPath, args: [path.join(__dirname, 'team-mcp.js')], env } } }));
    args.push('--mcp-config', mcpFile, '--strict-mcp-config');
    const tools = Array.isArray(payload.allowedTools) ? payload.allowedTools : [];
    if (!payload.hub) tools.push(`Bash(node ${path.join(__dirname, 'worktree.js').replace(/\\/g, '/')}:*)`);
    if (tools.length) args.push('--allowedTools', tools.join(','));
  }
  if (payload.systemPrompt) args.push('--append-system-prompt', String(payload.systemPrompt));
  if (payload.model) args.push('--model', String(payload.model));
  if (payload.resume) args.push('--resume', String(payload.resume));
  const pe = payload.env && typeof payload.env === 'object' ? payload.env : {};
  // a Work run's Claude fans out at most 5 subagents at once (its own default is 20; work.maxConcurrentSubagents moves it)
  const subcap = Math.trunc(Number(WORK.maxConcurrentSubagents === undefined ? 5 : WORK.maxConcurrentSubagents));
  const capEnv = subcap > 0 && !process.env.CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS ? { CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS: String(subcap) } : {};
  const who = String(payload.account || '').replace(/[^a-z0-9-]/g, '');
  const env = { ...process.env, ...(p.kind === 'claude-cli' && p.configDir ? { CLAUDE_CONFIG_DIR: String(p.configDir) } : {}), ...(p.kind === 'anthropic' && p.apiKey ? { ANTHROPIC_API_KEY: String(p.apiKey) } : {}), ...capEnv, ...pe,
    ...(who ? require('./fj').env(path.join(__dirname, '.fj', who), { url: pe.FORGEJO_URL, token: pe.FORGEJO_TOKEN, login: pe.FORGEJO_LOGIN }) : {}) }; // fj (the Forgejo CLI) signed in as the person, from the token the hub sent

  const command = String(WORK.claudeCommand || 'claude'), pre = Array.isArray(WORK.claudeArgs) ? WORK.claudeArgs : [];
  log(`run ${jobId} for ${payload.account}: ${payload.sandbox ? 'API answer' : payload.project + ' in ' + wd.dir} (${p.label}${payload.model ? ', ' + payload.model : ''})`);
  let child;
  try { const r = resolveCommand(command, env); child = spawn(r.file, [...r.pre, ...pre, ...args], { cwd: wd.dir, windowsHide: true, env, shell: r.shell }); }
  catch (e) { emit({ type: 'bridge_error', text: `${nickname} could not start claude: ${e.message}` }); try { fs.unlinkSync(mcpFile); } catch {} return flush({ done: true, code: 1 }); }
  const run = { child, stopped: false };
  runs.set(jobId, run);
  const timer = setInterval(() => flush(), 150);
  let buf = '';
  child.stdout.on('data', (chunk) => {
    buf += chunk; let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, i).trim(); buf = buf.slice(i + 1);
      if (!line) continue;
      try { const ev = JSON.parse(line); noteUsage(p.id, ev); emit(ev); } catch { emit({ type: 'raw', text: line }); }
    }
  });
  child.stderr.on('data', (d) => emit({ type: 'stderr', text: String(d) }));
  child.on('error', (e) => emit({ type: 'bridge_error', text: `${nickname} could not start claude: ${e.message}` }));
  child.on('close', async (code) => {
    closed = true; clearInterval(timer); runs.delete(jobId);
    try { fs.unlinkSync(mcpFile); } catch {}
    await flush({ done: true, code: run.stopped ? 130 : code });
    log(`run ${jobId} ended (code ${code})`);
  });
  child.stdin.end(String(payload.message || ''));
}
// How to start a command such as `claude` (Linux / macOS: as it is). On Windows Node starts no .cmd / .bat without a
// shell, and npm installs Claude Code as the shim claude.cmd, so: the name's .exe on the PATH; else its npm shim's script
// run by this node (the shim names it: "%dp0%\node_modules\...\cli.js"), so the long arguments (a system prompt with
// quotes and line breaks) pass untouched; else, last, through the shell.
function resolveCommand(command, env = process.env) {
  const plain = { file: command, pre: [], shell: false };
  if (process.platform !== 'win32') return plain;
  const ext = path.extname(command).toLowerCase();
  const dirs = path.isAbsolute(command) || command.includes('\\') || command.includes('/') ? [''] : String(env.PATH || env.Path || '').split(';').filter(Boolean);
  const find = (exts) => { for (const d of dirs) for (const e of exts) { const f = d ? path.join(d, command + e) : command + e; try { if (fs.statSync(f).isFile()) return f; } catch {} } return ''; };
  if (ext === '.exe' || ext === '.com') return plain;
  const exe = ext ? '' : find(['.exe']);
  if (exe) return { file: exe, pre: [], shell: false };
  const shim = ext === '.cmd' || ext === '.bat' ? find(['']) : find(['.cmd', '.bat']);
  if (!shim) return plain; // not found: let spawn say so
  try {
    const m = /"%~?dp0%?\\?([^"%]+\.(?:c|m)?js)"/i.exec(fs.readFileSync(shim, 'utf8'));
    const js = m && path.join(path.dirname(shim), ...m[1].split(/[\\/]+/));
    if (js && fs.existsSync(js)) return { file: process.execPath, pre: [js], shell: false };
  } catch {}
  return { file: shim, pre: [], shell: true };
}
function kill(child) { try { if (process.platform === 'win32') spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' }); else child.kill('SIGTERM'); } catch {} }

// ---------- new code or new config: restart on it by ourselves (run.js / the service start us again within seconds) ----------
// so an update reaches Gee's PC without anyone touching it. Waits until no relayed answer is in flight.
const WATCH = [__filename, path.join(__dirname, 'host-relay.js'), CFG_FILE];
const stamp = () => WATCH.map((f) => { try { return fs.statSync(f).mtimeMs; } catch { return 0; } }).join(',');
let started = stamp();
const ownWrite = () => { started = stamp(); }; // our own nickname write into the config is not a change to restart on
setInterval(() => {
  if (stamp() !== started && quiet(60000)) { log('new code or config here: restarting on it'); process.exit(3); }
  if (fs.existsSync(UPDATE_NOW) && !runs.size && !active) { fs.rmSync(UPDATE_NOW, { force: true }); log('asked to update now'); checkUpdate({ now: true }); }
}, 20000).unref();

// ---------- updates from the hub (on by default; "autoUpdate": false in ai-node.json switches them off) ----------
// The hub hands out the files a host runs, as it runs them itself, in a manifest signed with THIS host's secret (HMAC),
// so only the hub that knows our token can give us code. Checked after every hello and every 5 minutes, and acted on
// only between answers: the changed files are downloaded and checked against the manifest's sha256, the new version is
// started once on its own (--selftest: it must load), then swapped in with the old files kept in .update-backup, and we
// restart on it. A host that runs from a git checkout (a hub folder handed off to hosting, like Gee's PC) fast-forwards
// the checkout to the hub's commit instead (only when the checkout is clean). The first starts after an update are a
// trial: a version that has not reached the hub after 3 starts is put back and skipped from then on.
const AUTO_UPDATE = cfg.autoUpdate !== false;
const UPD = { trial: path.join(__dirname, '.update-trial.json'), bad: path.join(__dirname, '.update-bad'), backup: path.join(__dirname, '.update-backup'), stage: path.join(__dirname, '.update-staging') };
const sha256 = (b) => crypto.createHash('sha256').update(b).digest('hex');
const gitHere = (...a) => require('child_process').execFileSync('git', a, { cwd: __dirname, encoding: 'utf8', windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'], timeout: 120000, env: { ...process.env, GIT_TERMINAL_PROMPT: '0' } }).trim();
const IN_GIT = (() => { try { return gitHere('rev-parse', '--is-inside-work-tree') === 'true'; } catch { return false; } })();
(function trialStart() {
  if (SELFTEST) return;
  let t; try { t = JSON.parse(fs.readFileSync(UPD.trial, 'utf8')); } catch { return; }
  t.starts = (t.starts || 0) + 1;
  if (t.starts <= 3) { fs.writeFileSync(UPD.trial, JSON.stringify(t)); return; }
  console.log(`[ai-host] the update to ${t.to} has not reached the hub in 3 starts: going back to ${t.from}`);
  try { fs.writeFileSync(path.join(__dirname, 'ai-node.status.json'), JSON.stringify({ pid: process.pid, lastUpdate: `update to ${t.to} put back (it never reached the hub)`, lastUpdateAt: Date.now() })); } catch {}
  try {
    if (t.git) gitHere('reset', '-q', '--hard', t.from);
    else for (const f of fs.readdirSync(UPD.backup)) fs.copyFileSync(path.join(UPD.backup, f), path.join(__dirname, f));
    fs.writeFileSync(UPD.bad, String(t.to));
  } catch (e) { log('could not go back:', e.message); }
  fs.rmSync(UPD.trial, { force: true });
  process.exit(3); // run.js / the service start the old version again
})();
function updateConfirmed() {
  if (!fs.existsSync(UPD.trial)) return;
  let t = {}; try { t = JSON.parse(fs.readFileSync(UPD.trial, 'utf8')); } catch {}
  fs.rmSync(UPD.trial, { force: true }); fs.rmSync(UPD.backup, { recursive: true, force: true });
  noteUpdate(`update to ${t.to || 'the new version'} confirmed: it reached the hub`);
}
// the new version must at least load (every file it requires, its config): run it once with --selftest
function selftest(dir) {
  const r = spawnSync(process.execPath, [path.join(dir, 'ai-node.js'), '--selftest', '--config', CFG_FILE], { encoding: 'utf8', timeout: 30000, windowsHide: true });
  if (r.status !== 0) throw new Error('the new version does not start: ' + String(r.stderr || r.stdout || (r.error && r.error.message) || '').trim().split('\n').slice(-2).join(' ').slice(0, 300));
}
let updating = false, retry = null;
async function checkUpdate({ now = false } = {}) {
  if ((!AUTO_UPDATE && !now) || SELFTEST || updating || !key || fs.existsSync(UPD.trial)) return;
  if (now ? runs.size || active : !quiet()) { if (!now && !retry) retry = setTimeout(() => { retry = null; checkUpdate(); }, 60000); return; } // in use: try again in a minute
  updating = true;
  try {
    const r = await fetch(HUB + '/node/update', { headers, signal: AbortSignal.timeout(20000) });
    if (!r.ok) return; // an older hub hands out no updates
    const m = await r.json(), body = JSON.stringify({ version: m.version, commit: m.commit, files: m.files });
    const want = Buffer.from(crypto.createHmac('sha256', TOKEN).update(body).digest('hex')), got = Buffer.from(String(m.sig || ''));
    if (got.length !== want.length || !crypto.timingSafeEqual(got, want)) { log('an update manifest not signed by our hub: ignored'); return; }
    let bad = ''; try { bad = fs.readFileSync(UPD.bad, 'utf8').trim(); } catch {}
    if (bad && (bad === m.commit || bad === m.version)) return; // that one was tried and put back
    const files = (Array.isArray(m.files) ? m.files : []).filter((f) => f && /^[a-z0-9-]+\.js$/.test(f.name) && /^[0-9a-f]{64}$/.test(f.sha256));
    if (!files.some((f) => f.name === 'ai-node.js')) return;
    const changed = files.filter((f) => { try { return sha256(fs.readFileSync(path.join(__dirname, f.name))) !== f.sha256; } catch { return true; } });
    if (!changed.length) return;
    fs.rmSync(UPD.stage, { recursive: true, force: true }); fs.mkdirSync(UPD.stage, { recursive: true });
    if (IN_GIT) return gitUpdate(m, files);
    for (const f of files) {
      if (!changed.includes(f)) { fs.copyFileSync(path.join(__dirname, f.name), path.join(UPD.stage, f.name)); continue; }
      const d = await fetch(HUB + '/node/update/file/' + f.name, { headers, signal: AbortSignal.timeout(120000) });
      const b = Buffer.from(await d.arrayBuffer());
      if (!d.ok || sha256(b) !== f.sha256) throw new Error(`${f.name} did not match the signed manifest`);
      fs.writeFileSync(path.join(UPD.stage, f.name), b);
    }
    selftest(UPD.stage);
    if (runs.size) return; // a run started meanwhile: next time
    fs.rmSync(UPD.backup, { recursive: true, force: true }); fs.mkdirSync(UPD.backup, { recursive: true });
    for (const f of changed) { try { fs.copyFileSync(path.join(__dirname, f.name), path.join(UPD.backup, f.name)); } catch {} }
    fs.writeFileSync(UPD.trial, JSON.stringify({ from: VERSION, to: m.version || m.commit.slice(0, 7), starts: 0 }));
    for (const f of changed) fs.copyFileSync(path.join(UPD.stage, f.name), path.join(__dirname, f.name));
    noteUpdate(`updated from the hub to ${m.version} (${changed.map((f) => f.name).join(', ')}): restarting on it`); writeStatusNow();
    process.exit(3);
  } catch (e) { noteUpdate('update skipped: ' + e.message); }
  finally { updating = false; try { fs.rmSync(UPD.stage, { recursive: true, force: true }); } catch {} }
}
// a host running from a git checkout: fast-forward it to the hub's commit (fetching first), only when it is clean
function gitUpdate(m, files) {
  if (!/^[0-9a-f]{40}$/.test(String(m.commit || ''))) return;
  if (gitHere('status', '--porcelain', '--untracked-files=no')) { log(`this checkout has changes of its own, so it is not updated (the hub runs ${m.version})`); return; }
  const from = gitHere('rev-parse', 'HEAD');
  if (from === m.commit) return;
  try { gitHere('cat-file', '-e', m.commit + '^{commit}'); } catch { try { gitHere('fetch', '-q', '--all'); } catch (e) { log('update: git fetch failed:', String(e.stderr || e.message).trim().split('\n').pop()); return; } }
  try { gitHere('merge-base', '--is-ancestor', from, m.commit); } catch { log(`the hub's version (${m.commit.slice(0, 7)}) is not ahead of this checkout: not updated`); return; }
  const prefix = gitHere('rev-parse', '--show-prefix'); // e.g. "bridge/"
  for (const f of files) {
    const b = require('child_process').execFileSync('git', ['show', `${m.commit}:${prefix}${f.name}`], { cwd: __dirname, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    if (sha256(b) !== f.sha256) { log(`update: ${f.name} at ${m.commit.slice(0, 7)} differs from what the hub runs: not updated`); return; }
    fs.writeFileSync(path.join(UPD.stage, f.name), b);
  }
  selftest(UPD.stage);
  if (runs.size) return;
  fs.writeFileSync(UPD.trial, JSON.stringify({ git: true, from, to: m.commit, starts: 0 }));
  gitHere('merge', '--ff-only', '-q', m.commit);
  noteUpdate(`updated this checkout to the hub's ${m.version} (${m.commit.slice(0, 7)}): restarting on it`); writeStatusNow();
  process.exit(3);
}
setInterval(() => { checkUpdate(); }, UPDATE_CHECK_MS).unref(); // every 5 minutes by default (and after every hello, and when the hub's beat names a new version)
if (SELFTEST) { console.log('[ai-host] selftest: ' + VERSION + ' loads'); process.exit(0); }

// ---------- the loop ----------
// The poll is the heartbeat both ways: the hub counts this host up while it keeps polling, and every answer carries the
// hub's beat (time, version, commit). A failed poll means the hub (or the line to it) is down: reconnect within 1-5 s,
// log how long it was gone, and carry on as if nothing happened (the hub keeps our session across its restarts; if it
// lost it anyway, it answers 428 and we say hello again at once). A new hub version in the beat → look for an update.
(async function loop() {
  let paused = false, misses = 0, downSince = 0, hubCommit = '';
  for (;;) {
    if (fs.existsSync(PAUSE_FILE)) { if (!paused) { paused = true; log('paused by this machine\'s host (ai-host.off)'); setStatus({ paused: true, connected: false }); } await sleep(3000); continue; }
    if (paused) { paused = false; log('back on'); setStatus({ paused: false }); }
    try {
      if (!key) await hello();
      const r = await fetch(HUB + '/node/poll', { headers, signal: AbortSignal.timeout(pollMs + 15000) });
      if (r.status === 428) { log('the hub asks for a hello again (it restarted without our session)'); key = null; continue; }
      if (r.status === 401) { log('the hub does not know this host (id / token): check ai-node.json'); setStatus({ connected: false, lastError: 'the hub does not know this host: check its id and token' }); key = null; await sleep(30000); continue; }
      if (!r.ok) throw new Error('hub answered ' + r.status);
      const { jobs = [], cancel = [], beat = null } = await r.json();
      if (downSince) { log(`hub back after ${Math.round((Date.now() - downSince) / 1000)} s`); downSince = 0; setStatus({ connected: true, connectedAt: Date.now() }); }
      misses = 0;
      setStatus({ connected: true, lastOkAt: Date.now(), downSince: 0, lastError: '', ...(beat ? { hubVersion: beat.version || status.hubVersion, hubCommit: beat.commit || '' } : {}) });
      if (beat && beat.commit && beat.commit !== hubCommit) { if (hubCommit) { log(`the hub is now on ${beat.version || beat.commit.slice(0, 7)}`); setTimeout(checkUpdate, 15000); } hubCommit = beat.commit; }
      for (const id of cancel) stopRun(id, 'stopped by its person');
      for (const job of jobs) { // in parallel; the next poll starts right away
        if (job.kind === 'work') { if (cfg.allowWork === true) workJob(job); else reply(job, 403, { 'content-type': 'application/json' }, Buffer.from('{"error":"This host shares its AI only, not its computer."}')); }
        else if (job.engine === 'pc') track(pcJob(job));
        else track(relayJob(job));
      }
    } catch (e) {
      if (e.auth) { log(e.message); setStatus({ connected: false, lastError: e.message }); await sleep(60000); continue; }
      if (!downSince) downSince = Date.now();
      setStatus({ connected: false, downSince, lastError: String(e.message || e).slice(0, 200) });
      if (misses++ % 30 === 0) log(`hub not reachable (${e.message}); reconnecting`);
      await sleep(Math.min(RECONNECT_MAX_MS, 1000 * misses)); // 1 s, 2 s … 5 s (the setting): back within seconds of the hub
    }
  }
})();
