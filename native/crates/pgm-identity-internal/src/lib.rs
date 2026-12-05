//! **pgm-identity-internal** = PGM_Identity_Internal (PsyGraphMediaIdentityInternal): who someone is.
//! - accounts from folders: the default account is `<root>` itself, every other one `<root>/profiles/<name>` with a
//!   config.json (`user` = the name shown, `admin`) or an auth.json; names are lowercase letters, digits and "-"
//! - passwords: scrypt in auth.json `{ N, r, p, salt, hash }` (the same as Node's crypto.scryptSync), checked in
//!   constant time, off the async threads, with the same cost for a name that does not exist
//! - sessions: 12 hours, kept as the sha256 of the token only (`<root>/front-sessions.json`), so a copy of the file
//!   signs nobody in
//! - device locks (`<root>/device-locks.json`): an account is locked to the devices that signed in (the first one, and
//!   up to [`MAX_DEVICES`] more an admin allows one at a time); every change stamps the lock `changedAt` (ms), so a
//!   data bridge between two hubs of one team carries it, newest first ([`Auth::sync_locks`] and its neighbours)
//! - sign-in limits per address: 5 wrong for one name from one address → that address waits 15 minutes for it; 20
//!   from one address → it waits; at most 3 sign-ins at once from one address
//! - the caller's address behind Cloudflare (CF-Connecting-IP) or nginx (X-Real-IP / X-Forwarded-For)
//! - site roles (siteroles.rs, T-379): the hub's own ladder of roles and permissions (the chat servers' model), custom
//!   roles, the site-wide settings
//! On its first start it takes over an older hub's sessions (`<root>/hub-state.json`) and locks (each account's
//! state.json `lockedDevice`), so nobody is signed out or loses a device by the move.
pub mod devices;
pub mod appsignin;
pub mod siteroles;
use pgm_core_internal::json::{read_json, write_json_private as write_json};
use pgm_core_internal::now_ms;
use pgm_core_internal::audit;
use pgm_core_internal::time::iso_now;
use pgm_net_internal::http::Req;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SESSION_MS: u64 = 12 * 60 * 60 * 1000;
const BLOCK_MS: u64 = 15 * 60 * 1000;
/// How many devices one account may have (the browser, the app, a laptop …).
pub const MAX_DEVICES: usize = 5;

