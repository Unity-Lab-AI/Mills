//! ai-node.json: the AI host's settings, the same file the JavaScript host (bridge/ai-node.js) and its control app
//! (bridge/vr-host.js) use. Kept as the JSON object it is, so keys this version does not know (and their order) survive
//! every save; typed getters give each setting with the same default and range the JavaScript side applies.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

use pgm_core_internal::{Error, Result};

#[derive(Clone, Debug)]
pub struct HostSettings { pub path: PathBuf, pub raw: Map<String, Value> }

/// One provider this host may lend (an entry of "providers").
#[derive(Clone, Debug, Default)]
pub struct Provider {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub models: Vec<String>,
    pub enabled: bool,
    pub share_with_group: bool,
    pub allowed_users: Vec<String>,
    pub max5h: Option<f64>,
    pub max7d: Option<f64>,
    /// Work sessions working at once per person through this provider (None = the host's per-provider limit; T-286).
    pub max_sessions: Option<u64>,
    pub base_url: String,
    pub api_key: String,
    pub config_dir: String,
    pub codex_home: String,
    pub command: String,
    /// Work through Jcode PGM (WORKPLAN 9c, opt-in): the `jcodepgm` binary on this machine ("" = `jcodepgm` on the PATH),
    /// its provider profile (`-p`), and arguments before `run`. Only a provider of kind "jcode" uses them.
    pub jcode_command: String,
    pub jcode_provider: String,
    pub jcode_args: Vec<String>,
}
impl Provider {
    fn from(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = s("id"); if id.is_empty() { return None; }
        let list = |k: &str| v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        // `"harness": "jcode"` is the flag form of `"kind": "jcode"`
        let kind = if s("harness") == "jcode" { "jcode".to_string() } else { s("kind") };
        Some(Provider { id, kind, label: s("label"), models: list("models"), enabled: v.get("enabled").and_then(Value::as_bool) != Some(false),
            share_with_group: v.get("shareWithGroup").and_then(Value::as_bool) == Some(true), allowed_users: list("allowedUsers"),
            max5h: v.get("max5h").and_then(Value::as_f64), max7d: v.get("max7d").and_then(Value::as_f64), max_sessions: v.get("maxSessions").and_then(Value::as_u64).filter(|n| *n >= 1),
            base_url: s("baseUrl"), api_key: s("apiKey"), config_dir: s("configDir"), codex_home: s("codexHome"), command: s("command"),
            jcode_command: s("jcodeCommand"), jcode_provider: s("jcodeProvider"), jcode_args: list("jcodeArgs") })
    }
    /// The kind told to the hub: a Claude Code login is lent as a relay, never as a computer (host-relay.js relayKind).
    pub fn relay_kind(&self) -> &str { if self.kind == "claude-cli" { "claude-relay" } else { &self.kind } }
    pub fn is_relay(&self) -> bool { matches!(self.relay_kind(), "claude-relay" | "codex-relay") }
    /// Does this provider run Work through Jcode PGM?
    pub fn is_jcode(&self) -> bool { self.kind == "jcode" }
}

fn clamp(v: Option<&Value>, lo: f64, hi: f64, d: f64) -> f64 { v.and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).filter(|n| n.is_finite() && *n >= lo && *n <= hi).unwrap_or(d) }
pub fn yes(v: &str) -> bool { matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "y" | "yes" | "on" | "true") }
fn user_list(v: &str) -> Vec<Value> {
    v.split(|c: char| c == ',' || c.is_whitespace()).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')).map(Value::String).collect()
}
fn csv(v: &str) -> Vec<String> { v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() }
fn is_local_http(hub: &str) -> bool {
    let rest = match hub.strip_prefix("http://") { Some(r) => r, None => return false };
    let host = rest.split(':').next().unwrap_or("");
    let port_ok = rest.split_once(':').map(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).unwrap_or(true);
    (host == "127.0.0.1" || host == "localhost" || rest.starts_with("[::1]")) && port_ok && !rest.contains('/')
}

