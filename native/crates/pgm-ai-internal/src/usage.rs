//! Usage (moved from bridge/usage.js): every Claude account's 5-hour / 7-day windows (this hub's own login "hub", and
//! each AI host's Claude "h:<hostId>/<provider>"), and each person's context window. Claude Code reports the limits in
//! its stream (rate-limit events); a relayed call's Anthropic headers carry the exact numbers, which win. Until one was
//! seen, the windows are estimated from when the account started being used. State: bridge/usage.json (the same file).
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

use pgm_context_internal::cachestats::{self, Row};
use pgm_context_internal::ledger::Usage as LedgerUsage;
use pgm_core_internal::now_ms;

const FIVE_H: u64 = 5 * 3600 * 1000;
const SEVEN_D: u64 = 7 * 86400 * 1000;

fn to_ms(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_f64().map(|x| if x < 1e12 { (x * 1000.0) as u64 } else { x as u64 }),
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis() as u64).or_else(|| s.parse::<f64>().ok().map(|x| if x < 1e12 { (x * 1000.0) as u64 } else { x as u64 })),
        _ => None,
    }
}
fn num(v: &Value) -> Option<f64> { match v { Value::Number(n) => n.as_f64(), Value::String(s) if !s.is_empty() => s.parse().ok(), _ => None } }

/// How long the cache ledger keeps a request (T-400: a baseline week, and a month to compare against).
const CACHE_LEDGER_DAYS: u64 = 40;

/// persist: whether this hub writes usage.json. Not while the JavaScript hub runs Work (it owns the file then, and hears
/// every host window from here); this copy then keeps what it saw in memory, on top of the file as it was at start.
/// The cache ledger (T-400, `cache-ledger.jsonl`, the Rust hub's alone) is one line per answered request with its time,
/// person, session, engine, model and usage: what the cache view over time (`/api/cache-stats`) is computed from. Since
/// 5.98.0 it records the jcode / OpenRouter engines only in the cache ledger (a Claude subscription run writes no cache
/// row; see [`claude_engine`]); the window ledger still takes every source's readings (T-448, R710).
pub struct Usage { file: PathBuf, db: Mutex<Value>, context_window: u64, persist: bool, ledger: PathBuf, last_msg: Mutex<std::collections::HashMap<String, String>>, ledger_lock: Mutex<()>, last_window: Mutex<std::collections::HashMap<String, (u64, u64)>>, client: PathBuf, shape: PathBuf, record_claude: bool }

/// Whether an engine is a Claude subscription path (Claude Code's `work-claude` / `host-claude`, Unity's `claude-cli`).
/// Since 5.98.0 (Sponge, 2026-12-13) the cache ledger records jcode / OpenRouter only: a Claude run's cache use is not
/// written, and the cache view leaves the Claude rows it already holds out unless an admin asks for them (`claude=1`).
/// Config `cache.recordClaude` (default false) turns the analysis rows back on.
pub fn claude_engine(engine: &str) -> bool { engine.to_ascii_lowercase().contains("claude") }

/// The most turns one `POST /api/cache-ledger/client` may carry (T-446).
pub const CLIENT_BATCH_MAX: usize = 500;

