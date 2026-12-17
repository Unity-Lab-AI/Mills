//! MCP connectors (T-412, the team note plans/mcp-connectors.md): a person's (or a team's) own MCP server, for any AI
//! site that lets you add a custom connector (Claude, ChatGPT, Gemini, Grok …). The hub gives each one a random id and
//! answers MCP itself (Streamable HTTP) at `<hub>/mcp/<id>` (and `<id>-mcp.<host>` once the wildcard DNS is there).
//!
//! Two kinds:
//! - `server`: Jcode PGM's tools (`jcodepgm mcp serve`) in a container of its own on this server (pgm-sandbox-internal:
//!   2 CPUs / 4 GB, no network unless switched on, a workspace that is kept); stopped after 30 idle minutes and started
//!   again by the next call;
//! - `pc`: Jcode PGM on the person's own computer (`jcodepgm mcp link` once, then `jcodepgm mcp run`): it asks the hub
//!   for calls (a long poll), so nobody forwards a port. Jcode's own safety (its destructive-command gate, its hooks)
//!   decides there, as in Jcode; no container.
//!
//! Two ways in, each can be on or off, both at once: a secret URL (`/mcp/<id>/<secret>`), and OAuth 2.1 (the AI site
//! registers itself, the person approves it on the page, PKCE). The hub answers initialize, ping and the prompts (the
//! team's rules) itself and passes tools/list and tools/call to the connector's Jcode.
//!
//! Everyone makes personal connectors (5 each); team ones (a chat server = a team) are made by its admins, anyone else
//! in it asks and an admin approves. Secrets are shown once; the store keeps only their hashes (Mcp/connectors.json,
//! the Rust hub's own file: the JavaScript hub has no connectors).
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pgm_sandbox_internal::{Actor, Cli, Config as SbConfig, Extra, Manager, Mount, StartOpts, State};

use super::auth::Account;
use super::{Config, Routed};
use crate::front::{full, Hub, Req};