impl HostSettings {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let text = std::fs::read_to_string(&path).map_err(|e| Error::msg(format!("Cannot read {}: {e}", path.display())))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| Error::msg(format!("{} is not valid JSON: {e}", path.display())))?;
        match v { Value::Object(raw) => Ok(HostSettings { path, raw }), _ => Err(Error::msg(format!("{} must hold a JSON object", path.display()))) }
    }
    pub fn new(path: impl AsRef<Path>) -> Self { HostSettings { path: path.as_ref().to_path_buf(), raw: Map::new() } }
    /// Written atomically (a temporary file renamed over it) and readable by its owner only: it holds the token.
    pub fn save(&self) -> Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&Value::Object(self.raw.clone()))? + "\n")?;
        private(&tmp);
        std::fs::rename(&tmp, &self.path)?;
        private(&self.path);
        Ok(())
    }
    fn s(&self, k: &str) -> String { self.raw.get(k).and_then(Value::as_str).unwrap_or("").to_string() }
    fn obj(&self, k: &str) -> Option<&Map<String, Value>> { self.raw.get(k).and_then(Value::as_object) }
    pub fn hub(&self) -> String { self.s("hub").trim_end_matches('/').to_string() }
    pub fn id(&self) -> String { let id = self.s("id"); if id.is_empty() { self.s("name") } else { id } }
    pub fn token(&self) -> String { self.s("token") }
    pub fn user(&self) -> String { self.s("user") }
    pub fn nickname(&self) -> String { let n = self.s("nickname"); if n.is_empty() { self.id() } else { n } }
    pub fn auto_update(&self) -> bool { self.raw.get("autoUpdate").and_then(Value::as_bool) != Some(false) }
    /// The start at boot its owner chose (`bootMode`: "task", "service", "sign-in", "user" or "off"), set by `vr-host boot`,
    /// the control app and doctor; None = never chosen (the host repairs a missing or broken entry by itself, and never
    /// touches an explicit "off").
    pub fn boot_mode(&self) -> Option<String> { self.raw.get("bootMode").and_then(Value::as_str).filter(|m| !m.is_empty()).map(String::from) }
    pub fn set_boot_mode(&mut self, mode: &str) { self.raw.insert("bootMode".into(), json!(mode)); }
    pub fn allow_work(&self) -> bool { self.raw.get("allowWork").and_then(Value::as_bool) == Some(true) }
    pub fn reconnect_max_ms(&self) -> u64 { (clamp(self.obj("reconnect").and_then(|o| o.get("maxDelaySeconds")), 1.0, 60.0, 5.0) * 1000.0) as u64 }
    pub fn update_quiet_ms(&self) -> u64 { (clamp(self.obj("update").and_then(|o| o.get("quietMinutes")), 1.0, 60.0, 3.0) * 60000.0) as u64 }
    pub fn update_check_ms(&self) -> u64 { (clamp(self.obj("update").and_then(|o| o.get("checkMinutes")), 1.0, 60.0, 5.0) * 60000.0) as u64 }
    pub fn allow_insecure_hub(&self) -> bool { self.obj("security").and_then(|o| o.get("allowInsecureHub")).and_then(Value::as_bool) == Some(true) }
    pub fn engine_guard(&self) -> bool { self.obj("security").and_then(|o| o.get("engineGuard")).and_then(Value::as_bool) != Some(false) }
    /// The session limits this host sets (T-286; plans/multi-session.md § 6): Work sessions working at once per person,
    /// per provider (and per provider id), per-person exceptions, and whether its owner may exceed them on it. Sent to
    /// the hub in hello as `sessionLimits` (an older hub ignores it; a host without it gets the hub's defaults).
    pub fn session_limits(&self) -> Value {
        let o = self.obj("sessions");
        let per_user = clamp(o.and_then(|o| o.get("perUser")), 1.0, 100.0, 5.0) as u64;
        let per_provider = clamp(o.and_then(|o| o.get("perProvider")), 1.0, 100.0, 3.0) as u64;
        let mut provs = Map::new(); for p in self.all_providers() { if let Some(n) = p.max_sessions { provs.insert(p.id, json!(n)); } }
        let exceptions: Map<String, Value> = o.and_then(|o| o.get("exceptions")).and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, v)| v.as_u64().filter(|n| (1..=100).contains(n)).map(|n| (k.clone(), json!(n)))).collect()).unwrap_or_default();
        let bypass = o.and_then(|o| o.get("ownerBypass")).and_then(Value::as_bool) != Some(false);
        json!({ "perUser": per_user, "perProvider": per_provider, "providers": provs, "exceptions": exceptions, "ownerBypass": bypass })
    }
    /// Sets the session limits from what the hub's page sent (the `limits` control): each given field through `set`.
    pub fn set_session_limits(&mut self, l: &Value) -> Result<()> {
        let num = |v: &Value| v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().map(String::from)).unwrap_or_default();
        if let Some(v) = l.get("perUser") { self.set("sessions.perUser", &num(v))?; }
        if let Some(v) = l.get("perProvider") { self.set("sessions.perProvider", &num(v))?; }
        if let Some(v) = l.get("ownerBypass") { self.set("sessions.ownerBypass", if v.as_bool() == Some(true) { "on" } else { "off" })?; }
        if let Some(m) = l.get("exceptions").and_then(Value::as_object) { let t: Vec<String> = m.iter().map(|(k, v)| format!("{k}={}", num(v))).collect(); self.set("sessions.exceptions", &t.join(", "))?; }
        if let Some(m) = l.get("providers").and_then(Value::as_object) { for (id, v) in m { self.set(&format!("provider.{id}.maxSessions"), &if v.is_null() { String::new() } else { num(v) })?; } }
        Ok(())
    }
    /// Unity's local brain on this machine (T-293), all optional under "unity": the model she runs on (default
    /// "unity-brain"), the Modelfile it is loaded from when Ollama here does not have it (default: looked for next to the
    /// hub checkout and the host folder, `brain_modelfile_candidates`), the `ollama` program ("ollama" on the PATH), and
    /// whether the host starts an installed Ollama that is not running (`autoDetect.startOllama`, default on).
    pub fn unity_model(&self) -> String { self.obj("unity").and_then(|o| o.get("model")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("unity-brain").to_string() }
    pub fn unity_modelfile(&self) -> Option<PathBuf> { self.obj("unity").and_then(|o| o.get("modelfile")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(|s| std::path::absolute(s).unwrap_or_else(|_| PathBuf::from(s))) }
    pub fn ollama_command(&self) -> String { self.obj("unity").and_then(|o| o.get("ollamaCommand")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("ollama").to_string() }
    pub fn start_ollama(&self) -> bool { self.obj("autoDetect").and_then(|o| o.get("startOllama")).and_then(Value::as_bool) != Some(false) }
    /// The hub checkout this host works from ("work.hubRepo"), when set.
    pub fn hub_repo(&self) -> Option<PathBuf> { self.obj("work").and_then(|o| o.get("hubRepo")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(|s| std::path::absolute(s).unwrap_or_else(|_| PathBuf::from(s))) }
    pub fn pc_folder(&self) -> Option<PathBuf> { self.obj("pc").and_then(|o| o.get("folder")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| std::path::absolute(s).unwrap_or_else(|_| PathBuf::from(s))) }
    pub fn work(&self) -> Map<String, Value> { self.obj("work").cloned().unwrap_or_default() }
    /// The engines lent to the hub by name → their local address (the ones switched off live under "enginesOff").
    pub fn engines(&self) -> Vec<(String, String)> { self.obj("engines").map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|u| (k.clone(), u.to_string()))).collect()).unwrap_or_default() }
    /// Every provider, the switched-off ones too.
    pub fn all_providers(&self) -> Vec<Provider> { self.raw.get("providers").and_then(Value::as_array).map(|a| a.iter().filter_map(Provider::from).collect()).unwrap_or_default() }
    /// The providers offered to the hub ("enabled": false ones are not offered at all).
    pub fn providers(&self) -> Vec<Provider> { self.all_providers().into_iter().filter(|p| p.enabled).collect() }

    /// What the host refuses to start with: no hub / id / token, or a plain-http hub on another machine.
    pub fn check(&self) -> Result<()> {
        let hub = self.hub();
        if !(hub.starts_with("https://") || hub.starts_with("http://")) || self.id().is_empty() || self.token().is_empty() { return Err(Error::msg("ai-node.json needs hub, id (or name) and token.")); }
        if !hub.starts_with("https://") && !is_local_http(&hub) && !self.allow_insecure_hub() {
            return Err(Error::msg(format!("{hub} is not https: the token would cross the network in the clear. Use the hub's https address (or set security.allowInsecureHub in the control app, on a network you trust).")));
        }
        Ok(())
    }

    /// Every setting the control app shows and changes: (key, label, value as shown). Mirrors vr-host.js settingsList.
    pub fn list(&self) -> Vec<(String, String, String)> {
        let mut out = vec![];
        let on = |b: bool| if b { "on".to_string() } else { "off".to_string() };
        out.push(("hub".into(), "Hub address".into(), self.hub()));
        out.push(("token".into(), "Token (secret; never shown)".into(), if self.token().is_empty() { "(not set)".into() } else { "•••••••• (set)".into() }));
        out.push(("autoUpdate".into(), "Automatic updates from the hub".into(), on(self.auto_update())));
        out.push(("update.quietMinutes".into(), "Update / restart only after this many quiet minutes".into(), (self.update_quiet_ms() / 60000).to_string()));
        out.push(("update.checkMinutes".into(), "Look for updates every N minutes".into(), (self.update_check_ms() / 60000).to_string()));
        out.push(("reconnect.maxDelaySeconds".into(), "Reconnect: longest wait between tries (seconds)".into(), (self.reconnect_max_ms() / 1000).to_string()));
        let sl = self.session_limits();
        out.push(("sessions.perUser".into(), "Work sessions: working at once per person on this host".into(), sl["perUser"].to_string()));
        out.push(("sessions.perProvider".into(), "Work sessions: working at once per person per provider".into(), sl["perProvider"].to_string()));
        out.push(("sessions.exceptions".into(), "Work sessions: per-person limits (name=n, …)".into(), { let e: Vec<String> = sl["exceptions"].as_object().map(|m| m.iter().map(|(k, v)| format!("{k}={v}")).collect()).unwrap_or_default(); if e.is_empty() { "(none)".into() } else { e.join(", ") } }));
        out.push(("sessions.ownerBypass".into(), "Work sessions: I may exceed them on my own host".into(), on(sl["ownerBypass"] == json!(true))));
        for p in self.all_providers() {
            let name = if p.label.is_empty() { p.id.clone() } else { p.label.clone() };
            out.push((format!("provider.{}.enabled", p.id), format!("{name} ({}): offered", p.kind), on(p.enabled)));
            out.push((format!("provider.{}.shareWithGroup", p.id), format!("{name}: shared with the hub's team group"), if p.share_with_group { "yes".into() } else { "no".into() }));
            out.push((format!("provider.{}.allowedUsers", p.id), format!("{name}: shared with these users (comma list)"), if p.allowed_users.is_empty() { "(none)".into() } else { p.allowed_users.join(", ") }));
            out.push((format!("provider.{}.max5h", p.id), format!("{name}: 5-hour usage cap (%)"), p.max5h.unwrap_or(90.0).to_string()));
            out.push((format!("provider.{}.max7d", p.id), format!("{name}: 7-day usage cap (%)"), p.max7d.unwrap_or(90.0).to_string()));
            out.push((format!("provider.{}.maxSessions", p.id), format!("{name}: Work sessions working at once per person"), p.max_sessions.map(|n| n.to_string()).unwrap_or_else(|| "(host default)".into())));
            if p.is_jcode() {
                out.push((format!("provider.{}.jcodeCommand", p.id), format!("{name}: the jcodepgm program that runs Work (empty = jcodepgm on the PATH)"), if p.jcode_command.is_empty() { "(jcodepgm)".into() } else { p.jcode_command.clone() }));
                out.push((format!("provider.{}.jcodeProvider", p.id), format!("{name}: jcode provider profile (-p; empty = jcode's own)"), if p.jcode_provider.is_empty() { "(none)".into() } else { p.jcode_provider.clone() }));
            }
        }
        let off: Vec<String> = self.obj("enginesOff").map(|o| o.keys().cloned().collect()).unwrap_or_default();
        for (name, _) in self.engines() { out.push((format!("engine.{name}.enabled"), format!("Engine {name} (Unity)"), "on".into())); }
        for name in off { out.push((format!("engine.{name}.enabled"), format!("Engine {name} (Unity)"), "off".into())); }
        out.push(("allowWork".into(), "SECURITY · let Work runs execute ON this machine (off = share AI only)".into(), if self.allow_work() { "ON".into() } else { "off".into() }));
        out.push(("pc.folder".into(), "SECURITY · direct file access for your own Work runs (a folder; empty = off)".into(), self.pc_folder().map(|p| p.display().to_string()).unwrap_or_else(|| "off".into())));
        out.push(("security.allowInsecureHub".into(), "SECURITY · allow a plain-http hub on another machine".into(), if self.allow_insecure_hub() { "ON".into() } else { "off".into() }));
        out.push(("security.engineGuard".into(), "SECURITY · engine guard (the hub may use the engines, never manage them)".into(), on(self.engine_guard())));
        out
    }

    /// A settings object from its JSON text (a pasted ai-node.json), to be saved at `path`. Not checked: call check().
    pub fn from_text(path: impl AsRef<Path>, text: &str) -> Result<Self> {
        let v: Value = serde_json::from_str(text.trim()).map_err(|e| Error::msg(format!("that is not valid JSON: {e}")))?;
        match v { Value::Object(raw) => Ok(HostSettings { path: path.as_ref().to_path_buf(), raw }), _ => Err(Error::msg("that must be a JSON object ({ \"hub\": …, \"id\": …, \"token\": … })")) }
    }
    /// A fresh settings object from the three values every host needs (each checked like `set` checks it).
    pub fn from_parts(path: impl AsRef<Path>, hub: &str, id: &str, token: &str) -> Result<Self> {
        let mut s = HostSettings::new(path);
        s.set("hub", hub)?; s.set("id", id)?; s.set("token", token)?;
        Ok(s)
    }
    /// Is this setting a switch (on / off, yes / no) the control app flips instead of asking for text?
    pub fn is_switch(key: &str) -> bool {
        matches!(key, "autoUpdate" | "allowWork" | "security.allowInsecureHub" | "security.engineGuard" | "sessions.ownerBypass")
            || (key.starts_with("provider.") && (key.ends_with(".enabled") || key.ends_with(".shareWithGroup"))) || (key.starts_with("engine.") && key.ends_with(".enabled"))
    }
    /// One line saying what a setting does (shown under the list in the control app).
    pub fn explain(key: &str) -> &'static str {
        match key {
            "hub" => "The VibeRoller address this host connects out to. Must be https:// (or this machine).",
            "token" => "The host's secret key to the hub. Never shown; type a new one (24+ characters) to replace it.",
            "autoUpdate" => "The host fetches new versions of itself from the hub (signed, tried first, put back if they fail) between answers.",
            "update.quietMinutes" => "An update or restart waits for this many minutes with nothing in flight (after 30 minutes of waiting it takes any gap).",
            "update.checkMinutes" => "How often the host asks the hub whether there is a newer version.",
            "reconnect.maxDelaySeconds" => "When the hub cannot be reached the host retries with growing waits, at most this long.",
            "sessions.perUser" => "How many Work sessions one person may have working at once through this host (an idle session counts for nothing).",
            "sessions.perProvider" => "How many of one person's working sessions may use the same provider of this host at once (a provider can set its own).",
            "sessions.exceptions" => "Per-person limits instead of the one above: name=n, comma separated (e.g. mills=8, guest=1). Empty = none.",
            "sessions.ownerBypass" => "On: you (this host's owner) are not limited on your own host. Off: the limits apply to you too.",
            "allowWork" => "SECURITY: lets Work runs from VibeRoller execute their tools on THIS machine. Off = only AI answers are shared.",
            "pc.folder" => "SECURITY: one folder your own Work runs may read and write directly. Empty = off.",
            "security.allowInsecureHub" => "SECURITY: lets the host use a plain-http hub on another machine (the token would travel unencrypted). Keep off.",
            "security.engineGuard" => "SECURITY: the hub may use your engines (e.g. Ollama) but never manage them (pull / delete models). Keep on.",
            k if k.starts_with("provider.") && k.ends_with(".enabled") => "Whether this provider is offered to the hub at all.",
            k if k.starts_with("provider.") && k.ends_with(".shareWithGroup") => "Lets everyone in your VibeRoller team group use this provider through your host.",
            k if k.starts_with("provider.") && k.ends_with(".allowedUsers") => "VibeRoller user names (comma list) who may use this provider besides you.",
            k if k.starts_with("provider.") && k.ends_with(".jcodeCommand") => "Work through Jcode PGM (needs allowWork): the jcodepgm program this host runs for each Work turn, in the person's own jcode home on this machine.",
            k if k.starts_with("provider.") && k.ends_with(".jcodeProvider") => "The jcode provider profile (jcodepgm -p) its Work turns use. Empty = jcode's own default.",
            k if k.starts_with("provider.") && k.ends_with(".max5h") => "This host stops lending the login once its 5-hour usage reaches this percent.",
            k if k.starts_with("provider.") && k.ends_with(".max7d") => "This host stops lending the login once its 7-day usage reaches this percent.",
            k if k.starts_with("provider.") && k.ends_with(".maxSessions") => "Work sessions one person may have working at once through this provider. Empty = the host's per-provider limit.",
            k if k.starts_with("engine.") => "An engine (a local AI server such as Ollama) lent to Unity; off keeps the address but stops lending it.",
            _ => "",
        }
    }
    /// Adds an OpenAI-compatible endpoint as a provider (kept at the end; every other key stays). Not saved.
    pub fn add_endpoint(&mut self, id: &str, label: &str, base_url: &str, api_key: &str, models: &str) -> Result<()> {
        let id = id.trim().to_ascii_lowercase();
        if id.is_empty() || id.len() > 32 || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { return Err(Error::msg("The id is letters, digits and dashes (up to 32), e.g. lmstudio.")); }
        if self.all_providers().iter().any(|p| p.id == id) { return Err(Error::msg(format!("There is a provider \"{id}\" already."))); }
        let base = base_url.trim().trim_end_matches('/');
        if !(base.starts_with("http://") || base.starts_with("https://")) || base.len() < 9 || base.contains(char::is_whitespace) { return Err(Error::msg("The base URL starts with http:// or https:// (e.g. http://127.0.0.1:1234/v1).")); }
        let models: Vec<Value> = csv(models).into_iter().map(Value::String).collect();
        let mut o = Map::new();
        o.insert("id".into(), json!(id)); o.insert("kind".into(), json!("openai")); o.insert("label".into(), json!(if label.trim().is_empty() { id.clone() } else { label.trim().to_string() }));
        o.insert("baseUrl".into(), json!(base)); if !api_key.trim().is_empty() { o.insert("apiKey".into(), json!(api_key.trim())); }
        o.insert("models".into(), Value::Array(models)); o.insert("enabled".into(), json!(true)); o.insert("shareWithGroup".into(), json!(false));
        let e = self.raw.entry("providers").or_insert_with(|| json!([]));
        if !e.is_array() { *e = json!([]); }
        e.as_array_mut().expect("array").push(Value::Object(o));
        Ok(())
    }
    /// Takes a local Ollama into the settings as a provider "ollama" (an OpenAI-compatible endpoint at `<url>/v1`), so it can
    /// be shared like any other. Not saved.
    pub fn adopt_ollama(&mut self, url: &str, models: &[String]) -> Result<()> {
        let label = if self.user().is_empty() { "Ollama (this machine)".to_string() } else { format!("{}'s Ollama (this machine)", self.user()) };
        self.add_endpoint("ollama", &label, &format!("{}/v1", url.trim_end_matches('/')), "", &models.join(","))
    }
    /// Removes a provider by id; false when there is none. Not saved.
    pub fn remove_provider(&mut self, id: &str) -> bool {
        let Some(a) = self.raw.get_mut("providers").and_then(Value::as_array_mut) else { return false };
        let n = a.len();
        a.retain(|p| p.get("id").and_then(Value::as_str) != Some(id));
        a.len() != n
    }

    /// Changes one setting by its key (as listed), checked like the control app checks it. Not saved: call save().
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        let v = value.trim();
        let range = |lo: f64, hi: f64| -> Result<f64> { v.parse::<f64>().ok().filter(|n| *n >= lo && *n <= hi).ok_or_else(|| Error::msg(format!("{lo} to {hi}."))) };
        let sub = |s: &mut Self, o: &str, k: &str, val: Value| { let e = s.raw.entry(o.to_string()).or_insert_with(|| json!({})); if !e.is_object() { *e = json!({}); } e.as_object_mut().expect("object").insert(k.to_string(), val); };
        match key {
            "hub" => {
                let h = v.trim_end_matches('/');
                let https_ok = h.strip_prefix("https://").map(|r| !r.is_empty() && !r.contains('/') && !r.contains(char::is_whitespace)).unwrap_or(false);
                if !https_ok && !is_local_http(h) { return Err(Error::msg("Give the hub's https:// address (e.g. https://portal.unityailab.com).")); }
                self.raw.insert("hub".into(), json!(h));
            }
            "id" => {
                if v.is_empty() || v.len() > 64 || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') { return Err(Error::msg("The host id is letters, digits, - _ . (the one VibeRoller → AI Admin → My AI hosts shows).")); }
                self.raw.insert("id".into(), json!(v));
            }
            "token" => { if v.len() < 24 { return Err(Error::msg("A token is at least 24 characters (VibeRoller → AI Admin → My AI hosts).")); } self.raw.insert("token".into(), json!(v)); }
            "autoUpdate" => { self.raw.insert("autoUpdate".into(), json!(yes(v))); }
            "update.quietMinutes" => { let n = range(1.0, 60.0)?; sub(self, "update", "quietMinutes", json!(n)); }
            "update.checkMinutes" => { let n = range(1.0, 60.0)?; sub(self, "update", "checkMinutes", json!(n)); }
            "reconnect.maxDelaySeconds" => { let n = range(1.0, 60.0)?; sub(self, "reconnect", "maxDelaySeconds", json!(n)); }
            "allowWork" => { self.raw.insert("allowWork".into(), json!(yes(v))); }
            "pc.folder" => {
                if v.is_empty() || v.eq_ignore_ascii_case("off") { self.raw.remove("pc"); }
                else { let p = Path::new(v); if !p.is_dir() { return Err(Error::msg("That folder does not exist.")); } sub(self, "pc", "folder", json!(std::path::absolute(p)?.display().to_string())); }
            }
            "security.allowInsecureHub" => sub(self, "security", "allowInsecureHub", json!(yes(v))),
            "security.engineGuard" => sub(self, "security", "engineGuard", json!(yes(v))),
            "sessions.perUser" => { let n = range(1.0, 100.0)?; sub(self, "sessions", "perUser", json!(n as u64)); }
            "sessions.perProvider" => { let n = range(1.0, 100.0)?; sub(self, "sessions", "perProvider", json!(n as u64)); }
            "sessions.ownerBypass" => sub(self, "sessions", "ownerBypass", json!(yes(v))),
            "sessions.exceptions" => {
                let mut m = Map::new();
                if !(v.is_empty() || v == "(none)") {
                    for part in v.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                        let (name, n) = part.split_once('=').ok_or_else(|| Error::msg("Write name=n, comma separated (e.g. mills=8, guest=1)."))?;
                        let name = name.trim().to_ascii_lowercase(); let n: u64 = n.trim().parse().ok().filter(|n| (1..=100).contains(n)).ok_or_else(|| Error::msg("Each limit is 1 to 100."))?;
                        if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { return Err(Error::msg(format!("\"{name}\" is not a user name."))); }
                        m.insert(name, json!(n));
                    }
                }
                sub(self, "sessions", "exceptions", Value::Object(m));
            }
            k if k.starts_with("provider.") => {
                let rest = &k["provider.".len()..];
                let (id, field) = rest.rsplit_once('.').ok_or_else(|| Error::msg(format!("No setting \"{k}\".")))?;
                let val = match field {
                    "enabled" | "shareWithGroup" => json!(yes(v)),
                    "allowedUsers" => Value::Array(user_list(v)),
                    "label" => json!(v),
                    "jcodeCommand" | "jcodeProvider" => json!(if v == "(jcodepgm)" || v == "(none)" { "" } else { v }),
                    "models" => Value::Array(csv(v).into_iter().map(Value::String).collect()),
                    "max5h" | "max7d" => json!(range(1.0, 100.0)?),
                    "maxSessions" => if v.is_empty() || v == "(host default)" { Value::Null } else { json!(range(1.0, 100.0)? as u64) },
                    _ => return Err(Error::msg(format!("No setting \"{k}\"."))),
                };
                let p = self.raw.get_mut("providers").and_then(Value::as_array_mut).and_then(|a| a.iter_mut().find(|p| p.get("id").and_then(Value::as_str) == Some(id)))
                    .ok_or_else(|| Error::msg(format!("No setting \"{k}\".")))?;
                p.as_object_mut().ok_or_else(|| Error::msg("bad provider"))?.insert(field.to_string(), val);
            }
            k if k.starts_with("engine.") && k.ends_with(".enabled") => {
                let name = &k["engine.".len()..k.len() - ".enabled".len()];
                let url = self.obj("engines").and_then(|o| o.get(name)).or_else(|| self.obj("enginesOff").and_then(|o| o.get(name))).cloned().ok_or_else(|| Error::msg(format!("No setting \"{k}\".")))?;
                for o in ["engines", "enginesOff"] { if let Some(m) = self.raw.get_mut(o).and_then(Value::as_object_mut) { m.remove(name); } }
                sub(self, if yes(v) { "engines" } else { "enginesOff" }, name, url);
                if self.obj("enginesOff").map(|o| o.is_empty()).unwrap_or(false) { self.raw.remove("enginesOff"); }
            }
            _ => return Err(Error::msg(format!("No setting \"{key}\". \"vr-host settings\" lists them."))),
        }
        Ok(())
    }
}