/// One turn as Jcode PGM saw it on the person's machine (T-446, `client-ledger.jsonl`, the Rust hub's alone): what the
/// hub cannot see from the requests it relays: the session, the sub-provider picked, and what the context optimizer
/// saved before the request left (shaped tool outputs, stashed ones). Numbers and names only, never content.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientTurn {
    pub at_ms: u64,
    pub person: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    /// Tool output tokens before and after the context optimizer shaped them this turn, and how many were stashed.
    #[serde(default)]
    pub shaped_original: u64,
    #[serde(default)]
    pub shaped_tokens: u64,
    #[serde(default)]
    pub shaped_tools: u64,
    #[serde(default)]
    pub stashed: u64,
}
impl Usage {
    pub fn new(root: &std::path::Path, cfg: &pgm_core_internal::config::Config, persist: bool) -> Usage {
        let file = root.join("usage.json");
        let mut db: Value = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
        if !db.is_object() { db = json!({}); }
        if !db["sources"].is_object() { db["sources"] = json!({}); }
        let ledger = root.join("cache-ledger.jsonl");
        prune_ledger(&ledger, now_ms().saturating_sub(CACHE_LEDGER_DAYS * 86_400_000));
        let client = root.join("client-ledger.jsonl");
        prune_client(&client, now_ms().saturating_sub(CACHE_LEDGER_DAYS * 86_400_000));
        let shape = root.join("shape-ledger.jsonl");
        prune_shape(&shape, now_ms().saturating_sub(CACHE_LEDGER_DAYS * 86_400_000));
        // the Claude subscription's cache rows: off by default (5.98.0); the existing history stays readable for analysis
        let record_claude = cfg.get("cache").and_then(|c| c.get("recordClaude")).and_then(Value::as_bool).unwrap_or(false);
        Usage { file, db: Mutex::new(db), context_window: cfg.get("contextWindow").and_then(Value::as_u64).unwrap_or(200000), persist, ledger, last_msg: Mutex::new(Default::default()), ledger_lock: Mutex::new(()), last_window: Mutex::new(Default::default()), client, shape, record_claude }
    }
    /// T-400: the cache ledger from before it existed, once (a marker file says it was done): every Work request in the
    /// accounts' journals of the last 40 days (each session's `work-sessions/<id>.jsonl` and its `.old` generation, the
    /// first session's `work-journal.jsonl`), each message once, with the session's harness as its engine. They go before
    /// what the ledger already holds, and only from before its first line, so nothing is counted twice. `accounts` =
    /// (username, account folder). Returns how many requests it added.
    pub fn backfill(&self, accounts: &[(String, PathBuf)]) -> usize {
        let marker = self.ledger.with_file_name("cache-ledger.backfilled");
        if marker.exists() { return 0; }
        // jcode / OpenRouter only, like everything else the cache view counts since 5.98.0 (unless `cache.recordClaude`)
        let mut rows = journal_rows(accounts, now_ms().saturating_sub(CACHE_LEDGER_DAYS * 86_400_000));
        if !self.record_claude { rows.retain(|r| !claude_engine(&r.engine)); }
        let _g = self.ledger_lock.lock().unwrap_or_else(|e| e.into_inner());
        let existing = std::fs::read_to_string(&self.ledger).unwrap_or_default();
        let first = existing.lines().filter_map(|l| serde_json::from_str::<Row>(l).ok()).map(|r| r.at_ms).min().unwrap_or(u64::MAX);
        let older: Vec<String> = rows.iter().filter(|r| r.at_ms < first).filter_map(|r| serde_json::to_string(r).ok()).collect();
        if !older.is_empty() {
            let tmp = self.ledger.with_extension("jsonl.tmp");
            let text: String = older.iter().map(|l| format!("{l}\n")).collect::<String>() + &existing;
            if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, &self.ledger).is_err() { return 0; }
        }
        let _ = std::fs::write(&marker, format!("{{\"at\":{},\"rows\":{}}}\n", now_ms(), older.len()));
        older.len()
    }
    /// One answered request into the cache ledger. A request with no tokens is left out, and so is the same message seen
    /// again in a session (Claude Code repeats a message's usage on each of its content blocks).
    pub fn note_turn(&self, row: Row, msg_id: &str) {
        if row.usage.total_input() + row.usage.output == 0 { return; }
        // a Claude subscription run: not part of the cache view (Sponge: keep the cache hit stuff on the jcode part only)
        if claude_engine(&row.engine) && !self.record_claude { return; }
        if !msg_id.is_empty() && !row.session.is_empty() {
            let mut m = self.last_msg.lock().unwrap_or_else(|e| e.into_inner());
            if m.get(&row.session).map(|x| x == msg_id).unwrap_or(false) { return; }
            if m.len() > 10_000 { m.clear(); }
            m.insert(row.session.clone(), msg_id.to_string());
        }
        let Ok(line) = serde_json::to_string(&row) else { return };
        use std::io::Write;
        let _g = self.ledger_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.ledger) { let _ = writeln!(f, "{line}"); }
    }
    /// T-446: turns Jcode PGM reports for `person` (the signed-in account, never what the body says). Each must have a
    /// time within the ledger's window and not in the future; numbers are taken as they are, names are cut to 200
    /// characters, anything else in a turn is ignored. Returns how many were kept.
    pub fn note_client_turns(&self, person: &str, turns: &Value) -> usize {
        let now = now_ms();
        let since = now.saturating_sub(CACHE_LEDGER_DAYS * 86_400_000);
        let cut = |v: &Value| -> String { v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect() };
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let lines: Vec<String> = turns.as_array().into_iter().flatten().take(CLIENT_BATCH_MAX).filter_map(|t| {
            let at = n(&t["atMs"]);
            if at < since || at > now + 300_000 { return None; }
            let c = ClientTurn {
                at_ms: at, person: person.to_string(), session: cut(&t["session"]), model: cut(&t["model"]), sub: cut(&t["sub"]),
                input: n(&t["input"]), output: n(&t["output"]), cache_read: n(&t["cacheRead"]), cache_write: n(&t["cacheWrite"]),
                shaped_original: n(&t["shapedOriginal"]), shaped_tokens: n(&t["shapedTokens"]), shaped_tools: n(&t["shapedTools"]), stashed: n(&t["stashed"]),
            };
            serde_json::to_string(&c).ok()
        }).collect();
        if lines.is_empty() { return 0; }
        use std::io::Write;
        let _g = self.ledger_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.client) else { return 0 };
        lines.iter().filter(|l| writeln!(f, "{l}").is_ok()).count()
    }
    /// Item 11 (5.87.0 review): one relayed request whose tool results the relay shaped (`relay_shape`): the bytes and
    /// tokens before and after, into `shape-ledger.jsonl` (numbers only, never content). A request that shaped nothing new
    /// is left out.
    pub fn note_shaping(&self, person: &str, model: &str, st: &crate::relay_shape::Stats) {
        if st.blocks == 0 { return; }
        let row = ShapeRow { at_ms: now_ms(), person: person.to_string(), model: model.chars().take(200).collect(), stats: st.clone() };
        let Ok(line) = serde_json::to_string(&row) else { return };
        use std::io::Write;
        let _g = self.ledger_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.shape) { let _ = writeln!(f, "{line}"); }
    }
    /// The shaped requests since `since_ms`, of one person (None: everyone's).
    pub fn shape_rows(&self, since_ms: u64, person: Option<&str>) -> Vec<ShapeRow> {
        let text = std::fs::read_to_string(&self.shape).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str::<ShapeRow>(l).ok()).filter(|r| r.at_ms >= since_ms && person.map(|p| r.person == p).unwrap_or(true)).collect()
    }
    /// T-446: the client turns since `since_ms`, of one person (None: everyone's).
    pub fn client_rows(&self, since_ms: u64, person: Option<&str>) -> Vec<ClientTurn> {
        let text = std::fs::read_to_string(&self.client).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str::<ClientTurn>(l).ok()).filter(|c| c.at_ms >= since_ms && person.map(|p| c.person == p).unwrap_or(true)).collect()
    }
    /// The ledger's requests since `since_ms`, of one person (None: everyone's).
    pub fn cache_rows(&self, since_ms: u64, person: Option<&str>) -> Vec<Row> {
        let text = std::fs::read_to_string(&self.ledger).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str::<Row>(l).ok()).filter(|r| r.at_ms >= since_ms && person.map(|p| r.person == p).unwrap_or(true)).collect()
    }
    fn save(&self, db: &Value) { if !self.persist { return; } let tmp = self.file.with_extension("json.tmp"); if std::fs::write(&tmp, serde_json::to_string_pretty(db).unwrap_or_default()).is_ok() { let _ = std::fs::rename(&tmp, &self.file); } }
    fn with_bucket<R>(&self, source: &str, f: impl FnOnce(&mut Value) -> R) -> R {
        let mut db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let r = if source.is_empty() || source == "hub" { f(&mut db) } else {
            if !db["sources"][source].is_object() { db["sources"][source] = json!({}); }
            f(&mut db["sources"][source])
        };
        self.save(&db);
        r
    }
    /// A Work run on that source's Claude started.
    pub fn note_activity(&self, source: &str) {
        self.with_bucket(source, |b| { let now = now_ms(); if b["fiveStart"].as_u64().map(|s| now - s >= FIVE_H).unwrap_or(true) { b["fiveStart"] = json!(now); } if b["weekStart"].as_u64().map(|s| now - s >= SEVEN_D).unwrap_or(true) { b["weekStart"] = json!(now); } });
    }
    /// One stream event of a Work run: the windows, and the person's context (returned for their Work state).
    pub fn note_event(&self, ev: &Value, source: &str) {
        let t = ev["type"].as_str().unwrap_or("");
        if t.contains("rate_limit") {
            let info = if ev.get("rate_limit_info").is_some() { ev["rate_limit_info"].clone() } else if ev.get("rateLimitInfo").is_some() { ev["rateLimitInfo"].clone() } else { ev.clone() };
            let kind = info["rateLimitType"].as_str().or(info["rate_limit_type"].as_str()).or(info["type"].as_str()).unwrap_or("").to_lowercase();
            // only the all-models windows (not seven_day_opus / _sonnet / _overage_included)
            let key = match kind.as_str() { "seven_day" | "weekly" | "7d" => Some("seven_day"), "five_hour" | "5h" | "session" => Some("five_hour"), _ => None };
            if let Some(key) = key {
                // a reading with its own number, for the window ledger (T-400)
                // (either window: Claude Code names only the one that binds, often the weekly one, T-448)
                if let (Some(u), Some(r)) = (num(&info["utilization"]).or(num(&info["usage"])), to_ms(&info["resetsAt"]).or(to_ms(&info["resets_at"]))) { self.note_window_sample(source, key, (if u > 1.0 { u / 100.0 } else { u }).clamp(0.0, 1.0), r); }
                self.with_bucket(source, |b| {
                    if !b["limits"].is_object() { b["limits"] = json!({}); }
                    let prev = b["limits"][key].clone(); let now = now_ms();
                    let resets = to_ms(&info["resetsAt"]).or(to_ms(&info["resets_at"])).or(prev["resetsAt"].as_u64().filter(|r| *r > now));
                    let raw = num(&info["utilization"]).or(num(&info["usage"]));
                    let same = prev["resetsAt"].as_u64().is_some() && resets == prev["resetsAt"].as_u64();
                    if prev["exact"].as_bool() == Some(true) && prev["resetsAt"].as_u64().map(|r| r > now).unwrap_or(false) && raw.is_none() {
                        if let Some(s) = info["status"].as_str() { b["limits"][key]["status"] = json!(s); }
                        return;
                    }
                    let util = raw.map(|u| (if u > 1.0 { u / 100.0 } else { u }).clamp(0.0, 1.0)).or(if same { prev["utilization"].as_f64() } else { None });
                    b["limits"][key] = json!({ "status": info["status"].as_str().map(String::from).unwrap_or_else(|| if same { prev["status"].as_str().unwrap_or("").to_string() } else { String::new() }), "utilization": util, "resetsAt": resets, "at": now });
                });
            }
        }
        if t == "result" && ["rate limit", "rate_limit", "ratelimit", "usage limit"].iter().any(|k| ev["result"].as_str().unwrap_or("").to_lowercase().contains(k)) {
            self.with_bucket(source, |b| { if !b["limits"].is_object() { b["limits"] = json!({}); } let mut f = b["limits"]["five_hour"].clone(); if !f.is_object() { f = json!({}); } f["status"] = json!("rejected"); f["at"] = json!(now_ms()); b["limits"]["five_hour"] = f; });
        }
    }
    /// One answer outside Work (the /v1 API, Unity, a product's AI), normalised by pgm-context's ledger: added to that
    /// person's total for the provider kind (usage.json "answers": { person: { kind: { turns, input, output, cached,
    /// written, model, at } } }). `/api/usage` shows the person's sum as `answers`.
    pub fn note_answer(&self, person: &str, kind: &str, model: &str, u: &LedgerUsage) {
        let (person, kind) = (if person.is_empty() { "hub" } else { person }, if kind.is_empty() { "unknown" } else { kind });
        let mut db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        if !db["answers"].is_object() { db["answers"] = json!({}); }
        if !db["answers"][person].is_object() { db["answers"][person] = json!({}); }
        let mut t = db["answers"][person][kind].clone(); if !t.is_object() { t = json!({}); }
        let add = |t: &mut Value, n: &str, v: u64| { let cur = t[n].as_u64().unwrap_or(0); t[n] = json!(cur + v); };
        add(&mut t, "turns", 1); add(&mut t, "input", u.input); add(&mut t, "output", u.output); add(&mut t, "cached", u.cache_read); add(&mut t, "written", u.cache_write);
        t["model"] = json!(model); t["at"] = json!(now_ms());
        db["answers"][person][kind] = t;
        self.save(&db);
        drop(db);
        self.note_turn(Row { at_ms: now_ms(), person: person.into(), session: String::new(), engine: kind.into(), model: model.into(), usage: u.clone(), usd: None, source: String::new() }, "");
    }
    /// A person's answers outside Work, summed over their providers (Null when none yet): turns, input (paid), output,
    /// cached (read from the cache), written (into it), hit = cached / (input + cached + written), and `by` per kind.
    pub fn answers(&self, person: &str) -> Value {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        let Some(kinds) = db["answers"][person].as_object().filter(|k| !k.is_empty()) else { return Value::Null };
        let mut sum = LedgerUsage::default(); let mut turns = 0u64; let mut by = serde_json::Map::new();
        for (k, t) in kinds {
            let g = |n: &str| t[n].as_u64().unwrap_or(0);
            let u = LedgerUsage { input: g("input"), output: g("output"), cache_read: g("cached"), cache_write: g("written") };
            sum.add(&u); turns += g("turns");
            by.insert(k.clone(), json!({ "turns": g("turns"), "input": u.input, "output": u.output, "cached": u.cache_read, "written": u.cache_write, "hit": u.hit_ratio(), "model": t["model"] }));
        }
        json!({ "turns": turns, "input": sum.input, "output": sum.output, "cached": sum.cache_read, "written": sum.cache_write, "hit": sum.hit_ratio(), "by": Value::Object(by) })
    }
    /// Anthropic's own numbers for one source (the relayed calls' headers): exact, kept, they win.
    pub fn note_windows(&self, source: &str, w: &Value) {
        let mut seen = vec![];
        self.with_bucket(source, |b| {
            if !b["limits"].is_object() { b["limits"] = json!({}); }
            for key in ["five_hour", "seven_day"] {
                let x = &w[key]; let (Some(u), Some(r)) = (num(&x["utilization"]), to_ms(&x["resetsAt"])) else { continue };
                let u = (if u > 1.0 { u / 100.0 } else { u }).clamp(0.0, 1.0);
                seen.push((key, u, r));
                b["limits"][key] = json!({ "status": x["status"].as_str().unwrap_or(""), "utilization": u, "resetsAt": r, "at": now_ms(), "exact": true });
            }
        });
        for (key, u, r) in seen { self.note_window_sample(source, key, u, r); }
    }
    /// T-400 (open question 2): a reading of a source's window (`five_hour` or `seven_day`, T-448) into
    /// `window-ledger.jsonl` when it changed, so how much each kind of token moves it can be fitted against the cache
    /// ledger (`cachestats::window_weights_of`). Recorded for every source, a Claude one included: one line per change,
    /// no tokens spent, and the fit itself runs only in the analysis view (`?claude=1`). The cache ledger is what
    /// stopped for a Claude run in 5.98.0; its window readings are the only way to weigh the cache later (R710).
    fn note_window_sample(&self, source: &str, window: &str, utilization: f64, resets_at: u64) {
        let source = if source.is_empty() { "hub" } else { source };
        {
            let mut last = self.last_window.lock().unwrap_or_else(|e| e.into_inner());
            let k = format!("{source}\n{window}");
            if last.get(&k) == Some(&(utilization.to_bits(), resets_at)) { return; }
            last.insert(k, (utilization.to_bits(), resets_at));
        }
        let s = cachestats::WindowSample { at_ms: now_ms(), source: source.into(), utilization, resets_at, window: window.into() };
        let Ok(line) = serde_json::to_string(&s) else { return };
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.ledger.with_file_name("window-ledger.jsonl")) { let _ = writeln!(f, "{line}"); }
    }
    /// The window readings since `since_ms`.
    pub fn window_samples(&self, since_ms: u64) -> Vec<cachestats::WindowSample> {
        let text = std::fs::read_to_string(self.ledger.with_file_name("window-ledger.jsonl")).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str::<cachestats::WindowSample>(l).ok()).filter(|s| s.at_ms >= since_ms).collect()
    }
    /// The exact windows of a source (null when not known or reset).
    pub fn windows(&self, source: &str) -> Value {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner()); let now = now_ms();
        let b = if source.is_empty() || source == "hub" { &*db } else { &db["sources"][source] };
        let ok = |l: &Value| if l["exact"].as_bool() == Some(true) && l["resetsAt"].as_u64().map(|r| r > now).unwrap_or(false) { json!({ "utilization": l["utilization"], "resetsAt": l["resetsAt"], "status": l["status"], "at": l["at"] }) } else { Value::Null };
        json!({ "five_hour": ok(&b["limits"]["five_hour"]), "seven_day": ok(&b["limits"]["seven_day"]) })
    }
    /// The /api/usage answer: the windows of the source the person's provider uses, and their context (ctx, session).
    pub fn status(&self, source: &str, ctx: &Value, session: &str) -> Value {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner()); let now = now_ms();
        let b = if source.is_empty() || source == "hub" { (*db).clone() } else { db["sources"][source].clone() };
        let win = |key: &str, start: &Value, len: u64| -> Value {
            let l = &b["limits"][key];
            if l["resetsAt"].as_u64().map(|r| r > now).unwrap_or(false) { return json!({ "source": "claude", "status": l["status"], "utilization": l["utilization"], "resetsAt": l["resetsAt"] }); }
            let s = start.as_u64().filter(|s| now - s < len);
            let rejected = l["status"] == json!("rejected") && l["at"].as_u64().map(|a| now - a < len).unwrap_or(false);
            json!({ "source": "estimate", "status": if rejected { "rejected" } else { "allowed" }, "utilization": Value::Null, "resetsAt": s.map(|s| s + len) })
        };
        // the session's cache ledger (TOKENS.md): paid vs cached input over its turns, and the hit ratio
        let cache = if ctx["cache"].is_object() { let k = &ctx["cache"]; let g = |n: &str| k[n].as_u64().unwrap_or(0); let total = g("paid") + g("read") + g("write"); json!({ "turns": g("turns"), "paid": g("paid"), "read": g("read"), "write": g("write"), "hit": if total == 0 { 0.0 } else { g("read") as f64 / total as f64 } }) } else { Value::Null };
        let c = if ctx.is_object() && ctx["session"].as_str().unwrap_or("") == session { json!({ "tokens": ctx["tokens"], "window": context_window(ctx, self.context_window), "model": ctx["model"], "cache": cache }) } else { Value::Null };
        json!({ "now": now, "of": if source.is_empty() { "hub" } else { source }, "five_hour": win("five_hour", &b["fiveStart"], FIVE_H), "seven_day": win("seven_day", &b["weekStart"], SEVEN_D), "context": c })
    }
}
/// The Work requests in the accounts' journals since `since_ms`, in time order (see [`Usage::backfill`]). A journal line
/// is `{ run, n, at, ev }`; a request is an `assistant` event with `message.usage`, counted once per message id.
pub fn journal_rows(accounts: &[(String, PathBuf)], since_ms: u64) -> Vec<Row> {
    let mut rows = vec![];
    let mut seen = std::collections::HashSet::new();
    for (user, dir) in accounts {
        let ws = dir.join("work-sessions");
        let primary = read_json_file(&dir.join("work-sessions.json"))["primary"].as_str().map(String::from).unwrap_or_else(|| "primary".into());
        let mut files: Vec<(String, PathBuf)> = vec![];
        for f in ["work-journal.old.jsonl", "work-journal.jsonl"] { files.push((primary.clone(), dir.join(f))); }
        if let Ok(rd) = std::fs::read_dir(&ws) {
            let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".jsonl")).collect();
            names.sort();
            for n in names { let sid = n.trim_end_matches(".jsonl").trim_end_matches(".old").to_string(); files.push((sid, ws.join(n))); }
        }
        for (sid, f) in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let st = read_json_file(&ws.join(format!("{sid}.json")));
            let harness = st["state"]["sessionHarness"].as_str().filter(|h| !h.is_empty()).unwrap_or("claude").to_string();
            for line in text.lines().filter(|l| l.contains("\"usage\"") && l.contains("\"assistant\"")) {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                let (ev, at) = (&v["ev"], v["at"].as_u64().unwrap_or(0));
                if ev["type"] != "assistant" || at < since_ms { continue; }
                let Some(u) = pgm_context_internal::ledger::parse_usage(&ev["message"]["usage"]) else { continue };
                let id = ev["message"]["id"].as_str().unwrap_or("");
                if !id.is_empty() && !seen.insert((sid.clone(), id.to_string())) { continue; }
                if u.total_input() + u.output == 0 { continue; }
                rows.push(Row { at_ms: at, person: user.clone(), session: sid.clone(), engine: format!("work-{harness}"), model: ev["message"]["model"].as_str().unwrap_or("").to_string(), usage: u, usd: None, source: String::new() });
            }
        }
    }
    rows.sort_by_key(|r| r.at_ms);
    rows
}
fn read_json_file(p: &std::path::Path) -> Value { std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null) }