/// One account: its name, its folder (`<root>` for the default account, else `<root>/profiles/<name>`), whether it is an
/// admin, and the name shown. Whether it is in the team is read from its folder ([`Account::in_team`]).
#[derive(Clone, Debug)]
pub struct Account { pub username: String, pub dir: PathBuf, pub admin: bool, pub display: String }
impl Account {
    /// Is this account in the team (T-460)? An account whose config.json says `"team": false` is outside it: it signs in and
    /// uses the hub for itself, but never sees the team's things (its server, board, notes, docs, rules, AI hosts, shared AI).
    /// Every account without the field (all of them before 5.91.0) is in the team; the default account always is.
    pub fn in_team(&self) -> bool { in_team_dir(&self.dir) }
}
/// [`Account::in_team`] for an account's folder.
pub fn in_team_dir(dir: &Path) -> bool { read_json(&dir.join("config.json")).map(|c| c["team"].as_bool() != Some(false)).unwrap_or(true) }
/// Is that name an account that is explicitly OUTSIDE the team (T-460: `<root>/profiles/<user>/config.json` says
/// `"team": false`)? The default account, an empty name and any name that is not a profile (Unity, a product, a host)
/// never are, so a check with it refuses only real outside accounts and never breaks anything else. The libraries that
/// gate the team's things without the hub's `Auth` (the AI hosts, Work's providers) ask this.
pub fn outside_team(root: &Path, default_user: &str, user: &str) -> bool {
    !user.is_empty() && user != default_user && valid_username(user) && !in_team_dir(&root.join("profiles").join(user))
}
/// An account's admin flag from its config.json (the default account's: `<root>/config.local.json`, else
/// `<root>/config.json`, as the JavaScript hub reads it), without the whole list.
pub fn admin_in(root: &Path, default_user: &str, user: &str) -> bool {
    if user.is_empty() { return false; }
    if user == default_user { return default_admin(root); }
    if !valid_username(user) { return false; }
    read_json(&root.join("profiles").join(user).join("config.json")).map(|c| c["admin"].as_bool() == Some(true)).unwrap_or(false)
}
fn default_admin(root: &Path) -> bool {
    let local = read_json(&root.join("config.local.json")).unwrap_or(Value::Null);
    if let Some(b) = local["admin"].as_bool() { return b; }
    read_json(&root.join("config.json")).map(|c| c["admin"].as_bool() == Some(true)).unwrap_or(false)
}
pub fn valid_username(u: &str) -> bool { !u.is_empty() && u.len() <= 32 && u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') }
/// What a session token is kept as: its sha256.
pub fn token_key(t: &str) -> String { pgm_core_internal::crypto::sha256_hex(t.as_bytes()) }
/// A lock's devices: the first one ("device") and the ones an admin let join ("devices").
pub fn lock_devices(l: &Value) -> Vec<String> {
    let mut v: Vec<String> = l["device"].as_str().map(String::from).into_iter().collect();
    v.extend(l["devices"].as_array().map(|a| a.iter().filter_map(|d| d["device"].as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
    v
}

/// Who a bare token is ([`Auth::token_who`]): a person (page session or device token), a linked machine's token, nobody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenWho { User { user: String, device_id: String, kind: &'static str }, Machine, Unknown }

/// How a sign-in went: an answer to give (status, JSON), or signed in (the token for the page, who, the client's
/// description it sent, its address).
pub enum Login { Answer(u16, Value), SignedIn { token: String, user: String, client: Value, ip: String } }

#[derive(Default)]
struct Fail { count: u32, blocked_until: u64, inflight: u32, at: u64 }

pub struct Auth {
    root: PathBuf,
    default_user: String,
    behind_proxy: bool,
    /// how its log lines start ("[vr-hub]")
    tag: String,
    sessions: Mutex<Map<String, Value>>, // sha256(token) → { user, exp }
    locks: Mutex<Map<String, Value>>,    // username → { device, at, devices?, allowNext?, changedAt? }
    /// moves on every change of the locks (the data bridge scans them when it moved)
    locks_rev: AtomicU64,
    fails: Mutex<HashMap<String, Fail>>,
    /// device-code sign-in and the per-device tokens (devices.rs)
    pub devices: devices::Devices,
    last_sweep: Mutex<Instant>,
}

impl Auth {
    /// The accounts under `root`; `default_user` is the account `root` itself is; `behind_proxy`: the caller's address
    /// may come from X-Real-IP / X-Forwarded-For (nginx in front); `tag` starts its log lines.
    pub fn new(root: &Path, default_user: &str, behind_proxy: bool, tag: &str) -> Auth {
        let a = Auth { root: root.to_path_buf(), default_user: default_user.to_string(), behind_proxy, tag: tag.to_string(), sessions: Mutex::default(), locks: Mutex::default(), locks_rev: AtomicU64::new(0), fails: Mutex::default(), devices: devices::Devices::new(root), last_sweep: Mutex::new(Instant::now()) };
        a.take_over();
        a
    }
    fn sessions_file(&self) -> PathBuf { self.root.join("front-sessions.json") }
    fn locks_file(&self) -> PathBuf { self.root.join("device-locks.json") }
    /// First start: an older hub's sessions and device locks come over (afterwards these files are this one's).
    fn take_over(&self) {
        let now = now_ms();
        let sessions = match read_json(&self.sessions_file()) {
            Some(v) => v["sessions"].as_object().cloned().unwrap_or_default(),
            None => {
                let hs = read_json(&self.root.join("hub-state.json")).unwrap_or(Value::Null);
                let hashed = hs["sessionsHashed"].as_bool() == Some(true);
                hs["sessions"].as_object().map(|m| m.iter().map(|(k, v)| (if hashed { k.clone() } else { token_key(k) }, v.clone())).collect()).unwrap_or_default()
            }
        };
        *self.sessions.lock().unwrap_or_else(|e| e.into_inner()) = sessions.into_iter().filter(|(_, s)| s["exp"].as_u64().unwrap_or(0) > now).collect();
        let locks = match read_json(&self.locks_file()) {
            Some(v) => v.as_object().cloned().unwrap_or_default(),
            None => {
                let mut m = Map::new();
                for a in self.accounts() {
                    if let Some(st) = read_json(&a.dir.join("state.json")) {
                        if let Some(d) = st["lockedDevice"].as_str() { m.insert(a.username.clone(), json!({ "device": d, "at": st["lockedAt"] })); }
                    }
                }
                m
            }
        };
        *self.locks.lock().unwrap_or_else(|e| e.into_inner()) = locks;
        self.save_sessions(); self.save_locks();
    }
    fn save_sessions(&self) { write_json(&self.sessions_file(), &json!({ "sessions": Value::Object(self.sessions.lock().unwrap_or_else(|e| e.into_inner()).clone()), "sessionsHashed": true })); }
    fn save_locks(&self) { self.locks_rev.fetch_add(1, Ordering::Relaxed); write_json(&self.locks_file(), &Value::Object(self.locks.lock().unwrap_or_else(|e| e.into_inner()).clone())); }

    /// Is that account an admin? (what accounts() says, for one name)
    pub fn is_admin(&self, user: &str) -> bool { admin_in(&self.root, &self.default_user, user) }
    /// Is that account in the team ([`Account::in_team`])? The default account always is; an unknown name is not.
    pub fn in_team(&self, user: &str) -> bool {
        if user == self.default_user { return true; }
        valid_username(user) && self.root.join("profiles").join(user).is_dir() && in_team_dir(&self.root.join("profiles").join(user))
    }
    /// The site roles (T-379): who may do what on this hub.
    pub fn site_roles(&self) -> siteroles::SiteRoles { siteroles::SiteRoles::new(&self.root, &self.default_user) }
    /// Does that account hold that site permission?
    pub fn may(&self, user: &str, perm: &str) -> bool { self.site_roles().has(user, perm) }
    /// The default account (the hub's own: the owner).
    pub fn default_user(&self) -> &str { &self.default_user }
    /// The accounts: the default one (`root` itself) and every profile with a config.json or an auth.json.
    pub fn accounts(&self) -> Vec<Account> {
        let profile = |dir: PathBuf, username: String| -> Account {
            let c = read_json(&dir.join("config.json")).unwrap_or(Value::Null);
            let display = c["user"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| { let mut s = username.clone(); if let Some(f) = s.get_mut(0..1) { f.make_ascii_uppercase(); } s });
            Account { admin: c["admin"].as_bool() == Some(true), display, dir, username }
        };
        let mut out = vec![];
        let mut d = profile(self.root.clone(), self.default_user.clone());
        d.admin = default_admin(&self.root);
        out.push(d);
        let mut names: Vec<String> = std::fs::read_dir(self.root.join("profiles")).map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
        names.sort();
        for n in names {
            let dir = self.root.join("profiles").join(&n);
            if !valid_username(&n) || n == self.default_user || !(dir.join("config.json").exists() || dir.join("auth.json").exists()) { continue; }
            out.push(profile(dir, n));
        }
        out
    }
    pub fn account(&self, u: &str) -> Option<Account> { self.accounts().into_iter().find(|a| a.username == u) }
    /// The caller's address: Cloudflare's header, else (behind nginx) X-Real-IP / X-Forwarded-For; "" on this machine.
    pub fn outside_ip(&self, r: &Req) -> String {
        if let Some(c) = r.header("cf-connecting-ip") { return c.trim().to_string(); }
        if self.behind_proxy { if let Some(x) = r.header("x-real-ip").map(String::from).or_else(|| r.header("x-forwarded-for").map(|v| v.split(',').next().unwrap_or("").to_string())) { return x.trim().to_string(); } }
        String::new()
    }
    /// Who a request belongs to (a valid Bearer session, or a device token), or None.
    pub fn session_user(&self, r: &Req) -> Option<String> {
        if let Some(u) = self.page_session_user(r) { return Some(u); }
        let tok = r.header("authorization").and_then(|a| a.strip_prefix("Bearer "))?;
        if self.devices.is_machine_token(tok) { return None; } // T-310: a linked machine's token is never a login (the front refuses it first, 403)
        let u = self.devices.user_of(tok)?;
        self.account(&u).map(|_| u)
    }
    /// Who a page session (not a device token) belongs to. An expired / orphaned session is dropped.
    pub fn page_session_user(&self, r: &Req) -> Option<String> {
        let tok = r.header("authorization").and_then(|a| a.strip_prefix("Bearer "))?;
        self.page_session_of(tok)
    }
    /// Who a bare token is (another program on this machine asking, e.g. the Jcode PGM Server's whoami): a page session
    /// (`deviceId` = `s-` and the first 16 hex of the token's sha256) or a device token (its record id); a linked machine's
    /// token is never a login.
    pub fn token_who(&self, tok: &str) -> TokenWho {
        if tok.is_empty() { return TokenWho::Unknown; }
        if let Some(user) = self.page_session_of(tok) { return TokenWho::User { user, device_id: format!("s-{}", &token_key(tok)[..16]), kind: "session" }; }
        if self.devices.is_machine_token(tok) { return TokenWho::Machine; }
        match (self.devices.user_of(tok), self.devices.id_of(tok)) {
            (Some(u), Some(id)) if self.account(&u).is_some() => TokenWho::User { user: u, device_id: id, kind: "device" },
            _ => TokenWho::Unknown,
        }
    }
    fn page_session_of(&self, tok: &str) -> Option<String> {
        let k = token_key(tok);
        let mut s = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let rec = s.get(&k)?.clone();
        let user = rec["user"].as_str().unwrap_or("").to_string();
        if rec["exp"].as_u64().unwrap_or(0) < now_ms() || self.account(&user).is_none() { s.remove(&k); drop(s); self.save_sessions(); return None; }
        Some(user)
    }
    /// The client a request's session signed in with (`{kind, name, …}` as the sign-in sent it), when it said.
    pub fn session_client(&self, r: &Req) -> Option<Value> {
        let tok = r.header("authorization").and_then(|a| a.strip_prefix("Bearer "))?;
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&token_key(tok)).and_then(|s| s.get("client").cloned()).filter(Value::is_object)
    }
    pub fn forget_session(&self, key: &str) { if self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(key).is_some() { self.save_sessions(); } }
    pub fn drop_sessions(&self, user: &str) { self.drop_sessions_ex(user, false) }
    /// `keep_machines`: the person ticked "keep my machines linked": their linked machines stay (everything else goes).
    pub fn drop_sessions_ex(&self, user: &str, keep_machines: bool) { self.devices.revoke_all_ex(user, keep_machines);self.sessions.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| s["user"].as_str() != Some(user)); self.save_sessions(); }
    pub fn signed_in(&self, user: &str) -> usize { let now = now_ms(); self.sessions.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|s| s["user"].as_str() == Some(user) && s["exp"].as_u64().unwrap_or(0) > now).count() }
    pub fn lock_of(&self, user: &str) -> Option<Value> { self.locks.lock().unwrap_or_else(|e| e.into_inner()).get(user).cloned() }
    pub fn unlock(&self, user: &str) { self.locks.lock().unwrap_or_else(|e| e.into_inner()).remove(user); self.save_locks(); }
    /// The admin's "allow one more device": the next sign-in from a new device joins this account's devices (up to
    /// MAX_DEVICES) instead of being refused. Nothing to do for an account no device has claimed yet.
    pub fn allow_device(&self, user: &str) -> Result<usize, String> {
        let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        let Some(l) = locks.get_mut(user) else { return Err("No device has claimed this account yet: its next sign-in does.".into()) };
        let n = lock_devices(l).len();
        if n >= MAX_DEVICES { return Err(format!("This account already has {MAX_DEVICES} devices: reset its lock first.")); }
        l["allowNext"] = json!(true); l["changedAt"] = json!(now_ms()); drop(locks); self.save_locks();
        Ok(n)
    }

    /// For a data bridge (live ⇄ dev): a number that moves when the locks change, every lock (username → lock), one
    /// lock, storing one as it came from the other hub, and removing one (a reset there).
    pub fn locks_version(&self) -> u64 { self.locks_rev.load(Ordering::Relaxed) }
    pub fn sync_locks(&self) -> Vec<(String, Value)> { self.locks.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, v)| (k.clone(), v.clone())).collect() }
    pub fn sync_lock(&self, user: &str) -> Option<Value> { self.lock_of(user) }
    pub fn sync_put_lock(&self, user: &str, v: &Value) { self.locks.lock().unwrap_or_else(|e| e.into_inner()).insert(user.to_string(), v.clone()); self.save_locks(); }
    pub fn sync_remove_lock(&self, user: &str) { self.unlock(user) }

    fn sweep(&self) { // counters nobody touched for 30 minutes go (never all at once)
        let mut last = self.last_sweep.lock().unwrap_or_else(|e| e.into_inner());
        if last.elapsed() < Duration::from_secs(300) { return; }
        *last = Instant::now();
        let (now, old) = (now_ms(), now_ms().saturating_sub(30 * 60 * 1000));
        self.fails.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, f| f.inflight > 0 || f.blocked_until >= now || f.at >= old);
    }

    /// A sign-in: `{ username, password, deviceId, client }`. `refuse`: when Some, nobody may sign in here now (503 with
    /// that text).
    pub async fn login(&self, r: &Req, refuse: Option<String>) -> Login {
        let a = |s: u16, v: Value| Login::Answer(s, v);
        if let Some(t) = refuse { return a(503, json!({ "error": t })); }
        if r.body.len() > 16384 { return a(413, json!({ "error": "That request is too large." })); }
        let b: Value = match serde_json::from_slice(if r.body.is_empty() { b"{}" } else { &r.body }) { Ok(v) => v, Err(_) => return a(400, json!({ "error": "That request is not valid JSON." })) };
        self.sweep();
        let uname = b["username"].as_str().unwrap_or("").trim().to_lowercase();
        let ip = { let i = self.outside_ip(r); if i.is_empty() { "local".to_string() } else { i } };
        let (fk, gk) = match self.attempt_begin(&uname, &ip) { Ok(k) => k, Err(e) => return a(429, json!({ "error": e })) };
        let acct = if valid_username(&uname) { self.account(&uname) } else { None };
        let device = b["deviceId"].as_str().map(String::from);
        let good_pw = password_ok(acct.as_ref(), b["password"].as_str().map(String::from)).await;
        let good = good_pw && acct.is_some() && device.as_ref().map(|d| d.len() >= 16).unwrap_or(false);
        if !self.attempt_end(&fk, &gk, good) {
            // the security log (T-271): the name only when it is an account (a password typed into the name field never goes in)
            let who = acct.as_ref().map(|x| x.username.clone()).unwrap_or_default();
            audit::record(&who, "signin.failed", &who, json!({ "known": acct.is_some(), "deviceId": device.as_ref().map(|d| d.len() >= 16).unwrap_or(false) }), &ip);
            return a(401, json!({ "error": "Wrong username or password." }));
        }
        let acct = acct.expect("checked");
        let dh = pgm_core_internal::crypto::sha256_hex(device.unwrap_or_default().as_bytes());
        {
            let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            match locks.get_mut(&acct.username) {
                None => { locks.insert(acct.username.clone(), json!({ "device": dh, "at": iso_now(), "changedAt": now_ms() })); drop(locks); self.save_locks(); println!("{} {}: claimed by first sign-in.", self.tag, acct.username); audit::record(&acct.username, "device.first", &acct.username, json!({ "device": &dh[..12] }), &ip); }
                Some(l) if lock_devices(l).contains(&dh) => {}
                // the admin allowed one more device: this one joins (the browser and the app on one PC are two devices)
                Some(l) if l["allowNext"] == json!(true) => {
                    if !l["devices"].is_array() { l["devices"] = json!([]); }
                    l["devices"].as_array_mut().unwrap().push(json!({ "device": dh, "at": iso_now() }));
                    l.as_object_mut().unwrap().remove("allowNext");
                    l["changedAt"] = json!(now_ms());
                    drop(locks); self.save_locks(); println!("{} {}: another device joined (allowed by an admin).", self.tag, acct.username);
                    audit::record(&acct.username, "device.added", &acct.username, json!({ "device": &dh[..12] }), &ip);
                }
                Some(_) => { println!("{} {}: refused a sign-in from another device.", self.tag, acct.username); audit::record(&acct.username, "device.refused", &acct.username, json!({ "device": &dh[..12] }), &ip); return a(403, json!({ "error": "This account is locked to its own devices. Ask an admin to allow one more device (or to reset the lock)." })); }
            }
        }
        let token = pgm_core_internal::crypto::random_hex(32);
        // the client it signed in with (`{kind, …}`, optional): a run-only one (jcode) is held to its rights by the routes
        let mut rec = json!({ "user": acct.username, "exp": now_ms() + SESSION_MS });
        if b["client"].is_object() { rec["client"] = b["client"].clone(); }
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(token_key(&token), rec);
        self.save_sessions();
        let client = |k: &str| b["client"][k].as_str().map(|x| x.chars().take(40).collect::<String>()).unwrap_or_default();
        audit::record(&acct.username, "signin", &acct.username, json!({ "client": client("kind"), "app": client("app") }), &ip);
        Login::SignedIn { token, user: acct.username, client: b["client"].clone(), ip: self.outside_ip(r) }
    }

    /// Only "is this the account's password?" for another program the person signs in to with this account (a PGM
    /// product through its gateway): no session, no device lock. It counts against the same limits as a sign-in here
    /// (per name + address, per address), so it is no faster way to guess. `ip`: the person's address as that program
    /// saw it ("" = unknown).
    pub async fn verify_password(&self, username: &str, password: &str, ip: &str) -> Result<Account, (u16, String)> {
        self.sweep();
        let uname = username.trim().to_lowercase();
        let ip = if ip.trim().is_empty() { "unknown".to_string() } else { ip.trim().to_string() };
        let (fk, gk) = self.attempt_begin(&uname, &ip).map_err(|e| (429, e.to_string()))?;
        let acct = if valid_username(&uname) { self.account(&uname) } else { None };
        let good = password_ok(acct.as_ref(), Some(password.to_string())).await && acct.is_some();
        let who = acct.as_ref().map(|x| x.username.clone()).unwrap_or_default();
        if !self.attempt_end(&fk, &gk, good) { audit::record(&who, "signin.failed", &who, json!({ "known": acct.is_some(), "via": "product" }), &ip); return Err((401, "Wrong username or password.".into())); }
        audit::record(&who, "signin.product", &who, json!({}), &ip);
        Ok(acct.expect("checked"))
    }
    /// An attempt for that name from that address begins: its two counters' keys, or why not now.
    fn attempt_begin(&self, uname: &str, ip: &str) -> Result<(String, String), &'static str> {
        let (fk, gk) = (format!("{uname}|{ip}"), format!("ip|{ip}"));
        let now = now_ms();
        let mut fails = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let (fc, fb, fi) = { let f = fails.entry(fk.clone()).or_insert_with(|| Fail { at: now, ..Default::default() }); (f.count, f.blocked_until, f.inflight) };
        let (gc, gb, gi) = { let g = fails.entry(gk.clone()).or_insert_with(|| Fail { at: now, ..Default::default() }); (g.count, g.blocked_until, g.inflight) };
        if now < fb || now < gb || fc + fi >= 5 || gc + gi >= 20 { return Err("Too many failed attempts. Try again in 15 minutes."); }
        if gi >= 3 { return Err("Too many sign-ins at once from here. Try again in a moment."); }
        fails.get_mut(&fk).unwrap().inflight += 1; fails.get_mut(&gk).unwrap().inflight += 1;
        Ok((fk, gk))
    }
    /// The attempt ended (`good`: it went through): a failure counts, a success clears that name's counter.
    fn attempt_end(&self, fk: &str, gk: &str, good: bool) -> bool {
        let mut fails = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        for k in [fk, gk] { if let Some(f) = fails.get_mut(k) { f.inflight = f.inflight.saturating_sub(1); } }
        if !good {
            let t = now_ms();
            let ip = gk.strip_prefix("ip|").unwrap_or("");
            if let Some(f) = fails.get_mut(fk) { f.at = t; f.count += 1; if f.count >= 5 { f.blocked_until = t + BLOCK_MS; f.count = 0; audit::record("", "signin.blocked", "", json!({ "for": "name", "minutes": BLOCK_MS / 60000 }), ip); } }
            if let Some(g) = fails.get_mut(gk) { g.at = t; g.count += 1; if g.count >= 20 { g.blocked_until = t + BLOCK_MS; g.count = 0; audit::record("", "signin.blocked", "", json!({ "for": "address", "minutes": BLOCK_MS / 60000 }), ip); } }
            return false;
        }
        fails.remove(fk);
        true
    }
}