const ACCESS_MS: u64 = 3_600_000;
const REFRESH_MS: u64 = 30 * 86_400_000;
const PENDING_MS: u64 = 10 * 60_000;
const CODE_MS: u64 = 5 * 60_000;
const LINK_CODE_MS: u64 = 10 * 60_000;
/// a computer that has not asked for calls for this long is offline
const ONLINE_MS: u64 = 70_000;
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn now() -> u64 { pgm_core_internal::now_ms() }
fn hash(s: &str) -> String { vr_core::crypto::sha256_hex(s.as_bytes()) }
fn same(a: &str, b: &str) -> bool { !a.is_empty() && pgm_core_internal::crypto::same(a.as_bytes(), b.as_bytes()) }
fn secret() -> String { vr_core::crypto::random_hex(24) }
fn is_id(s: &str) -> bool { s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn b64url(b: &[u8]) -> String { pgm_core_internal::b64(b).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string() }
fn clean(s: &str, max: usize) -> String { s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string() }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Conn {
    pub id: String,
    pub name: String,
    /// "server" | "pc"
    pub kind: String,
    /// "personal" | "team"
    pub scope: String,
    /// who made it (personal: whose it is)
    pub owner: String,
    /// the team (a chat server's id) of a team connector
    pub team: String,
    pub team_name: String,
    /// "active" | "requested" (a team connector someone asked for, waiting for an admin)
    pub state: String,
    pub requested_by: String,
    pub decided_by: String,
    /// the secret URL's hash; "" = that way in is off
    pub url_hash: String,
    pub oauth: bool,
    pub network: bool,
    pub link_code_hash: String,
    pub link_code_until: u64,
    pub link_hash: String,
    pub link_device: String,
    pub linked_at: u64,
    pub created: u64,
    pub last_used: u64,
    pub calls: u64,
    /// the tools switched off on the page (T-420): never listed to the AI site, never passed to Jcode
    pub tools_off: Vec<String>,
    /// the tools its Jcode offered the last time an AI site listed them (what the page's switches show)
    pub tools_seen: Vec<Seen>,
}

/// One tool a connector's Jcode offers, as the page shows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Seen { pub name: String, pub title: String, pub read_only: bool }

/// One answered tool call, timed (T-419): where its time went.
#[derive(Clone, Debug, Default)]
struct Timing { at: u64, tool: String, total: u64, wait: u64, pc: Option<u64>, trip: Option<u64>, bytes_in: usize, bytes_out: usize }
const TIMINGS: usize = 50;
/// how long a checked OAuth token is believed without looking again (a change to the connectors forgets them all)
const AUTH_MS: u64 = 30_000;

/// What a linked computer said about itself when it asked for calls (newer Jcode PGM; none from an older one).
#[derive(Clone, Debug, Default)]
struct PcInfo { version: String, caps: Vec<String>, folder: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Client { id: String, name: String, redirects: Vec<String>, created: u64, last_used: u64 }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Tok { hash: String, kind: String, client: String, conn: String, user: String, until: u64, created: u64 }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Db { connectors: Vec<Conn>, clients: Vec<Client>, tokens: Vec<Tok> }

/// An authorization waiting for the person's yes on the page.
#[derive(Clone, Debug)]
struct Pending { client: String, client_name: String, redirect: String, challenge: String, state: String, conn: Option<String>, until: u64 }
/// A code the AI site trades for its tokens (once).
#[derive(Clone, Debug)]
struct Code { client: String, redirect: String, challenge: String, conn: String, user: String, until: u64 }

/// The calls waiting for one linked computer, and who waits for each answer.
/// An answer from the computer: the message, how long Jcode took on it (`ms`, newer Jcode PGM), when it came in.
type Answer = (Value, Option<u64>, Instant);
#[derive(Default)]
struct LinkQ {
    q: Mutex<VecDeque<(String, Value)>>,
    waiters: Mutex<HashMap<String, tokio::sync::oneshot::Sender<Answer>>>,
    /// when each call was handed to the computer's poll
    picked: Mutex<HashMap<String, Instant>>,
    notify: tokio::sync::Notify,
    seen: AtomicU64,
    info: Mutex<PcInfo>,
}

pub struct Connectors {
    dir: PathBuf,
    db: Mutex<Db>,
    pub mgr: Arc<Manager>,
    per_person: usize,
    per_team: usize,
    idle_ms: u64,
    call_timeout: u64,
    /// how often the housekeeping runs (config mcp.tickSeconds, 30)
    pub tick_secs: u64,
    jcodepgm: Option<PathBuf>,
    /// the domain under which `<id>-mcp.<domain>` answers (config mcp.hostDomain), "" = the address only
    host_domain: String,
    pending: Mutex<HashMap<String, Pending>>,
    codes: Mutex<HashMap<String, Code>>,
    /// connector id -> its running copy's id
    copies: Mutex<HashMap<String, String>>,
    used: Mutex<HashMap<String, u64>>,
    /// tool calls running now, by connector (never idle while one runs)
    calls: Mutex<HashMap<String, usize>>,
    starting: Mutex<()>,
    links: Mutex<HashMap<String, Arc<LinkQ>>>,
    /// tool calls counted since the store was last written (written by the housekeeping, never once per call)
    counts: Mutex<HashMap<String, u64>>,
    timings: Mutex<HashMap<String, VecDeque<Timing>>>,
    /// a checked OAuth access token (its hash) -> (who, which connector, believed until)
    auth: Mutex<HashMap<String, (String, String, u64)>>,
    auth_gen: AtomicU64,
    ready: Mutex<Option<(Instant, Result<(), String>)>>,
    reconciled: std::sync::atomic::AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// A refusal: the HTTP status and what to tell the person.
pub type Fail = (u16, String);
fn fail(s: u16, m: impl Into<String>) -> Fail { (s, m.into()) }

/// A team someone is in: a chat server (the "everyone" one is the whole team).
#[derive(Clone, Debug)]
pub struct Team { pub id: String, pub name: String, pub admin: bool }

impl Connectors {
    pub fn new(mills: &Path, cfg: &Config) -> Connectors {
        let c = cfg.get("mcp").cloned().unwrap_or(json!({}));
        let dir = c["dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| mills.join("Mcp"));
        let mut sc = c.clone();
        // the defaults of a connector's container (the RE copies' are REA's): Jcode PGM's MCP server, no extra capability
        if sc.get("namePrefix").is_none() { sc["namePrefix"] = json!("pgm-mcp-"); }
        if sc.get("maxConcurrent").is_none() { sc["maxConcurrent"] = json!(20); }
        if sc.get("capAdd").is_none() { sc["capAdd"] = json!([]); }
        if sc.get("mcpCommand").is_none() { sc["mcpCommand"] = json!(["/opt/jcodepgm/jcodepgm", "mcp", "serve", "--folder", "/work/ws"]); }
        let env: Vec<(String, String)> = c["env"].as_object().map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect()).unwrap_or_default();
        let eargs: Vec<String> = c["engineArgs"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let cli = Cli::named(c["runtime"].as_str().unwrap_or("auto")).with_env(env).with_args(eargs);
        let mgr = Arc::new(Manager::new(Box::new(cli), SbConfig::from_json(dir.join("copies"), &sc)));
        let db = std::fs::read_to_string(dir.join("connectors.json")).ok().and_then(|t| serde_json::from_str::<Db>(&t).ok()).unwrap_or_default();
        Connectors {
            per_person: c["perPerson"].as_u64().unwrap_or(5).max(1) as usize,
            per_team: c["perTeam"].as_u64().unwrap_or(20).max(1) as usize,
            idle_ms: (c["idleMinutes"].as_f64().unwrap_or(30.0).max(0.05) * 60_000.0) as u64,
            call_timeout: c["callTimeoutSec"].as_u64().unwrap_or(600).clamp(5, 3600),
            tick_secs: c["tickSeconds"].as_u64().unwrap_or(30).clamp(1, 600),
            jcodepgm: c["jcodepgm"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from),
            host_domain: c["hostDomain"].as_str().unwrap_or("").trim().trim_start_matches('.').to_lowercase(),
            dir, db: Mutex::new(db), mgr, pending: Default::default(), codes: Default::default(), copies: Default::default(), used: Default::default(), calls: Default::default(), starting: Default::default(), links: Default::default(), counts: Default::default(), timings: Default::default(), auth: Default::default(), auth_gen: Default::default(), ready: Default::default(), reconciled: Default::default(),
        }
    }

    fn save(&self, d: &Db) {
        let _ = std::fs::create_dir_all(&self.dir);
        protect(&self.dir);
        let f = self.dir.join("connectors.json");
        let tmp = self.dir.join("connectors.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(d).unwrap_or_default()).is_ok() { protect_file(&tmp); let _ = std::fs::rename(&tmp, &f); }
    }
    /// A change to the store, saved at once. Every change forgets the believed tokens (a revoke, a switch, a delete
    /// is felt by the very next call).
    fn with<T>(&self, f: impl FnOnce(&mut Db) -> T) -> T { let mut d = lock(&self.db); let t = now(); d.tokens.retain(|k| k.until > t); let out = f(&mut d); self.save(&d); { let mut a = lock(&self.auth); self.auth_gen.fetch_add(1, Ordering::SeqCst); a.clear(); } out }
    /// One more tool call (in memory; the housekeeping writes them down).
    fn count(&self, id: &str) { *lock(&self.counts).entry(id.to_string()).or_default() += 1; }
    fn record(&self, id: &str, t: Timing) { let mut m = lock(&self.timings); let v = m.entry(id.to_string()).or_default(); v.push_back(t); while v.len() > TIMINGS { v.pop_front(); } }
    /// What the page shows of a connector's last calls: the last one, and the median of each part over the last 50.
    fn timing_view(&self, id: &str) -> Value {
        let m = lock(&self.timings);
        let Some(v) = m.get(id).filter(|v| !v.is_empty()) else { return Value::Null };
        fn hub_ms(t: &Timing) -> u64 { t.total.saturating_sub(t.wait + t.pc.unwrap_or(0) + t.trip.unwrap_or(0)) }
        fn med(v: &VecDeque<Timing>, f: fn(&Timing) -> Option<u64>) -> Option<u64> { let mut x: Vec<u64> = v.iter().filter_map(f).collect(); x.sort_unstable(); x.get(x.len() / 2).copied() }
        let t = v.back().expect("one");
        json!({ "n": v.len(),
            "last": { "at": t.at, "tool": t.tool, "total": t.total, "wait": t.wait, "pc": t.pc, "trip": t.trip, "hub": hub_ms(t), "bytesIn": t.bytes_in, "bytesOut": t.bytes_out },
            "median": { "total": med(v, |t| Some(t.total)), "wait": med(v, |t| Some(t.wait)), "pc": med(v, |t| t.pc), "trip": med(v, |t| t.trip), "hub": med(v, |t| Some(hub_ms(t))) } })
    }
    /// tools/list's answer as the AI site gets it: without the tools switched off; what was offered is remembered for
    /// the page (written only when it changed)
    fn shape_list(&self, c: &Conn, mut res: Value) -> Value {
        let Some(all) = res["tools"].as_array() else { return res };
        let seen: Vec<Seen> = all.iter().filter_map(|t| { let name = t["name"].as_str()?.to_string(); Some(Seen { title: t["annotations"]["title"].as_str().or(t["title"].as_str()).unwrap_or("").to_string(), read_only: t["annotations"]["readOnlyHint"] == json!(true), name }) }).collect();
        if self.get(&c.id).is_some_and(|x| x.tools_seen != seen) { self.with(|d| if let Some(x) = d.connectors.iter_mut().find(|x| x.id == c.id) { x.tools_seen = seen.clone(); }); }
        if let Some(tools) = res.get_mut("tools").and_then(Value::as_array_mut) { tools.retain(|t| !c.tools_off.iter().any(|o| t["name"].as_str() == Some(o.as_str()))); }
        res
    }
    pub fn get(&self, id: &str) -> Option<Conn> { lock(&self.db).connectors.iter().find(|c| c.id == id).cloned() }
    fn link(&self, id: &str) -> Arc<LinkQ> { lock(&self.links).entry(id.to_string()).or_default().clone() }
    fn online(&self, id: &str) -> bool { lock(&self.links).get(id).map(|q| now().saturating_sub(q.seen.load(Ordering::SeqCst)) < ONLINE_MS).unwrap_or(false) }
    fn actor(id: &str) -> Actor { Actor::new(&format!("mcp-{id}"), false) }
    fn touch(&self, id: &str) { lock(&self.used).insert(id.to_string(), now()); }

    // ---------- the addresses ----------
    pub fn path_url(public: &str, id: &str) -> String { format!("{public}/mcp/{id}") }
    fn host_url(&self, id: &str) -> Option<String> { if self.host_domain.is_empty() { None } else { Some(format!("https://{id}-mcp.{}", self.host_domain)) } }

    /// What the page shows of a connector to `u`: everything to who manages it, the address to who may use it.
    fn view(&self, c: &Conn, manage: bool, public: &str) -> Value {
        let mut v = json!({ "id": c.id, "name": c.name, "kind": c.kind, "scope": c.scope, "team": c.team, "teamName": c.team_name, "state": c.state, "owner": c.owner,
            "oauth": c.oauth, "url": !c.url_hash.is_empty(), "network": c.network, "manage": manage,
            "oauthUrl": Self::path_url(public, &c.id), "hostUrl": self.host_url(&c.id), "created": c.created });
        if manage {
            let grants = lock(&self.db).tokens.iter().filter(|t| t.conn == c.id && t.kind == "refresh").count();
            v["requestedBy"] = json!(c.requested_by); v["decidedBy"] = json!(c.decided_by);
            v["lastUsed"] = json!(lock(&self.used).get(&c.id).copied().unwrap_or(c.last_used)); v["calls"] = json!(c.calls + lock(&self.counts).get(&c.id).copied().unwrap_or(0)); v["grants"] = json!(grants);
            v["toolsOff"] = json!(c.tools_off); v["tools"] = json!(c.tools_seen); v["timing"] = self.timing_view(&c.id);
            if c.kind == "pc" {
                v["linked"] = json!(!c.link_hash.is_empty()); v["linkDevice"] = json!(c.link_device); v["linkedAt"] = json!(c.linked_at); v["online"] = json!(self.online(&c.id)); v["linkCodeUntil"] = json!(if c.link_code_until > now() { c.link_code_until } else { 0 });
                if let Some(q) = lock(&self.links).get(&c.id) { let i = lock(&q.info); if !i.version.is_empty() { v["jcodeVersion"] = json!(i.version); } if !i.folder.is_empty() { v["folder"] = json!(i.folder); } }
            }
            if c.kind == "server" { v["running"] = json!(lock(&self.copies).contains_key(&c.id)); }
        }
        v
    }

    // ---------- who may ----------
    pub fn may_manage(c: &Conn, u: &Account, teams: &[Team]) -> bool {
        if c.scope == "team" { u.admin || teams.iter().any(|t| t.id == c.team && t.admin) } else { c.owner == u.username }
    }
    pub fn may_use(c: &Conn, user: &str, admin: bool, teams: &[Team]) -> bool {
        if c.state != "active" { return false; }
        if c.scope == "team" { admin || teams.iter().any(|t| t.id == c.team) } else { c.owner == user }
    }

    /// The secrets of a connector, made new: what `what` names ("url", "link"), shown once.
    fn mint(&self, c: &mut Conn, what: &str, public: &str) -> Value {
        match what {
            "url" => { let s = secret(); c.url_hash = hash(&s); json!({ "url": format!("{}/{s}", Self::path_url(public, &c.id)), "hostUrl": self.host_url(&c.id).map(|h| format!("{h}/{s}")) }) }
            "link" => {
                let code = vr_core::crypto::random_hex(6);
                c.link_code_hash = hash(&code); c.link_code_until = now() + LINK_CODE_MS;
                json!({ "linkCode": code, "linkCommand": format!("jcodepgm mcp link --hub {public} --code {code}"), "linkCodeUntil": c.link_code_until })
            }
            _ => json!({}),
        }
    }
    fn drop_link(&self, id: &str) {
        if let Some(q) = lock(&self.links).remove(id) {
            for (_, tx) in lock(&q.waiters).drain() { let _ = tx.send((json!({ "error": { "code": -32001, "message": "The computer's link was ended." } }), None, Instant::now())); }
            q.notify.notify_waiters();
        }
    }

    /// A new connector (the page's form): `{ connector, secrets }`.
    pub fn create(&self, u: &Account, teams: &[Team], b: &Value, public: &str) -> Result<Value, Fail> {
        let name = clean(b["name"].as_str().unwrap_or(""), 60);
        if name.is_empty() { return Err(fail(400, "Give it a name you will know it by.")); }
        let kind = match b["kind"].as_str().unwrap_or("server") { "server" => "server", "pc" => "pc", _ => return Err(fail(400, "kind is server (on this server) or pc (your own computer).")) };
        let scope = if b["scope"].as_str() == Some("team") { "team" } else { "personal" };
        let (url_on, oauth) = (b["url"].as_bool().unwrap_or(true), b["oauth"].as_bool().unwrap_or(true));
        let mut c = Conn { name, kind: kind.into(), scope: scope.into(), owner: u.username.clone(), state: "active".into(), oauth, network: b["network"].as_bool().unwrap_or(false), created: now(), ..Default::default() };
        if scope == "team" {
            if kind != "server" { return Err(fail(400, "A team connector runs on this server (kind server): a computer is one person's.")); }
            let tid = b["team"].as_str().unwrap_or("");
            let Some(t) = teams.iter().find(|t| t.id == tid) else { return Err(fail(403, "You are not in that team.")) };
            c.team = t.id.clone(); c.team_name = t.name.clone();
            if !(t.admin || u.admin) { c.state = "requested".into(); c.requested_by = u.username.clone(); }
        }
        let public = public.to_string();
        let mut out = json!({});
        let made = self.with(|d| {
            let mine = d.connectors.iter().filter(|x| x.scope == "personal" && x.owner == u.username).count();
            if scope == "personal" && mine >= self.per_person { return Err(fail(429, format!("You have {} connectors already (the most each person may have): delete one first.", self.per_person))); }
            if scope == "team" && d.connectors.iter().filter(|x| x.scope == "team" && x.team == c.team).count() >= self.per_team { return Err(fail(429, format!("That team has {} connectors already (the most a team may have).", self.per_team))); }
            if scope == "team" && c.state == "requested" && d.connectors.iter().filter(|x| x.state == "requested" && x.requested_by == u.username).count() >= self.per_person { return Err(fail(429, "You have enough requests waiting already.")); }
            if d.connectors.iter().any(|x| x.name.eq_ignore_ascii_case(&c.name) && ((scope == "personal" && x.scope == "personal" && x.owner == u.username) || (scope == "team" && x.team == c.team))) { return Err(fail(409, "There is a connector with that name already: pick another (it is how you will find it later).")); }
            let mut id = vr_core::crypto::random_hex(4);
            while d.connectors.iter().any(|x| x.id == id) { id = vr_core::crypto::random_hex(4); }
            c.id = id;
            if c.state == "active" {
                if url_on { out = merge(out.clone(), self.mint(&mut c, "url", &public)); }
                if kind == "pc" { out = merge(out.clone(), self.mint(&mut c, "link", &public)); }
            } else if url_on { c.url_hash = "pending".into(); /* made when an admin approves */ }
            d.connectors.push(c.clone());
            Ok(c.clone())
        })?;
        Ok(json!({ "connector": self.view(&made, true, &public), "secrets": out }))
    }

    /// Change a connector (name, the two ways in, network): `{ connector, secrets }` (a URL switched on gets a new secret).
    pub fn update(&self, u: &Account, teams: &[Team], b: &Value, public: &str) -> Result<Value, Fail> {
        let id = b["id"].as_str().unwrap_or("").to_string();
        let mut out = json!({});
        let mut stop = false;
        let c = self.with(|d| {
            let Some(c) = d.connectors.iter_mut().find(|c| c.id == id) else { return Err(fail(404, "No such connector.")) };
            if !Self::may_manage(c, u, teams) { return Err(fail(403, "Only who manages it can change it.")); }
            if let Some(n) = b["name"].as_str() { let n = clean(n, 60); if n.is_empty() { return Err(fail(400, "The name cannot be empty.")); } c.name = n; }
            if let Some(on) = b["url"].as_bool() { if on && c.url_hash.is_empty() { if c.state == "active" { out = self.mint(c, "url", public); } else { c.url_hash = "pending".into(); } } else if !on { c.url_hash.clear(); } }
            if let Some(on) = b["oauth"].as_bool() { c.oauth = on; }
            if let Some(on) = b["network"].as_bool() { if on != c.network { c.network = on; stop = true; } }
            if let Some(off) = b["toolsOff"].as_array() {
                let mut off: Vec<String> = off.iter().filter_map(|x| x.as_str()).map(|s| clean(s, 80)).filter(|s| !s.is_empty()).collect();
                off.sort(); off.dedup(); off.truncate(500);
                c.tools_off = off;
            }
            Ok(c.clone())
        })?;
        if !c.oauth { self.with(|d| d.tokens.retain(|t| t.conn != c.id)); }
        if stop { self.stop_copy(&c.id); } // the next call starts it with the network as it is now
        Ok(json!({ "connector": self.view(&c, true, public), "secrets": out }))
    }

    /// New secrets: `url` (the old URL stops at once), `link` (a new link code; the linked computer is unlinked),
    /// `oauth` (every AI site that was let in has to ask again).
    pub fn regenerate(&self, u: &Account, teams: &[Team], b: &Value, public: &str) -> Result<Value, Fail> {
        let (id, what) = (b["id"].as_str().unwrap_or("").to_string(), b["what"].as_str().unwrap_or("").to_string());
        let mut out = json!({});
        let c = self.with(|d| {
            let Some(c) = d.connectors.iter_mut().find(|c| c.id == id) else { return Err(fail(404, "No such connector.")) };
            if !Self::may_manage(c, u, teams) { return Err(fail(403, "Only who manages it can do that.")); }
            if c.state != "active" { return Err(fail(409, "It is still waiting for an admin.")); }
            match what.as_str() {
                "url" => out = self.mint(c, "url", public),
                "link" if c.kind == "pc" => { c.link_hash.clear(); c.link_device.clear(); c.linked_at = 0; out = self.mint(c, "link", public); }
                "oauth" => {}
                _ => return Err(fail(400, "what is url, link (a computer's connector) or oauth.")),
            }
            Ok(c.clone())
        })?;
        if what == "oauth" { self.with(|d| d.tokens.retain(|t| t.conn != c.id)); lock(&self.codes).retain(|_, k| k.conn != c.id); }
        if what == "link" { self.drop_link(&c.id); }
        Ok(json!({ "connector": self.view(&c, true, public), "secrets": out }))
    }

    /// Delete a connector: its container, its workspace, its grants and its link go with it.
    pub fn delete(&self, u: &Account, teams: &[Team], id: &str) -> Result<Value, Fail> {
        let c = self.get(id).ok_or_else(|| fail(404, "No such connector."))?;
        let own_request = c.state == "requested" && c.requested_by == u.username;
        if !(Self::may_manage(&c, u, teams) || own_request) { return Err(fail(403, "Only who manages it can delete it.")); }
        self.with(|d| { d.connectors.retain(|x| x.id != id); d.tokens.retain(|t| t.conn != id); });
        lock(&self.codes).retain(|_, k| k.conn != id);
        self.drop_link(id);
        self.stop_copy(id);
        let ws = self.dir.join(id);
        if ws.exists() { self.mgr.purge_dir(&ws); }
        Ok(json!({ "ok": true, "deleted": id }))
    }

    /// An admin of the team says yes or no to a request: yes makes it active (and its secret URL, shown to them once).
    pub fn decide(&self, u: &Account, teams: &[Team], b: &Value, public: &str) -> Result<Value, Fail> {
        let id = b["id"].as_str().unwrap_or("").to_string();
        let yes = b["approve"].as_bool().unwrap_or(false);
        let c = self.get(&id).ok_or_else(|| fail(404, "No such request."))?;
        if c.state != "requested" { return Err(fail(409, "That is not waiting for a decision.")); }
        if !Self::may_manage(&c, u, teams) { return Err(fail(403, "Only an admin of that team decides.")); }
        if !yes { self.with(|d| d.connectors.retain(|x| x.id != id)); return Ok(json!({ "ok": true, "refused": id })); }
        let mut out = json!({});
        let c = self.with(|d| {
            let c = d.connectors.iter_mut().find(|c| c.id == id).expect("there");
            c.state = "active".into(); c.decided_by = u.username.clone();
            if c.url_hash == "pending" { out = self.mint(c, "url", public); }
            c.clone()
        });
        Ok(json!({ "connector": self.view(&c, true, public), "secrets": out }))
    }

    /// The page's list for `u`: their own, their teams' (in full for a team's admins), the requests they decide.
    pub fn list(&self, u: &Account, teams: &[Team], public: &str) -> Value {
        let all = lock(&self.db).connectors.clone();
        let mut mine = vec![]; let mut team = vec![]; let mut requests = vec![];
        for c in &all {
            let manage = Self::may_manage(c, u, teams);
            if c.scope == "personal" { if c.owner == u.username { mine.push(self.view(c, true, public)); } continue; }
            if c.state == "requested" { if manage { requests.push(self.view(c, true, public)); } else if c.requested_by == u.username { team.push(self.view(c, false, public)); } continue; }
            if manage || teams.iter().any(|t| t.id == c.team) { team.push(self.view(c, manage, public)); }
        }
        json!({ "mine": mine, "team": team, "requests": requests,
            "teams": teams.iter().map(|t| json!({ "id": t.id, "name": t.name, "admin": t.admin || u.admin })).collect::<Vec<_>>(),
            "limits": { "perPerson": self.per_person, "perTeam": self.per_team, "idleMinutes": self.idle_ms / 60_000, "cpus": self.mgr.config().cpus, "memory": self.mgr.config().memory },
            "public": public, "hostDomain": self.host_domain, "serverReady": self.ready_now().err() })
    }

    // ---------- the container of a server connector ----------
    fn ready_now(&self) -> Result<(), String> {
        let mut g = lock(&self.ready);
        if let Some((t, r)) = &*g { if t.elapsed() < Duration::from_secs(if r.is_ok() { 60 } else { 15 }) { return r.clone(); } }
        let r = self.mgr.ready();
        *g = Some((Instant::now(), r.clone()));
        r
    }
    fn stop_copy(&self, id: &str) {
        let sid = lock(&self.copies).remove(id);
        if let Some(sid) = sid { let _ = self.mgr.stop(&Self::actor(id), &sid); }
    }
    /// Stop exactly that copy of the connector, and forget it only if it is still the connector's copy (a newer one
    /// started meanwhile is left alone): what the housekeeping and a failed call stop
    fn stop_this_copy(&self, id: &str, sid: &str) {
        { let mut c = lock(&self.copies); if c.get(id).map(String::as_str) == Some(sid) { c.remove(id); } }
        let _ = self.mgr.stop(&Self::actor(id), sid);
    }
    /// Whether a call to the connector is running now (its container is never idle then)
    fn busy(&self, id: &str) -> bool { lock(&self.calls).get(id).copied().unwrap_or(0) > 0 }
    /// The hub's own copy of Jcode PGM for the containers (config mcp.jcodepgm): readable and runnable by the container's
    /// user whatever the original's mode, and a running container keeps its copy when the original is swapped. Copied
    /// again when the original changed (size or time); None when there is none.
    fn tool_copy(&self) -> Option<PathBuf> {
        let src = self.jcodepgm.as_ref()?;
        let m = std::fs::metadata(src).ok()?;
        let stamp = format!("{}-{}", m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0));
        let bin = self.dir.join("bin");
        let dest = bin.join(format!("jcodepgm-{stamp}"));
        if dest.exists() { return Some(dest); }
        std::fs::create_dir_all(&bin).ok()?;
        let tmp = bin.join(format!(".jcodepgm-{stamp}.tmp"));
        std::fs::copy(src, &tmp).ok()?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)); }
        std::fs::rename(&tmp, &dest).ok()?;
        // the older copies: a running container keeps its own file open, so removing the name is safe
        if let Ok(rd) = std::fs::read_dir(&bin) { for e in rd.flatten() { if e.path() != dest { let _ = std::fs::remove_file(e.path()); } } }
        Some(dest)
    }
    /// The connector's running copy, started when there is none (blocking: run it off the async threads).
    fn copy_for(&self, c: &Conn) -> Result<String, String> {
        let who = Self::actor(&c.id);
        let check = |sid: &str| self.mgr.status(sid).ok().map(|s| s.state);
        if let Some(sid) = lock(&self.copies).get(&c.id).cloned() {
            match check(&sid) { Some(State::Running) => return Ok(sid), Some(State::Queued) | Some(State::Starting) => return Err("The connector's container is starting (or waiting for a free slot): try again in a moment.".into()), _ => { lock(&self.copies).remove(&c.id); } }
        }
        let _one = lock(&self.starting);
        if let Some(sid) = lock(&self.copies).get(&c.id).cloned() { if check(&sid) == Some(State::Running) { return Ok(sid); } }
        self.ready_now().map_err(|e| format!("Connectors on this server cannot start right now: {e}"))?;
        let base = self.dir.join(&c.id);
        let (ws, home) = (base.join("work"), base.join("home"));
        for d in [&ws, &home] { std::fs::create_dir_all(d).map_err(|e| format!("could not make the workspace: {e}"))?; open_up(d); }
        protect(&base);
        let mut mounts = vec![Mount { src: ws, dst: "/work/ws".into(), read_only: false }, Mount { src: home, dst: "/work/home".into(), read_only: false }];
        if let Some(j) = self.tool_copy() { mounts.push(Mount { src: j, dst: "/opt/jcodepgm/jcodepgm".into(), read_only: true }); }
        let extra = Extra { mounts, env: vec![("HOME".into(), "/work/home".into()), ("JCODE_NO_AUTO_UPDATE".into(), "1".into())] };
        let s = self.mgr.start_with(&who, &format!("MCP connector {}", c.name), &StartOpts { network: c.network, image: None }, extra).map_err(|e| e.msg)?;
        // the connector may have been deleted while its container was starting (an AI site's initialize starts it off
        // the request; the delete found nothing to stop yet): that container is nobody's, stop it now rather than leave
        // it behind (5.93.0, R678 saw the orphan counted as a second running copy)
        if self.get(&c.id).is_none() { let _ = self.mgr.stop(&who, &s.id); return Err("The connector was deleted meanwhile.".into()); }
        match s.state {
            // used first, then known: the housekeeping must never see a copy it knows with no use yet (it took it for
            // idle and stopped it while its first call was starting: two containers, one left behind, R678)
            State::Running => { self.touch(&c.id); lock(&self.copies).insert(c.id.clone(), s.id.clone()); Ok(s.id) }
            State::Queued => { self.touch(&c.id); lock(&self.copies).insert(c.id.clone(), s.id.clone()); Err(format!("Every connector container slot is in use: this one is waiting (place {}). Try again in a moment.", s.queue_position.unwrap_or(1))) }
            _ => Err(s.error.unwrap_or_else(|| "The connector's container did not start.".into())),
        }
    }
    /// tools/list or tools/call to a server connector's Jcode: its result, or (code, message).
    fn server_call(&self, c: &Conn, method: &str, params: Value) -> Result<Value, (i64, String)> {
        // while it runs the connector is busy: a long call is never stopped for being idle
        *lock(&self.calls).entry(c.id.clone()).or_default() += 1;
        struct Done<'a>(&'a Connectors, String);
        impl Drop for Done<'_> { fn drop(&mut self) { let mut m = lock(&self.0.calls); if let Some(n) = m.get_mut(&self.1) { *n = n.saturating_sub(1); if *n == 0 { m.remove(&self.1); } } } }
        let _done = Done(self, c.id.clone());
        for attempt in 0..2 {
            let sid = self.copy_for(c).map_err(|e| (-32002, e))?;
            self.touch(&c.id);
            match self.mgr.mcp_request(&Self::actor(&c.id), &sid, method, params.clone(), Some(self.call_timeout)) {
                Ok(v) => { self.touch(&c.id); return Ok(v); }
                Err(e) if e.status == 422 => { let code = e.msg.rsplit_once("(MCP error ").and_then(|(_, r)| r.trim_end_matches(')').parse::<i64>().ok()).unwrap_or(-32603); return Err((code, e.msg.rsplit_once(" (MCP error ").map(|(m, _)| m.to_string()).unwrap_or(e.msg))); }
                Err(e) if attempt == 0 && matches!(e.status, 404 | 409 | 502) => { self.stop_this_copy(&c.id, &sid); continue; }
                Err(e) => return Err((-32603, e.msg)),
            }
        }
        Err((-32603, "The connector's Jcode did not answer.".into()))
    }
    /// What the linked computer said about itself (newer Jcode PGM), and whether it is asking for calls now.
    fn pc_info(&self, id: &str) -> Option<PcInfo> { if !self.online(id) { return None; } lock(&self.links).get(id).map(|q| lock(&q.info).clone()) }
    fn pc_can(&self, id: &str, cap: &str) -> bool { self.pc_info(id).is_some_and(|i| i.caps.iter().any(|c| c == cap)) }
    /// The same to a linked computer: queued for its long poll, answered by its reply. With the answer, where its time
    /// went: (waiting for the computer to ask, Jcode's own time on it, the way there and back).
    async fn pc_call(&self, c: &Conn, method: &str, params: Value, timeout: u64) -> (Result<Value, (i64, String)>, Option<(u64, Option<u64>, Option<u64>)>) {
        if c.link_hash.is_empty() { return (Err((-32001, "No computer is linked to this connector yet: on your computer, run the link command the VibeRoller MCP page shows (jcodepgm mcp link …), then jcodepgm mcp run.".into())), None); }
        let q = self.link(&c.id);
        if now().saturating_sub(q.seen.load(Ordering::SeqCst)) >= ONLINE_MS { return (Err((-32001, "The linked computer is not connected right now: on it, run jcodepgm mcp run (or open Jcode PGM).".into())), None); }
        let rid = vr_core::crypto::random_hex(8);
        let (tx, rx) = tokio::sync::oneshot::channel();
        lock(&q.waiters).insert(rid.clone(), tx);
        let queued = Instant::now();
        lock(&q.q).push_back((rid.clone(), json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })));
        q.notify.notify_one();
        self.touch(&c.id);
        let got = tokio::time::timeout(Duration::from_secs(timeout), rx).await;
        lock(&q.waiters).remove(&rid);
        lock(&q.q).retain(|(r, _)| r != &rid);
        let picked = lock(&q.picked).remove(&rid);
        match got {
            Ok(Ok((v, ms, at))) => {
                let parts = picked.map(|p| { let wait = p.saturating_duration_since(queued).as_millis() as u64; let there = at.saturating_duration_since(p).as_millis() as u64; (wait, ms, ms.map(|m| there.saturating_sub(m))) });
                let r = if let Some(e) = v.get("error").filter(|e| !e.is_null()) { Err((e["code"].as_i64().unwrap_or(-32603), e["message"].as_str().unwrap_or("error").to_string())) } else { Ok(v.get("result").cloned().unwrap_or(json!({}))) };
                (r, parts)
            }
            Ok(Err(_)) => (Err((-32001, "The linked computer went away.".into())), None),
            Err(_) => (Err((-32001, "The linked computer did not answer in time.".into())), None),
        }
    }

    /// The housekeeping every 30 s: idle containers stopped, gone ones forgotten, last use saved.
    pub fn tick(&self) {
        use std::sync::atomic::Ordering as O;
        if !self.reconciled.load(O::SeqCst) && self.mgr.ready().is_ok() {
            if self.mgr.reconcile().is_ok() {
                self.reconciled.store(true, O::SeqCst);
                for s in self.mgr.list() { if let Some(cid) = s.owner.strip_prefix("mcp-") { if self.get(cid).is_some() { lock(&self.copies).insert(cid.to_string(), s.id.clone()); self.touch(cid); } else { let _ = self.mgr.stop(&Actor::new(&s.owner, false), &s.id); } } }
            }
        }
        self.mgr.tick();
        let t = now();
        let list: Vec<(String, String)> = lock(&self.copies).iter().map(|(a, b)| (a.clone(), b.clone())).collect();
        for (cid, sid) in list {
            let st = self.mgr.status(&sid).ok().map(|s| s.state);
            let idle = t.saturating_sub(lock(&self.used).get(&cid).copied().unwrap_or(0)) >= self.idle_ms;
            if !matches!(st, Some(State::Running) | Some(State::Queued) | Some(State::Starting)) { let mut c = lock(&self.copies); if c.get(&cid) == Some(&sid) { c.remove(&cid); } }
            // a copy of a connector that no longer exists (deleted in the moment its container registered): stopped at once
            else if self.get(&cid).is_none() { println!("[vr-hub] MCP connector {cid} is gone: its container is stopped"); self.stop_this_copy(&cid, &sid); }
            else if idle && st == Some(State::Running) && !self.busy(&cid) { println!("[vr-hub] MCP connector {cid}: idle for {} minutes, its container is stopped (the next call starts it again)", self.idle_ms / 60_000); self.stop_this_copy(&cid, &sid); }
        }
        let used = lock(&self.used).clone();
        let changed = lock(&self.db).connectors.iter().any(|c| used.get(&c.id).is_some_and(|u| *u > c.last_used + 60_000));
        let counts = std::mem::take(&mut *lock(&self.counts));
        if changed || !counts.is_empty() { self.with(|d| for c in d.connectors.iter_mut() { if let Some(u) = used.get(&c.id) { c.last_used = c.last_used.max(*u); } if let Some(n) = counts.get(&c.id) { c.calls += n; } }); }
        lock(&self.auth).retain(|_, a| a.2 > t);
        let t = now();
        lock(&self.pending).retain(|_, p| p.until > t);
        lock(&self.codes).retain(|_, k| k.until > t);
    }
}