/// Drops the cache ledger's lines older than `before_ms` (at start; a line that does not parse goes too).
fn prune_ledger(path: &std::path::Path, before_ms: u64) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let keep: Vec<&str> = text.lines().filter(|l| serde_json::from_str::<Row>(l).map(|r| r.at_ms >= before_ms).unwrap_or(false)).collect();
    if keep.len() == text.lines().count() { return; }
    let tmp = path.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, keep.iter().map(|l| format!("{l}\n")).collect::<String>()).is_ok() { let _ = std::fs::rename(&tmp, path); }
}

/// `/api/cache-stats` (T-400): the cache view over the last `days` (1–40, default 7) for one person, or the team's
/// (`team`, admins only), grouped `by` engine (default), person, session, model or day; `all` sums everything shown.
/// Since 5.98.0 it is the jcode / OpenRouter cache only: Claude Code's rows are left out unless `include_claude` asks for
/// them (the analysis view, `?claude=1`, admins on the team view), and the window weights come only with them.
pub fn cache_stats(u: &Usage, me: &str, admin: bool, team: bool, by: &str, days: u64, include_claude: bool) -> Value {
    let days = days.clamp(1, CACHE_LEDGER_DAYS);
    let team = team && admin;
    let rows: Vec<Row> = u.cache_rows(now_ms().saturating_sub(days * 86_400_000), if team { None } else { Some(me) }).into_iter().filter(|r| include_claude || !claude_engine(&r.engine)).collect();
    // the catalogue's own prices where it has the model (Sponge 2026-11-22: "the catalogue first"), else the family table
    let o = cachestats::Opts { rates: Some(crate::openrouter_catalog::cached_rates_of), ..cachestats::Opts::default() };
    let by = if ["engine", "person", "session", "model", "day"].contains(&by) { by } else { "engine" };
    let key = |r: &Row| match by {
        "person" => r.person.clone(), "session" => if r.session.is_empty() { "(no session)".into() } else { r.session.clone() }, "model" => r.model.clone(),
        "day" => chrono::DateTime::from_timestamp_millis(r.at_ms as i64).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
        _ => r.engine.clone(),
    };
    let all = cachestats::stats(&rows.iter().collect::<Vec<_>>(), &o);
    let groups: Vec<Value> = cachestats::group(&rows, key, &o).into_iter().take(100).map(|(k, s)| json!({ "key": k, "stats": s })).collect();
    // open question 2 (team view only: every account's tokens): how much a cached read moves a subscription window
    // against a paid token, once 20 intervals of readings carry tokens (null until then). The analysis view only: the
    // fit needs the Claude cache rows the view leaves out since 5.98.0 (the window readings themselves are kept).
    let windows = if team && include_claude { let since = now_ms().saturating_sub(days * 86_400_000); window_weights_json(&rows, &u.window_samples(since), 20) } else { Value::Null };
    let client = client_summary(&u.client_rows(now_ms().saturating_sub(days * 86_400_000), if team { None } else { Some(me) }));
    let shaping = shape_summary(&u.shape_rows(now_ms().saturating_sub(days * 86_400_000), if team { None } else { Some(me) }));
    json!({ "ok": true, "days": days, "team": team, "by": by, "ttlMs": o.ttl_ms, "maxPings": o.max_pings, "all": all, "groups": groups, "windowWeights": windows, "client": client, "shaping": shaping })
}