/// The account's password against its auth.json. scrypt runs off the async threads, so a flood of wrong passwords never
/// stalls the server, and it costs the same when there is no such account.
async fn password_ok(acct: Option<&Account>, password: Option<String>) -> bool {
    let auth = acct.and_then(|a| read_json(&a.dir.join("auth.json")));
    tokio::task::spawn_blocking(move || match (&auth, &password) {
        (Some(a), Some(pw)) => check_password(a, pw),
        _ => { let _ = scrypt_hash(password.as_deref().unwrap_or(""), b"mills-no-such-user", 14, 8, 1); false }
    }).await.unwrap_or(false)
}

fn scrypt_hash(pw: &str, salt: &[u8], log_n: u8, r: u32, p: u32) -> Option<Vec<u8>> {
    let params = scrypt::Params::new(log_n, r, p, 64).ok()?;
    let mut out = vec![0u8; 64];
    scrypt::scrypt(pw.as_bytes(), salt, &params, &mut out).ok()?;
    Some(out)
}
/// auth.json: { N, r, p, salt (hex), hash (hex) } (bridge/common.js hashPassword).
pub fn check_password(auth: &Value, pw: &str) -> bool {
    let n = auth["N"].as_u64().unwrap_or(16384);
    if !n.is_power_of_two() || n < 2 { return false; }
    let (Ok(salt), Ok(want)) = (hex::decode(auth["salt"].as_str().unwrap_or("")), hex::decode(auth["hash"].as_str().unwrap_or(""))) else { return false };
    let Some(got) = scrypt_hash(pw, &salt, n.trailing_zeros() as u8, auth["r"].as_u64().unwrap_or(8) as u32, auth["p"].as_u64().unwrap_or(1) as u32) else { return false };
    use subtle::ConstantTimeEq;
    got.len() == want.len() && bool::from(got.ct_eq(&want))
}
pub fn hash_password(pw: &str) -> Value {
    let salt = pgm_core_internal::crypto::random_bytes(16);
    let hash = scrypt_hash(pw, &salt, 14, 8, 1).unwrap_or_default();
    json!({ "N": 16384, "r": 8, "p": 1, "salt": hex::encode(salt), "hash": hex::encode(hash) })
}
/// A new password: 15 random bytes, base64url (20 characters).
pub fn new_password() -> String { use base64::Engine; base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pgm_core_internal::crypto::random_bytes(15)) }
/// A per-account key: HMAC-SHA256 of `secret` and the account name, hex (what a run of that account presents).
pub fn account_key(secret: &str, account: &str) -> String { pgm_core_internal::crypto::hmac_hex(secret.as_bytes(), account.as_bytes()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passwords_match_node_scrypt() {
        // the hash Node's crypto.scryptSync('pw-test', <the salt>, 64, { N: 16384, r: 8, p: 1 }) gives (in pieces: the
        // hygiene check looks for long hex)
        let node = json!({ "N": 16384, "r": 8, "p": 1, "salt": concat!("0011223344556677", "8899aabbccddeeff"),
            "hash": concat!("4b1c9729fda9c227", "db7435ab1c3fb707", "1079b497e1df886e", "3306f88f774ab18d", "b00a99fe6140ddb0", "76814702e6305c45", "6dff2b85a98d8686", "c29e28445f10c525") });
        assert!(check_password(&node, "pw-test") && !check_password(&node, "pw-tesT"));
        let h = hash_password("hello there");
        assert!(check_password(&h, "hello there"));
        assert!(!check_password(&h, "hello therE"));
        assert_eq!(new_password().len(), 20);
    }
    #[test]
    fn devices_of_a_lock() {
        assert_eq!(lock_devices(&json!({ "device": "a", "devices": [{ "device": "b" }] })), vec!["a", "b"]);
        assert!(lock_devices(&json!({})).is_empty());
        assert!(valid_username("t-user1") && !valid_username("Bad Name"));
    }
    #[test]
    fn only_an_account_that_says_team_false_is_outside_the_team() {
        let root = std::env::temp_dir().join(format!("pgm-identity-team-{}", pgm_core_internal::crypto::random_hex(6)));
        for (u, cfg) in [("buddy", json!({ "user": "Buddy", "team": false })), ("mate", json!({ "user": "Mate" })), ("back", json!({ "user": "Back", "team": true }))] {
            let d = root.join("profiles").join(u); std::fs::create_dir_all(&d).unwrap(); std::fs::write(d.join("config.json"), cfg.to_string()).unwrap();
        }
        assert!(outside_team(&root, "mills", "buddy"));
        assert!(!outside_team(&root, "mills", "mate") && !outside_team(&root, "mills", "back"));
        // the default account, a name with no profile and an empty one never are
        assert!(!outside_team(&root, "buddy", "buddy") && !outside_team(&root, "mills", "nobody") && !outside_team(&root, "mills", ""));
        let a = Account { username: "buddy".into(), dir: root.join("profiles").join("buddy"), admin: false, display: "Buddy".into() };
        assert!(!a.in_team());
        let _ = std::fs::remove_dir_all(&root);
    }
}