fn merge(mut a: Value, b: Value) -> Value { if let (Some(m), Some(n)) = (a.as_object_mut(), b.as_object()) { for (k, v) in n { m.insert(k.clone(), v.clone()); } } a }
#[cfg(unix)]
fn protect(d: &Path) { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)); }
#[cfg(not(unix))]
fn protect(_d: &Path) {}
#[cfg(unix)]
fn protect_file(f: &Path) { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o600)); }
#[cfg(not(unix))]
fn protect_file(_f: &Path) {}
/// The workspace is the container user's to write (its own uid inside, a sub-uid here); its parent stays private.
#[cfg(unix)]
fn open_up(d: &Path) { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o777)); }
#[cfg(not(unix))]
fn open_up(_d: &Path) {}

/// The teams `u` is in (the chat servers), and whether they are an admin there.
pub fn teams(hub: &Hub, u: &Account) -> Vec<Team> {
    let c = &hub.mods.chat;
    let accs = hub.mods.auth.accounts();
    let outside: Vec<String> = accs.iter().filter(|x| !x.in_team()).map(|x| x.username.clone()).collect(); // T-460: never the everyone-server for them
    let us: Vec<(String, String, bool)> = accs.into_iter().map(|x| (x.username, x.display, x.admin)).collect();
    let ctx = super::guilds::Ctx { users: &us, seq: c.seq(), msg_conv: &|n| c.msg_conv(n), delete_recent: &|_, _, _| 0, outside: &outside };
    let v = c.guilds.view(&u.username, &ctx);
    v["servers"].as_array().map(|a| a.iter().map(|s| Team {
        id: s["id"].as_str().unwrap_or("").to_string(), name: s["name"].as_str().unwrap_or("").to_string(),
        admin: u.admin || s["me"]["admin"] == json!(true) || s["me"]["owner"] == json!(true),
    }).filter(|t| !t.id.is_empty()).collect()).unwrap_or_default()
}
fn teams_of(hub: &Hub, user: &str) -> (bool, Vec<Team>) { match hub.mods.auth.account(user) { Some(a) => (a.admin, teams(hub, &a)), None => (false, vec![]) } }