/// `windowWeights` of /api/cache-stats: each window fitted from its own readings (T-448), `windows: { five_hour,
/// seven_day }` (each the weights or null); the 5-hour fit's fields stay at the top as before (left out when only
/// the weekly window has one). Null when neither window has enough readings.
pub fn window_weights_json(rows: &[Row], samples: &[cachestats::WindowSample], min_intervals: u64) -> Value {
    let fits: Vec<(&str, Option<cachestats::WindowWeights>)> = cachestats::WINDOWS.iter().map(|w| (*w, cachestats::window_weights_of(rows, samples, w, min_intervals))).collect();
    if fits.iter().all(|(_, f)| f.is_none()) { return Value::Null; }
    let mut out = match &fits[0].1 { Some(f) => json!(f), None => json!({}) };
    out["windows"] = Value::Object(fits.into_iter().map(|(w, f)| (w.to_string(), f.map(|f| json!(f)).unwrap_or(Value::Null))).collect());
    out
}

/// T-446: what Jcode PGM's turns through VibeRoller say, summed: tokens, the cache hit ratio, and what the context
/// optimizer saved before the requests left; overall, per sub-provider and per model.
pub fn client_summary(rows: &[ClientTurn]) -> Value {
    fn sum<'a>(rows: impl Iterator<Item = &'a ClientTurn>) -> Value {
        let (mut turns, mut input, mut output, mut read, mut write, mut orig, mut shaped, mut tools, mut stashed) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        for r in rows { turns += 1; input += r.input; output += r.output; read += r.cache_read; write += r.cache_write; orig += r.shaped_original; shaped += r.shaped_tokens; tools += r.shaped_tools; stashed += r.stashed; }
        let total_in = input + read + write;
        json!({ "turns": turns, "input": input, "output": output, "cacheRead": read, "cacheWrite": write,
            "hitRatio": if total_in == 0 { 0.0 } else { read as f64 / total_in as f64 },
            "shapedOriginal": orig, "shapedTokens": shaped, "savedTokens": orig.saturating_sub(shaped), "shapedTools": tools, "stashed": stashed,
            "savedShare": if orig == 0 { 0.0 } else { orig.saturating_sub(shaped) as f64 / orig as f64 } })
    }
    let group = |key: &dyn Fn(&ClientTurn) -> String| -> Vec<Value> {
        let mut keys: Vec<String> = rows.iter().map(key).collect();
        keys.sort(); keys.dedup();
        let mut out: Vec<Value> = keys.into_iter().map(|k| { let s = sum(rows.iter().filter(|r| key(r) == k)); json!({ "key": if k.is_empty() { "(auto)".to_string() } else { k }, "stats": s }) }).collect();
        out.sort_by(|a, b| b["stats"]["turns"].as_u64().cmp(&a["stats"]["turns"].as_u64()));
        out.truncate(50);
        out
    };
    json!({ "all": sum(rows.iter()), "bySub": group(&|r: &ClientTurn| r.sub.clone()), "byModel": group(&|r: &ClientTurn| r.model.clone()) })
}

