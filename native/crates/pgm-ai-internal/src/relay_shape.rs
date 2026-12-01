//! Tool output shaped on the relay (item 11 of the 5.87.0 review; plans/context-caching-report.md § 5, "Shaping for Claude
//! Code"). A Work run on a host's Claude reaches Anthropic through this hub (`/llm/<token>` or `/llm-relay`): its Claude
//! Code sends the whole conversation on every step, tool results included, as they came out. Jcode PGM shapes a tool's
//! output before it enters the context; here the same shaper (`pgm_context_internal::shape`, unchanged: the library law)
//! runs on the request on its way out.
//!
//! The rules it keeps:
//! - **Cache-safe.** Only the tool results of the request's newest message are shaped, the first time they are seen. What
//!   came out is remembered (per account, on disk, keyed by the tool call's id and the raw text), and every later request
//!   that carries the same block gets exactly those bytes again. A block first sent as it was (shaping off then, or too
//!   short) is never shaped later. Nothing else in the request is touched, and a request with nothing to change goes out
//!   byte for byte as it came (it is not even re-serialized), so turn N's bytes are the start of turn N+1's.
//! - **Deterministic.** A stash handle is named after the block (`stash-<hash>-<turn>-1`), so a retry, or the same block
//!   after a hub restart with its memory gone, names the same handle.
//! - **Lossless where it matters.** An error result (`is_error`) and an output under [`MIN_BYTES`] are never touched;
//!   images and other non-text parts neither. What the shaper folds or cuts is stashed first (as in Jcode PGM), and the
//!   team tool `context_fetch` brings any lines back. A `context_fetch` result is never shaped again.
//! - **A switch.** Config `work.shapeToolOutput` (true / false); without it, on for the dev instance only ([`enabled`]).
//! - **Measured.** Each request that shaped something adds a line to `shape-ledger.jsonl` (bytes and tokens before and
//!   after), summed in `/api/cache-stats` as `shaping`.
use pgm_context_internal::shape::{Limits, SeenEntry, Shaper, ShaperState};
use pgm_context_internal::tokens::{Counter, Estimator};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// A tool output shorter than this (bytes) is never shaped: there is little to gain and every byte of it may matter.
pub const MIN_BYTES: usize = 2_000;
/// How long a remembered block is kept (a conversation resumed later than this pays one cache write for it).
const MEMO_DAYS: u64 = 3;
/// How long a stashed output stays fetchable.
const STASH_DAYS: u64 = 7;

/// Whether the relay shapes tool output: config `work.shapeToolOutput` when it says true or false, else on for the dev
/// instance (`"instance": "dev"`) and off everywhere else (live waits for Sponge's word).
pub fn enabled(work: Option<&Value>, instance: Option<&Value>) -> bool {
    match work.and_then(|w| w.get("shapeToolOutput")).and_then(Value::as_bool) {
        Some(b) => b,
        None => instance.and_then(Value::as_str).map(|s| s.trim().eq_ignore_ascii_case("dev")).unwrap_or(false),
    }
}

/// What shaping one request did. `blocks` = tool results shaped for the first time in this request (their bytes and
/// tokens before and after); `reused` = earlier blocks sent again as they were shaped then.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub blocks: u64,
    pub reused: u64,
    pub raw_bytes: u64,
    pub shaped_bytes: u64,
    pub raw_tokens: u64,
    pub shaped_tokens: u64,
    pub stashed: u64,
    /// Which passes ran ("clean", "fold", "cargo", "cap", "unchanged", ...), counted over the new blocks.
    #[serde(default)]
    pub passes: BTreeMap<String, u64>,
}

/// The remembered blocks of one account: memo key → the text sent. `fresh` = what was added by the last call (to append
/// to the file).
#[derive(Default)]
pub struct Memo { map: HashMap<String, String>, fresh: Vec<(String, String)> }
impl Memo {
    pub fn get(&self, k: &str) -> Option<&String> { self.map.get(k) }
    fn put(&mut self, k: String, v: String) { self.fresh.push((k.clone(), v.clone())); self.map.insert(k, v); }
    pub fn len(&self) -> usize { self.map.len() }
    pub fn is_empty(&self) -> bool { self.map.is_empty() }
}