// ---------- answers ----------
fn resp(status: u16, body: Vec<u8>, ctype: &str, extra: &[(&str, String)]) -> Routed {
    let mut b = hyper::Response::builder().status(status).header("cache-control", "no-store")
        .header("access-control-allow-origin", "*").header("access-control-expose-headers", "mcp-session-id, www-authenticate, mcp-protocol-version");
    if !ctype.is_empty() { b = b.header("content-type", ctype); }
    for (k, v) in extra { b = b.header(*k, v.as_str()); }
    Routed::Answer(b.body(full(body)).expect("response"))
}
fn j(status: u16, v: Value) -> Routed { resp(status, v.to_string().into_bytes(), "application/json", &[]) }
fn err(f: Fail) -> Routed { j(f.0, json!({ "error": f.1 })) }
fn oauth_err(status: u16, code: &str, desc: &str) -> Routed { j(status, json!({ "error": code, "error_description": desc })) }
fn redirect(to: &str) -> Routed { resp(302, vec![], "", &[("location", to.to_string())]) }
fn page_text(status: u16, t: &str) -> Routed { resp(status, format!("<!doctype html><meta charset=utf-8><title>VibeRoller MCP</title><body style=\"font-family:sans-serif;max-width:40em;margin:3em auto\"><h3>VibeRoller MCP</h3><p>{}</p>", t.replace('&', "&amp;").replace('<', "&lt;")).into_bytes(), "text/html; charset=utf-8", &[]) }
fn rpc_err(id: &Value, code: i64, msg: &str) -> Value { json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }) }
fn rpc_ok(id: &Value, result: Value) -> Value { json!({ "jsonrpc": "2.0", "id": id, "result": result }) }
fn add_q(url: &str, pairs: &[(&str, &str)]) -> String {
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let q = pairs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&");
    format!("{url}{}{q}", if url.contains('?') { "&" } else { "?" })
}