/// One line of `shape-ledger.jsonl`: a relayed request whose tool results were shaped (see [`Usage::note_shaping`]).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShapeRow {
    pub at_ms: u64,
    pub person: String,
    #[serde(default)]
    pub model: String,
    #[serde(flatten)]
    pub stats: crate::relay_shape::Stats,
}

/// `shaping` of /api/cache-stats: the relay's tool-output shaping summed (`all`) and per model: requests, blocks shaped,
/// bytes and tokens before and after, the share of tokens saved, how many were stashed, and which passes ran.
pub fn shape_summary(rows: &[ShapeRow]) -> Value {
    fn sum<'a>(rows: impl Iterator<Item = &'a ShapeRow>) -> Value {
        let mut t = crate::relay_shape::Stats::default(); let mut n = 0u64;
        for r in rows {
            n += 1; let s = &r.stats;
            t.blocks += s.blocks; t.reused += s.reused; t.raw_bytes += s.raw_bytes; t.shaped_bytes += s.shaped_bytes; t.raw_tokens += s.raw_tokens; t.shaped_tokens += s.shaped_tokens; t.stashed += s.stashed;
            for (k, v) in &s.passes { *t.passes.entry(k.clone()).or_default() += v; }
        }
        json!({ "requests": n, "blocks": t.blocks, "rawBytes": t.raw_bytes, "shapedBytes": t.shaped_bytes, "savedBytes": t.raw_bytes.saturating_sub(t.shaped_bytes),
            "rawTokens": t.raw_tokens, "shapedTokens": t.shaped_tokens, "savedTokens": t.raw_tokens.saturating_sub(t.shaped_tokens),
            "savedShare": if t.raw_tokens == 0 { 0.0 } else { t.raw_tokens.saturating_sub(t.shaped_tokens) as f64 / t.raw_tokens as f64 }, "stashed": t.stashed, "passes": t.passes })
    }
    let mut models: Vec<String> = rows.iter().map(|r| r.model.clone()).collect();
    models.sort(); models.dedup();
    let by: Vec<Value> = models.into_iter().take(50).map(|m| { let s = sum(rows.iter().filter(|r| r.model == m)); json!({ "key": m, "stats": s }) }).collect();
    json!({ "all": sum(rows.iter()), "byModel": by })
}
fn prune_shape(file: &std::path::Path, since_ms: u64) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let kept: Vec<&str> = text.lines().filter(|l| serde_json::from_str::<ShapeRow>(l).map(|c| c.at_ms >= since_ms).unwrap_or(false)).collect();
    if kept.len() == text.lines().count() { return; }
    let tmp = file.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, kept.iter().map(|l| format!("{l}\n")).collect::<String>()).is_ok() { let _ = std::fs::rename(&tmp, file); }
}

/// Drop client turns older than the ledger's window (at start).
fn prune_client(file: &std::path::Path, since_ms: u64) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let kept: Vec<&str> = text.lines().filter(|l| serde_json::from_str::<ClientTurn>(l).map(|c| c.at_ms >= since_ms).unwrap_or(false)).collect();
    if kept.len() == text.lines().count() { return; }
    let tmp = file.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, kept.iter().map(|l| format!("{l}\n")).collect::<String>()).is_ok() { let _ = std::fs::rename(&tmp, file); }
}