fn memo_key(tool_use_id: &str, part: usize, raw: &str) -> String {
    let mut b = Vec::with_capacity(raw.len() + tool_use_id.len() + 8);
    b.extend_from_slice(tool_use_id.as_bytes()); b.push(0); b.extend_from_slice(part.to_string().as_bytes()); b.push(0); b.extend_from_slice(raw.as_bytes());
    pgm_core_internal::crypto::sha256_hex(&b)[..32].to_string()
}

/// What the shaper keys a repeat on, from the tool call that made the result: a file read by its path (and range), a
/// command by its text, anything else by its name and input.
fn key_of(name: &str, input: &Value) -> String {
    let n = name.to_ascii_lowercase();
    let st = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if n == "read" || n.ends_with("__read") || n.ends_with("_read") {
        let p = if st("file_path").is_empty() { st("path") } else { st("file_path") };
        let range = match (input.get("offset"), input.get("limit")) { (None, None) => String::new(), (o, l) => format!("#{}+{}", o.map(|v| v.to_string()).unwrap_or_default(), l.map(|v| v.to_string()).unwrap_or_default()) };
        return format!("read:{p}{range}");
    }
    if n == "bash" || n.ends_with("__shell_run") { let c = if st("command").is_empty() { st("cmd") } else { st("command") }; return format!("bash:{c}"); }
    let mut s = serde_json::to_string(input).unwrap_or_default();
    if s.len() > 300 { let mut i = 300; while !s.is_char_boundary(i) { i -= 1; } s.truncate(i); }
    format!("{n}:{s}")
}

/// The text parts of a tool result: (index, text). `content` is a string (part 0) or a list of blocks (each text block).
fn text_parts(block: &Value) -> Vec<(usize, String)> {
    match block.get("content") {
        Some(Value::String(s)) => vec![(0, s.clone())],
        Some(Value::Array(a)) => a.iter().enumerate().filter(|(_, b)| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|(i, b)| b.get("text").and_then(Value::as_str).map(|t| (i, t.to_string()))).collect(),
        _ => vec![],
    }
}
fn set_part(block: &mut Value, part: usize, text: String) {
    match block.get_mut("content") {
        Some(c @ Value::String(_)) => *c = Value::String(text),
        Some(Value::Array(a)) => { if let Some(b) = a.get_mut(part) { b["text"] = Value::String(text); } }
        _ => {}
    }
}