/// Which connector a resource address (RFC 8707) names: `…/mcp/<id>` or `https://<id>-mcp.<domain>`.
pub fn conn_of_resource(res: &str) -> Option<String> {
    let r = res.trim().trim_end_matches('/');
    if let Some(i) = r.find("/mcp/") { let id = &r[i + 5..]; let id = id.split('/').next().unwrap_or(""); if is_id(id) { return Some(id.to_string()); } }
    let host = r.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    host.split_once("-mcp.").map(|(id, _)| id.to_string()).filter(|id| is_id(id))
}
/// `<id>` when the request came in on `<id>-mcp.<domain>` (config mcp.hostDomain; none when it is not set).
fn host_conn(r: &Req, domain: &str) -> Option<String> {
    if domain.is_empty() { return None; }
    let h = r.header("host").unwrap_or("").to_lowercase();
    let h = h.split(':').next().unwrap_or("");
    h.split_once("-mcp.").filter(|(_, d)| *d == domain).map(|(id, _)| id.to_string()).filter(|id| is_id(id))
}
pub fn is_connector_host(hub: &Hub, r: &Req) -> bool { host_conn(r, &hub.mods.mcp.host_domain).is_some() }
fn public(hub: &Hub) -> String { hub.mods.public_url(&hub.cfg).trim_end_matches('/').to_string() }

fn as_meta(public: &str) -> Value {
    json!({ "issuer": public, "authorization_endpoint": format!("{public}/mcp-oauth/authorize"), "token_endpoint": format!("{public}/mcp-oauth/token"), "registration_endpoint": format!("{public}/mcp-oauth/register"),
        "response_types_supported": ["code"], "grant_types_supported": ["authorization_code", "refresh_token"], "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none", "client_secret_post", "client_secret_basic"], "scopes_supported": ["mcp"], "service_documentation": format!("{public}/#mcp") })
}

/// The routes anyone may reach (the AI sites, a linked computer): the MCP endpoint, OAuth, the computer's link.
/// None = not these.
pub async fn early(hub: &Arc<Hub>, r: &Req) -> Option<Routed> {
    let p = r.path.as_str();
    let m = &r.method;
    if let Some(id) = host_conn(r, &hub.mods.mcp.host_domain) {
        let resource = format!("https://{}", r.header("host").unwrap_or("").to_lowercase());
        return Some(match p {
            "/.well-known/oauth-protected-resource" => j(200, prm(hub, &resource)),
            "/.well-known/oauth-authorization-server" | "/.well-known/openid-configuration" => j(200, as_meta(&public(hub))),
            "/" | "/mcp" => endpoint(hub, r, &id, None, &resource, &format!("{resource}/.well-known/oauth-protected-resource")).await,
            s => { let sec = s.trim_start_matches('/'); if sec.len() == 48 && !sec.contains('/') { endpoint(hub, r, &id, Some(sec), &resource, "").await } else { j(404, json!({ "error": "Not found" })) } }
        });
    }
    if p.starts_with("/.well-known/oauth-protected-resource") {
        let id = conn_of_resource(p)?;
        return Some(j(200, prm(hub, &Connectors::path_url(&public(hub), &id))));
    }
    if p.starts_with("/.well-known/oauth-authorization-server") || p == "/.well-known/openid-configuration" || p.starts_with("/.well-known/openid-configuration/") { return Some(j(200, as_meta(&public(hub)))); }
    if let Some(rest) = p.strip_prefix("/mcp/") {
        let mut parts = rest.trim_end_matches('/').splitn(2, '/');
        let id = parts.next().unwrap_or("");
        if !is_id(id) { return Some(j(404, json!({ "error": "Not found" }))); }
        let sec = parts.next();
        let resource = Connectors::path_url(&public(hub), id);
        let meta = format!("{}/.well-known/oauth-protected-resource/mcp/{id}", public(hub));
        return Some(endpoint(hub, r, id, sec, &resource, &meta).await);
    }
    if let Some(rest) = p.strip_prefix("/mcp-oauth/") {
        if *m == hyper::Method::OPTIONS { return Some(resp(204, vec![], "", &[("access-control-allow-methods", "GET, POST, OPTIONS".into()), ("access-control-allow-headers", "authorization, content-type".into())])); }
        return Some(match rest { "register" if *m == hyper::Method::POST => register(hub, r), "authorize" if *m == hyper::Method::GET => authorize(hub, r), "token" if *m == hyper::Method::POST => token(hub, r), _ => j(404, json!({ "error": "Not found" })) });
    }
    if let Some(rest) = p.strip_prefix("/mcp-link/") {
        if *m != hyper::Method::POST { return Some(j(405, json!({ "error": "POST only" }))); }
        return Some(match rest { "poll" => link_poll(hub, r).await, "reply" => link_reply(hub, r), _ => j(404, json!({ "error": "Not found" })) });
    }
    if p == "/api/mcp/link/claim" && *m == hyper::Method::POST { return Some(link_claim(hub, r)); }
    None
}

fn prm(hub: &Hub, resource: &str) -> Value {
    json!({ "resource": resource, "authorization_servers": [public(hub)], "bearer_methods_supported": ["header"], "scopes_supported": ["mcp"], "resource_name": "VibeRoller MCP connector" })
}

/// Who a call to a connector is from: the person (OAuth, or a personal connector's own URL) when known.
struct Caller { user: String }