/// The larger window a model can have (Claude's 1M context).
const LARGE_WINDOW: u64 = 1_000_000;
/// The window to show for a context (T-302): what the run's result reported (else the configured default), at least 1M for
/// a model id tagged `[1m]`, and never less than what the session already holds. A 1M model whose result says 200 000, or
/// a long first run before any result, used to show 200 %+ of a 200k window; past the window it is corrected to the next
/// tier (1M), and past that to the tokens themselves.
pub fn context_window(ctx: &Value, default: u64) -> u64 {
    let mut w = ctx["window"].as_u64().filter(|w| *w > 0).unwrap_or(default);
    if ctx["model"].as_str().map(|m| m.to_ascii_lowercase().contains("[1m]")).unwrap_or(false) { w = w.max(LARGE_WINDOW); }
    let tokens = ctx["tokens"].as_u64().unwrap_or(0);
    if tokens > w { w = if tokens <= LARGE_WINDOW { LARGE_WINDOW } else { tokens }; }
    w
}
/// jcode's token counts in Claude's usage shape (`input_tokens` without the cache, `cache_read_input_tokens`,
/// `cache_creation_input_tokens`, `output_tokens`; T-388). jcode names them `input`, `output`, `cache_read_input`,
/// `cache_creation_input` (its `run --ndjson`), the Jcode PGM Server `input`, `output`, `cacheRead`, `cacheWrite`. An
/// OpenAI-shaped count (OpenRouter's `prompt_tokens`, what jcode reports for every provider but Anthropic's) already holds the
/// cached part: `prompt_includes_cache` takes it out once, so the context is never counted twice.
pub fn claude_usage(u: &Value, prompt_includes_cache: bool) -> Value {
    let g = |a: &str, b: &str| u[a].as_u64().or_else(|| u[b].as_u64()).unwrap_or(0);
    let (input, output, read, write) = (g("input", "input_tokens"), g("output", "output_tokens"), g("cache_read_input", "cacheRead"), g("cache_creation_input", "cacheWrite"));
    json!({ "input_tokens": if prompt_includes_cache { input.saturating_sub(read + write) } else { input }, "output_tokens": output, "cache_read_input_tokens": read, "cache_creation_input_tokens": write })
}
/// The context a run's event shows (input + cache tokens of the latest reply; the window from the result). Also a `usage`
/// event (T-388: a Jcode PGM Server session's latest count, never shown on the page): `usage` in Claude's shape, and
/// optionally `model` and `contextWindow` (the model's own, from OpenRouter's catalogue).
pub fn note_context(ctx: &mut Value, ev: &Value, session: &str) {
    let usage = if ev["type"] == "assistant" && ev["message"]["usage"].is_object() { Some((&ev["message"]["usage"], ev["message"]["model"].as_str().unwrap_or(""))) }
        else if ev["type"] == "usage" && ev["usage"].is_object() { Some((&ev["usage"], ev["model"].as_str().unwrap_or(""))) } else { None };
    if let Some((u, model)) = usage {
        let tokens = u["input_tokens"].as_u64().unwrap_or(0) + u["cache_read_input_tokens"].as_u64().unwrap_or(0) + u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        let mut c = if ctx.is_object() { ctx.clone() } else { json!({}) };
        let sid = if session.is_empty() { ev["session_id"].as_str().unwrap_or("") } else { session };
        // the cache ledger of this session: paid input, cache reads, cache writes, turns (a new session starts it again)
        let mut k = if c["session"].as_str() == Some(sid) && c["cache"].is_object() { c["cache"].clone() } else { json!({ "turns": 0, "paid": 0, "read": 0, "write": 0 }) };
        let add = |k: &mut Value, n: &str, v: u64| { let cur = k[n].as_u64().unwrap_or(0); k[n] = json!(cur + v); };
        add(&mut k, "turns", 1); add(&mut k, "paid", u["input_tokens"].as_u64().unwrap_or(0)); add(&mut k, "read", u["cache_read_input_tokens"].as_u64().unwrap_or(0)); add(&mut k, "write", u["cache_creation_input_tokens"].as_u64().unwrap_or(0));
        let same = c["session"].as_str() == Some(sid);
        c["session"] = json!(sid); c["tokens"] = json!(tokens); c["at"] = json!(now_ms()); c["cache"] = k;
        if !model.is_empty() || !same { c["model"] = json!(model); } // a usage event without a model keeps the session's
        if let Some(w) = ev["contextWindow"].as_u64().filter(|w| *w > 0) { c["window"] = json!(w); }
        *ctx = c;
    }
    if ev["type"] == "result" { if let Some(m) = ev["modelUsage"].as_object() { let w = m.values().filter_map(|x| x["contextWindow"].as_u64()).max(); if let (Some(w), true) = (w, ctx.is_object()) { ctx["window"] = json!(w); } } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgm_context_internal::ledger::parse_usage;

    #[test]
    fn a_usage_event_fills_the_context_with_its_model_and_window_and_counts_an_openai_prompt_once() {
        // the Jcode PGM Server's count (OpenRouter: prompt_tokens 30 000 of which 25 000 cached)
        let u = claude_usage(&json!({ "input": 30_000, "output": 900, "cacheRead": 25_000, "cacheWrite": 0, "promptIncludesCache": true }), true);
        assert_eq!(u, json!({ "input_tokens": 5_000, "output_tokens": 900, "cache_read_input_tokens": 25_000, "cache_creation_input_tokens": 0 }));
        assert_eq!(claude_usage(&json!({ "input": 100, "cache_read_input": 400 }), false)["input_tokens"], 100, "Anthropic's input is without the cache");
        let mut ctx = Value::Null;
        note_context(&mut ctx, &json!({ "type": "usage", "usage": u, "model": "deepseek/deepseek-v4-flash", "contextWindow": 1_048_576 }), "s1");
        assert_eq!((ctx["tokens"].clone(), ctx["model"].clone(), ctx["window"].clone(), ctx["session"].clone()), (json!(30_000), json!("deepseek/deepseek-v4-flash"), json!(1_048_576), json!("s1")));
        // the next count of the same session without a model keeps the model; the cache ledger adds up
        note_context(&mut ctx, &json!({ "type": "usage", "usage": { "input_tokens": 1_000, "cache_read_input_tokens": 31_000 } }), "s1");
        assert_eq!((ctx["tokens"].clone(), ctx["model"].clone(), ctx["cache"]["turns"].clone(), ctx["cache"]["read"].clone()), (json!(32_000), json!("deepseek/deepseek-v4-flash"), json!(2), json!(56_000)));
        assert_eq!(context_window(&ctx, 200_000), 1_048_576, "the model's own window, not the default");
        note_context(&mut ctx, &json!({ "type": "usage", "usage": "not an object" }), "s1"); assert_eq!(ctx["tokens"], 32_000, "nothing else changes it");
    }
    #[test]
    fn only_the_all_models_windows_count_for_the_caps() {
        // a host refused at 43 % "over its 90 % weekly cap": another weekly limit overwrote the all-models week
        let root = std::env::temp_dir().join(format!("vr-usage-kinds-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let u = Usage::new(&root, &cfg, false);
        let at = (now_ms() / 1000 + 86_400) as f64;
        u.note_event(&json!({ "type": "rate_limit_event", "rate_limit_info": { "rateLimitType": "seven_day", "status": "allowed", "utilization": 0.43, "resetsAt": at } }), "h:x/claude");
        for k in ["seven_day_overage_included", "seven_day_opus", "seven_day_sonnet", "five_hour_overage"] {
            u.note_event(&json!({ "type": "rate_limit_event", "rate_limit_info": { "rateLimitType": k, "status": "allowed_warning", "utilization": 0.95, "resetsAt": at } }), "h:x/claude");
        }
        let s = u.status("h:x/claude", &json!(null), "");
        assert!((s["seven_day"]["utilization"].as_f64().unwrap() - 0.43).abs() < 1e-9, "{s}");
        assert!(s["five_hour"]["utilization"].is_null(), "{s}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_window_is_never_below_what_the_session_holds() {
        // T-302: a 1M model shown as 200k with 200 %+ (Gee, 2026-10-25)
        assert_eq!(context_window(&json!({ "tokens": 50_000, "window": 200_000 }), 200_000), 200_000);
        assert_eq!(context_window(&json!({ "tokens": 50_000 }), 200_000), 200_000, "no result yet: the configured default");
        assert_eq!(context_window(&json!({ "tokens": 450_000, "window": 200_000 }), 200_000), 1_000_000, "past 200k: the 1M tier");
        assert_eq!(context_window(&json!({ "tokens": 450_000 }), 200_000), 1_000_000, "a long first run before any result");
        assert_eq!(context_window(&json!({ "tokens": 10_000, "model": "claude-opus-5-5[1m]" }), 200_000), 1_000_000, "the [1m] tag");
        assert_eq!(context_window(&json!({ "tokens": 1_200_000, "window": 1_000_000 }), 200_000), 1_200_000, "never above 100 %");
        assert_eq!(context_window(&json!({ "tokens": 10_000, "window": 0 }), 200_000), 200_000, "a zero window is no window");
    }

    #[test]
    fn answers_are_summed_per_person_and_provider_and_survive_a_restart() {
        let root = std::env::temp_dir().join(format!("vr-usage-answers-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let u = Usage::new(&root, &cfg, true);
        assert!(u.answers("sponge").is_null(), "no answers yet: the key is left out of /api/usage");
        let a = parse_usage(&json!({ "prompt_tokens": 1000, "completion_tokens": 20, "prompt_tokens_details": { "cached_tokens": 900 } })).unwrap();
        let b = parse_usage(&json!({ "input_tokens": 100, "output_tokens": 10, "cache_read_input_tokens": 600, "cache_creation_input_tokens": 300 })).unwrap();
        u.note_answer("sponge", "openai", "gpt-x", &a); u.note_answer("sponge", "anthropic", "claude-y", &b); u.note_answer("sponge", "openai", "gpt-x", &a); u.note_answer("other", "openai", "gpt-x", &a);
        let s = u.answers("sponge");
        assert_eq!((s["turns"].as_u64(), s["input"].as_u64(), s["output"].as_u64(), s["cached"].as_u64(), s["written"].as_u64()), (Some(3), Some(300), Some(50), Some(2400), Some(300)));
        assert!((s["hit"].as_f64().unwrap() - 2400.0 / 3000.0).abs() < 1e-9);
        assert_eq!(s["by"]["openai"]["turns"], json!(2)); assert!((s["by"]["openai"]["hit"].as_f64().unwrap() - 0.9).abs() < 1e-9);
        assert_eq!(s["by"]["anthropic"]["written"], json!(300)); assert_eq!(s["by"]["anthropic"]["model"], json!("claude-y"));
        assert_eq!(u.answers("other")["turns"], json!(1));
        let again = Usage::new(&root, &cfg, true);
        assert_eq!(again.answers("sponge")["cached"], json!(2400), "kept in usage.json");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// T-400 (open question 2): a source's 5-hour readings go into the window ledger when they change, from Anthropic's
    /// headers (note_windows) and from the stream's own rate-limit events
    #[test]
    fn window_readings_are_kept_when_they_change() {
        let root = std::env::temp_dir().join(format!("vr-usage-windows-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        // the analysis switch: window readings feed the Claude cache weights, so they are kept only when it is on
        let cfg = pgm_core_internal::config::Config { raw: [("cache".to_string(), json!({ "recordClaude": true }))].into_iter().collect(), port: 0 };
        let u = Usage::new(&root, &cfg, true);
        let resets = now_ms() + 3_600_000;
        let w = |p: f64| json!({ "five_hour": { "utilization": p, "resetsAt": resets, "status": "allowed" } });
        u.note_windows("h:gee/claude", &w(0.40)); u.note_windows("h:gee/claude", &w(0.40)); u.note_windows("h:gee/claude", &w(0.41));
        u.note_event(&json!({ "type": "rate_limit_event", "rate_limit_info": { "rateLimitType": "five_hour", "utilization": 42, "resetsAt": resets, "status": "allowed" } }), "");
        let s = u.window_samples(0);
        assert_eq!(s.iter().map(|x| (x.source.as_str(), (x.utilization * 100.0).round() as u64)).collect::<Vec<_>>(), [("h:gee/claude", 40), ("h:gee/claude", 41), ("hub", 42)], "the same reading twice is one line; 42 is 42 %");
        assert!(s.iter().all(|x| x.resets_at == resets));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// T-448: a source that reports only its weekly window (Claude Code names only the window that binds: Gee's PC
    /// said `seven_day` alone for days) still leaves readings in the window ledger, named by window, and the weights
    /// are fitted from them; an old line without a window still reads as a 5-hour reading.
    #[test]
    fn a_source_reporting_only_its_weekly_window_leaves_readings_the_weights_use() {
        let root = std::env::temp_dir().join(format!("vr-usage-weekly-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: [("cache".to_string(), json!({ "recordClaude": true }))].into_iter().collect(), port: 0 };
        let u = Usage::new(&root, &cfg, true);
        let resets = now_ms() + 3 * 86_400_000;
        // from the relay's headers and from the stream's rate-limit events, the 7-day window only
        u.note_windows("h:gee/claude", &json!({ "seven_day": { "utilization": 0.61, "resetsAt": resets, "status": "allowed" } }));
        u.note_windows("h:gee/claude", &json!({ "seven_day": { "utilization": 0.61, "resetsAt": resets, "status": "allowed" } }));
        u.note_event(&json!({ "type": "rate_limit_event", "rate_limit_info": { "rateLimitType": "seven_day", "utilization": 62, "resetsAt": resets / 1000, "status": "allowed" } }), "h:gee/claude");
        let s = u.window_samples(0);
        assert_eq!(s.iter().map(|x| (x.window.as_str(), (x.utilization * 100.0).round() as u64)).collect::<Vec<_>>(), [("seven_day", 61), ("seven_day", 62)], "{s:?}");
        // the same numbers for the 5-hour window are their own readings (a change of one window is not one of the other)
        u.note_windows("h:gee/claude", &json!({ "five_hour": { "utilization": 0.61, "resetsAt": resets, "status": "allowed" } }));
        assert_eq!(u.window_samples(0).iter().filter(|x| x.window == "five_hour").count(), 1);
        // an old line (5.81.0: no window) is a 5-hour reading
        let old: cachestats::WindowSample = serde_json::from_str(r#"{"at_ms":1,"source":"hub","utilization":0.5,"resets_at":9}"#).unwrap();
        assert_eq!(old.window, "five_hour");
        // the weights from weekly readings alone: 25 readings 10 minutes apart, tokens in between
        let (mut rows, mut samples, mut util) = (vec![], vec![], 0.30f64);
        samples.push(cachestats::WindowSample { at_ms: 0, source: "h:gee/claude".into(), utilization: util, resets_at: 99, window: "seven_day".into() });
        for k in 1..=25u64 {
            let t = LedgerUsage { input: 1_000 * k, output: 50 + 30 * (k % 3), cache_read: 40_000 + 7_000 * (k % 5), cache_write: 2_000 * (k % 4) };
            util += 3e-9 * (t.input as f64 + 0.1 * t.cache_read as f64 + t.cache_write as f64 + 5.0 * t.output as f64);
            rows.push(Row { at_ms: k * 600_000 - 1, person: "gee".into(), session: String::new(), engine: "work-claude".into(), model: String::new(), usage: t, usd: None, source: "h:gee/claude".into() });
            samples.push(cachestats::WindowSample { at_ms: k * 600_000, source: "h:gee/claude".into(), utilization: util, resets_at: 99, window: "seven_day".into() });
        }
        let w = window_weights_json(&rows, &samples, 20);
        assert!(w["intervals"].is_null(), "no 5-hour fit: the old fields are left out: {w}");
        assert_eq!(w["windows"]["seven_day"]["intervals"], json!(25), "{w}");
        assert!((w["windows"]["seven_day"]["read"].as_f64().unwrap() - 0.1).abs() < 1e-6, "{w}");
        assert!(w["windows"]["five_hour"].is_null(), "{w}");
        assert!(window_weights_json(&rows, &[], 20).is_null(), "no readings: null, as before");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// T-400: the ledger fills in from the Work journals once: each message once, the session's harness as its engine,
    /// only from before the ledger's own first line, and never again after the marker.
    #[test]
    fn the_cache_ledger_fills_in_once_from_the_work_journals() {
        let root = std::env::temp_dir().join(format!("vr-usage-backfill-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root);
        let acct = root.join("profiles").join("ann"); std::fs::create_dir_all(acct.join("work-sessions")).unwrap();
        let now = now_ms();
        let ev = |at: u64, id: &str, read: u64| format!("{{\"run\":\"r\",\"n\":1,\"at\":{at},\"ev\":{{\"type\":\"assistant\",\"message\":{{\"id\":\"{id}\",\"model\":\"m\",\"usage\":{{\"input_tokens\":10,\"output_tokens\":5,\"cache_read_input_tokens\":{read},\"cache_creation_input_tokens\":0}}}}}}}}\n");
        let journal = [ev(now - 3_600_000, "m1", 100), ev(now - 3_599_000, "m1", 100), ev(now - 60_000, "m2", 200), format!("{{\"run\":\"r\",\"at\":{},\"user\":\"hi\"}}\n", now - 3_700_000), ev(now - 50 * 86_400_000, "m0", 9)].concat();
        std::fs::write(acct.join("work-sessions").join("s-1.jsonl"), journal).unwrap();
        std::fs::write(acct.join("work-sessions").join("s-1.json"), r#"{"state":{"sessionHarness":"jcode"}}"#).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let u = Usage::new(&root, &cfg, true);
        // a request the live ledger already holds, from 30 s ago: the journal's last request (60 s ago) is older, so it comes in
        u.note_turn(Row { at_ms: now - 30_000, person: "ann".into(), session: "s-1".into(), engine: "work-jcode".into(), model: "m".into(), usage: LedgerUsage { input: 1, ..Default::default() }, usd: None, source: String::new() }, "m3");
        let accounts = vec![("ann".to_string(), acct.clone())];
        assert_eq!(u.backfill(&accounts), 2, "m1 once, m2; not the 50-day-old one, not the user line");
        let rows = u.cache_rows(0, None);
        assert_eq!(rows.iter().map(|r| r.usage.cache_read).collect::<Vec<_>>(), [100, 200, 0], "in time order, before the live line");
        assert!(rows.iter().all(|r| r.engine == "work-jcode" && r.person == "ann" && r.session == "s-1"));
        assert_eq!(u.backfill(&accounts), 0, "once only");
        assert_eq!(u.cache_rows(0, None).len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// T-400: every answer goes into the cache ledger once (a message repeated on its content blocks is one request);
    /// a person sees their own requests, an admin the team's, and lines past 40 days are gone after a restart.
    #[test]
    fn the_cache_ledger_counts_each_request_once_and_shows_each_person_their_own() {
        let root = std::env::temp_dir().join(format!("vr-usage-ledger-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let old = Row { at_ms: now_ms() - 41 * 86_400_000, person: "ann".into(), engine: "hub".into(), usage: LedgerUsage { input: 1, ..Default::default() }, ..Default::default() };
        std::fs::write(root.join("cache-ledger.jsonl"), format!("{}\nnot json\n", serde_json::to_string(&old).unwrap())).unwrap();
        let u = Usage::new(&root, &cfg, true);
        assert!(u.cache_rows(0, None).is_empty(), "the 41-day-old line and the broken one were pruned at start");
        let w = |at: u64, write: u64, read: u64| Row { at_ms: at, person: "sponge".into(), session: "s1".into(), engine: "work-jcode".into(), model: "deepseek/deepseek-v4.1-flash-1017".into(), usage: LedgerUsage { input: 10, output: 5, cache_read: read, cache_write: write }, usd: None, source: String::new() };
        let now = now_ms();
        u.note_turn(w(now - 900_000, 40_000, 0), "m1"); u.note_turn(w(now - 899_000, 40_000, 0), "m1"); // the same message again: once
        u.note_turn(w(now - 60_000, 0, 40_000), "m2");
        u.note_turn(Row { usage: LedgerUsage::default(), ..w(now, 0, 0) }, "m3"); // no tokens: left out
        // a Claude Code run is not recorded (5.98.0); a row the ledger already holds is history, shown only when asked
        u.note_turn(Row { engine: "work-claude".into(), ..w(now - 30_000, 1_000, 0) }, "m4");
        use std::io::Write;
        let old_claude = Row { at_ms: now - 20_000, person: "sponge".into(), session: "s1".into(), engine: "work-claude".into(), model: "claude-opus-5-5".into(), usage: LedgerUsage { input: 10, output: 5, cache_read: 200_000, cache_write: 0 }, usd: None, source: "h:gee/claude".into() };
        std::fs::OpenOptions::new().append(true).open(root.join("cache-ledger.jsonl")).unwrap().write_all(format!("{}\n", serde_json::to_string(&old_claude).unwrap()).as_bytes()).unwrap();
        u.note_answer("mills", "openrouter", "deepseek/deepseek-chat", &LedgerUsage { input: 100, output: 10, cache_read: 900, cache_write: 0 });
        let mine = cache_stats(&u, "sponge", false, true, "engine", 7, false);
        assert_eq!((mine["team"].as_bool(), mine["all"]["turns"].as_u64(), mine["all"]["sessions"].as_u64()), (Some(false), Some(2), Some(1)), "{mine}");
        assert_eq!(mine["all"]["expiries"], json!(1), "14 minutes between the two requests: the cache had expired");
        assert_eq!(mine["groups"][0]["key"], json!("work-jcode"));
        assert!((mine["groups"]).as_array().unwrap().iter().all(|g| g["key"] != json!("work-claude")), "Claude Code is left out: {mine}");
        let team = cache_stats(&u, "sponge", true, true, "person", 7, false);
        assert_eq!(team["all"]["turns"], json!(3));
        let people: Vec<&str> = team["groups"].as_array().unwrap().iter().filter_map(|g| g["key"].as_str()).collect();
        assert!(people.contains(&"mills") && people.contains(&"sponge"), "{team}");
        // the analysis view (?claude=1): the Claude rows still in the ledger are counted, and the Claude weight fit runs
        let all = cache_stats(&u, "sponge", true, true, "engine", 7, true);
        assert_eq!(all["all"]["turns"], json!(4), "the historical Claude row is counted in the analysis view: {all}");
        assert!(all["groups"].as_array().unwrap().iter().any(|g| g["key"] == json!("work-claude")), "{all}");
        assert_eq!(cache_stats(&u, "mills", false, false, "nonsense", 0, false)["by"], json!("engine"), "an unknown grouping is the engine; days clamp to at least 1");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 5.98.0 (Sponge, 2026-12-13): the cache hit stuff stays on the jcode / OpenRouter part. A Claude subscription run
    /// (Claude Code's work-claude / host-claude, Unity's claude-cli) writes no cache row and no window reading unless
    /// `cache.recordClaude` turns the analysis back on; a jcode run always does.
    #[test]
    fn claude_subscription_runs_are_not_part_of_the_cache_ledger_unless_asked() {
        let root = std::env::temp_dir().join(format!("vr-usage-claude-off-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        assert!(claude_engine("work-claude") && claude_engine("host-claude") && claude_engine("claude-cli"));
        assert!(!claude_engine("work-jcode") && !claude_engine("openrouter") && !claude_engine("gateway") && !claude_engine("ollama"));
        let off = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let u = Usage::new(&root, &off, true);
        let now = now_ms();
        let row = |engine: &str| Row { at_ms: now - 1_000, person: "ann".into(), session: "s1".into(), engine: engine.into(), model: "m".into(), usage: LedgerUsage { input: 10, output: 5, cache_read: 1_000, cache_write: 0 }, usd: None, source: String::new() };
        u.note_turn(row("work-claude"), "c1"); u.note_turn(row("host-claude"), "c2");
        assert!(u.cache_rows(0, None).is_empty(), "no Claude row is written");
        u.note_turn(row("work-jcode"), "j1");
        assert_eq!(u.cache_rows(0, None).len(), 1, "a jcode run is written");
        u.note_windows("h:gee/claude", &json!({ "five_hour": { "utilization": 0.5, "resetsAt": now + 3_600_000, "status": "allowed" } }));
        assert_eq!(u.window_samples(0).len(), 1, "a window reading is still kept for a Claude source: it is what the fit needs (T-448, R710), and it costs no tokens");
        // the analysis switch brings the cache rows back, for the data Sponge asked us to look at
        let root2 = std::env::temp_dir().join(format!("vr-usage-claude-on-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root2); std::fs::create_dir_all(&root2).unwrap();
        let on = pgm_core_internal::config::Config { raw: [("cache".to_string(), json!({ "recordClaude": true }))].into_iter().collect(), port: 0 };
        let v = Usage::new(&root2, &on, true);
        v.note_turn(row("work-claude"), "c1");
        assert_eq!(v.cache_rows(0, None).len(), 1, "cache.recordClaude: the analysis rows are written again");
        let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(&root2);
    }

    // T-446: Jcode PGM's own record of its turns through VibeRoller: kept for the signed-in person (never a name in the
    // body), only within the ledger's window, numbers only, and summed overall, per sub-provider and per model
    #[test]
    fn client_turns_count_for_the_person_signed_in_and_are_summed_per_sub_provider() {
        let root = std::env::temp_dir().join(format!("pgm-usage-client-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&root).unwrap();
        let cfg = pgm_core_internal::config::Config { raw: Default::default(), port: 0 };
        let u = Usage::new(&root, &cfg, true);
        let now = now_ms();
        let turns = json!([
            { "atMs": now - 1000, "person": "someone-else", "session": "s1", "model": "qwen3-coder", "sub": "gee", "input": 100, "output": 20, "cacheRead": 900, "cacheWrite": 0, "shapedOriginal": 5000, "shapedTokens": 1000, "shapedTools": 2, "stashed": 1, "prompt": "never kept" },
            { "atMs": now - 500, "session": "s1", "model": "qwen3-coder", "sub": "sponge", "input": 300, "output": 10, "cacheRead": 0, "cacheWrite": 700 },
            { "atMs": now - 50 * 86_400_000, "model": "too-old" },
            { "atMs": now + 3_600_000, "model": "in-the-future" }
        ]);
        assert_eq!(u.note_client_turns("sponge", &turns), 2);
        let rows = u.client_rows(0, Some("sponge"));
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.person == "sponge"), "the body's person is ignored");
        assert!(!std::fs::read_to_string(root.join("client-ledger.jsonl")).unwrap().contains("never kept"), "no content is stored");
        let s = client_summary(&rows);
        assert_eq!(s["all"]["turns"], 2);
        assert_eq!(s["all"]["savedTokens"], 4000);
        assert!((s["all"]["hitRatio"].as_f64().unwrap() - 900.0 / 2000.0).abs() < 1e-9);
        let gee = s["bySub"].as_array().unwrap().iter().find(|g| g["key"] == "gee").unwrap();
        assert_eq!(gee["stats"]["stashed"], 1);
        assert!(u.client_rows(0, Some("other")).is_empty());
        assert_eq!(u.note_client_turns("sponge", &json!("not a list")), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
