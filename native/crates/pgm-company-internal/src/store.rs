//! The files under `<root>/.company/` (spec "Files"): `company.json`, `agents/<name>.json`, `issues/<id>.json`,
//! `approvals/a<n>.json`, `routines/rt<n>.json`, the journals `costs.jsonl` and `activity.jsonl` (one JSON line per
//! event, append-only), and the local state git ignores (`.company/.gitignore`, written when the company is made):
//! `runs/r<n>.json` with its `runs/r<n>.ndjson` stream, `queue.json` (the wake queue per agent) and `warned.json` (the
//! budget warnings already given, `<scope>:<YYYY-MM>`). Every record is a `serde_json::Value` with its key order kept,
//! so unknown fields survive a read and a write; every write goes through a temporary file and a rename. The counters
//! for ids live in `company.json` (`counters: { issue, run, approval, routine }`). Round 2 adds `questions/q<n>.json`
//! (counter `question`, made on first use) and the chat with the orchestrator, `chat.jsonl` (one message per line,
//! counter `message`; a read keeps the last [`CHAT_KEEP`]), and wakes that carry a question or a message id.
use crate::model::check_id;
use pgm_core_internal::{now_ms, Error, Result};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The folder the company lives in, under the project root.
pub const DIR: &str = ".company";
/// What `.company/.gitignore` says: the run records, the wake queue and the warning marks are this machine's.
pub const GITIGNORE: &str = "runs/\nqueue.json\nwarned.json\n";

/// A read of the chat keeps at most this many of the last messages (the file itself may be longer).
pub const CHAT_KEEP: usize = 400;

/// The files of one company folder.
#[derive(Debug, Clone)]
pub struct Store { pub root: PathBuf }

/// The UTC month of a time in ms since 1970, as `YYYY-MM`.
pub fn month_of(ms: u64) -> String {
    let (y, m, _) = pgm_core_internal::time::civil((ms / 1000 / 86400) as i64);
    format!("{y:04}-{m:02}")
}

/// The UTC date of a time in ms since 1970, as `YYYY-MM-DD`.
pub fn date_of(ms: u64) -> String { pgm_core_internal::time::iso_at(ms as i64).chars().take(10).collect() }

/// Days since 1970-01-01 of a civil date (the inverse of `pgm_core_internal::time::civil`).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m as i64 - 3 } else { m as i64 + 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// How many days a month has.
pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, _ => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 } }
}

fn io(what: &str, p: &Path, e: impl std::fmt::Display) -> Error { Error::status(500, format!("{what} {}: {e}", p.display())) }

/// A JSON file (None when missing, empty or not JSON: a broken record is left where it is and reported by the caller).
pub fn read_json(p: &Path) -> Option<Value> {
    let t = std::fs::read_to_string(p).ok()?;
    if t.trim().is_empty() { return None; }
    serde_json::from_str(&t).ok()
}

/// Writes a JSON file atomically (a temporary file next to it, then a rename), pretty, the folder made.
pub fn write_json(p: &Path, v: &Value) -> Result<()> {
    if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| io("the folder cannot be made for", p, e))?; }
    let tmp = p.with_file_name(format!("{}.tmp-{}", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), std::process::id()));
    let mut text = serde_json::to_string_pretty(v).map_err(|e| io("cannot be written as JSON:", p, e))?;
    text.push('\n');
    std::fs::write(&tmp, text).map_err(|e| io("cannot be written:", p, e))?;
    std::fs::rename(&tmp, p).map_err(|e| { let _ = std::fs::remove_file(&tmp); io("cannot be written:", p, e) })
}

/// Appends one JSON line to a journal (the folder made).
pub fn append_line(p: &Path, v: &Value) -> Result<()> {
    if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| io("the folder cannot be made for", p, e))?; }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).map_err(|e| io("cannot be opened:", p, e))?;
    let mut b = serde_json::to_vec(v).map_err(|e| io("cannot be written as JSON:", p, e))?;
    b.push(b'\n');
    f.write_all(&b).map_err(|e| io("cannot be appended to:", p, e))
}

/// The lines of a journal, oldest first (a torn last line is left out).
pub fn read_lines(p: &Path) -> Vec<Value> { pgm_core_internal::store::read_lines(p) }

fn every_json(dir: &Path) -> Vec<Value> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<Value> = rd.flatten().filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json")).filter_map(|e| read_json(&e.path())).collect();
    out.sort_by_key(|v| (v["createdAt"].as_u64().unwrap_or(0), trailing_number(v["id"].as_str().or(v["name"].as_str()).unwrap_or("")), v["id"].as_str().or(v["name"].as_str()).unwrap_or("").to_string()));
    out
}