/// The MCP endpoint of one connector (Streamable HTTP; answers are plain JSON).
async fn endpoint(hub: &Arc<Hub>, r: &Req, id: &str, sec: Option<&str>, resource: &str, meta: &str) -> Routed {
    let mc = &hub.mods.mcp;
    if r.method == hyper::Method::OPTIONS { return resp(204, vec![], "", &[("access-control-allow-methods", "GET, POST, DELETE, OPTIONS".into()), ("access-control-allow-headers", "authorization, content-type, mcp-session-id, mcp-protocol-version, last-event-id".into())]); }
    let missing = || j(404, json!({ "error": "No such connector." }));
    let Some(c) = mc.get(id).filter(|c| c.state == "active") else { return missing() };
    let caller = match sec {
        Some(s) => { if c.url_hash.is_empty() || c.url_hash == "pending" || !same(&hash(s), &c.url_hash) { return missing(); } Caller { user: if c.scope == "personal" { c.owner.clone() } else { String::new() } } }
        None => {
            let tok = r.header("authorization").and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer "))).unwrap_or("").trim().to_string();
            if !c.oauth { return missing(); }
            let challenge = |e: &str| { let mut h = format!("Bearer resource_metadata=\"{meta}\", scope=\"mcp\""); if !e.is_empty() { h.push_str(&format!(", error=\"{e}\"")); } resp(401, json!({ "error": "Sign in to use this connector (OAuth)." }).to_string().into_bytes(), "application/json", &[("www-authenticate", h)]) };
            if tok.is_empty() { return challenge(""); }
            let h = hash(&tok);
            // a token checked in the last 30 s is believed (no search of the tokens, the accounts and the teams on
            // every call); any change to the connectors forgets them all
            let known = lock(&mc.auth).get(&h).filter(|a| a.2 > now() && a.1 == c.id).map(|a| a.0.clone());
            match known {
                Some(user) => Caller { user },
                None => {
                    let gen = mc.auth_gen.load(Ordering::SeqCst);
                    let t = lock(&mc.db).tokens.iter().find(|t| t.kind == "access" && t.hash == h && t.until > now()).cloned();
                    let Some(t) = t.filter(|t| t.conn == c.id) else { return challenge("invalid_token") };
                    let (admin, teams) = teams_of(hub, &t.user);
                    if !Connectors::may_use(&c, &t.user, admin, &teams) { return challenge("invalid_token"); }
                    let mut a = lock(&mc.auth);
                    if a.len() > 10_000 { a.clear(); }
                    // only when nothing changed while it was checked (a revoke meanwhile must not be believed away)
                    if mc.auth_gen.load(Ordering::SeqCst) == gen { a.insert(h, (t.user.clone(), c.id.clone(), (now() + AUTH_MS).min(t.until))); }
                    Caller { user: t.user }
                }
            }
        }
    };
    let _ = resource;
    match r.method {
        hyper::Method::GET => return resp(405, json!({ "error": "This connector sends no server-sent events: POST JSON-RPC to it." }).to_string().into_bytes(), "application/json", &[("allow", "POST, DELETE".into())]),
        hyper::Method::DELETE => return resp(204, vec![], "", &[]),
        hyper::Method::POST => {}
        _ => return j(405, json!({ "error": "POST only" })),
    }
    let body: Value = match serde_json::from_slice(&r.body) { Ok(v) => v, Err(_) => return j(400, rpc_err(&Value::Null, -32700, "Parse error")) };
    let mut session = String::new();
    let out = if let Some(batch) = body.as_array() {
        if batch.is_empty() { return j(400, rpc_err(&Value::Null, -32600, "An empty batch.")); }
        let mut outs = vec![];
        for m in batch { if let Some(o) = one(hub, &c, &caller, m, &mut session).await { outs.push(o); } }
        if outs.is_empty() { None } else { Some(json!(outs)) }
    } else { one(hub, &c, &caller, &body, &mut session).await };
    let mut extra: Vec<(&str, String)> = vec![];
    if !session.is_empty() { extra.push(("mcp-session-id", session)); }
    // a big answer (a file read) goes compressed to an AI site that takes it
    let gz = r.header("accept-encoding").is_some_and(|a| a.to_lowercase().contains("gzip"));
    match out { Some(v) => { let raw = v.to_string().into_bytes(); if gz && raw.len() >= 1024 { if let Some(z) = gzip(&raw) { extra.push(("content-encoding", "gzip".into())); extra.push(("vary", "accept-encoding".into())); return resp(200, z, "application/json", &extra); } } resp(200, raw, "application/json", &extra) } None => resp(202, vec![], "", &extra) }
}

/// One JSON-RPC message: the answer, or None (a notification, or an answer from the client).
async fn one(hub: &Arc<Hub>, c: &Conn, caller: &Caller, m: &Value, session: &mut String) -> Option<Value> {
    let mc = &hub.mods.mcp;
    if !m.is_object() { return Some(rpc_err(&Value::Null, -32600, "Invalid request")); }
    let Some(method) = m["method"].as_str() else { return None };
    let id = m.get("id").cloned().unwrap_or(Value::Null);
    if id.is_null() { return None; } // a notification (initialized, cancelled): nothing to answer
    let params = if m["params"].is_object() { m["params"].clone() } else { json!({}) };
    Some(match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let v = if VERSIONS.contains(&asked) { asked } else { VERSIONS[1] };
            *session = vr_core::crypto::random_hex(16);
            // a server connector's container is started now (an AI site lists the tools and calls one right after),
            // so the first call does not wait for it
            if c.kind == "server" && !lock(&mc.copies).contains_key(&c.id) { let (h2, c2) = (hub.clone(), c.clone()); tokio::task::spawn_blocking(move || { let _ = h2.mods.mcp.copy_for(&c2); }); }
            rpc_ok(&id, json!({ "protocolVersion": v, "capabilities": { "tools": { "listChanged": false }, "prompts": { "listChanged": false }, "resources": { "listChanged": false } },
                "serverInfo": { "name": "viberoller-mcp", "title": format!("VibeRoller · {}", c.name), "version": crate::VERSION },
                "instructions": mc.about(c) }))
        }
        "ping" => rpc_ok(&id, json!({})),
        "prompts/list" => {
            let mut list: Vec<Value> = prompts(hub, c, caller).into_iter().map(|(n, t, d, _)| json!({ "name": n, "title": t, "description": d })).collect();
            // Jcode's own (its skills, how it works: jcode-…), when the computer offers them
            if let Some(Ok(v)) = forward(hub, c, "prompts", "prompts/list", json!({})).await { for p in v["prompts"].as_array().cloned().unwrap_or_default() { if p["name"].as_str().is_some_and(|n| n.starts_with("jcode-")) { list.push(p); } } }
            rpc_ok(&id, json!({ "prompts": list }))
        }
        "prompts/get" => {
            let name = params["name"].as_str().unwrap_or("").to_string();
            match prompts(hub, c, caller).into_iter().find(|p| p.0 == name) {
                Some((_, _, d, text)) => rpc_ok(&id, json!({ "description": d, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] })),
                None if name.starts_with("jcode-") => match forward(hub, c, "prompts", "prompts/get", params).await { Some(Ok(v)) => rpc_ok(&id, v), Some(Err((code, m))) => rpc_err(&id, code, &m), None => rpc_err(&id, -32602, &format!("No prompt {name}")) },
                None => rpc_err(&id, -32602, &format!("No prompt {name}")),
            }
        }
        "resources/list" | "resources/templates/list" | "resources/read" => {
            let empty = if method == "resources/list" { json!({ "resources": [] }) } else if method == "resources/templates/list" { json!({ "resourceTemplates": [] }) } else { Value::Null };
            match forward(hub, c, "resources", method, params).await {
                Some(Ok(v)) => rpc_ok(&id, v),
                Some(Err((code, m))) if empty.is_null() => rpc_err(&id, code, &m),
                _ if empty.is_null() => rpc_err(&id, -32002, "No such resource."),
                _ => rpc_ok(&id, empty),
            }
        }
        "logging/setLevel" => rpc_ok(&id, json!({})),
        "tools/list" | "tools/call" => {
            let started = Instant::now();
            let tool = if method == "tools/call" { params["name"].as_str().unwrap_or("").to_string() } else { String::new() };
            // a tool switched off on the page never reaches Jcode
            if c.tools_off.iter().any(|t| *t == tool) { return Some(rpc_err(&id, -32602, &format!("The tool {tool} is switched off for this connector (who manages it can switch it on on VibeRoller's MCP screen)."))); }
            mc.count(&c.id);
            let bytes_in = params.to_string().len();
            let (res, parts) = if c.kind == "pc" { mc.pc_call(c, method, params, mc.call_timeout).await } else {
                let (mc2, c2, meth) = (hub.clone(), c.clone(), method.to_string());
                (match tokio::task::spawn_blocking(move || mc2.mods.mcp.server_call(&c2, &meth, params)).await { Ok(r) => r, Err(_) => Err((-32603, "The connector failed (a panic inside it); it was logged.".to_string())) }, None)
            };
            let res = if method == "tools/list" { res.map(|v| mc.shape_list(c, v)) } else { res };
            let out = match res { Ok(v) => rpc_ok(&id, v), Err((code, msg)) => rpc_err(&id, code, &msg) };
            if method == "tools/call" {
                let (wait, pc, trip) = parts.unwrap_or((0, None, None));
                mc.record(&c.id, Timing { at: now(), tool, total: started.elapsed().as_millis() as u64, wait, pc, trip, bytes_in, bytes_out: out.to_string().len() });
            }
            out
        }
        _ => rpc_err(&id, -32601, &format!("Method not found: {method}")),
    })
}

impl Connectors {
    /// What the AI site is told about the connector (initialize's instructions, the `about` prompt).
    fn about(&self, c: &Conn) -> String {
        if c.kind == "pc" {
            let folder = lock(&self.links).get(&c.id).map(|q| lock(&q.info).folder.clone()).unwrap_or_default();
            let place = if folder.is_empty() { "in the folder Jcode was started in".to_string() } else { format!("in {folder}: relative paths are relative to it and shell commands start there (no need to cd into it)") };
            format!("VibeRoller connector \"{}\": Jcode PGM on its owner's own computer (files, search, shell, web and the rest of Jcode's tools), {place}. Jcode's own safety rules apply: a destructive command is refused. The prompts are the team's rules (and Jcode's own, jcode-…).", c.name)
        } else { format!("VibeRoller connector \"{}\": Jcode PGM's tools (files, search, shell{}) in a container of its own on the team's server; the workspace is /work/ws (relative paths are relative to it) and is kept between calls. The prompts are the team's rules.", c.name, if c.network { ", web" } else { "; no network" }) }
    }
}

/// prompts/* or resources/* passed on to the connector's Jcode when it offers them (`cap`): a linked computer that
/// said so, a server connector whose container is running already (never started for this). None = not offered.
async fn forward(hub: &Arc<Hub>, c: &Conn, cap: &str, method: &str, params: Value) -> Option<Result<Value, (i64, String)>> {
    let mc = &hub.mods.mcp;
    if c.kind == "pc" {
        if !mc.pc_can(&c.id, cap) { return None; }
        return Some(mc.pc_call(c, method, params, 15).await.0);
    }
    if !lock(&mc.copies).contains_key(&c.id) { return None; }
    let (h2, c2, m2) = (hub.clone(), c.clone(), method.to_string());
    tokio::task::spawn_blocking(move || h2.mods.mcp.server_call(&c2, &m2, params)).await.ok()
}

