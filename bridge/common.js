'use strict';
// Shared by server.js (the bridge app), run.js (the supervisor that owns the tunnel and keeps
// the app running) and restart.js: profile resolution, config merge and the JSON helpers.
// Keeping it in one place means all three always agree on which port, state file, flag file
// and gist belong to which person.
const fs = require('fs');
const path = require('path');

const ROOT = __dirname;
const MILLS_DIR = path.join(ROOT, '..');

function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch { return fallback; }
}
function writeJson(file, data) {
  // Write-then-rename so a crash mid-write never leaves a half-written file behind: the device
  // lock, sign-in sessions and model choice in state.json survive any restart intact.
  const tmp = file + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2));
  fs.renameSync(tmp, file);
}

// --profile <name> on the command line, or MILLS_PROFILE in the environment. '' = the default
// account (files directly in bridge/: auth.json, state.json, Mills/Archive).
function profileFromArgv(argv = process.argv) {
  const i = argv.indexOf('--profile');
  return (i >= 0 && argv[i + 1]) || process.env.MILLS_PROFILE || '';
}

const isPlain = (v) => !!v && typeof v === 'object' && !Array.isArray(v);
function overlay(base, local) {
  const out = { ...base };
  for (const [k, v] of Object.entries(local || {})) out[k] = isPlain(v) && isPlain(base[k]) ? { ...base[k], ...v } : v;
  return out;
}

function loadProfile(PROFILE) {
  if (PROFILE && !/^[a-z0-9-]{1,32}$/.test(PROFILE)) {
    console.error('Profile names use lowercase letters, digits and dashes only.');
    process.exit(1);
  }
  const PROFILE_DIR = PROFILE ? path.join(ROOT, 'profiles', PROFILE) : ROOT;
  // config.json (tracked, the shared defaults) + config.local.json (gitignored, this machine's own settings, e.g. a
  // server's publicUrl / tunnel: false / behindProxy / worktreeRoot / projectsRoot): the local file wins key by key, so
  // a server's git checkout stays clean and a deploy is a plain fast-forward pull. A nested object (assistant, aiNodes)
  // is merged one level deep, so the local file can set assistant.via without repeating the rest of assistant.
  const baseConfig = overlay(readJson(path.join(ROOT, 'config.json'), {}), readJson(path.join(ROOT, 'config.local.json'), {}));
  let profileConfig = PROFILE ? readJson(path.join(PROFILE_DIR, 'config.json'), null) : {};
  // An account whose config.json went missing still has its password: keep it signing in
  // (display name = username, not admin) instead of silently dropping the account.
  if (PROFILE && !profileConfig && fs.existsSync(path.join(PROFILE_DIR, 'auth.json'))) {
    console.error(`[mills] bridge/profiles/${PROFILE}/config.json is missing: account kept with defaults (not admin). Recreate it to restore the display name / admin flag.`);
    profileConfig = {};
  }
  if (PROFILE && !profileConfig) {
    console.error(`Missing bridge/profiles/${PROFILE}/config.json (at least {"user": "<display name>"}).`);
    process.exit(1);
  }
  if (PROFILE) { delete baseConfig.port; delete baseConfig.gistId; delete baseConfig.admin; } // never share a port, a gist or the default account's admin flag between profiles
  const config = Object.assign({
    port: 7777,
    user: '', // display name of the account ('' = its username, capitalised)
    allowedOrigins: [], // other sites whose pages may call this hub (the GitHub Pages copy is gone: Forgejo only, 5.83.0)
    permissionMode: 'acceptEdits',
    allowedTools: ['mcp__pc', 'Read', 'Edit', 'Write', 'Glob', 'Grep', 'WebFetch', 'WebSearch'],
    model: '', // this bridge's default model ('' = Claude Code's own default); the web app's dropdown overrides it
    models: [  // what the web app's model dropdown offers; id = what `claude --model` accepts
      { id: 'claude-fable-5-1', label: 'Fable 5.1' },
      { id: 'claude-opus-5-5', label: 'Opus 5.5' },
      { id: 'claude-sonnet-5-5', label: 'Sonnet 5.5' },
      { id: 'claude-haiku-5-5', label: 'Haiku 5.5' },
    ],
    tunnel: true,
    cloudflared: 'cloudflared',
    gistId: '',
  }, baseConfig, profileConfig);
  if (PROFILE && !profileConfig.user) config.user = PROFILE[0].toUpperCase() + PROFILE.slice(1);

  return {
    PROFILE,
    PROFILE_DIR,
    config,
    AUTH_FILE: path.join(PROFILE_DIR, 'auth.json'),
    STATE_FILE: path.join(PROFILE_DIR, 'state.json'),
    MCP_RUNTIME: path.join(PROFILE_DIR, '.mcp-runtime.json'),
    TUNNEL_FILE: path.join(PROFILE_DIR, 'tunnel.json'),   // written by run.js: gist id + current public URL
    RESTART_FLAG: path.join(PROFILE_DIR, '.restart'),      // dropped by restart.js, consumed by server.js
    ARCHIVE_DIR: PROFILE ? path.join(MILLS_DIR, 'Archive', PROFILE) : path.join(MILLS_DIR, 'Archive'), // saved conversations, one JSON file each
    GIST_FILE: PROFILE ? `mills-bridge-${PROFILE}.json` : 'mills-bridge.json', // what the web app looks for
  };
}

// Every profile that has a config.json or a password (auth.json), default first.
function allProfiles() {
  const dir = path.join(ROOT, 'profiles');
  const named = fs.existsSync(dir) ? fs.readdirSync(dir).filter((p) => /^[a-z0-9-]{1,32}$/.test(p) && ['config.json', 'auth.json'].some((f) => fs.existsSync(path.join(dir, p, f)))).sort() : [];
  return ['', ...named];
}

// scrypt password hash, the format auth.json has always used (N=16384 r=8 p=1, 16-byte salt).
function hashPassword(password) {
  const crypto = require('crypto');
  const params = { N: 16384, r: 8, p: 1 };
  const salt = crypto.randomBytes(16);
  const hash = crypto.scryptSync(password, salt, 64, params);
  return { ...params, salt: salt.toString('hex'), hash: hash.toString('hex') };
}

module.exports = { ROOT, MILLS_DIR, readJson, writeJson, profileFromArgv, loadProfile, allProfiles, hashPassword };