/// Shape one Anthropic Messages request body. Returns the new body (None: nothing changed, send the original bytes) and
/// what was done. `stash` = where whole outputs are kept (None: the lossy passes are skipped, as in the library).
pub fn shape_request(body: &[u8], memo: &mut Memo, stash: Option<&Path>) -> (Option<Vec<u8>>, Stats) {
    let mut st = Stats::default();
    let Ok(mut req) = serde_json::from_slice::<Value>(body) else { return (None, st) };
    let Some(msgs) = req.get("messages").and_then(Value::as_array) else { return (None, st) };
    // the tool calls, by id: their name and input (for the shaper's kind and repeat key)
    let mut calls: HashMap<String, (String, Value)> = HashMap::new();
    for m in msgs {
        if m.get("role").and_then(Value::as_str) != Some("assistant") { continue; }
        for b in m.get("content").and_then(Value::as_array).into_iter().flatten() {
            if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                if let Some(id) = b.get("id").and_then(Value::as_str) { calls.insert(id.to_string(), (b.get("name").and_then(Value::as_str).unwrap_or("").to_string(), b.get("input").cloned().unwrap_or(Value::Null))); }
            }
        }
    }
    let last = msgs.len().saturating_sub(1);
    let newest_is_user = msgs.last().and_then(|m| m.get("role")).and_then(Value::as_str) == Some("user");
    // what earlier results the model already has in this very request (an unchanged re-read refers to it)
    let mut seen: BTreeMap<String, SeenEntry> = BTreeMap::new();
    for (i, m) in msgs.iter().enumerate().take(last) {
        if m.get("role").and_then(Value::as_str) != Some("user") { continue; }
        for b in m.get("content").and_then(Value::as_array).into_iter().flatten() {
            if b.get("type").and_then(Value::as_str) != Some("tool_result") || b.get("is_error").and_then(Value::as_bool) == Some(true) { continue; }
            let Some((name, input)) = b.get("tool_use_id").and_then(Value::as_str).and_then(|id| calls.get(id)) else { continue };
            let parts = text_parts(b);
            if parts.len() != 1 { continue; }
            let k = key_of(name, input);
            let h = pgm_context_internal::short_hash(&Shaper::fold(&Shaper::clean(&parts[0].1), Limits::default().fold_at));
            seen.insert(k.clone(), SeenEntry { key: k, hash: h, turn: i });
        }
    }
    let state = ShaperState { seen: seen.into_values().collect(), next_handle: 1 };
    let counter = Estimator::anthropic();
    let mut changed = false;
    let msgs = req.get_mut("messages").and_then(Value::as_array_mut).expect("checked above");
    for (i, m) in msgs.iter_mut().enumerate() {
        if m.get("role").and_then(Value::as_str) != Some("user") { continue; }
        let Some(blocks) = m.get_mut("content").and_then(Value::as_array_mut) else { continue };
        for b in blocks.iter_mut() {
            if b.get("type").and_then(Value::as_str) != Some("tool_result") { continue; }
            let id = b.get("tool_use_id").and_then(Value::as_str).unwrap_or("").to_string();
            let is_error = b.get("is_error").and_then(Value::as_bool) == Some(true);
            for (p, raw) in text_parts(b) {
                let k = memo_key(&id, p, &raw);
                if let Some(sent) = memo.get(&k) { set_part(b, p, sent.clone()); st.reused += 1; changed = true; continue; }
                // only the newest message's results, the first time: never an error, a short output or a fetched stash
                if i != last || !newest_is_user || is_error || raw.len() < MIN_BYTES || id.is_empty() { continue; }
                let (name, input) = calls.get(&id).cloned().unwrap_or_default();
                if name.to_ascii_lowercase().contains("context_fetch") { continue; }
                let mut sh = Shaper::new(Limits::default(), stash).with_handle_prefix(&k[..12]);
                sh.restore(state.clone());
                let out = sh.shape_tool(&name.to_ascii_lowercase(), Some(&key_of(&name, &input)), &raw, i);
                if out.text.len() >= raw.len() { continue; }
                st.blocks += 1;
                st.raw_bytes += raw.len() as u64; st.shaped_bytes += out.text.len() as u64;
                st.raw_tokens += counter.count(&raw) as u64; st.shaped_tokens += counter.count(&out.text) as u64;
                if out.stashed.is_some() { st.stashed += 1; }
                for ps in &out.passes { *st.passes.entry(ps.to_string()).or_default() += 1; }
                memo.put(k, out.text.clone());
                set_part(b, p, out.text);
                changed = true;
            }
        }
    }
    if !changed { return (None, st); }
    (serde_json::to_vec(&req).ok(), st)
}

/// One account's memo, loaded once from `<dir>/memo.jsonl` (lines `{k, v, at}`; older than [`MEMO_DAYS`] dropped, and
/// stashes older than [`STASH_DAYS`] removed, at that load).
fn stores() -> &'static Mutex<HashMap<PathBuf, Memo>> { static S: OnceLock<Mutex<HashMap<PathBuf, Memo>>> = OnceLock::new(); S.get_or_init(|| Mutex::new(HashMap::new())) }

fn load(dir: &Path) -> Memo {
    let now = pgm_core_internal::now_ms();
    let f = dir.join("memo.jsonl");
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    let mut m = Memo::default();
    let (mut kept, mut total) = (vec![], 0usize);
    for l in text.lines() {
        total += 1;
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if v["at"].as_u64().unwrap_or(0) + MEMO_DAYS * 86_400_000 < now { continue; }
        if let (Some(k), Some(t)) = (v["k"].as_str(), v["v"].as_str()) { m.map.insert(k.to_string(), t.to_string()); kept.push(l); }
    }
    if kept.len() < total { let tmp = f.with_extension("jsonl.tmp"); if std::fs::write(&tmp, kept.iter().map(|l| format!("{l}\n")).collect::<String>()).is_ok() { let _ = std::fs::rename(&tmp, &f); } }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let old = e.metadata().ok().and_then(|md| md.modified().ok()).and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() > STASH_DAYS * 86_400).unwrap_or(false);
            if n.starts_with("stash-") && n.ends_with(".txt") && old { let _ = std::fs::remove_file(e.path()); }
        }
    }
    m
}