/// The connector's prompts: (name, title, description, text).
fn prompts(hub: &Hub, c: &Conn, caller: &Caller) -> Vec<(String, String, String, String)> {
    let (team, mine) = hub.mods.rules.prompt(&caller.user, "");
    let team = team.unwrap_or_else(|| std::fs::read_to_string(hub.mods.mills_dir().join("LAWS.md")).unwrap_or_default());
    let mut v = vec![("about".to_string(), "About this connector".to_string(), "Where its tools run and what they may do.".to_string(), hub.mods.mcp.about(c))];
    if !team.trim().is_empty() { v.push(("team-rules".into(), "The team's rules".into(), "VibeRoller's team laws and knowledge index: work by them.".into(), team)); }
    if !caller.user.is_empty() && !mine.trim().is_empty() { v.push(("my-rules".into(), "My own rules".into(), format!("{}'s own rules and knowledge index.", caller.user), mine)); }
    v
}

// ---------- OAuth 2.1 ----------
fn form(r: &Req) -> HashMap<String, String> {
    if r.header("content-type").unwrap_or("").contains("json") { return r.json().as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect()).unwrap_or_default(); }
    crate::front::url_params(&String::from_utf8_lossy(&r.body)).into_iter().collect()
}
fn redirect_ok(u: &str) -> bool {
    if u.len() > 500 || u.contains(['#', ' ', '\n']) { return false; }
    let l = u.to_lowercase();
    if l.starts_with("https://") { return true; }
    if let Some(rest) = l.strip_prefix("http://") { let h = rest.split(['/', '?']).next().unwrap_or("").rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_else(|| rest.split(['/', '?']).next().unwrap_or("").to_string()); return matches!(h.as_str(), "localhost" | "127.0.0.1" | "[::1]"); }
    // a desktop app's own scheme (cursor://, vscode://): never a script or a file
    l.split_once("://").is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)) && !matches!(s, "javascript" | "data" | "file" | "vbscript" | "http"))
}
/// RFC 7591: an AI site registers itself (no secret: a public client with PKCE).
fn register(hub: &Hub, r: &Req) -> Routed {
    let b = r.json();
    let redirects: Vec<String> = b["redirect_uris"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if redirects.is_empty() || redirects.len() > 10 || !redirects.iter().all(|u| redirect_ok(u)) { return oauth_err(400, "invalid_redirect_uri", "redirect_uris: 1 to 10 https addresses (or http://localhost)."); }
    let name = clean(b["client_name"].as_str().unwrap_or("An AI app"), 100);
    let mc = &hub.mods.mcp;
    let id = format!("mcp-{}", vr_core::crypto::random_hex(12));
    let t = now();
    mc.with(|d| { d.clients.push(Client { id: id.clone(), name: name.clone(), redirects: redirects.clone(), created: t, last_used: t }); if d.clients.len() > 1000 { d.clients.sort_by_key(|c| std::cmp::Reverse(c.last_used)); d.clients.truncate(1000); } });
    j(201, json!({ "client_id": id, "client_name": name, "redirect_uris": redirects, "client_id_issued_at": t / 1000, "token_endpoint_auth_method": "none", "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "scope": "mcp" }))
}
/// The AI site sends the person here; the page asks them (`/#mcp-authorize=<id>`).
fn authorize(hub: &Hub, r: &Req) -> Routed {
    let q = |k: &str| r.param(k).unwrap_or_default();
    let mc = &hub.mods.mcp;
    let Some(cl) = lock(&mc.db).clients.iter().find(|c| c.id == q("client_id")).cloned() else { return page_text(400, "This AI app is not registered here (an unknown client_id). Remove the connector in the app and add it again.") };
    let redir = q("redirect_uri");
    let redir = if redir.is_empty() && cl.redirects.len() == 1 { cl.redirects[0].clone() } else { redir };
    if !cl.redirects.contains(&redir) { return page_text(400, "That redirect address is not the one this AI app registered."); }
    let back = |e: &str, d: &str| redirect(&add_q(&redir, &[("error", e), ("error_description", d), ("state", &q("state")), ("iss", &public(hub))]));
    if q("response_type") != "code" { return back("unsupported_response_type", "Only response_type=code."); }
    if q("code_challenge").len() < 43 || q("code_challenge_method") != "S256" { return back("invalid_request", "PKCE with S256 is required."); }
    let conn = if q("resource").is_empty() { None } else { match conn_of_resource(&q("resource")) { Some(id) => Some(id), None => return back("invalid_target", "That resource is not a connector of this hub.") } };
    if let Some(id) = &conn { if !mc.get(id).is_some_and(|c| c.state == "active" && c.oauth) { return back("invalid_target", "That connector is not there, or its OAuth sign-in is switched off."); } }
    let pid = vr_core::crypto::random_hex(16);
    lock(&mc.pending).insert(pid.clone(), Pending { client: cl.id, client_name: cl.name, redirect: redir, challenge: q("code_challenge"), state: q("state"), conn, until: now() + PENDING_MS });
    redirect(&format!("{}/#mcp-authorize={pid}", public(hub)))
}
/// The code (with its PKCE verifier) or a refresh token, for an access token (1 hour) and a refresh token (30 days, used once).
fn token(hub: &Hub, r: &Req) -> Routed {
    let f = form(r);
    let g = |k: &str| f.get(k).cloned().unwrap_or_default();
    let basic = r.header("authorization").and_then(|v| v.strip_prefix("Basic ")).and_then(|b| pgm_core_internal::unb64(b).ok()).map(|b| String::from_utf8_lossy(&b).split(':').next().unwrap_or("").to_string()).unwrap_or_default();
    let client = if g("client_id").is_empty() { basic } else { g("client_id") };
    let mc = &hub.mods.mcp;
    let issue = |conn: &str, user: &str, client: &str| -> Value {
        let (a, rf) = (secret(), secret()); let t = now();
        mc.with(|d| {
            d.tokens.push(Tok { hash: hash(&a), kind: "access".into(), client: client.into(), conn: conn.into(), user: user.into(), until: t + ACCESS_MS, created: t });
            d.tokens.push(Tok { hash: hash(&rf), kind: "refresh".into(), client: client.into(), conn: conn.into(), user: user.into(), until: t + REFRESH_MS, created: t });
            if let Some(c) = d.clients.iter_mut().find(|c| c.id == client) { c.last_used = t; }
        });
        json!({ "access_token": a, "token_type": "Bearer", "expires_in": ACCESS_MS / 1000, "refresh_token": rf, "scope": "mcp" })
    };
    match g("grant_type").as_str() {
        "authorization_code" => {
            let Some(k) = lock(&mc.codes).remove(&hash(&g("code"))) else { return oauth_err(400, "invalid_grant", "That code is not valid (used, expired, or never given).") };
            if k.until < now() || k.client != client || (!g("redirect_uri").is_empty() && k.redirect != g("redirect_uri")) { return oauth_err(400, "invalid_grant", "That code was given to another app or address."); }
            if b64url(&vr_core::crypto::sha256(g("code_verifier").as_bytes())) != k.challenge { return oauth_err(400, "invalid_grant", "The PKCE code_verifier does not match."); }
            j(200, issue(&k.conn, &k.user, &k.client))
        }
        "refresh_token" => {
            let h = hash(&g("refresh_token"));
            let t = mc.with(|d| { let i = d.tokens.iter().position(|t| t.kind == "refresh" && t.hash == h && t.until > now()); i.map(|i| d.tokens.remove(i)) });
            let Some(t) = t else { return oauth_err(400, "invalid_grant", "That refresh token is not valid any more: sign in again.") };
            if !client.is_empty() && client != t.client { return oauth_err(400, "invalid_grant", "That refresh token belongs to another app."); }
            let ok = mc.get(&t.conn).is_some_and(|c| { let (admin, teams) = teams_of(hub, &t.user); c.oauth && Connectors::may_use(&c, &t.user, admin, &teams) });
            if !ok { return oauth_err(400, "invalid_grant", "You may not use that connector any more."); }
            j(200, issue(&t.conn, &t.user, &t.client))
        }
        _ => oauth_err(400, "unsupported_grant_type", "authorization_code or refresh_token."),
    }
}

// ---------- a linked computer ----------
fn link_conn(hub: &Hub, r: &Req) -> Option<Conn> {
    let t = r.header("x-mcp-link").unwrap_or("").trim();
    if t.len() < 32 { return None; }
    let h = hash(t);
    lock(&hub.mods.mcp.db).connectors.iter().find(|c| c.kind == "pc" && c.state == "active" && same(&c.link_hash, &h)).cloned()
}
/// `jcodepgm mcp link`: the one-time link code for the computer's own token.
fn link_claim(hub: &Hub, r: &Req) -> Routed {
    let b = r.json();
    let code = b["code"].as_str().unwrap_or("").trim().to_lowercase();
    if code.len() < 8 { return j(400, json!({ "error": "Give the link code the page showed." })); }
    let h = hash(&code);
    let tok = secret();
    let device = clean(b["device"].as_str().unwrap_or("a computer"), 80);
    let mc = &hub.mods.mcp;
    let got = mc.with(|d| {
        let c = d.connectors.iter_mut().find(|c| c.kind == "pc" && c.state == "active" && same(&c.link_code_hash, &h) && c.link_code_until > now())?;
        c.link_code_hash.clear(); c.link_code_until = 0; c.link_hash = hash(&tok); c.link_device = device.clone(); c.linked_at = now();
        Some(c.clone())
    });
    match got {
        Some(c) => { mc.drop_link(&c.id); println!("[vr-hub] MCP connector {}: linked to {}", c.id, c.link_device); j(200, json!({ "id": c.id, "name": c.name, "token": tok, "hub": public(hub) })) }
        None => j(404, json!({ "error": "That link code is not valid (used, expired after 10 minutes, or mistyped): make a new one on the page." })),
    }
}
async fn link_poll(hub: &Arc<Hub>, r: &Req) -> Routed {
    let Some(c) = link_conn(hub, r) else { return j(401, json!({ "error": "This link is not valid any more (the connector was deleted, or its link made new)." })) };
    let q = hub.mods.mcp.link(&c.id);
    let b = body_json(r);
    let wait = b["wait"].as_u64().unwrap_or(25).min(25);
    // what a newer Jcode PGM says about itself: its version, what it can (prompts, resources, timing, gzip), its folder
    if b.get("version").is_some() || b.get("caps").is_some() {
        let strs = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| clean(s, 40)).take(40).collect()).unwrap_or_default() };
        *lock(&q.info) = PcInfo { version: clean(b["version"].as_str().unwrap_or(""), 40), caps: strs(&b["caps"]), folder: clean(b["folder"].as_str().unwrap_or(""), 400) };
    }
    let gz = r.header("accept-encoding").is_some_and(|a| a.to_lowercase().contains("gzip"));
    // with every answer: the tools switched off (Jcode refuses them too) and what this hub can
    // (as they are when it answers: a switch made while the poll waited is in this answer)
    let answer = |calls: Vec<Value>| {
        let deny = hub.mods.mcp.get(&c.id).map(|x| x.tools_off).unwrap_or_default();
        let v = json!({ "calls": calls, "deny": deny, "caps": ["gzip", "deny", "timing", "prompts", "resources"] });
        if gz { gzipped(200, &v) } else { j(200, v) }
    };
    let deadline = Instant::now() + Duration::from_secs(wait);
    loop {
        q.seen.store(now(), Ordering::SeqCst);
        let calls: Vec<Value> = {
            let mut g = lock(&q.q); let n = g.len().min(16);
            let t = Instant::now(); let mut p = lock(&q.picked);
            g.drain(..n).map(|(rid, msg)| { p.insert(rid.clone(), t); json!({ "rid": rid, "msg": msg }) }).collect()
        };
        if !calls.is_empty() { return answer(calls); }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return answer(vec![]); }
        let _ = tokio::time::timeout(left, q.notify.notified()).await;
        if hub.mods.mcp.get(&c.id).is_none_or(|x| x.link_hash != c.link_hash) { return j(401, json!({ "error": "This link was ended." })); }
    }
}
fn link_reply(hub: &Hub, r: &Req) -> Routed {
    let Some(c) = link_conn(hub, r) else { return j(401, json!({ "error": "This link is not valid any more." })) };
    let at = Instant::now();
    let b = body_json(r);
    let q = hub.mods.mcp.link(&c.id);
    q.seen.store(now(), Ordering::SeqCst);
    let tx = lock(&q.waiters).remove(b["rid"].as_str().unwrap_or(""));
    match tx { Some(tx) => { let _ = tx.send((b["msg"].clone(), b["ms"].as_u64(), at)); j(200, json!({ "ok": true })) } None => j(404, json!({ "error": "Nobody waits for that answer any more (it took too long)." })) }
}
/// A computer's request body as JSON, gzip-compressed (Content-Encoding: gzip, a newer Jcode PGM's big answers) or not.
fn body_json(r: &Req) -> Value {
    if r.header("content-encoding").is_some_and(|e| e.trim().eq_ignore_ascii_case("gzip")) {
        use std::io::Read;
        let mut out = vec![];
        // at most 64 MB unpacked: a small body never becomes a huge one here
        if flate2::read::GzDecoder::new(&r.body[..]).take(64 << 20).read_to_end(&mut out).is_err() { return Value::Null; }
        return serde_json::from_slice(&out).unwrap_or(Value::Null);
    }
    r.json()
}
/// A JSON answer gzip-compressed (a poll answer carrying a big file to write is mostly text: a fifth of the bytes).
fn gzipped(status: u16, v: &Value) -> Routed {
    let raw = v.to_string().into_bytes();
    if raw.len() < 1024 { return resp(status, raw, "application/json", &[]); }
    match gzip(&raw) { Some(z) => resp(status, z, "application/json", &[("content-encoding", "gzip".into()), ("vary", "accept-encoding".into())]), None => resp(status, raw, "application/json", &[]) }
}
fn gzip(raw: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::with_capacity(raw.len() / 4 + 64), flate2::Compression::fast());
    e.write_all(raw).ok()?;
    e.finish().ok()
}