/// The number an id ends in (`ACME-12` → 12; 0 when none), for sorting records in the order they were made.
pub fn trailing_number(id: &str) -> u64 { id.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect::<String>().parse().unwrap_or(0) }

impl Store {
    /// The store over this project folder (the files live in `<root>/.company/`).
    pub fn new(root: impl Into<PathBuf>) -> Store { Store { root: root.into() } }
    /// `<root>/.company`.
    pub fn dir(&self) -> PathBuf { self.root.join(DIR) }
    fn path(&self, rel: &str) -> PathBuf { self.dir().join(rel) }
    fn record(&self, sub: &str, id: &str) -> Result<PathBuf> { check_id(id).map_err(|e| Error::status(400, e))?; Ok(self.dir().join(sub).join(format!("{id}.json"))) }
    /// Is there a company here (`company.json` exists)?
    pub fn exists(&self) -> bool { self.path("company.json").is_file() }

    /// Makes the company folder: `company.json`, the sub folders and `.gitignore`. 409 when one is there.
    pub fn create(&self, company: &Value) -> Result<()> {
        if self.exists() { return Err(Error::status(409, "there is already a company here")); }
        for sub in ["agents", "issues", "approvals", "routines", "runs"] { std::fs::create_dir_all(self.path(sub)).map_err(|e| io("the folder cannot be made:", &self.path(sub), e))?; }
        std::fs::write(self.path(".gitignore"), GITIGNORE).map_err(|e| io("cannot be written:", &self.path(".gitignore"), e))?;
        write_json(&self.path("company.json"), company)
    }

    /// `company.json` (None when there is no company).
    pub fn company(&self) -> Option<Value> { read_json(&self.path("company.json")) }
    /// Writes `company.json`.
    pub fn write_company(&self, v: &Value) -> Result<()> { write_json(&self.path("company.json"), v) }

    /// The next number of a counter (`issue`, `run`, `approval`, `routine`), saved in `company.json`.
    pub fn next(&self, kind: &str) -> Result<u64> {
        let mut c = self.company().ok_or_else(|| Error::status(404, "there is no company here yet"))?;
        let n = c["counters"][kind].as_u64().unwrap_or(0) + 1;
        if !c["counters"].is_object() { c["counters"] = json!({}); }
        c["counters"][kind] = json!(n);
        self.write_company(&c)?;
        Ok(n)
    }

    /// Every agent, in the order they were made.
    pub fn agents(&self) -> Vec<Value> { every_json(&self.path("agents")) }
    /// One agent by name.
    pub fn agent(&self, name: &str) -> Option<Value> { self.record("agents", name).ok().and_then(|p| read_json(&p)) }
    /// Writes an agent record (by its `name`).
    pub fn write_agent(&self, v: &Value) -> Result<()> { write_json(&self.record("agents", v["name"].as_str().unwrap_or(""))?, v) }

    /// Every issue, in the order they were made.
    pub fn issues(&self) -> Vec<Value> { every_json(&self.path("issues")) }
    /// One issue by id.
    pub fn issue(&self, id: &str) -> Option<Value> { self.record("issues", id).ok().and_then(|p| read_json(&p)) }
    /// Writes an issue record (by its `id`).
    pub fn write_issue(&self, v: &Value) -> Result<()> { write_json(&self.record("issues", v["id"].as_str().unwrap_or(""))?, v) }
    /// The issue's parent, grandparent ... up to the root (nearest first; a loop or a missing parent ends it).
    pub fn ancestors(&self, issue: &Value) -> Vec<Value> {
        let mut out = vec![];
        let mut p = issue["parent"].as_str().map(str::to_string);
        while let Some(pid) = p {
            if out.len() > 50 || out.iter().any(|a: &Value| a["id"] == pid.as_str()) || issue["id"] == pid.as_str() { break; }
            match self.issue(&pid) { Some(a) => { p = a["parent"].as_str().map(str::to_string); out.push(a); } None => break }
        }
        out
    }
    /// The issue and its ancestors (the issue first).
    pub fn ancestry(&self, issue: &Value) -> Vec<Value> { let mut v = vec![issue.clone()]; v.extend(self.ancestors(issue)); v }
    /// The issues whose `parent` is `id`.
    pub fn children(&self, id: &str) -> Vec<Value> { self.issues().into_iter().filter(|i| i["parent"].as_str() == Some(id)).collect() }