// File protection lives in pgm-core-internal (PGM_Core_Internal) since 4.2.0: only the owner may read a file (Linux mode
// 600; Windows its own ACL: the person, SYSTEM, Administrators).
#[cfg(windows)]
pub use pgm_core_internal::fs::win_lock;
pub use pgm_core_internal::fs::{private, readable_by_others};

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> HostSettings {
        let mut s = HostSettings::new(std::env::temp_dir().join(format!("vr-core-test-{}.json", pgm_core_internal::crypto::random_hex(4))));
        s.raw = serde_json::from_value(json!({ "hub": "https://portal.example.org", "id": "abc", "token": "t".repeat(30), "custom": { "kept": true },
            "providers": [{ "id": "claude", "kind": "claude-cli", "label": "My Claude", "models": ["m1"] }, { "id": "off", "kind": "openai", "enabled": false }],
            "engines": { "ollama": "http://127.0.0.1:11434" } })).unwrap();
        s
    }
    #[test]
    fn session_limits_have_defaults_and_take_settings() {
        let mut s = sample();
        let l = s.session_limits();
        assert_eq!((l["perUser"].clone(), l["perProvider"].clone(), l["ownerBypass"].clone()), (json!(5), json!(3), json!(true)));
        s.set("sessions.perUser", "2").unwrap(); s.set("sessions.exceptions", "mills=8, guest=1").unwrap();
        s.set("provider.claude.maxSessions", "1").unwrap(); s.set("sessions.ownerBypass", "off").unwrap();
        let l = s.session_limits();
        assert_eq!(l["perUser"], json!(2)); assert_eq!(l["exceptions"]["mills"], json!(8)); assert_eq!(l["providers"]["claude"], json!(1)); assert_eq!(l["ownerBypass"], json!(false));
        assert!(s.set("sessions.exceptions", "mills=0").is_err() && s.set("sessions.exceptions", "Bad Name=2").is_err() && s.set("sessions.perUser", "0").is_err());
        s.set("provider.claude.maxSessions", "").unwrap(); assert!(s.session_limits()["providers"].get("claude").is_none());
        s.set_session_limits(&json!({ "perProvider": 4, "providers": { "claude": 2 }, "ownerBypass": true })).unwrap();
        let l = s.session_limits(); assert_eq!((l["perProvider"].clone(), l["providers"]["claude"].clone(), l["ownerBypass"].clone()), (json!(4), json!(2), json!(true)));
        assert!(s.list().iter().any(|(k, _, v)| k == "sessions.perUser" && v == "2") && HostSettings::is_switch("sessions.ownerBypass") && !HostSettings::explain("sessions.exceptions").is_empty());
    }
    #[test]
    fn defaults_and_checks() {
        let s = sample();
        assert_eq!(s.reconnect_max_ms(), 5000);
        assert_eq!(s.update_quiet_ms(), 180000);
        assert!(s.auto_update() && s.engine_guard() && !s.allow_work());
        assert_eq!(s.providers().len(), 1);
        assert_eq!(s.providers()[0].relay_kind(), "claude-relay");
        assert!(s.check().is_ok());
        let mut t = s.clone(); t.raw.insert("hub".into(), json!("http://10.0.0.5:7777"));
        assert!(t.check().is_err());
        t.raw.insert("hub".into(), json!("http://127.0.0.1:7777"));
        assert!(t.check().is_ok());
    }
    #[test]
    fn providers_added_adopted_removed_and_edited_keep_the_rest() {
        let mut s = sample();
        s.raw.insert("zzz".into(), json!(1));
        assert!(s.add_endpoint("Bad Id", "", "http://127.0.0.1:1/v1", "", "").is_err());
        assert!(s.add_endpoint("claude", "", "http://127.0.0.1:1/v1", "", "").is_err());
        assert!(s.add_endpoint("lm", "", "ftp://x", "", "").is_err());
        s.add_endpoint("LM", "LM Studio", "http://127.0.0.1:1234/v1/", "sk-x", "a, b,,c").unwrap();
        let lm = s.all_providers().into_iter().find(|p| p.id == "lm").unwrap();
        assert_eq!((lm.kind.as_str(), lm.base_url.as_str(), lm.api_key.as_str(), lm.models.len(), lm.enabled), ("openai", "http://127.0.0.1:1234/v1", "sk-x", 3, true));
        s.adopt_ollama("http://127.0.0.1:11434", &["llama3".to_string()]).unwrap();
        assert!(s.adopt_ollama("http://127.0.0.1:11434", &[]).is_err());
        let o = s.all_providers().into_iter().find(|p| p.id == "ollama").unwrap();
        assert_eq!((o.base_url.as_str(), o.models.clone()), ("http://127.0.0.1:11434/v1", vec!["llama3".to_string()]));
        s.set("provider.lm.label", "Mine").unwrap(); s.set("provider.lm.models", "x,y").unwrap();
        let lm = s.all_providers().into_iter().find(|p| p.id == "lm").unwrap();
        assert_eq!((lm.label.as_str(), lm.models.clone()), ("Mine", vec!["x".to_string(), "y".to_string()]));
        assert!(s.remove_provider("lm") && !s.remove_provider("lm"));
        assert_eq!(s.raw["custom"], json!({ "kept": true })); assert_eq!(s.raw["zzz"], json!(1));
        assert_eq!(s.raw.keys().map(String::as_str).collect::<Vec<_>>(), vec!["hub", "id", "token", "custom", "providers", "engines", "zzz"]);
        assert!(HostSettings::is_switch("autoUpdate") && HostSettings::is_switch("provider.x.enabled") && !HostSettings::is_switch("hub") && !HostSettings::is_switch("provider.x.allowedUsers"));
        assert!(!HostSettings::explain("provider.x.max5h").is_empty() && HostSettings::explain("nope").is_empty());
    }
    #[test]
    fn a_jcode_provider_is_set_and_listed_with_its_program_and_profile() {
        let mut s = sample();
        s.raw.insert("providers".into(), json!([{ "id": "jc", "harness": "jcode", "label": "J" }]));
        assert!(s.all_providers()[0].is_jcode() && s.all_providers()[0].jcode_command.is_empty());
        s.set("provider.jc.jcodeCommand", "/opt/jcodepgm").unwrap(); s.set("provider.jc.jcodeProvider", "viberoller").unwrap();
        let p = &s.all_providers()[0];
        assert_eq!((p.jcode_command.as_str(), p.jcode_provider.as_str()), ("/opt/jcodepgm", "viberoller"));
        let keys: Vec<String> = s.list().into_iter().map(|x| x.0).collect();
        assert!(keys.contains(&"provider.jc.jcodeCommand".to_string()) && keys.contains(&"provider.jc.jcodeProvider".to_string()));
        assert!(!HostSettings::explain("provider.jc.jcodeCommand").is_empty());
        s.set("provider.jc.jcodeCommand", "(jcodepgm)").unwrap();
        assert!(s.all_providers()[0].jcode_command.is_empty());
    }

    #[test]
    fn a_new_host_from_three_values_or_pasted_text() {
        let p = std::env::temp_dir().join("vr-core-never-written.json");
        assert!(HostSettings::from_parts(&p, "https://portal.example.org/", "my-host", "short").is_err());
        assert!(HostSettings::from_parts(&p, "http://evil.example", "my-host", &"t".repeat(30)).is_err());
        let s = HostSettings::from_parts(&p, "https://portal.example.org/", "my-host", &"t".repeat(30)).unwrap();
        assert!(s.check().is_ok() && s.hub() == "https://portal.example.org" && s.id() == "my-host");
        let t = HostSettings::from_text(&p, &format!("{{ \"hub\": \"https://h.example\", \"id\": \"a\", \"token\": \"{}\", \"extra\": 2 }}", "k".repeat(30))).unwrap();
        assert!(t.check().is_ok() && t.raw.contains_key("extra"));
        assert!(HostSettings::from_text(&p, "[1]").is_err() && HostSettings::from_text(&p, "{ nope").is_err());
        assert!(HostSettings::from_text(&p, "{}").unwrap().check().is_err());
    }
    #[test]
    fn set_validates_like_the_control_app_and_keeps_unknown_keys() {
        let mut s = sample();
        assert!(s.set("hub", "http://evil.example").is_err());
        assert!(s.set("token", "short").is_err());
        assert!(s.set("update.quietMinutes", "0").is_err());
        s.set("update.quietMinutes", "7").unwrap();
        assert_eq!(s.update_quiet_ms(), 7 * 60000);
        s.set("provider.claude.allowedUsers", "Gee, mills bad!name").unwrap();
        assert_eq!(s.all_providers()[0].allowed_users, vec!["gee", "mills"]);
        s.set("engine.ollama.enabled", "off").unwrap();
        assert!(s.engines().is_empty());
        s.set("engine.ollama.enabled", "on").unwrap();
        assert_eq!(s.engines().len(), 1);
        assert!(s.raw.get("enginesOff").is_none());
        assert!(s.set("nope", "1").is_err());
        s.save().unwrap();
        let back = HostSettings::load(&s.path).unwrap();
        assert_eq!(back.raw["custom"], json!({ "kept": true }));
        assert!(!readable_by_others(&s.path));
        let _ = std::fs::remove_file(&s.path);
    }
}