/// Shape a request for the account whose folder for this is `dir` (`<account>/context-stash`): its memo is loaded once,
/// what this request adds is appended to the file.
pub fn apply(dir: &Path, body: &[u8]) -> (Option<Vec<u8>>, Stats) {
    let mut all = stores().lock().unwrap_or_else(|e| e.into_inner());
    if !all.contains_key(dir) { let m = load(dir); all.insert(dir.to_path_buf(), m); }
    let memo = all.get_mut(dir).expect("inserted");
    // the folder holds tool output: only the hub's own user may open it (the stashes are written into it while shaping)
    if !dir.exists() { let _ = pgm_core_internal::fs::private_dir(dir); }
    let out = shape_request(body, memo, Some(dir));
    if !memo.fresh.is_empty() {
        let now = pgm_core_internal::now_ms();
        let lines: String = memo.fresh.drain(..).filter_map(|(k, v)| serde_json::to_string(&serde_json::json!({ "k": k, "v": v, "at": now })).ok()).map(|l| l + "\n").collect();
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("memo.jsonl")) { let _ = f.write_all(lines.as_bytes()); }
    }
    out
}

/// The team tool `context_fetch`: lines `from..=to` (1-based) of a stashed output in `dir`, at most 2 000 lines and
/// 100 000 bytes at once. None when there is no such stash.
pub fn fetch(dir: &Path, id: &str, from: usize, to: usize) -> Option<Value> {
    let from = from.max(1);
    let to = to.max(from).min(from + 1_999);
    let mut text = Shaper::new(Limits::default(), Some(dir)).fetch(id, from, to)?;
    let total = std::fs::read_to_string(dir.join(format!("{id}.txt"))).map(|t| t.lines().count()).unwrap_or(0);
    let cut = text.len() > 100_000;
    if cut { let mut i = 100_000; while !text.is_char_boundary(i) { i -= 1; } text.truncate(i); }
    Some(serde_json::json!({ "id": id, "from": from, "to": to.min(total.max(from)), "lines": total, "text": text, "cut": cut }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("vr-relay-shape-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); d }

    fn build_log() -> String {
        let mut s = String::from("\x1b[1m   Compiling\x1b[0m start v0.1.0\n");
        for i in 0..300 { s.push_str(&format!("   Compiling crate{i} v1.{i}.0\n")); }
        s.push_str("error[E0308]: mismatched types\n  --> src/main.rs:17:20\n\nerror: could not compile `app` (bin \"app\") due to 1 previous error\n");
        s
    }
    fn read_out() -> String { (1..=1500).map(|i| format!("{i:>6}\tlet value_{i} = {i}; // a line of a big file, long enough to count\n")).collect() }
    fn turn1() -> Value {
        json!({ "model": "claude-haiku-5-5", "max_tokens": 50, "system": [{ "type": "text", "text": "sys" }], "messages": [
            { "role": "user", "content": "build it ünïcode ✓" },
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "t_a", "name": "Bash", "input": { "command": "cargo build", "timeout": 1.5 } }, { "type": "tool_use", "id": "t_b", "name": "Bash", "input": { "command": "cat x" } }, { "type": "tool_use", "id": "t_c", "name": "Bash", "input": { "command": "echo hi" } }] },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t_a", "content": build_log() }, { "type": "tool_result", "tool_use_id": "t_b", "content": "Error: no such file\n".repeat(400), "is_error": true }, { "type": "tool_result", "tool_use_id": "t_c", "content": "hi\n" }] }] })
    }
    fn turn2() -> Value {
        let mut t = turn1();
        let m = t["messages"].as_array_mut().unwrap();
        m.push(json!({ "role": "assistant", "content": [{ "type": "text", "text": "reading" }, { "type": "tool_use", "id": "t_d", "name": "Read", "input": { "file_path": "/w/big.rs" } }] }));
        m.push(json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t_d", "content": [{ "type": "text", "text": read_out(), "cache_control": { "type": "ephemeral" } }] }] }));
        t
    }
    fn bytes(v: &Value) -> Vec<u8> { serde_json::to_vec(v).unwrap() }
    fn result<'a>(v: &'a Value, id: &str) -> &'a Value { v["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_array()).flatten().find(|b| b["tool_use_id"] == json!(id)).unwrap() }
    /// everything up to the messages array's end: what the next turn must start with
    fn prefix(b: &[u8]) -> &[u8] { &b[..b.iter().rposition(|c| *c == b']').unwrap()] }

    #[test]
    fn the_switch_is_on_for_dev_and_off_on_live_unless_config_says() {
        assert!(enabled(None, Some(&json!("dev"))));
        assert!(enabled(None, Some(&json!(" Dev "))));
        assert!(!enabled(None, Some(&json!("live"))));
        assert!(!enabled(None, None));
        assert!(!enabled(Some(&json!({ "shapeToolOutput": false })), Some(&json!("dev"))));
        assert!(enabled(Some(&json!({ "shapeToolOutput": true })), None));
        assert!(!enabled(Some(&json!({ "other": 1 })), None));
    }

    #[test]
    fn the_newest_build_log_is_folded_and_stashed_and_errors_and_short_outputs_stay() {
        let dir = tmp("first");
        let mut memo = Memo::default();
        let (out, st) = shape_request(&bytes(&turn1()), &mut memo, Some(&dir));
        let v: Value = serde_json::from_slice(&out.expect("changed")).unwrap();
        let a = result(&v, "t_a")["content"].as_str().unwrap();
        assert!(a.contains("[compiled 301 crates]") && a.contains("error[E0308]: mismatched types") && !a.contains('\x1b'), "{a}");
        let h = regex::Regex::new(r#"context_fetch\("(stash-[0-9a-f]{12}-2-1)""#).unwrap().captures(a).expect("a handle")[1].to_string();
        assert_eq!(result(&v, "t_b")["content"], json!("Error: no such file\n".repeat(400)), "an error is never touched");
        assert_eq!(result(&v, "t_b")["is_error"], json!(true));
        assert_eq!(result(&v, "t_c")["content"], json!("hi\n"), "a short output is never touched");
        assert_eq!((st.blocks, st.reused, st.stashed), (1, 0, 1));
        assert!(st.raw_bytes as usize == build_log().len() && st.shaped_bytes as usize == a.len() && st.raw_tokens > st.shaped_tokens * 5, "{st:?}");
        assert_eq!(st.passes.get("cargo"), Some(&1));
        // the whole output comes back by its handle
        let f = fetch(&dir, &h, 3, 4).unwrap();
        assert_eq!(f["text"], json!("   Compiling crate1 v1.1.0\n   Compiling crate2 v1.2.0"));
        assert_eq!(f["lines"], json!(305));
        assert!(fetch(&dir, "../memo", 1, 2).is_none() && fetch(&dir, "stash-nope", 1, 2).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn turn_n_is_the_byte_exact_start_of_turn_n_plus_1_and_a_retry_is_identical() {
        let dir = tmp("prefix");
        let mut memo = Memo::default();
        let (o1, _) = shape_request(&bytes(&turn1()), &mut memo, Some(&dir));
        let o1 = o1.unwrap();
        let (o2, st2) = shape_request(&bytes(&turn2()), &mut memo, Some(&dir));
        let o2 = o2.unwrap();
        assert!(o2.starts_with(prefix(&o1)), "turn 1's bytes start turn 2");
        assert_eq!((st2.blocks, st2.reused), (1, 1), "the build log is reused, the read is new: {st2:?}");
        let v2: Value = serde_json::from_slice(&o2).unwrap();
        let d = &result(&v2, "t_d")["content"][0];
        assert!(d["text"].as_str().unwrap().len() < read_out().len() / 2 && d["text"].as_str().unwrap().contains("context_fetch(\"stash-"));
        assert_eq!(d["cache_control"], json!({ "type": "ephemeral" }), "the cache marker stays");
        let (o3, st3) = shape_request(&bytes(&turn2()), &mut memo, Some(&dir));
        assert_eq!(o3.unwrap(), o2, "a retry is the same bytes");
        assert_eq!((st3.blocks, st3.reused), (0, 2));
        // a turn 3 that adds a short result: turn 2's bytes start it
        let mut t3 = turn2();
        t3["messages"].as_array_mut().unwrap().push(json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "t_e", "name": "Bash", "input": { "command": "ls" } }] }));
        t3["messages"].as_array_mut().unwrap().push(json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t_e", "content": "a\nb\n" }] }));
        let (o4, _) = shape_request(&bytes(&t3), &mut memo, Some(&dir));
        assert!(o4.unwrap().starts_with(prefix(&o2)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_block_first_sent_as_it_was_is_never_shaped_later_and_nothing_to_do_means_the_same_bytes() {
        let dir = tmp("late");
        // shaping switched on in the middle: turn 1 went out raw; with an empty memo turn 2 leaves the build log as it was
        let mut memo = Memo::default();
        let raw2 = bytes(&turn2());
        let (o2, st) = shape_request(&raw2, &mut memo, Some(&dir));
        let o2 = o2.unwrap();
        assert!(o2.starts_with(prefix(&bytes(&turn1()))), "the earlier blocks are sent as they were sent before");
        assert_eq!((st.blocks, st.reused), (1, 0));
        // nothing to shape: the original bytes go (None), not a re-serialization
        let short = json!({ "model": "m", "messages": [{ "role": "user", "content": "hello" }] });
        assert_eq!(shape_request(&bytes(&short), &mut Memo::default(), Some(&dir)).0, None);
        assert_eq!(shape_request(b"not json", &mut Memo::default(), Some(&dir)).0, None);
        assert_eq!(shape_request(br#"{"model":"m"}"#, &mut Memo::default(), Some(&dir)).0, None);
        // the newest message is the assistant's (a prefill): nothing new is shaped
        let mut pre = turn1(); pre["messages"].as_array_mut().unwrap().push(json!({ "role": "assistant", "content": "ok" }));
        assert_eq!(shape_request(&bytes(&pre), &mut Memo::default(), Some(&dir)).0, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_body_as_claude_code_writes_it_survives_a_round_trip_byte_for_byte() {
        // key order, unicode, escapes, floats and integers as JSON.stringify writes them
        let body = r#"{"model":"claude-opus-5-5","max_tokens":32000,"temperature":1,"top_p":0.7,"system":[{"type":"text","text":"You are Claude Code \u001b \"quoted\" \\ / ✓ 日本","cache_control":{"type":"ephemeral"}}],"tools":[{"name":"Bash","input_schema":{"type":"object","required":["command"],"properties":{"timeout":{"type":"number"},"command":{"type":"string"}}}}],"messages":[{"role":"user","content":"line\nnext\ttab ü"}],"metadata":{"user_id":"x"},"stream":true}"#;
        let v: Value = serde_json::from_str(body).unwrap();
        assert_eq!(String::from_utf8(serde_json::to_vec(&v).unwrap()).unwrap(), body);
    }

    #[test]
    fn an_unchanged_re_read_in_the_same_request_becomes_a_reference() {
        let dir = tmp("reread");
        let mut t = turn2();
        let m = t["messages"].as_array_mut().unwrap();
        m.push(json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "t_f", "name": "Read", "input": { "file_path": "/w/big.rs" } }] }));
        m.push(json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t_f", "content": read_out() }] }));
        let mut memo = Memo::default();
        let (o, st) = shape_request(&bytes(&t), &mut memo, Some(&dir));
        let v: Value = serde_json::from_slice(&o.unwrap()).unwrap();
        let f = result(&v, "t_f")["content"].as_str().unwrap();
        assert!(f.starts_with("[unchanged since turn 4: read:/w/big.rs") && f.contains("it is already in the conversation"), "{f}");
        assert_eq!(st.passes.get("unchanged"), Some(&1));
        // the earlier read in this request is NOT shaped now (it was sent before): only the newest message is
        assert_eq!(result(&v, "t_d")["content"][0]["text"], json!(read_out()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fetched_stash_is_not_shaped_again_and_the_memo_survives_a_restart() {
        let dir = tmp("restart");
        let big = "some fetched line that is long enough\n".repeat(2000);
        let t = json!({ "model": "m", "messages": [{ "role": "user", "content": "x" }, { "role": "assistant", "content": [{ "type": "tool_use", "id": "t_g", "name": "mcp__team__context_fetch", "input": { "id": "stash-x" } }] },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t_g", "content": big }] }] });
        assert_eq!(apply(&dir, &bytes(&t)).0, None);
        // a hub restart: the memo is read back from the file, and turn 2 starts with turn 1's bytes
        let (o1, _) = apply(&dir, &bytes(&turn1()));
        stores().lock().unwrap().remove(&dir);
        let (o2, st) = apply(&dir, &bytes(&turn2()));
        assert!(o2.unwrap().starts_with(prefix(&o1.unwrap())));
        assert_eq!(st.reused, 1);
        assert!(std::fs::read_to_string(dir.join("memo.jsonl")).unwrap().lines().count() == 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