// ---------- the page's routes ----------
/// `/api/mcp/…` for a signed-in person.
pub async fn route(hub: &Arc<Hub>, r: &Req, a: &Account) -> Option<Routed> {
    let rest = r.path.strip_prefix("/api/mcp/")?;
    let mc = &hub.mods.mcp;
    let teams = teams(hub, a);
    let pb = public(hub);
    let post = r.method == hyper::Method::POST;
    let b = r.json();
    let res = |x: Result<Value, Fail>| match x { Ok(v) => j(200, v), Err(f) => err(f) };
    // the ones that may stop a container (the engine's command line): off the async threads
    if (post && matches!(rest, "connectors/update" | "connectors/delete")) || (rest == "connectors" && r.method == hyper::Method::GET) {
        let (h, a2, t2, op) = (hub.clone(), a.clone(), teams.clone(), rest.to_string());
        let out = tokio::task::spawn_blocking(move || { let m = &h.mods.mcp; match op.as_str() { "connectors/delete" => m.delete(&a2, &t2, b["id"].as_str().unwrap_or("")), "connectors/update" => m.update(&a2, &t2, &b, &pb), _ => Ok(m.list(&a2, &t2, &pb)) } }).await;
        return Some(match out { Ok(x) => res(x), Err(_) => err(fail(500, "The connectors failed (a panic inside); it was logged.")) });
    }
    Some(match rest {
        "connectors" if post => res(mc.create(a, &teams, &b, &pb)),
        "connectors/regenerate" if post => res(mc.regenerate(a, &teams, &b, &pb)),
        "requests/decide" if post => res(mc.decide(a, &teams, &b, &pb)),
        "oauth/pending" if r.method == hyper::Method::GET => {
            let id = r.param("id").unwrap_or_default();
            let Some(p) = lock(&mc.pending).get(&id).cloned().filter(|p| p.until > now()) else { return Some(err(fail(404, "That sign-in has expired: start it again in the AI app."))) };
            let usable: Vec<Value> = lock(&mc.db).connectors.iter().filter(|c| c.oauth && Connectors::may_use(c, &a.username, a.admin, &teams) && p.conn.as_ref().is_none_or(|x| x == &c.id)).map(|c| json!({ "id": c.id, "name": c.name, "kind": c.kind, "scope": c.scope, "teamName": c.team_name })).collect();
            let host = p.redirect.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("").to_string();
            j(200, json!({ "id": id, "client": p.client_name, "redirectHost": host, "connector": p.conn, "usable": usable }))
        }
        "oauth/decide" if post => {
            if hub.mods.auth.page_session_user(r).is_none() { return Some(err(fail(403, "Approve it on the page, signed in with your own session."))); }
            let id = b["id"].as_str().unwrap_or("");
            let Some(p) = lock(&mc.pending).get(id).cloned().filter(|p| p.until > now()) else { return Some(err(fail(404, "That sign-in has expired: start it again in the AI app."))) };
            if b["approve"].as_bool() != Some(true) { lock(&mc.pending).remove(id); return Some(j(200, json!({ "redirect": add_q(&p.redirect, &[("error", "access_denied"), ("state", &p.state), ("iss", &pb)]) }))); }
            let cid = p.conn.clone().or_else(|| b["connector"].as_str().map(String::from)).unwrap_or_default();
            let ok = mc.get(&cid).is_some_and(|c| c.oauth && Connectors::may_use(&c, &a.username, a.admin, &teams));
            // someone who may not use it leaves the sign-in waiting for who may
            if !ok { return Some(err(fail(403, "You may not use that connector (or its OAuth sign-in is off)."))); }
            if lock(&mc.pending).remove(id).is_none() { return Some(err(fail(404, "That sign-in was decided already."))); }
            let code = secret();
            lock(&mc.codes).insert(hash(&code), Code { client: p.client.clone(), redirect: p.redirect.clone(), challenge: p.challenge.clone(), conn: cid.clone(), user: a.username.clone(), until: now() + CODE_MS });
            println!("[vr-hub] MCP connector {cid}: {} let \"{}\" in (OAuth)", a.username, p.client_name);
            j(200, json!({ "redirect": add_q(&p.redirect, &[("code", &code), ("state", &p.state), ("iss", &pb)]) }))
        }
        _ => j(404, json!({ "error": "Unknown endpoint" })),
    })
}

/// Start-up: the housekeeping every 30 s (idle containers, adopting the last run's ones).
pub fn start(hub: &Arc<Hub>) {
    let h = hub.clone();
    super::forever("MCP connectors tick", move || { let h = h.clone(); async move {
        loop { tokio::time::sleep(Duration::from_secs(h.mods.mcp.tick_secs)).await; let h2 = h.clone(); let _ = tokio::task::spawn_blocking(move || h2.mods.mcp.tick()).await; }
    } });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_resource_address_names_its_connector_and_nothing_else() {
        assert_eq!(conn_of_resource("https://dev.portal.unityailab.com/mcp/ab12cd34").as_deref(), Some("ab12cd34"));
        assert_eq!(conn_of_resource("https://dev.portal.unityailab.com/mcp/ab12cd34/").as_deref(), Some("ab12cd34"));
        assert_eq!(conn_of_resource("https://ab12cd34-mcp.dev.portal.unityailab.com").as_deref(), Some("ab12cd34"));
        assert_eq!(conn_of_resource("/.well-known/oauth-protected-resource/mcp/ab12cd34").as_deref(), Some("ab12cd34"));
        for bad in ["https://x/mcp/zz12cd34", "https://x/mcp/ab12", "https://evil.example/", ""] { assert_eq!(conn_of_resource(bad), None, "{bad}"); }
    }
    #[test]
    fn only_safe_redirects_are_registered() {
        for ok in ["https://claude.ai/api/mcp/auth_callback", "http://localhost:6274/cb", "http://127.0.0.1/cb", "cursor://anysphere.cursor-mcp/oauth"] { assert!(redirect_ok(ok), "{ok}"); }
        for bad in ["http://evil.example/cb", "javascript:alert(1)", "javascript://x", "data://x", "file:///etc", "https://x/#frag", "http://localhost.evil.example/"] { assert!(!redirect_ok(bad), "{bad}"); }
    }
    #[test]
    fn pkce_s256_is_unpadded_base64url_of_sha256() {
        // what openssl dgst -sha256 -binary | base64 gives, in the URL alphabet without padding
        assert_eq!(b64url(&vr_core::crypto::sha256(b"dBjftJeZ4CVP-mB92K27uVtUP8hftsJE-3jMBeIu8rc")), "0EdLrxCMrPL2D90Qg-t102ehy8fKkiY87E6vXZq9amQ");
    }
}