    /// Every approval, in the order they were made.
    pub fn approvals(&self) -> Vec<Value> { every_json(&self.path("approvals")) }
    /// One approval by id.
    pub fn approval(&self, id: &str) -> Option<Value> { self.record("approvals", id).ok().and_then(|p| read_json(&p)) }
    /// Writes an approval record.
    pub fn write_approval(&self, v: &Value) -> Result<()> { write_json(&self.record("approvals", v["id"].as_str().unwrap_or(""))?, v) }

    /// Every routine, in the order they were made.
    pub fn routines(&self) -> Vec<Value> { every_json(&self.path("routines")) }
    /// One routine by id.
    pub fn routine(&self, id: &str) -> Option<Value> { self.record("routines", id).ok().and_then(|p| read_json(&p)) }
    /// Writes a routine record.
    pub fn write_routine(&self, v: &Value) -> Result<()> { write_json(&self.record("routines", v["id"].as_str().unwrap_or(""))?, v) }

    /// Every question, in the order they were made.
    pub fn questions(&self) -> Vec<Value> { every_json(&self.path("questions")) }
    /// One question by id.
    pub fn question(&self, id: &str) -> Option<Value> { self.record("questions", id).ok().and_then(|p| read_json(&p)) }
    /// Writes a question record (by its `id`; the folder is made on first use).
    pub fn write_question(&self, v: &Value) -> Result<()> { write_json(&self.record("questions", v["id"].as_str().unwrap_or(""))?, v) }

    /// Appends one chat message `{ id, at, by, who, text, run? }` to `chat.jsonl`.
    pub fn append_chat(&self, msg: &Value) -> Result<()> { append_line(&self.path("chat.jsonl"), msg) }
    /// The chat's last `limit` messages, oldest first (at most [`CHAT_KEEP`]; 0 means [`CHAT_KEEP`]).
    pub fn chat(&self, limit: usize) -> Vec<Value> {
        let all = read_lines(&self.path("chat.jsonl"));
        let n = if limit == 0 { CHAT_KEEP } else { limit.min(CHAT_KEEP) };
        let start = all.len().saturating_sub(n);
        all[start..].to_vec()
    }

    /// Every run record (local), in the order they were made.
    pub fn runs(&self) -> Vec<Value> { every_json(&self.path("runs")) }
    /// One run by id.
    pub fn run(&self, id: &str) -> Option<Value> { self.record("runs", id).ok().and_then(|p| read_json(&p)) }
    /// Writes a run record.
    pub fn write_run(&self, v: &Value) -> Result<()> { write_json(&self.record("runs", v["id"].as_str().unwrap_or(""))?, v) }
    /// Appends one raw line of a run's stream to `runs/<id>.ndjson`.
    pub fn append_run_line(&self, id: &str, line: &str) -> Result<()> {
        check_id(id).map_err(|e| Error::status(400, e))?;
        let p = self.path(&format!("runs/{id}.ndjson"));
        if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| io("the folder cannot be made for", &p, e))?; }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).map_err(|e| io("cannot be opened:", &p, e))?;
        f.write_all(line.trim_end_matches(['\r', '\n']).as_bytes()).and_then(|_| f.write_all(b"\n")).map_err(|e| io("cannot be appended to:", &p, e))
    }
    /// The last `tail` lines of a run's stream (every line when `tail` is 0).
    pub fn run_log(&self, id: &str, tail: usize) -> Vec<String> {
        if check_id(id).is_err() { return vec![]; }
        let Ok(t) = std::fs::read_to_string(self.path(&format!("runs/{id}.ndjson"))) else { return vec![] };
        let lines: Vec<&str> = t.lines().collect();
        let start = if tail == 0 { 0 } else { lines.len().saturating_sub(tail) };
        lines[start..].iter().map(|l| l.to_string()).collect()
    }

    /// The wake queue: `{ <agent>: { reasons: [{ reason, issue?, comment?, at }] } }`.
    pub fn queue(&self) -> Map<String, Value> { read_json(&self.path("queue.json")).and_then(|v| v.as_object().cloned()).unwrap_or_default() }
    /// Writes the wake queue.
    pub fn write_queue(&self, q: &Map<String, Value>) -> Result<()> { write_json(&self.path("queue.json"), &Value::Object(q.clone())) }
    /// Queues a wake for an agent: `{ reason, issue?, comment?, at }` (the same reason for the same issue is kept once,
    /// a comment is always new). True when something was added.
    pub fn enqueue(&self, agent: &str, reason: &str, issue: Option<&str>, comment: Option<Value>) -> Result<bool> {
        let mut q = self.queue();
        let entry = q.entry(agent.to_string()).or_insert_with(|| json!({ "reasons": [] }));
        if !entry["reasons"].is_array() { entry["reasons"] = json!([]); }
        let same = |r: &Value| r["reason"] == reason && r["issue"].as_str() == issue && r["comment"].is_null();
        if comment.is_none() && entry["reasons"].as_array().map(|a| a.iter().any(same)).unwrap_or(false) { return Ok(false); }
        let mut r = json!({ "reason": reason, "at": now_ms() });
        if let Some(i) = issue { r["issue"] = json!(i); }
        if let Some(c) = comment { r["comment"] = c; }
        if let Some(a) = entry["reasons"].as_array_mut() { a.push(r); }
        self.write_queue(&q)?;
        Ok(true)
    }
    /// Queues a wake with extra fields (`{ question: id }`, `{ message: id }` ...): `{ reason, issue?, at, ...extra }`.
    /// The same reason with the same issue and the same extra fields is kept once. True when something was added.
    pub fn enqueue_with(&self, agent: &str, reason: &str, issue: Option<&str>, extra: Value) -> Result<bool> {
        let mut q = self.queue();
        let entry = q.entry(agent.to_string()).or_insert_with(|| json!({ "reasons": [] }));
        if !entry["reasons"].is_array() { entry["reasons"] = json!([]); }
        let fields = extra.as_object().cloned().unwrap_or_default();
        let same = |r: &Value| r["reason"] == reason && r["issue"].as_str() == issue && r["comment"].is_null() && fields.iter().all(|(k, v)| r.get(k) == Some(v));
        if entry["reasons"].as_array().map(|a| a.iter().any(same)).unwrap_or(false) { return Ok(false); }
        let mut r = json!({ "reason": reason, "at": now_ms() });
        if let Some(i) = issue { r["issue"] = json!(i); }
        for (k, v) in fields { if k != "reason" && k != "at" { r[k] = v; } }
        if let Some(a) = entry["reasons"].as_array_mut() { a.push(r); }
        self.write_queue(&q)?;
        Ok(true)
    }
    /// Takes an agent's queued wakes out of the queue (empty when none).
    pub fn take_queue(&self, agent: &str) -> Result<Vec<Value>> {
        let mut q = self.queue();
        let Some(e) = q.remove(agent) else { return Ok(vec![]) };
        self.write_queue(&q)?;
        Ok(e["reasons"].as_array().cloned().unwrap_or_default())
    }

    /// The budget warnings already given: `{ "<scope>:<YYYY-MM>": true }`.
    pub fn warned(&self) -> Map<String, Value> { read_json(&self.path("warned.json")).and_then(|v| v.as_object().cloned()).unwrap_or_default() }
    /// Writes the warning marks.
    pub fn write_warned(&self, w: &Map<String, Value>) -> Result<()> { write_json(&self.path("warned.json"), &Value::Object(w.clone())) }

    /// Appends one activity event `{ at, actor, action, entity, id, details? }`.
    pub fn append_activity(&self, actor: &str, action: &str, entity: &str, id: &str, details: Option<Value>) -> Result<()> {
        let mut e = json!({ "at": now_ms(), "actor": actor, "action": action, "entity": entity, "id": id });
        if let Some(d) = details { e["details"] = d; }
        append_line(&self.path("activity.jsonl"), &e)
    }
    /// The activity, newest first, at most `limit` (0: all), narrowed to an entity and / or an id when given.
    pub fn activity(&self, limit: usize, entity: Option<&str>, id: Option<&str>) -> Vec<Value> {
        let mut all = read_lines(&self.path("activity.jsonl"));
        all.retain(|e| entity.map(|x| e["entity"] == x).unwrap_or(true) && id.map(|x| e["id"] == x).unwrap_or(true));
        all.reverse();
        if limit > 0 { all.truncate(limit); }
        all
    }

    /// Appends one cost event (`{ at, agent, run, issue?, provider, model, usage, usd?, unpriced? }`).
    pub fn append_cost(&self, event: &Value) -> Result<()> { append_line(&self.path("costs.jsonl"), event) }
    /// The cost events, oldest first; with `month` (`YYYY-MM`, UTC from `at`) only that month's.
    pub fn costs(&self, month: Option<&str>) -> Vec<Value> {
        let all = read_lines(&self.path("costs.jsonl"));
        match month { Some(m) => all.into_iter().filter(|e| month_of(e["at"].as_u64().unwrap_or(0)) == m).collect(), None => all }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pgm-company-store-{tag}-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn months_and_days_round_trip() {
        assert_eq!(month_of(0), "1970-01");
        assert_eq!(month_of(1792645859919), "2026-10");
        assert_eq!(date_of(1792645859919), "2026-10-22");
        for days in [0i64, 59, 365, 10957, 20000, 20_500] { let (y, m, d) = pgm_core_internal::time::civil(days); assert_eq!(days_from_civil(y, m, d), days); }
        assert_eq!((days_in_month(2024, 2), days_in_month(2026, 2), days_in_month(2026, 4)), (29, 28, 30));
    }

    #[test]
    fn records_counters_queue_and_journals() {
        let root = tmp("records");
        let s = Store::new(&root);
        assert!(!s.exists());
        s.create(&json!({ "schema": 1, "name": "Acme", "prefix": "ACME", "counters": {} })).unwrap();
        assert_eq!(s.create(&json!({})).unwrap_err().code(), 409);
        assert_eq!(std::fs::read_to_string(root.join(".company/.gitignore")).unwrap(), GITIGNORE);
        assert_eq!((s.next("issue").unwrap(), s.next("issue").unwrap(), s.next("run").unwrap()), (1, 2, 1));
        s.write_issue(&json!({ "id": "ACME-1", "title": "Goal", "mood": "blue", "createdAt": 1 })).unwrap();
        s.write_issue(&json!({ "id": "ACME-2", "title": "Child", "parent": "ACME-1", "createdAt": 2 })).unwrap();
        assert_eq!(s.issue("ACME-1").unwrap()["mood"], "blue", "unknown fields are kept");
        assert_eq!(s.ancestors(&s.issue("ACME-2").unwrap())[0]["id"], "ACME-1");
        assert_eq!(s.children("ACME-1").len(), 1);
        assert!(s.issue("../x").is_none());
        assert!(s.enqueue("ceo", "assigned", Some("ACME-2"), None).unwrap());
        assert!(!s.enqueue("ceo", "assigned", Some("ACME-2"), None).unwrap(), "the same wake is kept once");
        assert!(s.enqueue("ceo", "commented", Some("ACME-2"), Some(json!({ "by": "sponge", "text": "hi" }))).unwrap());
        assert_eq!(s.take_queue("ceo").unwrap().len(), 2);
        assert!(s.take_queue("ceo").unwrap().is_empty());
        s.append_activity("sponge", "create", "issue", "ACME-1", None).unwrap();
        s.append_activity("sponge", "update", "issue", "ACME-2", Some(json!({ "status": "todo" }))).unwrap();
        assert_eq!(s.activity(1, None, None)[0]["id"], "ACME-2");
        assert_eq!(s.activity(0, Some("issue"), Some("ACME-1")).len(), 1);
        s.append_cost(&json!({ "at": 1792645859919u64, "agent": "ceo", "usd": 1.5 })).unwrap();
        s.append_cost(&json!({ "at": 1795000000000u64, "agent": "ceo", "usd": 2.0 })).unwrap();
        assert_eq!((s.costs(Some("2026-10")).len(), s.costs(None).len()), (1, 2));
        s.append_run_line("r1", "{\"type\":\"start\"}\n").unwrap();
        s.append_run_line("r1", "{\"type\":\"done\"}").unwrap();
        assert_eq!(s.run_log("r1", 1), vec!["{\"type\":\"done\"}"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn questions_the_chat_and_wakes_with_extra_fields() {
        let root = tmp("round2");
        let s = Store::new(&root);
        s.create(&json!({ "schema": 1, "name": "Acme", "prefix": "ACME", "counters": { "issue": 0 } })).unwrap();
        assert_eq!(s.next("question").unwrap(), 1, "the counter is made on first use");
        s.write_question(&json!({ "id": "q1", "from": "agent:dev", "to": "ceo", "text": "Which?", "status": "open", "createdAt": 1 })).unwrap();
        s.write_question(&json!({ "id": "q2", "from": "agent:ceo", "to": "board", "text": "Which?", "status": "open", "createdAt": 1 })).unwrap();
        assert_eq!(s.questions().iter().map(|q| q["id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["q1", "q2"]);
        assert_eq!(s.question("q2").unwrap()["to"], "board");
        for n in 1..=5 { s.append_chat(&json!({ "id": format!("m{n}"), "text": n })).unwrap(); }
        assert_eq!(s.chat(2).iter().map(|m| m["id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["m4", "m5"]);
        assert_eq!(s.chat(0).len(), 5);
        assert!(s.enqueue_with("ceo", "question", None, json!({ "question": "q1" })).unwrap());
        assert!(!s.enqueue_with("ceo", "question", None, json!({ "question": "q1" })).unwrap(), "kept once");
        assert!(s.enqueue_with("ceo", "question", None, json!({ "question": "q2" })).unwrap());
        assert_eq!(s.take_queue("ceo").unwrap()[1]["question"], "q2");
        let _ = std::fs::remove_dir_all(root);
    }
}
