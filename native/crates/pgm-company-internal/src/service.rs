//! The service (spec "Routes"): every route behind one HTTP-agnostic call, `handle(method, path, query, body, who)`,
//! so the VibeRoller hub mounts it at `/api/company/` and `jcodepgm company serve` at `/api/company/` with the same
//! code. Paths are relative to the mount (`company`, `issue/checkout`, `tick` ...). `who` is a person's username or
//! an agent run `agent:<name>` ([`crate::model::Who`]): a person may do everything, an agent what the spec's "Who"
//! section allows (403 otherwise). Answers are JSON; a refusal is `{ error }` with 404 (no company, no such record),
//! 409 (a checkout someone else holds, with `holder`; a company that is already there), 403 or 400. Every write holds
//! one process-wide lock, so a checkout is atomic between the runs of one host. The host also calls [`Service::tick`],
//! [`Service::run_started`], [`Service::run_line`] and [`Service::run_finished`] directly. Round 2's routes (the chat,
//! the questions, the inbox, an issue's documents) live in [`crate::conversation`]; the reviewer (`issue/update` with
//! `reviewer`, and the reviewer's `done` / `in_progress` moves) is here.
use crate::model::{self, Who, ACTIONABLE_STATUSES, APPROVAL_STATUSES, APPROVAL_TYPES, CONCURRENCY, ISSUE_KINDS, ISSUE_STATUSES, PRIORITIES, RUN_STATUSES};
use crate::store::{self, Store};
use crate::{budget, scheduler};
use pgm_core_internal::{now_ms, Error, Result};
pub use pgm_storyboard_internal::service::{query_map, url_decode, Reply};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

static LOCK: Mutex<()> = Mutex::new(());
/// The one write lock (a poisoned lock is taken over: the files are always whole).
pub(crate) fn lock() -> MutexGuard<'static, ()> { LOCK.lock().unwrap_or_else(|e| e.into_inner()) }

/// One project folder's company service (the files live in `<root>/.company/`).
#[derive(Debug, Clone)]
pub struct Service { pub root: PathBuf }

pub(crate) type R = std::result::Result<Reply, Reply>;
pub(crate) type Q = BTreeMap<String, String>;

pub(crate) fn err_reply(e: Error) -> Reply { let code = e.code(); Reply::error(if code == 502 { 500 } else { code }, e.to_string()) }
pub(crate) fn bad(msg: impl Into<String>) -> Reply { Reply::error(400, msg) }
pub(crate) fn forbidden(msg: impl Into<String>) -> Reply { Reply::error(403, msg) }
fn body_json(body: &[u8]) -> std::result::Result<Value, Reply> {
    if body.iter().all(|b| b.is_ascii_whitespace()) { return Ok(json!({})); }
    serde_json::from_slice(body).map_err(|e| bad(format!("the body is not JSON: {e}")))
}
pub(crate) fn need(v: &Value, key: &str) -> std::result::Result<String, Reply> {
    match v.get(key).and_then(Value::as_str).map(str::trim) { Some(s) if !s.is_empty() => Ok(s.to_string()), _ => Err(bad(format!("`{key}` is required"))) }
}
pub(crate) fn opt_str(v: &Value, key: &str) -> String { v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string() }
/// A list field as strings: an array of strings, or one comma-separated string.
pub(crate) fn strs_of(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        Some(Value::String(s)) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        _ => vec![],
    }
}
fn one_of(v: &str, allowed: &[&str], what: &str) -> std::result::Result<(), Reply> {
    if allowed.contains(&v) { Ok(()) } else { Err(bad(format!("`{what}` must be one of {}, not \"{v}\"", allowed.join(", ")))) }
}
pub(crate) fn qs<'a>(q: &'a Q, k: &str) -> &'a str { q.get(k).map(String::as_str).unwrap_or("").trim() }
pub(crate) fn q_opt<'a>(q: &'a Q, k: &str) -> Option<&'a str> { Some(qs(q, k)).filter(|s| !s.is_empty()) }
/// Shallow merge: every key of `from` but `skip` replaces the one in `into` (null removes it).
pub(crate) fn merge(into: &mut Value, from: &Value, skip: &[&str]) {
    let (Some(o), Some(f)) = (into.as_object_mut(), from.as_object()) else { return };
    for (k, v) in f {
        if skip.contains(&k.as_str()) { continue; }
        if v.is_null() { o.remove(k); } else { o.insert(k.clone(), v.clone()); }
    }
}
fn merge_sub(into: &mut Value, from: &Value, key: &str) {
    if let Some(sub) = from.get(key).filter(|v| v.is_object()) { if !into[key].is_object() { into[key] = json!({}); } merge(&mut into[key], sub, &[]); }
}
fn by_status(records: &[Value]) -> Map<String, Value> {
    let mut m = Map::new();
    for r in records { let k = r["status"].as_str().unwrap_or("?").to_string(); let n = m.get(&k).and_then(Value::as_u64).unwrap_or(0); m.insert(k, json!(n + 1)); }
    m
}
fn is_live_run(r: &Value) -> bool { matches!(r["status"].as_str(), Some("queued") | Some("running")) }

impl Service {
    /// The service over this project folder.
    pub fn new(root: impl Into<PathBuf>) -> Service { Service { root: root.into() } }
    /// The files.
    pub fn store(&self) -> Store { Store::new(&self.root) }
    fn company(&self, s: &Store) -> std::result::Result<Value, Reply> { s.company().ok_or_else(|| Reply::error(404, "there is no company here yet")) }
    /// `company.json`, or the 404 "there is no company here yet".
    pub(crate) fn company_of(&self, s: &Store) -> std::result::Result<Value, Reply> { self.company(s) }

    /// One request. `method` GET / POST, `path` relative to the mount (a leading `/` is fine), `query` the raw query
    /// string, `body` the raw JSON body, `who` the caller (a username, or `agent:<name>` for an agent's run).
    pub fn handle(&self, method: &str, path: &str, query: &str, body: &[u8], who: &str) -> Reply {
        let path = path.trim_matches('/');
        let q = query_map(query);
        let m = method.to_ascii_uppercase();
        let w = Who::parse(who);
        let s = self.store();
        let r = if m == "GET" { self.get(&s, path, &q, &w) } else if m == "POST" {
            let _g = lock();
            match body_json(body) { Ok(b) => self.post(&s, path, &b, &w), Err(e) => Err(e) }
        } else { Err(Reply::error(405, format!("{m} is not supported here: use GET or POST"))) };
        match r { Ok(r) | Err(r) => r }
    }

    fn get(&self, s: &Store, path: &str, q: &Q, who: &Who) -> R {
        match path {
            "company" => self.company_get(s),
            "agents" => { self.company(s)?; let agents = s.agents(); let orch = model::orchestrator(&agents).map(|a| a["name"].clone()); Ok(Reply::ok(json!({ "agents": agents, "orchestrator": orch }))) }
            "agent" => self.agent_get(s, q),
            "issues" => self.issues_get(s, q, who),
            "issue" => self.issue_get(s, q),
            "runs" => self.runs_get(s, q),
            "run" => self.run_get(s, q),
            "approvals" => { self.company(s)?; let st = qs(q, "status"); Ok(Reply::ok(json!({ "approvals": s.approvals().into_iter().filter(|a| st.is_empty() || a["status"] == st).collect::<Vec<_>>() }))) }
            "approval" => { self.company(s)?; let id = q_opt(q, "id").ok_or_else(|| bad("`id` is required"))?; s.approval(id).map(Reply::ok).ok_or_else(|| Reply::error(404, format!("no such approval: {id}"))) }
            "costs" => self.costs_get(s, q),
            "routines" => { self.company(s)?; Ok(Reply::ok(json!({ "routines": s.routines() }))) }
            "activity" => { self.company(s)?; let limit = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(100); Ok(Reply::ok(json!({ "activity": s.activity(limit, q_opt(q, "entity"), q_opt(q, "id")) }))) }
            "queue" => { self.company(s)?; Ok(Reply::ok(json!({ "queue": s.queue() }))) }
            "board" => { self.company(s)?; crate::board::current(self).map(Reply::ok).map_err(err_reply) }
            "export" => { self.company(s)?; Ok(Reply::ok(crate::package::export(s))) }
            "chat" => self.chat_get(s, q),
            "questions" => self.questions_get(s, q),
            "question" => self.question_get(s, q),
            "inbox" => self.inbox_get(s, who),
            _ => Err(Reply::error(404, format!("no such route: GET {path}"))),
        }
    }

    fn post(&self, s: &Store, path: &str, b: &Value, who: &Who) -> R {
        if path == "company" { return self.company_create(s, b, who); }
        if path == "import" { return self.import(s, b, who); }
        let c = self.company(s)?;
        match path {
            "company/update" => self.company_update(s, c, b, who),
            "company/pause" | "company/resume" => self.company_pause(s, c, b, who, path.ends_with("pause")),
            "agent" => self.agent_create(s, &c, b, who),
            "agent/update" => self.agent_update(s, b, who),
            "agent/pause" | "agent/resume" | "agent/terminate" => self.agent_status(s, b, who, path.rsplit('/').next().unwrap_or("")),
            "agent/wake" => self.agent_wake(s, b, who),
            "issue" => self.create_issue(s, &c, b, who, now_ms(), None).map(Reply::ok),
            "issue/update" => self.issue_update(s, b, who),
            "issue/comment" => self.issue_comment(s, b, who),
            "issue/checkout" => self.issue_checkout(s, b, who),
            "issue/release" => self.issue_release(s, b, who),
            "run/cancel" => self.run_cancel(s, b, who),
            "approval" => self.approval_create(s, b, who),
            "approval/decide" => self.approval_decide(s, c, b, who),
            "cost" => self.cost_post(s, b, who),
            "routine" => self.routine_post(s, b, who),
            "routine/run" => self.routine_run(s, &c, b, who),
            "routine/pause" | "routine/resume" => self.routine_enabled(s, b, who, path.ends_with("resume")),
            "tick" => { model::person_only(who, "tick the scheduler").map_err(forbidden)?; let now = b["now"].as_u64().unwrap_or_else(now_ms); Ok(Reply::ok(json!({ "started": scheduler::tick(self, now) }))) }
            "run/started" => { model::person_only(who, "report a run").map_err(forbidden)?; let id = need(b, "id")?; scheduler::run_started(self, &id, b["pid"].as_u64()).map(Reply::ok).map_err(err_reply) }
            "run/line" => { model::person_only(who, "report a run").map_err(forbidden)?; let id = need(b, "id")?; let line = b["line"].as_str().ok_or_else(|| bad("`line` is required"))?; scheduler::run_line(self, &id, line).map(Reply::ok).map_err(err_reply) }
            "run/finished" => {
                model::person_only(who, "report a run").map_err(forbidden)?;
                let id = need(b, "id")?;
                scheduler::run_finished(self, &id, b["exit"].as_i64().map(|x| x as i32), b["error"].as_str(), b["status"].as_str()).map(Reply::ok).map_err(err_reply)
            }
            "board/sync" => crate::board::sync(self).map(Reply::ok).map_err(err_reply),
            "chat" => self.chat_post(s, b, who),
            "question" => self.question_post(s, &c, b, who),
            "question/answer" => self.question_answer(s, b, who),
            "question/escalate" => self.question_escalate(s, b, who),
            "question/withdraw" => self.question_withdraw(s, b, who),
            "issue/document" => self.document_post(s, b, who),
            _ => Err(Reply::error(404, format!("no such route: POST {path}"))),
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // the host's direct calls

    /// One scheduler tick at `now_ms`: the RunSpecs of the runs to start (spec "RunSpec"; the host runs each).
    pub fn tick(&self, now_ms: u64) -> Vec<Value> { let _g = lock(); scheduler::tick(self, now_ms) }
    /// The host started run `id` (with its process id when it has one): the run record is `running`.
    pub fn run_started(&self, id: &str, pid: Option<u64>) -> Result<Value> { let _g = lock(); scheduler::run_started(self, id, pid) }
    /// One line of the run's ndjson stream: appended raw, and read for the session id, usage, cost, text and error.
    pub fn run_line(&self, id: &str, line: &str) -> Result<Value> { let _g = lock(); scheduler::run_line(self, id, line) }
    /// The run ended: `exit` the process's exit code, `error` the host's reason when it failed to run, `status` a final
    /// status the host insists on (`timed_out`, `cancelled`). Records the cost event, releases the agent's checkouts,
    /// applies budgets, notes the session and `lastRunAt`, queues follow-up wakes; answers the final run record.
    pub fn run_finished(&self, id: &str, exit: Option<i32>, error: Option<&str>, status: Option<&str>) -> Result<Value> { let _g = lock(); scheduler::run_finished(self, id, exit, error, status) }

    // -----------------------------------------------------------------------------------------------------------------
    // company

    fn company_get(&self, s: &Store) -> R {
        let mut c = self.company(s)?;
        let (agents, issues, approvals) = (s.agents(), s.issues(), s.approvals());
        let month = store::month_of(now_ms());
        let t = budget::month_totals(s, &month);
        c["summary"] = json!({
            "agents": { "total": agents.len(), "byStatus": by_status(&agents) },
            "issues": { "total": issues.len(), "byStatus": by_status(&issues) },
            "pendingApprovals": approvals.iter().filter(|a| a["status"] == "pending").count(),
            "boardQuestions": s.questions().iter().filter(|q| q["status"] == "open" && q["to"] == model::BOARD).count(),
            "orchestrator": model::orchestrator(&agents).map(|a| a["name"].clone()),
            "spend": { "month": month, "totalUsd": t.total_usd, "unpricedRuns": t.unpriced_runs, "limitUsd": budget::limit_of(&c["budget"]), "state": budget::state(budget::limit_of(&c["budget"]), t.total_usd, warn_at(&c)) },
            "runs": { "live": s.runs().iter().filter(|r| is_live_run(r)).count() },
        });
        Ok(Reply::ok(c))
    }

    fn company_create(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "create a company").map_err(forbidden)?;
        if s.exists() { return Err(Reply::error(409, "there is already a company here")); }
        let name = need(b, "name")?;
        let goal = opt_str(b, "goal");
        let prefix = { let p = opt_str(b, "prefix").to_ascii_uppercase(); if p.is_empty() { default_prefix(&name) } else { p } };
        model::check_prefix(&prefix).map_err(bad)?;
        let mut budget = model::default_budget();
        merge(&mut budget, b.get("budget").unwrap_or(&Value::Null), &[]);
        if let Some(m) = b["monthlyUsd"].as_f64() { budget["monthlyUsd"] = json!(m); }
        let c = json!({ "schema": crate::SCHEMA, "name": name, "goal": goal, "prefix": prefix, "counters": { "issue": 0, "run": 0, "approval": 0, "routine": 0 }, "status": "active", "budget": budget,
            "requireApprovalForHires": b["requireApprovalForHires"].as_bool().unwrap_or(true), "createdAt": now_ms(), "by": who.text() });
        s.create(&c).map_err(err_reply)?;
        s.append_activity(&who.text(), "create", "company", &prefix, None).map_err(err_reply)?;
        Ok(Reply::ok(c))
    }

    fn company_update(&self, s: &Store, mut c: Value, b: &Value, who: &Who) -> R {
        model::person_only(who, "change the company").map_err(forbidden)?;
        if let Some(p) = b["prefix"].as_str() { model::check_prefix(p).map_err(bad)?; }
        merge(&mut c, b, &["schema", "counters", "createdAt", "by", "status", "pausedReason", "budget", "summary"]);
        merge_sub(&mut c, b, "budget");
        s.write_company(&c).map_err(err_reply)?;
        s.append_activity(&who.text(), "update", "company", c["prefix"].as_str().unwrap_or(""), Some(json!({ "fields": b.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() }))).map_err(err_reply)?;
        Ok(Reply::ok(c))
    }

    fn company_pause(&self, s: &Store, mut c: Value, _b: &Value, who: &Who, pause: bool) -> R {
        model::person_only(who, "pause or resume the company").map_err(forbidden)?;
        set_paused(&mut c, pause, "board");
        s.write_company(&c).map_err(err_reply)?;
        s.append_activity(&who.text(), if pause { "pause" } else { "resume" }, "company", c["prefix"].as_str().unwrap_or(""), None).map_err(err_reply)?;
        Ok(Reply::ok(c))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // agents

    fn agent_get(&self, s: &Store, q: &Q) -> R {
        self.company(s)?;
        let name = q_opt(q, "name").ok_or_else(|| bad("`name` is required"))?;
        let mut a = s.agent(name).ok_or_else(|| Reply::error(404, format!("no such agent: {name}")))?;
        a["reports"] = json!(s.agents().iter().filter(|x| x["reportsTo"] == name).filter_map(|x| x["name"].as_str()).collect::<Vec<_>>());
        a["openIssues"] = json!(s.issues().iter().filter(|i| i["assignee"] == name && !model::is_terminal(i["status"].as_str().unwrap_or(""))).count());
        Ok(Reply::ok(a))
    }

    /// The agent record a `POST agent` body describes (`status` as given).
    fn new_agent(&self, s: &Store, b: &Value, who: &Who, status: &str, now: u64) -> std::result::Result<Value, Reply> {
        let name = need(b, "name")?;
        model::check_slug(&name).map_err(bad)?;
        if s.agent(&name).is_some() { return Err(Reply::error(409, format!("there is already an agent named {name}"))); }
        let title = need(b, "title")?;
        let mut reports_to = opt_str(b, "reportsTo");
        if reports_to.is_empty() { if let Who::Agent(me) = who { reports_to = me.clone(); } }
        if !reports_to.is_empty() && s.agent(&reports_to).is_none() { return Err(bad(format!("`reportsTo`: no such agent: {reports_to}"))); }
        let mut heartbeat = model::default_heartbeat();
        merge(&mut heartbeat, b.get("heartbeat").unwrap_or(&Value::Null), &[]);
        let mut runtime = model::default_runtime();
        merge(&mut runtime, b.get("runtime").unwrap_or(&Value::Null), &[]);
        let mut budget = b.get("budget").filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
        if let Some(m) = b["monthlyUsd"].as_f64() { budget["monthlyUsd"] = json!(m); }
        let mut a = json!({ "name": name, "title": title, "role": opt_str(b, "role"), "status": status, "budget": budget, "runtime": runtime, "heartbeat": heartbeat, "createdAt": now, "by": who.text() });
        if !reports_to.is_empty() { a["reportsTo"] = json!(reports_to); }
        if let Some(c) = b.get("capabilities").filter(|v| !v.is_null()) { a["capabilities"] = c.as_str().map(|t| json!(t.trim())).unwrap_or_else(|| c.clone()); }
        if b.get("skills").is_some_and(|v| !v.is_null()) { a["skills"] = json!(strs_of(b, "skills")); }
        Ok(a)
    }

    fn agent_create(&self, s: &Store, c: &Value, b: &Value, who: &Who) -> R {
        let now = now_ms();
        let needs_approval = !who.is_person() && c["requireApprovalForHires"].as_bool().unwrap_or(true);
        let mut a = self.new_agent(s, b, who, if needs_approval { "pending_approval" } else { "active" }, now)?;
        s.write_agent(&a).map_err(err_reply)?;
        let name = a["name"].as_str().unwrap_or("").to_string();
        s.append_activity(&who.text(), if needs_approval { "hire_requested" } else { "hire" }, "agent", &name, None).map_err(err_reply)?;
        if needs_approval {
            let ap = self.open_approval(s, "hire_agent", &format!("Hire {name} as {}", a["title"].as_str().unwrap_or("")), &format!("{} proposes to hire {name}: {}", who.text(), prompt_first_line(a["role"].as_str().unwrap_or(""))), who, vec![], json!({ "agent": a.clone() }), now)?;
            a["approval"] = ap;
        }
        Ok(Reply::ok(a))
    }

    fn agent_update(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "change an agent").map_err(forbidden)?;
        let name = need(b, "name")?;
        let mut a = s.agent(&name).ok_or_else(|| Reply::error(404, format!("no such agent: {name}")))?;
        if let Some(r) = b["reportsTo"].as_str().filter(|r| !r.is_empty()) { if r == name || s.agent(r).is_none() { return Err(bad(format!("`reportsTo`: no such agent: {r}"))); } }
        merge(&mut a, b, &["name", "status", "pausedReason", "createdAt", "by", "session", "lastRunAt", "budget", "runtime", "heartbeat"]);
        for k in ["budget", "runtime", "heartbeat"] { merge_sub(&mut a, b, k); }
        if let Some(m) = b["monthlyUsd"].as_f64() { a["budget"]["monthlyUsd"] = json!(m); }
        s.write_agent(&a).map_err(err_reply)?;
        s.append_activity(&who.text(), "update", "agent", &name, Some(json!({ "fields": b.as_object().map(|o| o.keys().filter(|k| *k != "name").cloned().collect::<Vec<_>>()).unwrap_or_default() }))).map_err(err_reply)?;
        Ok(Reply::ok(a))
    }

    fn agent_status(&self, s: &Store, b: &Value, who: &Who, what: &str) -> R {
        model::person_only(who, &format!("{what} an agent")).map_err(forbidden)?;
        let name = need(b, "name")?;
        let mut a = s.agent(&name).ok_or_else(|| Reply::error(404, format!("no such agent: {name}")))?;
        match what {
            "pause" => set_paused(&mut a, true, "board"),
            "resume" => { if a["status"] == "terminated" { return Err(Reply::error(409, format!("{name} is terminated"))); } set_paused(&mut a, false, "board"); }
            _ => { a["status"] = json!("terminated"); if let Some(o) = a.as_object_mut() { o.remove("pausedReason"); } release_all(s, &name, None)?; let _ = s.take_queue(&name); }
        }
        s.write_agent(&a).map_err(err_reply)?;
        s.append_activity(&who.text(), what, "agent", &name, None).map_err(err_reply)?;
        Ok(Reply::ok(a))
    }

    fn agent_wake(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "wake an agent").map_err(forbidden)?;
        let name = need(b, "name")?;
        let a = s.agent(&name).ok_or_else(|| Reply::error(404, format!("no such agent: {name}")))?;
        if a["status"] != "active" { return Err(Reply::error(409, format!("{name} is {}: only an active agent wakes", a["status"].as_str().unwrap_or("?")))); }
        if a["heartbeat"]["wakeOnDemand"] == json!(false) { return Err(bad(format!("{name} does not wake on demand (heartbeat.wakeOnDemand is false)"))); }
        let note = opt_str(b, "note");
        s.enqueue(&name, "on_demand", None, if note.is_empty() { None } else { Some(json!({ "at": now_ms(), "by": who.text(), "text": note })) }).map_err(err_reply)?;
        s.append_activity(&who.text(), "wake", "agent", &name, if note.is_empty() { None } else { Some(json!({ "note": note })) }).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "ok": true, "name": name, "queue": s.queue().get(&name).cloned().unwrap_or(Value::Null) })))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // issues

    fn issues_get(&self, s: &Store, q: &Q, _who: &Who) -> R {
        self.company(s)?;
        let statuses: Vec<&str> = qs(q, "status").split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let (assignee, parent, kind, text) = (qs(q, "assignee"), qs(q, "parent"), qs(q, "kind"), qs(q, "q").to_lowercase());
        let mut issues: Vec<Value> = s.issues().into_iter().filter(|i| {
            (statuses.is_empty() || statuses.contains(&i["status"].as_str().unwrap_or("")))
                && (assignee.is_empty() || i["assignee"] == assignee)
                && (parent.is_empty() || i["parent"] == parent)
                && (kind.is_empty() || i["kind"] == kind)
                && (text.is_empty() || [&i["id"], &i["title"], &i["description"]].iter().any(|v| v.as_str().unwrap_or("").to_lowercase().contains(&text)))
        }).collect();
        issues.sort_by_key(|i| (model::priority_rank(i["priority"].as_str().unwrap_or("")), i["createdAt"].as_u64().unwrap_or(0)));
        Ok(Reply::ok(json!({ "issues": issues })))
    }

    fn issue_get(&self, s: &Store, q: &Q) -> R {
        self.company(s)?;
        let id = q_opt(q, "id").ok_or_else(|| bad("`id` is required"))?;
        let mut i = s.issue(id).ok_or_else(|| Reply::error(404, format!("no such issue: {id}")))?;
        i["ancestors"] = json!(s.ancestors(&i));
        i["children"] = json!(s.children(id));
        i["blockers"] = json!(strs_of(&i, "blockedBy").iter().filter_map(|b| s.issue(b)).collect::<Vec<_>>());
        i["questions"] = json!(s.questions().into_iter().filter(|x| x["issue"] == id).collect::<Vec<_>>());
        Ok(Reply::ok(i))
    }

    /// Creates an issue from a `POST issue` body (also what a routine's due run makes, with `origin` set): the record.
    pub(crate) fn create_issue(&self, s: &Store, c: &Value, b: &Value, who: &Who, now: u64, origin: Option<Value>) -> std::result::Result<Value, Reply> {
        let title = need(b, "title")?;
        let kind = { let k = opt_str(b, "kind"); if k.is_empty() { "issue".to_string() } else { k } };
        one_of(&kind, ISSUE_KINDS, "kind")?;
        let parent = opt_str(b, "parent");
        let parent_issue = if parent.is_empty() { None } else { Some(s.issue(&parent).ok_or_else(|| bad(format!("`parent`: no such issue: {parent}")))?) };
        if kind == "issue" && parent_issue.is_none() && !(matches!(b.get("parent"), Some(Value::Null)) && who.is_person()) {
            return Err(bad("`parent` is required: the goal or issue this one belongs to"));
        }
        if let (Who::Agent(me), Some(p)) = (who, &parent_issue) { if !model::in_tree(me, &s.ancestry(p)) { return Err(forbidden("an agent may only create issues under its own tree (an issue assigned to it or made by it)")); } }
        let priority = { let p = opt_str(b, "priority"); if p.is_empty() { "medium".to_string() } else { p } };
        one_of(&priority, PRIORITIES, "priority")?;
        let assignee = opt_str(b, "assignee");
        if !assignee.is_empty() && !assignee.starts_with('@') && s.agent(&assignee).is_none() { return Err(bad(format!("`assignee`: no such agent: {assignee} (a person is @username)"))); }
        let blocked_by = strs_of(b, "blockedBy");
        for x in &blocked_by { if s.issue(x).is_none() { return Err(bad(format!("`blockedBy`: no such issue: {x}"))); } }
        let status = { let st = opt_str(b, "status"); if st.is_empty() { if assignee.is_empty() { "backlog".to_string() } else { "todo".to_string() } } else { st } };
        one_of(&status, ISSUE_STATUSES, "status")?;
        if !who.is_person() && !["backlog", "todo"].contains(&status.as_str()) { return Err(forbidden("an agent creates issues as backlog or todo")); }
        let prefix = c["prefix"].as_str().unwrap_or("CO");
        let n = s.next("issue").map_err(err_reply)?;
        let id = model::issue_id(prefix, n);
        let mut i = json!({ "id": id, "kind": kind, "title": title, "description": opt_str(b, "description"), "status": status, "priority": priority,
            "assignee": if assignee.is_empty() { Value::Null } else { json!(assignee) }, "parent": if parent.is_empty() { Value::Null } else { json!(parent) },
            "blockedBy": blocked_by, "labels": strs_of(b, "labels"), "comments": [], "createdAt": now, "createdBy": who.text(),
            "origin": origin.unwrap_or_else(|| json!({ "kind": if who.is_person() { "person" } else { "agent" }, "id": who.text() })) });
        if status == "in_progress" { i["startedAt"] = json!(now); }
        s.write_issue(&i).map_err(err_reply)?;
        s.append_activity(&who.text(), "create", "issue", &id, Some(json!({ "title": title, "assignee": assignee, "parent": parent }))).map_err(err_reply)?;
        if !assignee.is_empty() && !assignee.starts_with('@') && who.agent() != Some(assignee.as_str()) {
            let reason = if i["origin"]["kind"] == "routine" { "routine" } else { "assigned" };
            s.enqueue(&assignee, reason, Some(&id), None).map_err(err_reply)?;
        }
        Ok(i)
    }

    fn issue_update(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let mut i = s.issue(&id).ok_or_else(|| Reply::error(404, format!("no such issue: {id}")))?;
        let cancelling_own = b["status"] == "cancelled" && model::may_cancel(who, &i) && i["checkout"].is_null();
        // the reviewer's two moves (done: approved; in_progress with a comment: changes requested), without holding it
        let reviewer_act = !who.is_person() && model::reviews(who, &i)
            && b["status"].as_str().map(|st| model::reviewer_may_transition(i["status"].as_str().unwrap_or(""), st)).unwrap_or(false)
            && b.as_object().map(|o| o.keys().all(|k| ["id", "status", "comment"].contains(&k.as_str()))).unwrap_or(true);
        if reviewer_act && b["status"] == "in_progress" && b["comment"].as_str().map(|c| c.trim().is_empty()).unwrap_or(true) { return Err(bad("changes requested need a comment: say what to change")); }
        if !model::may_update(who, &i) && !cancelling_own && !reviewer_act { return Err(forbidden(format!("an agent may only update an issue it holds or is assigned: {id} is {}", holder_text(&i)))); }
        let now = now_ms();
        let mut changes = Map::new();
        let mut became_done = false;
        if let Some(st) = b["status"].as_str() {
            let from = i["status"].as_str().unwrap_or("").to_string();
            if st == "cancelled" && !model::may_cancel(who, &i) { return Err(forbidden("an agent may not cancel an issue it did not create")); }
            if !reviewer_act { model::check_transition(&from, st, who).map_err(bad)?; }
            if st != from {
                i["status"] = json!(st);
                if st == "in_progress" && i["startedAt"].is_null() { i["startedAt"] = json!(now); }
                if model::is_terminal(st) { i["completedAt"] = json!(now); if let Some(o) = i.as_object_mut() { o.remove("checkout"); } } else if let Some(o) = i.as_object_mut() { o.remove("completedAt"); }
                became_done = st == "done";
                changes.insert("status".into(), json!({ "from": from, "to": st }));
            }
        }
        for k in ["title", "description"] { if let Some(v) = b[k].as_str() { i[k] = json!(v.trim()); changes.insert(k.into(), json!(v.trim())); } }
        if let Some(p) = b["priority"].as_str() { one_of(p, PRIORITIES, "priority")?; i["priority"] = json!(p); changes.insert("priority".into(), json!(p)); }
        if b.get("labels").is_some() { let l = strs_of(b, "labels"); i["labels"] = json!(l); changes.insert("labels".into(), i["labels"].clone()); }
        if b.get("blockedBy").is_some() {
            let bl = strs_of(b, "blockedBy");
            for x in &bl { if x == &id || s.issue(x).is_none() { return Err(bad(format!("`blockedBy`: no such issue: {x}"))); } }
            i["blockedBy"] = json!(bl);
            changes.insert("blockedBy".into(), i["blockedBy"].clone());
        }
        let mut newly_assigned: Option<String> = None;
        if let Some(a) = b.get("assignee") {
            let a = a.as_str().unwrap_or("").trim().to_string();
            if !a.is_empty() && !a.starts_with('@') && s.agent(&a).is_none() { return Err(bad(format!("`assignee`: no such agent: {a} (a person is @username)"))); }
            if i["assignee"].as_str().unwrap_or("") != a {
                if !a.is_empty() && !a.starts_with('@') { newly_assigned = Some(a.clone()); }
                i["assignee"] = if a.is_empty() { Value::Null } else { json!(a) };
                changes.insert("assignee".into(), i["assignee"].clone());
            }
        }
        let mut reviewer_changed = false;
        if let Some(r) = b.get("reviewer") {
            let r = r.as_str().unwrap_or("").trim().to_string();
            if !r.is_empty() && !r.starts_with('@') && s.agent(&r).is_none() { return Err(bad(format!("`reviewer`: no such agent: {r} (a person is @username)"))); }
            if i["reviewer"].as_str().unwrap_or("") != r {
                if r.is_empty() { if let Some(o) = i.as_object_mut() { o.remove("reviewer"); } } else { i["reviewer"] = json!(r); }
                changes.insert("reviewer".into(), i["reviewer"].clone());
                reviewer_changed = true;
            }
        }
        let mut comment: Option<Value> = None;
        if let Some(text) = b["comment"].as_str().filter(|t| !t.trim().is_empty()) { comment = Some(push_comment(&mut i, who, text, now)); changes.insert("comment".into(), json!(text.trim())); }
        if changes.is_empty() { return Err(bad("nothing to change: give status, title, description, priority, assignee, reviewer, blockedBy, labels or comment")); }
        s.write_issue(&i).map_err(err_reply)?;
        let status_changed = changes.contains_key("status");
        s.append_activity(&who.text(), "update", "issue", &id, Some(Value::Object(changes))).map_err(err_reply)?;
        if let Some(a) = newly_assigned { if who.agent() != Some(a.as_str()) { s.enqueue(&a, "assigned", Some(&id), None).map_err(err_reply)?; } }
        let agent_named = |n: Option<&str>| n.filter(|n| !n.is_empty() && !n.starts_with('@') && who.agent() != Some(*n) && s.agent(n).is_some()).map(str::to_string);
        if i["status"] == "in_review" && (status_changed || reviewer_changed) {
            if let Some(r) = agent_named(i["reviewer"].as_str()) { s.enqueue(&r, "review_requested", Some(&id), None).map_err(err_reply)?; }
        }
        if reviewer_act && i["status"] == "in_progress" && status_changed {
            if let Some(a) = agent_named(i["assignee"].as_str()) { s.enqueue(&a, "changes_requested", Some(&id), comment).map_err(err_reply)?; }
        }
        if became_done { scheduler::follow_ups_for(s, &i).map_err(err_reply)?; }
        Ok(Reply::ok(i))
    }

    fn issue_comment(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let text = need(b, "text")?;
        let mut i = s.issue(&id).ok_or_else(|| Reply::error(404, format!("no such issue: {id}")))?;
        if !model::may_comment(who, &i) { return Err(forbidden(format!("an agent may only comment on an issue it holds, is assigned or created: {id}"))); }
        let now = now_ms();
        let c = push_comment(&mut i, who, &text, now);
        s.write_issue(&i).map_err(err_reply)?;
        s.append_activity(&who.text(), "comment", "issue", &id, Some(json!({ "text": text }))).map_err(err_reply)?;
        if let Some(a) = i["assignee"].as_str().filter(|a| !a.starts_with('@') && !a.is_empty()) {
            if who.agent() != Some(a) && s.agent(a).is_some() { s.enqueue(a, "commented", Some(&id), Some(c)).map_err(err_reply)?; }
        }
        Ok(Reply::ok(i))
    }

    fn issue_checkout(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let agent = need(b, "agent")?;
        if let Who::Agent(me) = who { if *me != agent { return Err(forbidden("an agent may only check out an issue as itself")); } }
        if s.agent(&agent).is_none() { return Err(bad(format!("`agent`: no such agent: {agent}"))); }
        let mut i = s.issue(&id).ok_or_else(|| Reply::error(404, format!("no such issue: {id}")))?;
        let status = i["status"].as_str().unwrap_or("").to_string();
        if model::is_terminal(&status) { return Err(Reply::error(409, format!("{id} is {status}: nothing to check out"))); }
        let expected = strs_of(b, "expectedStatuses");
        if !expected.is_empty() && !expected.contains(&status) { return Err(Reply::error(409, format!("{id} is {status}, not {}", expected.join(" / ")))); }
        let run = opt_str(b, "run");
        let now = now_ms();
        if let Some(h) = i["checkout"]["agent"].as_str().map(str::to_string) {
            if h != agent { return Err(Reply::Json(409, json!({ "error": format!("{id} is checked out by {h}: do not retry, work on something else"), "holder": h, "checkout": i["checkout"] }))); }
            if !run.is_empty() { i["checkout"]["run"] = json!(run); s.write_issue(&i).map_err(err_reply)?; }
            return Ok(Reply::ok(i));
        }
        let assignee = i["assignee"].as_str().unwrap_or("").to_string();
        if assignee.is_empty() {
            if !who.is_person() && !model::in_tree(&agent, &s.ancestry(&i)) { return Err(forbidden(format!("an agent may only check out an issue assigned to it, or an unassigned one under its own tree: {id} is neither"))); }
            i["assignee"] = json!(agent);
        } else if assignee != agent {
            if !who.is_person() { return Err(forbidden(format!("{id} is assigned to {assignee}, not to {agent}"))); }
            i["assignee"] = json!(agent);
        }
        i["checkout"] = json!({ "agent": agent, "run": if run.is_empty() { Value::Null } else { json!(run) }, "at": now });
        if ["backlog", "todo", "blocked"].contains(&status.as_str()) { i["status"] = json!("in_progress"); }
        if i["startedAt"].is_null() { i["startedAt"] = json!(now); }
        s.write_issue(&i).map_err(err_reply)?;
        s.append_activity(&who.text(), "checkout", "issue", &id, Some(json!({ "agent": agent, "run": run }))).map_err(err_reply)?;
        Ok(Reply::ok(i))
    }

    fn issue_release(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let mut i = s.issue(&id).ok_or_else(|| Reply::error(404, format!("no such issue: {id}")))?;
        let force = b["force"] == json!(true) && who.is_person();
        if i["checkout"].is_null() { return Ok(Reply::ok(i)); }
        if !force && !model::holds(who, &i) { return Err(forbidden(format!("{id} is held by {}: only the holder (or a person with force) releases it", holder_text(&i)))); }
        if let Some(o) = i.as_object_mut() { o.remove("checkout"); }
        s.write_issue(&i).map_err(err_reply)?;
        s.append_activity(&who.text(), "release", "issue", &id, Some(json!({ "force": force }))).map_err(err_reply)?;
        Ok(Reply::ok(i))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // runs

    fn runs_get(&self, s: &Store, q: &Q) -> R {
        self.company(s)?;
        let (agent, issue, status) = (qs(q, "agent"), qs(q, "issue"), qs(q, "status"));
        let limit = q.get("limit").and_then(|l| l.parse::<usize>().ok()).unwrap_or(50).max(1);
        let mut runs: Vec<Value> = s.runs().into_iter().filter(|r| (agent.is_empty() || r["agent"] == agent) && (issue.is_empty() || r["issue"] == issue) && (status.is_empty() || r["status"] == status)).collect();
        runs.reverse();
        runs.truncate(limit);
        for r in &mut runs { if let Some(o) = r.as_object_mut() { o.remove("prompt"); } }
        Ok(Reply::ok(json!({ "runs": runs })))
    }

    fn run_get(&self, s: &Store, q: &Q) -> R {
        self.company(s)?;
        let id = q_opt(q, "id").ok_or_else(|| bad("`id` is required"))?;
        let mut r = s.run(id).ok_or_else(|| Reply::error(404, format!("no such run: {id}")))?;
        if let Some(l) = q_opt(q, "log") { let n = l.parse::<usize>().unwrap_or(200); r["log"] = json!(s.run_log(id, if n == 1 { 200 } else { n })); }
        Ok(Reply::ok(r))
    }

    fn run_cancel(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "cancel a run").map_err(forbidden)?;
        let id = need(b, "id")?;
        let mut r = s.run(&id).ok_or_else(|| Reply::error(404, format!("no such run: {id}")))?;
        if !is_live_run(&r) { return Err(Reply::error(409, format!("{id} is already {}", r["status"].as_str().unwrap_or("?")))); }
        r["status"] = json!("cancelled");
        r["cancelledAt"] = json!(now_ms());
        s.write_run(&r).map_err(err_reply)?;
        s.append_activity(&who.text(), "cancel", "run", &id, None).map_err(err_reply)?;
        Ok(Reply::ok(r))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // approvals

    /// Opens an approval (`pending`): the record. Also used for hires and budget overrides. (Every field of the record
    /// is an argument on purpose: the three callers each know all of them.)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_approval(&self, s: &Store, kind: &str, title: &str, summary: &str, who: &Who, issues: Vec<String>, payload: Value, now: u64) -> std::result::Result<Value, Reply> {
        let n = s.next("approval").map_err(err_reply)?;
        let id = model::approval_id(n);
        let a = json!({ "id": id, "type": kind, "status": "pending", "requestedBy": who.text(), "issues": issues, "payload": payload, "title": title, "summary": summary, "createdAt": now });
        s.write_approval(&a).map_err(err_reply)?;
        s.append_activity(&who.text(), "request", "approval", &id, Some(json!({ "type": kind, "title": title }))).map_err(err_reply)?;
        Ok(a)
    }

    fn approval_create(&self, s: &Store, b: &Value, who: &Who) -> R {
        let kind = { let k = opt_str(b, "type"); if k.is_empty() { "board_approval".to_string() } else { k } };
        one_of(&kind, APPROVAL_TYPES, "type")?;
        let title = need(b, "title")?;
        let issues = strs_of(b, "issues");
        for x in &issues { if s.issue(x).is_none() { return Err(bad(format!("`issues`: no such issue: {x}"))); } }
        let payload = b.get("payload").cloned().unwrap_or_else(|| json!({}));
        if kind == "hire_agent" && payload["agent"]["name"].as_str().map(|n| s.agent(n).is_none()).unwrap_or(true) { return Err(bad("a hire is filed with `POST agent` (company_hire), which opens the approval with the agent in its payload")); }
        if kind == "strategy" && s.approvals().iter().any(|a| a["type"] == "strategy" && a["status"] == "pending") { return Err(Reply::error(409, "a strategy approval is already pending")); }
        let a = self.open_approval(s, &kind, &title, &opt_str(b, "summary"), who, issues, payload, now_ms())?;
        Ok(Reply::ok(a))
    }

    fn approval_decide(&self, s: &Store, mut c: Value, b: &Value, who: &Who) -> R {
        model::person_only(who, "decide an approval").map_err(forbidden)?;
        let id = need(b, "id")?;
        let decision = need(b, "decision")?;
        let status = match decision.as_str() { "approve" => "approved", "reject" => "rejected", "revise" => "revision_requested", _ => return Err(bad("`decision` must be approve, reject or revise")) };
        let mut a = s.approval(&id).ok_or_else(|| Reply::error(404, format!("no such approval: {id}")))?;
        if a["status"] != "pending" { return Err(Reply::error(409, format!("{id} is already {}", a["status"].as_str().unwrap_or("?")))); }
        let now = now_ms();
        let note = opt_str(b, "note");
        a["status"] = json!(status);
        a["decidedBy"] = json!(who.text());
        a["decidedAt"] = json!(now);
        if !note.is_empty() { a["decisionNote"] = json!(note); }
        let kind = a["type"].as_str().unwrap_or("").to_string();
        let mut effects = Map::new();
        if kind == "hire_agent" {
            if let Some(name) = a["payload"]["agent"]["name"].as_str() {
                if let Some(mut ag) = s.agent(name) {
                    if ag["status"] == "pending_approval" { ag["status"] = json!(if status == "approved" { "active" } else if status == "rejected" { "terminated" } else { "pending_approval" }); s.write_agent(&ag).map_err(err_reply)?; effects.insert("agent".into(), json!({ "name": name, "status": ag["status"] })); }
                } else if status == "approved" { let mut ag = a["payload"]["agent"].clone(); ag["status"] = json!("active"); s.write_agent(&ag).map_err(err_reply)?; effects.insert("agent".into(), json!({ "name": name, "status": "active" })); }
            }
        }
        if kind == "budget_override" && status == "approved" {
            let scope = a["payload"]["scope"].as_str().unwrap_or("company").to_string();
            let new_limit = b["newLimitUsd"].as_f64();
            if scope == "company" {
                if let Some(l) = new_limit { c["budget"]["monthlyUsd"] = json!(l); }
                if c["pausedReason"] == "budget" { set_paused(&mut c, false, "budget"); }
                s.write_company(&c).map_err(err_reply)?;
            } else if let Some(mut ag) = s.agent(&scope) {
                if let Some(l) = new_limit { if !ag["budget"].is_object() { ag["budget"] = json!({}); } ag["budget"]["monthlyUsd"] = json!(l); }
                if ag["pausedReason"] == "budget" { set_paused(&mut ag, false, "budget"); }
                s.write_agent(&ag).map_err(err_reply)?;
            }
            effects.insert("scope".into(), json!(scope));
            effects.insert("newLimitUsd".into(), json!(new_limit));
        }
        if kind == "strategy" && status == "approved" { c["strategyApproved"] = json!(true); s.write_company(&c).map_err(err_reply)?; effects.insert("strategyApproved".into(), json!(true)); }
        s.write_approval(&a).map_err(err_reply)?;
        s.append_activity(&who.text(), status, "approval", &id, Some(json!({ "type": kind, "note": note, "effects": effects }))).map_err(err_reply)?;
        if let Who::Agent(req) = Who::parse(a["requestedBy"].as_str().unwrap_or("")) {
            if s.agent(&req).is_some() {
                let text = format!("{id} \"{}\" was {status}{}", a["title"].as_str().unwrap_or(""), if note.is_empty() { String::new() } else { format!(": {note}") });
                s.enqueue(&req, "approval_decided", a["issues"][0].as_str(), Some(json!({ "at": now, "by": who.text(), "text": text, "approval": id, "decision": status }))).map_err(err_reply)?;
            }
        }
        a["effects"] = Value::Object(effects);
        Ok(Reply::ok(a))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // costs

    fn costs_get(&self, s: &Store, q: &Q) -> R {
        let c = self.company(s)?;
        let month = q_opt(q, "month").map(str::to_string).unwrap_or_else(|| store::month_of(now_ms()));
        if month.len() != 7 || month.as_bytes()[4] != b'-' { return Err(bad("`month` is YYYY-MM")); }
        Ok(Reply::ok(costs_report(s, &c, &month)))
    }

    fn cost_post(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "record a cost").map_err(forbidden)?;
        let agent = need(b, "agent")?;
        if s.agent(&agent).is_none() { return Err(bad(format!("`agent`: no such agent: {agent}"))); }
        // (a map is read with `get`: indexing a serde_json Map by a missing key panics, and a hand-written cost rarely names every kind)
        let n = |u: &serde_json::Map<String, Value>, k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        let usage = b.get("usage").and_then(Value::as_object).map(|u| json!({ "input": n(u, "input"), "output": n(u, "output"), "cacheRead": n(u, "cacheRead"), "cacheWrite": n(u, "cacheWrite") })).unwrap_or_else(|| json!({ "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 }));
        let now = b["at"].as_u64().unwrap_or_else(now_ms);
        let usd = b["usd"].as_f64();
        let mut e = json!({ "at": now, "agent": agent, "run": b["run"].as_str().unwrap_or(""), "provider": opt_str(b, "provider"), "model": opt_str(b, "model"), "usage": usage, "usd": usd });
        if let Some(i) = b["issue"].as_str() { e["issue"] = json!(i); }
        if usd.is_none() { e["unpriced"] = json!(true); }
        s.append_cost(&e).map_err(err_reply)?;
        s.append_activity(&who.text(), "cost", "agent", &agent, Some(json!({ "usd": usd }))).map_err(err_reply)?;
        let budgets = scheduler::apply_budgets(self, s, &agent, now).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "event": e, "budgets": budgets })))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // routines

    fn routine_post(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "change routines").map_err(forbidden)?;
        let now = now_ms();
        let id = opt_str(b, "id");
        let mut r = if id.is_empty() { json!({ "id": "", "enabled": true, "concurrency": "coalesce", "createdAt": now, "by": who.text() }) } else { s.routine(&id).ok_or_else(|| Reply::error(404, format!("no such routine: {id}")))? };
        let schedule_changed = b.get("schedule").is_some();
        merge(&mut r, b, &["id", "createdAt", "by", "lastRunAt", "nextAt", "lastIssue"]);
        if id.is_empty() { need(&r, "title")?; need(&r, "instructions")?; }
        let agent = need(&r, "agent")?;
        if s.agent(&agent).is_none() { return Err(bad(format!("`agent`: no such agent: {agent}"))); }
        if let Some(p) = r["parent"].as_str().filter(|p| !p.is_empty()) { if s.issue(p).is_none() { return Err(bad(format!("`parent`: no such issue: {p}"))); } }
        one_of(r["concurrency"].as_str().unwrap_or("coalesce"), CONCURRENCY, "concurrency")?;
        scheduler::check_schedule(&r["schedule"]).map_err(bad)?;
        if r["enabled"].as_bool().unwrap_or(true) && (schedule_changed || r["nextAt"].is_null()) { r["nextAt"] = json!(scheduler::next_at(&r["schedule"], now)); }
        if id.is_empty() { let n = s.next("routine").map_err(err_reply)?; r["id"] = json!(model::routine_id(n)); } // the counter moves only for a routine that is accepted
        s.write_routine(&r).map_err(err_reply)?;
        s.append_activity(&who.text(), if id.is_empty() { "create" } else { "update" }, "routine", r["id"].as_str().unwrap_or(""), None).map_err(err_reply)?;
        Ok(Reply::ok(r))
    }

    fn routine_run(&self, s: &Store, c: &Value, b: &Value, who: &Who) -> R {
        model::person_only(who, "run a routine").map_err(forbidden)?;
        let id = need(b, "id")?;
        let r = s.routine(&id).ok_or_else(|| Reply::error(404, format!("no such routine: {id}")))?;
        let issue = scheduler::fire_routine(self, s, c, &r, now_ms(), true)?;
        Ok(Reply::ok(json!({ "routine": s.routine(&id), "issue": issue })))
    }

    fn routine_enabled(&self, s: &Store, b: &Value, who: &Who, on: bool) -> R {
        model::person_only(who, "pause or resume a routine").map_err(forbidden)?;
        let id = need(b, "id")?;
        let mut r = s.routine(&id).ok_or_else(|| Reply::error(404, format!("no such routine: {id}")))?;
        r["enabled"] = json!(on);
        if on { r["nextAt"] = json!(scheduler::next_at(&r["schedule"], now_ms())); } else if let Some(o) = r.as_object_mut() { o.remove("nextAt"); }
        s.write_routine(&r).map_err(err_reply)?;
        s.append_activity(&who.text(), if on { "resume" } else { "pause" }, "routine", &id, None).map_err(err_reply)?;
        Ok(Reply::ok(r))
    }

    // -----------------------------------------------------------------------------------------------------------------
    // package

    fn import(&self, s: &Store, b: &Value, who: &Who) -> R {
        model::person_only(who, "import a company").map_err(forbidden)?;
        crate::package::import(s, b, &who.text()).map(Reply::ok).map_err(err_reply)
    }
}

/// `pausedReason` and `status` of a company or an agent: paused for `reason`, or active again (the reason removed).
pub(crate) fn set_paused(v: &mut Value, pause: bool, reason: &str) {
    if pause { v["status"] = json!("paused"); v["pausedReason"] = json!(reason); } else { v["status"] = json!("active"); if let Some(o) = v.as_object_mut() { o.remove("pausedReason"); } }
}

/// The company's warning share (`budget.warnAt`, 0.8 when unset).
pub(crate) fn warn_at(c: &Value) -> f64 { c["budget"]["warnAt"].as_f64().filter(|w| *w > 0.0 && *w < 1.0).unwrap_or(budget::DEFAULT_WARN_AT) }

/// Releases every checkout of an agent (of one run only when `run` is given); the issues stay `in_progress`.
pub(crate) fn release_all(s: &Store, agent: &str, run: Option<&str>) -> std::result::Result<Vec<String>, Reply> {
    let mut out = vec![];
    for mut i in s.issues() {
        if i["checkout"]["agent"].as_str() != Some(agent) { continue; }
        if let Some(r) = run { if i["checkout"]["run"].as_str().map(|x| x != r).unwrap_or(false) { continue; } }
        if let Some(o) = i.as_object_mut() { o.remove("checkout"); }
        s.write_issue(&i).map_err(err_reply)?;
        out.push(i["id"].as_str().unwrap_or("").to_string());
    }
    Ok(out)
}

/// Appends a comment `{ at, by, text }` to an issue and returns it.
pub(crate) fn push_comment(i: &mut Value, who: &Who, text: &str, now: u64) -> Value {
    let c = json!({ "at": now, "by": who.text(), "text": text.trim() });
    if !i["comments"].is_array() { i["comments"] = json!([]); }
    if let Some(a) = i["comments"].as_array_mut() { a.push(c.clone()); }
    c
}

fn holder_text(i: &Value) -> String { match i["checkout"]["agent"].as_str() { Some(a) => format!("held by {a}"), None => format!("assigned to {}", i["assignee"].as_str().unwrap_or("nobody")) } }
fn prompt_first_line(s: &str) -> String { crate::prompt::trim(s.lines().next().unwrap_or(""), 200) }

/// The default prefix from a company name: its first four letters and digits in upper case (`CO` when none).
pub fn default_prefix(name: &str) -> String {
    let p: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).take(4).collect::<String>().to_ascii_uppercase();
    if p.is_empty() { "CO".into() } else { p }
}

/// `GET costs` for a month: `{ month, totalUsd, unpricedRuns, byAgent, byModel, budgets: [...] }`.
pub(crate) fn costs_report(s: &Store, c: &Value, month: &str) -> Value {
    let t = budget::month_totals(s, month);
    let wa = warn_at(c);
    let mut budgets = vec![budget::line("company", budget::limit_of(&c["budget"]), t.total_usd, wa)];
    for a in s.agents() { let n = a["name"].as_str().unwrap_or(""); budgets.push(budget::line(n, budget::limit_of(&a["budget"]), budget::spent_by(&t, n), wa)); }
    json!({ "month": month, "totalUsd": t.total_usd, "unpricedRuns": t.unpriced_runs, "byAgent": t.by_agent, "byModel": t.by_model, "budgets": budgets })
}

/// Is this a known run status?
pub fn run_status_known(s: &str) -> bool { RUN_STATUSES.contains(&s) }
/// Is this a known approval status?
pub fn approval_status_known(s: &str) -> bool { APPROVAL_STATUSES.contains(&s) }
/// Does the agent have an issue it can act on (todo / in_progress / in_review assigned to it)?
pub(crate) fn has_actionable_work(s: &Store, agent: &str) -> bool { s.issues().iter().any(|i| i["assignee"] == agent && ACTIONABLE_STATUSES.contains(&i["status"].as_str().unwrap_or(""))) }

/// A root that exists, for tests and hosts: makes the folder.
pub fn ensure_root(root: &std::path::Path) -> Result<()> { std::fs::create_dir_all(root).map_err(|e| Error::status(500, format!("the folder {} cannot be made: {e}", root.display()))) }

#[cfg(test)]
mod tests {
    use super::*;

    fn svc(tag: &str) -> Service {
        let d = std::env::temp_dir().join(format!("pgm-company-svc-{tag}-{}-{}", std::process::id(), now_ms()));
        ensure_root(&d).unwrap();
        Service::new(d)
    }
    fn post(s: &Service, path: &str, body: Value, who: &str) -> Reply { s.handle("POST", path, "", body.to_string().as_bytes(), who) }
    fn get(s: &Service, path: &str, query: &str) -> Reply { s.handle("GET", path, query, b"", "sponge") }
    fn ok(r: Reply) -> Value { assert_eq!(r.status(), 200, "{:?}", r); r.json().clone() }
    /// A company with a CEO and a developer, both hired by the board.
    fn acme(tag: &str) -> Service {
        let s = svc(tag);
        ok(post(&s, "company", json!({ "name": "Acme", "goal": "Ship the thing", "prefix": "ACME", "monthlyUsd": 100 }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "ceo", "title": "CEO", "role": "Runs the company." }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "dev", "title": "Developer", "role": "Builds.", "reportsTo": "ceo", "monthlyUsd": 10 }), "sponge"));
        s
    }
    fn queue_of(s: &Service, agent: &str) -> Vec<Value> { s.store().queue().get(agent).and_then(|e| e["reasons"].as_array().cloned()).unwrap_or_default() }

    #[test]
    fn a_company_is_made_and_the_board_hires_a_ceo_who_is_active_at_once() {
        let s = svc("create");
        assert_eq!(get(&s, "company", "").status(), 404);
        assert_eq!(post(&s, "company", json!({ "name": "Acme" }), "agent:x").status(), 403);
        let c = ok(post(&s, "company", json!({ "name": "Acme Inc", "goal": "Ship" }), "sponge"));
        assert_eq!((c["prefix"].as_str(), c["status"].as_str(), c["budget"]["warnAt"].as_f64(), c["requireApprovalForHires"].as_bool()), (Some("ACME"), Some("active"), Some(0.8), Some(true)));
        assert_eq!(post(&s, "company", json!({ "name": "Again" }), "sponge").status(), 409);
        assert_eq!(std::fs::read_to_string(s.root.join(".company/.gitignore")).unwrap(), store::GITIGNORE);
        let a = ok(post(&s, "agent", json!({ "name": "ceo", "title": "CEO", "role": "Runs it." }), "sponge"));
        assert_eq!((a["status"].as_str(), a["heartbeat"]["cooldownSec"].as_u64(), a["runtime"]["timeoutSec"].as_u64(), a["reportsTo"].is_null()), (Some("active"), Some(10), Some(1800), true));
        assert_eq!(post(&s, "agent", json!({ "name": "Bad Name", "title": "x" }), "sponge").status(), 400);
        assert_eq!(post(&s, "agent", json!({ "name": "ceo", "title": "x" }), "sponge").status(), 409);
        let c = ok(get(&s, "company", ""));
        assert_eq!((c["summary"]["agents"]["total"].as_u64(), c["summary"]["agents"]["byStatus"]["active"].as_u64(), c["summary"]["spend"]["state"].as_str()), (Some(1), Some(1), Some("open")));
        assert_eq!(ok(get(&s, "agent", "name=ceo"))["reports"], json!([]));
        assert_eq!(get(&s, "agent", "name=nobody").status(), 404);
        assert_eq!(ok(get(&s, "activity", ""))["activity"][0]["action"], "hire");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn an_agents_hire_needs_the_boards_approval_and_approving_activates_it() {
        let s = acme("hire");
        let r = ok(post(&s, "agent", json!({ "name": "qa", "title": "Tester", "role": "Tests.", "monthlyUsd": 5 }), "agent:ceo"));
        assert_eq!((r["status"].as_str(), r["reportsTo"].as_str(), r["approval"]["type"].as_str(), r["approval"]["status"].as_str()), (Some("pending_approval"), Some("ceo"), Some("hire_agent"), Some("pending")));
        let aid = r["approval"]["id"].as_str().unwrap().to_string();
        assert_eq!(aid, "a1");
        assert_eq!(ok(get(&s, "approvals", "status=pending"))["approvals"][0]["payload"]["agent"]["name"], "qa");
        assert_eq!(post(&s, "approval/decide", json!({ "id": aid, "decision": "approve" }), "agent:ceo").status(), 403, "an agent never approves");
        let d = ok(post(&s, "approval/decide", json!({ "id": aid, "decision": "approve", "note": "welcome" }), "sponge"));
        assert_eq!((d["status"].as_str(), d["decidedBy"].as_str(), d["effects"]["agent"]["status"].as_str()), (Some("approved"), Some("sponge"), Some("active")));
        assert_eq!(ok(get(&s, "agent", "name=qa"))["status"], "active");
        assert_eq!(post(&s, "approval/decide", json!({ "id": aid, "decision": "approve" }), "sponge").status(), 409, "decided once");
        let q = queue_of(&s, "ceo");
        assert!(q.iter().any(|r| r["reason"] == "approval_decided" && r["comment"]["approval"] == "a1"), "the requester is woken: {q:?}");
        ok(post(&s, "company/update", json!({ "requireApprovalForHires": false }), "sponge"));
        assert_eq!(ok(post(&s, "agent", json!({ "name": "ops", "title": "Ops", "role": "Runs." }), "agent:ceo"))["status"], "active");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn issues_form_a_tree_with_ancestry() {
        let s = acme("tree");
        assert_eq!(post(&s, "issue", json!({ "title": "Loose" }), "sponge").status(), 400, "an issue needs a parent");
        let g = ok(post(&s, "issue", json!({ "title": "Goal one", "kind": "goal", "description": "The big one" }), "sponge"));
        assert_eq!((g["id"].as_str(), g["status"].as_str(), g["priority"].as_str()), (Some("ACME-1"), Some("backlog"), Some("medium")));
        let i = ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev", "priority": "high" }), "sponge"));
        assert_eq!((i["id"].as_str(), i["status"].as_str()), (Some("ACME-2"), Some("todo")));
        let sub = ok(post(&s, "issue", json!({ "title": "Sub task", "parent": "ACME-2", "assignee": "dev" }), "agent:dev"));
        assert_eq!(sub["createdBy"], "agent:dev");
        assert_eq!(post(&s, "issue", json!({ "title": "Elsewhere", "parent": "ACME-1" }), "agent:dev").status(), 403, "not dev's tree");
        assert_eq!(post(&s, "issue", json!({ "title": "x", "parent": "ACME-99" }), "sponge").status(), 400);
        assert_eq!(post(&s, "issue", json!({ "title": "x", "parent": "ACME-1", "assignee": "nobody" }), "sponge").status(), 400);
        let loose = ok(post(&s, "issue", json!({ "title": "Loose by the board", "parent": null }), "sponge"));
        assert!(loose["parent"].is_null());
        let full = ok(get(&s, "issue", "id=ACME-3"));
        assert_eq!(full["ancestors"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect::<Vec<_>>(), ["ACME-2", "ACME-1"]);
        assert_eq!(ok(get(&s, "issue", "id=ACME-1"))["children"][0]["id"], "ACME-2");
        assert_eq!(ok(get(&s, "issues", "assignee=dev"))["issues"].as_array().unwrap().len(), 2);
        assert_eq!(ok(get(&s, "issues", "status=backlog&kind=goal"))["issues"][0]["id"], "ACME-1");
        assert_eq!(ok(get(&s, "issues", "q=sub"))["issues"][0]["id"], "ACME-3");
        assert_eq!(get(&s, "issue", "id=ACME-77").status(), 404);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_checkout_is_atomic_and_idempotent_for_its_holder() {
        let s = acme("checkout");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Part", "parent": "ACME-2" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Other", "parent": "ACME-1" }), "sponge"));
        let r = ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev", "run": "r1" }), "agent:dev"));
        assert_eq!((r["checkout"]["agent"].as_str(), r["checkout"]["run"].as_str(), r["status"].as_str()), (Some("dev"), Some("r1"), Some("in_progress")));
        assert!(r["startedAt"].is_number());
        let busy = post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "ceo" }), "agent:ceo");
        assert_eq!((busy.status(), busy.json()["holder"].as_str()), (409, Some("dev")), "{busy:?}");
        assert_eq!(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev").status(), 200, "the holder again: fine");
        assert_eq!(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "ceo" }), "agent:dev").status(), 403, "an agent checks out as itself");
        assert_eq!(post(&s, "issue/release", json!({ "id": "ACME-2" }), "agent:ceo").status(), 403);
        let sub = ok(post(&s, "issue/checkout", json!({ "id": "ACME-3", "agent": "dev" }), "agent:dev"));
        assert_eq!(sub["assignee"], "dev", "an unassigned issue in its own tree is taken and assigned");
        assert_eq!(post(&s, "issue/checkout", json!({ "id": "ACME-4", "agent": "dev" }), "agent:dev").status(), 403, "not its tree");
        assert_eq!(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev", "expectedStatuses": ["todo"] }), "agent:dev").status(), 409);
        assert!(ok(post(&s, "issue/release", json!({ "id": "ACME-2" }), "agent:dev"))["checkout"].is_null());
        assert_eq!(ok(get(&s, "issue", "id=ACME-2"))["status"], "in_progress", "a release keeps the status");
        ok(post(&s, "issue/update", json!({ "id": "ACME-4", "status": "done" }), "sponge"));
        assert_eq!(post(&s, "issue/checkout", json!({ "id": "ACME-4", "agent": "dev" }), "sponge").status(), 409, "fail closed on a finished issue");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn an_agent_follows_the_status_rules_and_holds_what_it_changes() {
        let s = acme("status");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Plan", "parent": "ACME-1", "assignee": "ceo" }), "sponge"));
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-3", "status": "in_progress" }), "agent:dev").status(), 403, "not dev's issue");
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev"));
        let r = ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_review", "comment": "Please look" }), "agent:dev"));
        assert_eq!((r["status"].as_str(), r["comments"][0]["by"].as_str()), (Some("in_review"), Some("agent:dev")));
        let back = post(&s, "issue/update", json!({ "id": "ACME-2", "status": "todo" }), "agent:dev");
        assert_eq!((back.status(), back.json()["error"].as_str()), (400, Some("an agent may not move an issue from in_review to todo")));
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "cancelled" }), "agent:dev").status(), 403, "not its own issue to cancel");
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "flying" }), "sponge").status(), 400);
        assert_eq!(ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "todo" }), "sponge"))["status"], "todo", "a person may set any status");
        let mine = ok(post(&s, "issue", json!({ "title": "Mine", "parent": "ACME-2" }), "agent:dev"));
        assert_eq!(ok(post(&s, "issue/update", json!({ "id": mine["id"], "status": "cancelled" }), "agent:dev"))["status"], "cancelled", "an agent cancels what it created");
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2" }), "sponge").status(), 400, "nothing to change");
        let done = ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "done" }), "sponge"));
        assert!(done["completedAt"].is_number());
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_comment_on_an_assigned_issue_wakes_the_agent_and_the_tick_starts_one_run() {
        let s = acme("wake");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build the thing", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        assert_eq!(queue_of(&s, "dev")[0]["reason"], "assigned");
        let c = ok(post(&s, "issue/comment", json!({ "id": "ACME-2", "text": "Please start with the tests" }), "sponge"));
        assert_eq!(c["comments"][0]["text"], "Please start with the tests");
        let q = queue_of(&s, "dev");
        assert_eq!((q.len(), q[1]["reason"].as_str(), q[1]["comment"]["by"].as_str()), (2, Some("commented"), Some("sponge")));
        assert_eq!(post(&s, "issue/comment", json!({ "id": "ACME-2", "text": "me too" }), "agent:ceo").status(), 403, "ceo neither holds nor is assigned nor created it");
        let started = ok(post(&s, "tick", json!({}), "sponge"))["started"].clone();
        let runs = started.as_array().unwrap();
        assert_eq!(runs.len(), 1, "{started}");
        let r = &runs[0];
        assert_eq!((r["run"].as_str(), r["agent"].as_str(), r["issue"].as_str(), r["reason"].as_str(), r["reasons"].as_array().map(Vec::len), r["timeoutSec"].as_u64()), (Some("r1"), Some("dev"), Some("ACME-2"), Some("assigned"), Some(2), Some(1800)));
        assert_eq!((r["env"]["COMPANY_AGENT"].as_str(), r["env"]["COMPANY_RUN"].as_str(), r["env"]["COMPANY_ISSUE"].as_str(), r["env"]["COMPANY_WAKE_REASON"].as_str()), (Some("dev"), Some("r1"), Some("ACME-2"), Some("assigned")));
        assert!(r["resume"].is_null() && r["runtime"].is_object(), "{r}");
        let p = r["prompt"].as_str().unwrap();
        assert!(p.contains("ACME-2") && p.contains("Build the thing") && p.contains("sponge wrote: Please start with the tests") && p.contains("You report to ceo") && p.contains("company_checkout"), "{p}");
        assert!(!p.contains("strategy approval"), "dev is not the CEO: {p}");
        assert!(queue_of(&s, "dev").is_empty(), "the queue was taken");
        assert_eq!(ok(get(&s, "run", "id=r1"))["status"], "queued");
        assert_eq!(ok(get(&s, "queue", ""))["queue"], json!({}));
        assert!(ok(post(&s, "tick", json!({}), "sponge"))["started"].as_array().unwrap().is_empty(), "a live run: nothing more starts");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_run_records_its_session_usage_and_cost_releases_the_checkout_and_resumes_after_the_cooldown() {
        let s = acme("run");
        ok(post(&s, "agent/update", json!({ "name": "dev", "runtime": { "provider": "p1", "model": "m1" } }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        let started = s.tick(now_ms());
        assert_eq!(started.len(), 1);
        let run = started[0]["run"].as_str().unwrap().to_string();
        assert_eq!(s.run_started(&run, Some(4242)).unwrap()["status"], "running");
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev", "run": run }), "agent:dev"));
        s.run_line(&run, r#"{"type":"start","session_id":"sess-1"}"#).unwrap();
        s.run_line(&run, r#"{"type":"tokens","input_tokens":1000,"output_tokens":500,"cache_read_input_tokens":200,"cache_creation_input_tokens":0}"#).unwrap();
        s.run_line(&run, r#"{"type":"tokens","input_tokens":100,"output_tokens":50}"#).unwrap();
        s.run_line(&run, r#"{"type":"usage_cost","usd":0.03}"#).unwrap();
        s.run_line(&run, r#"{"type":"usage_cost","usd":0.02}"#).unwrap();
        s.run_line(&run, "not json at all").unwrap();
        let r = s.run_line(&run, r#"{"type":"done","text":"Did it."}"#).unwrap();
        assert_eq!((r["session"].as_str(), r["usage"]["input"].as_u64(), r["usage"]["cacheRead"].as_u64(), r["usd"].as_f64(), r["text"].as_str()), (Some("sess-1"), Some(1100), Some(200), Some(0.05), Some("Did it.")));
        assert_eq!(s.store().run_log(&run, 0).len(), 7, "every raw line is kept");
        let f = s.run_finished(&run, Some(0), None, None).unwrap();
        assert_eq!((f["status"].as_str(), f["released"].as_array().map(Vec::len), f["exit"].as_i64()), (Some("succeeded"), Some(1), Some(0)));
        assert!(f["finishedAt"].is_number());
        let i = ok(get(&s, "issue", "id=ACME-2"));
        assert!(i["checkout"].is_null() && i["status"] == "in_progress", "the lock goes, the status stays: {i}");
        let a = ok(get(&s, "agent", "name=dev"));
        assert_eq!(a["session"], "sess-1");
        assert!(a["lastRunAt"].is_number());
        let costs = ok(get(&s, "costs", ""));
        assert_eq!((costs["totalUsd"].as_f64(), costs["unpricedRuns"].as_u64(), costs["byAgent"]["dev"]["usd"].as_f64(), costs["byModel"]["p1/m1"]["tokens"].as_u64()), (Some(0.05), Some(0), Some(0.05), Some(1850)));
        assert_eq!(costs["budgets"].as_array().unwrap().iter().map(|b| b["scope"].as_str().unwrap()).collect::<Vec<_>>(), ["company", "ceo", "dev"]);
        assert_eq!(costs["budgets"][2]["state"], "healthy");
        assert_eq!(ok(get(&s, "runs", "agent=dev"))["runs"][0]["status"], "succeeded");
        assert_eq!(ok(get(&s, "run", &format!("id={run}&log=1")))["log"].as_array().map(Vec::len), Some(7));
        ok(post(&s, "issue/comment", json!({ "id": "ACME-2", "text": "And now the docs" }), "sponge"));
        assert!(s.tick(now_ms()).is_empty(), "within the cooldown nothing starts");
        let again = s.tick(now_ms() + 11_000);
        assert_eq!((again.len(), again[0]["resume"].as_str(), again[0]["reason"].as_str()), (1, Some("sess-1"), Some("commented")), "{again:?}");
        // an unpriced run (no cost events, no prices) is flagged, never $0; a failed run is failed
        let r2 = again[0]["run"].as_str().unwrap().to_string();
        s.run_line(&r2, r#"{"type":"tokens","input_tokens":10,"output_tokens":5}"#).unwrap();
        let f2 = s.run_finished(&r2, Some(1), Some("the model refused"), None).unwrap();
        assert_eq!((f2["status"].as_str(), f2["usd"].is_null(), f2["unpriced"].as_bool()), (Some("failed"), true, Some(true)));
        assert_eq!(ok(get(&s, "costs", ""))["unpricedRuns"], 1);
        assert_eq!(s.run_finished("r99", None, None, None).unwrap_err().code(), 404);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_cost_by_hand_may_name_only_some_token_kinds_or_none() {
        // seen failing: `usage` with only input and output made the route panic (a serde_json map indexed by a missing key)
        let s = acme("cost-by-hand");
        let partial = post(&s, "cost", json!({ "agent": "dev", "usd": 0.5, "usage": { "input": 10, "output": 5 } }), "sponge");
        assert_eq!(partial.status(), 200, "{:?}", partial.json());
        assert_eq!(partial.json()["event"]["usage"], json!({ "input": 10, "output": 5, "cacheRead": 0, "cacheWrite": 0 }));
        let bare = ok(post(&s, "cost", json!({ "agent": "dev", "usd": 0.25 }), "sponge"));
        assert_eq!(bare["event"]["usage"]["input"], 0);
        let unpriced = ok(post(&s, "cost", json!({ "agent": "dev", "usage": { "input": 3 } }), "sponge"));
        assert_eq!((unpriced["event"]["usd"].is_null(), unpriced["event"]["unpriced"].as_bool()), (true, Some(true)));
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_budget_warns_once_pauses_at_the_limit_and_an_override_resumes() {
        let s = acme("budget");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        assert_eq!(post(&s, "cost", json!({ "agent": "dev", "usd": 1 }), "agent:dev").status(), 403, "an agent never changes money");
        let r = ok(post(&s, "cost", json!({ "agent": "dev", "usd": 8.5, "model": "m" }), "sponge"));
        assert_eq!(r["budgets"], json!([{ "scope": "dev", "state": "warning", "action": "warned" }]));
        let r = ok(post(&s, "cost", json!({ "agent": "dev", "usd": 0.5 }), "sponge"));
        assert_eq!(r["budgets"], json!([]), "the warning is given once");
        assert_eq!(ok(get(&s, "activity", "entity=agent&id=dev")) ["activity"].as_array().unwrap().iter().filter(|e| e["action"] == "budget_warning").count(), 1);
        let r = ok(post(&s, "cost", json!({ "agent": "dev", "usd": 2 }), "sponge"));
        assert_eq!(r["budgets"][0]["action"], "paused+approval_opened", "{r}");
        let a = ok(get(&s, "agent", "name=dev"));
        assert_eq!((a["status"].as_str(), a["pausedReason"].as_str()), (Some("paused"), Some("budget")));
        let pending = ok(get(&s, "approvals", "status=pending"))["approvals"].clone();
        assert_eq!((pending[0]["type"].as_str(), pending[0]["payload"]["scope"].as_str(), pending[0]["payload"]["spentUsd"].as_f64()), (Some("budget_override"), Some("dev"), Some(11.0)));
        assert_eq!(ok(get(&s, "costs", ""))["budgets"][2]["state"], "hard_stop", "company, ceo, dev");
        assert!(s.tick(now_ms()).is_empty(), "a paused agent does not run even with a wake queued");
        ok(post(&s, "cost", json!({ "agent": "dev", "usd": 1 }), "sponge"));
        assert_eq!(ok(get(&s, "approvals", "status=pending"))["approvals"].as_array().unwrap().len(), 1, "one override approval per scope");
        let d = ok(post(&s, "approval/decide", json!({ "id": pending[0]["id"], "decision": "approve", "newLimitUsd": 50 }), "sponge"));
        assert_eq!((d["effects"]["scope"].as_str(), d["effects"]["newLimitUsd"].as_f64()), (Some("dev"), Some(50.0)));
        let a = ok(get(&s, "agent", "name=dev"));
        assert_eq!((a["status"].as_str(), a["budget"]["monthlyUsd"].as_f64(), a["pausedReason"].is_null()), (Some("active"), Some(50.0), true));
        assert_eq!(s.tick(now_ms()).len(), 1, "and it runs again");
        // the company's own limit stops everyone
        ok(post(&s, "company/update", json!({ "budget": { "monthlyUsd": 5 } }), "sponge"));
        let r = ok(post(&s, "cost", json!({ "agent": "ceo", "usd": 0.01 }), "sponge"));
        assert_eq!(r["budgets"][0]["scope"], "company");
        assert_eq!(ok(get(&s, "company", ""))["pausedReason"], "budget");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_routine_every_hour_makes_an_issue_advances_next_at_and_coalesces_while_it_is_open() {
        let s = acme("routine");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        let t0 = now_ms();
        assert_eq!(post(&s, "routine", json!({ "title": "Standup", "instructions": "Report.", "agent": "dev", "schedule": { "every": { "n": 1, "unit": "weeks" } } }), "sponge").status(), 400);
        assert_eq!(post(&s, "routine", json!({ "title": "Standup", "instructions": "Report.", "agent": "dev", "schedule": { "every": { "n": 1, "unit": "hours" } } }), "agent:ceo").status(), 403);
        let r = ok(post(&s, "routine", json!({ "title": "Standup", "instructions": "Report what moved.", "agent": "dev", "parent": "ACME-1", "schedule": { "every": { "n": 1, "unit": "hours" } } }), "sponge"));
        assert_eq!((r["id"].as_str(), r["enabled"].as_bool(), r["concurrency"].as_str()), (Some("rt1"), Some(true), Some("coalesce")));
        let next = r["nextAt"].as_u64().unwrap();
        assert!(next >= t0 + 3_600_000 && next < t0 + 3_700_000, "{next} vs {t0}");
        assert!(s.tick(t0 + 1000).is_empty() && ok(get(&s, "issues", ""))["issues"].as_array().unwrap().len() == 1, "not due yet");
        let fire = next + 5;
        let started = s.tick(fire);
        let issues = ok(get(&s, "issues", "kind=issue"))["issues"].clone();
        let i = &issues[0];
        assert_eq!((issues.as_array().unwrap().len(), i["assignee"].as_str(), i["parent"].as_str(), i["origin"]["kind"].as_str(), i["origin"]["id"].as_str(), i["description"].as_str(), i["labels"][0].as_str()), (1, Some("dev"), Some("ACME-1"), Some("routine"), Some("rt1"), Some("Report what moved."), Some("routine")));
        assert!(i["title"].as_str().unwrap().starts_with("Standup · 20"), "{}", i["title"]);
        assert_eq!((started.len(), started[0]["reason"].as_str()), (1, Some("routine")), "the agent wakes for it: {started:?}");
        let r = ok(get(&s, "routines", ""))["routines"][0].clone();
        assert_eq!((r["nextAt"].as_u64(), r["lastRunAt"].as_u64(), r["lastIssue"].as_str()), (Some(fire + 3_600_000), Some(fire), Some("ACME-2")));
        s.tick(fire + 3_600_010);
        let issues = ok(get(&s, "issues", "kind=issue"))["issues"].clone();
        assert_eq!(issues.as_array().unwrap().len(), 1, "coalesce: held while ACME-2 is open");
        assert!(issues[0]["comments"][0]["text"].as_str().unwrap().starts_with("Due again"), "{}", issues[0]);
        assert_eq!(ok(get(&s, "routines", ""))["routines"][0]["nextAt"].as_u64(), Some(fire + 7_200_010), "nextAt still advances");
        ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "done" }), "sponge"));
        s.tick(fire + 7_200_020);
        assert_eq!(ok(get(&s, "issues", "kind=issue"))["issues"].as_array().unwrap().len(), 2, "closed: the next one is made");
        let now_run = ok(post(&s, "routine/run", json!({ "id": "rt1" }), "sponge"));
        assert_eq!(now_run["issue"]["id"], "ACME-4", "run now ignores the hold");
        assert!(ok(post(&s, "routine/pause", json!({ "id": "rt1" }), "sponge"))["nextAt"].is_null());
        assert!(ok(post(&s, "routine/resume", json!({ "id": "rt1" }), "sponge"))["nextAt"].is_number());
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn children_all_done_wake_the_parents_assignee_and_resolved_blockers_wake_the_blocked() {
        let s = acme("children");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Epic", "parent": "ACME-1", "assignee": "ceo" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Part A", "parent": "ACME-2", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Part B", "parent": "ACME-2", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "After A", "parent": "ACME-1", "assignee": "dev", "blockedBy": ["ACME-3"] }), "sponge"));
        s.store().take_queue("ceo").unwrap();
        s.store().take_queue("dev").unwrap();
        ok(post(&s, "issue/update", json!({ "id": "ACME-3", "status": "done" }), "sponge"));
        assert!(queue_of(&s, "ceo").is_empty(), "one child left");
        let dq = queue_of(&s, "dev");
        assert_eq!((dq.len(), dq[0]["reason"].as_str(), dq[0]["issue"].as_str()), (1, Some("blockers_resolved"), Some("ACME-5")));
        ok(post(&s, "issue/update", json!({ "id": "ACME-4", "status": "done" }), "sponge"));
        let cq = queue_of(&s, "ceo");
        assert_eq!((cq.len(), cq[0]["reason"].as_str(), cq[0]["issue"].as_str()), (1, Some("children_completed"), Some("ACME-2")));
        let started = s.tick(now_ms());
        assert_eq!(started.len(), 2);
        assert!(started[0]["prompt"].as_str().unwrap().contains("children_completed: issue ACME-2 \"Epic\""), "{}", started[0]["prompt"]);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_pending_strategy_lets_only_the_ceo_run() {
        let s = acme("strategy");
        ok(post(&s, "agent/wake", json!({ "name": "dev", "note": "go" }), "sponge"));
        ok(post(&s, "agent/wake", json!({ "name": "ceo" }), "sponge"));
        assert_eq!(post(&s, "agent/wake", json!({ "name": "dev" }), "agent:ceo").status(), 403);
        let first = s.tick(now_ms());
        assert_eq!(first.len(), 2, "no strategy filed yet: both run");
        assert!(first[0]["prompt"].as_str().unwrap().contains("first heartbeat as CEO"), "{}", first[0]["prompt"]);
        let a = ok(post(&s, "approval", json!({ "type": "strategy", "title": "Plan", "summary": "Hire two, ship one.", "payload": { "recommended": "yes" } }), "agent:ceo"));
        assert_eq!(a["requestedBy"], "agent:ceo");
        assert_eq!(post(&s, "approval", json!({ "type": "strategy", "title": "Plan again", "summary": "x" }), "agent:ceo").status(), 409);
        for r in &first { s.run_finished(r["run"].as_str().unwrap(), Some(0), None, None).unwrap(); }
        ok(post(&s, "agent/wake", json!({ "name": "dev" }), "sponge"));
        ok(post(&s, "agent/wake", json!({ "name": "ceo" }), "sponge"));
        let later = now_ms() + 20_000;
        let second = s.tick(later);
        assert_eq!((second.len(), second[0]["agent"].as_str()), (1, Some("ceo")), "{second:?}");
        assert!(!second[0]["prompt"].as_str().unwrap().contains("first heartbeat as CEO"), "the strategy is filed");
        s.run_finished(second[0]["run"].as_str().unwrap(), Some(0), None, None).unwrap();
        ok(post(&s, "approval/decide", json!({ "id": a["id"], "decision": "approve" }), "sponge"));
        assert_eq!(ok(get(&s, "company", ""))["strategyApproved"], true);
        let third = s.tick(later + 20_000);
        assert_eq!(third.iter().map(|r| r["agent"].as_str().unwrap()).collect::<Vec<_>>(), ["ceo", "dev"], "the CEO is woken by the decision, dev's wake was waiting");
        ok(post(&s, "company/pause", json!({}), "sponge"));
        ok(post(&s, "agent/wake", json!({ "name": "dev" }), "sponge"));
        assert!(s.tick(later + 100_000).is_empty(), "a paused company starts nothing");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn the_board_sync_makes_a_frame_per_goal_and_a_card_per_issue_and_keeps_a_moved_card() {
        let s = acme("board");
        ok(post(&s, "issue", json!({ "title": "Ship", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev", "description": "Make it.", "labels": ["code"] }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build part", "parent": "ACME-2", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Sell", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Launch", "parent": "ACME-4", "blockedBy": ["ACME-2"] }), "sponge"));
        let r = ok(post(&s, "board/sync", json!({}), "sponge"));
        assert_eq!((r["name"].as_str(), r["cards"].as_u64(), r["frames"].as_u64()), (Some("company"), Some(3), Some(2)), "{r}");
        let sb = pgm_storyboard_internal::Service::new(&s.root);
        let (doc, _) = sb.read("company").unwrap();
        let frame = doc.items.values().find(|i| i.kind == "frame" && i.prop_str("task") == "ACME-1").unwrap().clone();
        assert_eq!(frame.prop_str("title"), "Ship");
        let card = doc.items.values().find(|i| i.kind == "card" && i.prop_str("task") == "ACME-2").unwrap().clone();
        assert_eq!((card.parent.as_deref(), card.prop_str("status"), card.prop_str("owner"), card.prop_str("text"), card.props["tags"].clone()), (Some(frame.id.as_str()), "idea", "dev", "Make it.", json!(["code", "todo"])));
        let part = doc.items.values().find(|i| i.kind == "card" && i.prop_str("task") == "ACME-3").unwrap().clone();
        assert!(doc.links.values().any(|l| l.from.item == card.id && l.to.item == part.id && l.kind() == "splits"), "parent to child");
        let launch = doc.items.values().find(|i| i.kind == "card" && i.prop_str("task") == "ACME-5").unwrap().clone();
        assert!(doc.links.values().any(|l| l.from.item == launch.id && l.to.item == card.id && l.kind() == "depends"), "blocked by");
        assert!(frame.w >= card.x + card.w && frame.h >= part.y + part.h, "the frame holds its cards: {frame:?} {card:?} {part:?}");
        // a person moves the card; the issue changes; a sync keeps the place and updates the props
        let e = sb.read("company").unwrap().1;
        assert_eq!(sb.handle("POST", "board/apply", "", json!({ "name": "company", "etag": e, "commands": [{ "type": "move", "ids": [card.id], "dx": 100, "dy": 30 }] }).to_string().as_bytes(), "sponge").status(), 200);
        ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_progress", "title": "Build it well" }), "sponge"));
        let r2 = ok(post(&s, "board/sync", json!({}), "sponge"));
        assert_eq!((r2["cards"].as_u64(), r2["frames"].as_u64()), (Some(3), Some(2)));
        let (doc2, _) = sb.read("company").unwrap();
        let moved = &doc2.items[&card.id];
        assert_eq!((moved.x, moved.y, moved.prop_str("status"), moved.prop_str("title"), moved.props["tags"].clone()), (card.x + 100.0, card.y + 30.0, "doing", "Build it well", json!(["code", "in_progress"])));
        assert_eq!(doc2.links.len(), 2, "links are not doubled");
        assert_eq!(ok(get(&s, "board", ""))["cards"], 3);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn export_and_import_round_trip_without_this_machines_state() {
        let s = acme("export");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev"));
        ok(post(&s, "routine", json!({ "title": "Standup", "instructions": "Report.", "agent": "dev", "schedule": { "recur": "daily", "at": "09:00" } }), "sponge"));
        let run = s.tick(now_ms())[0]["run"].as_str().unwrap().to_string();
        s.run_line(&run, r#"{"type":"start","session_id":"sess-9"}"#).unwrap();
        s.run_finished(&run, Some(0), None, None).unwrap();
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev"));
        let pkg = ok(get(&s, "export", ""));
        assert_eq!((pkg["company"]["name"].as_str(), pkg["agents"].as_array().map(Vec::len), pkg["issues"].as_array().map(Vec::len), pkg["routines"].as_array().map(Vec::len)), (Some("Acme"), Some(2), Some(2), Some(1)));
        assert!(pkg["agents"][1]["session"].is_null() && pkg["issues"][1]["checkout"].is_null() && pkg.get("runs").is_none(), "{pkg}");
        assert_eq!(post(&s, "import", pkg.clone(), "sponge").status(), 409);
        let t = svc("import");
        assert_eq!(post(&t, "import", pkg.clone(), "agent:ceo").status(), 403);
        let r = ok(post(&t, "import", pkg.clone(), "mills"));
        assert_eq!(r["counts"], json!({ "agents": 2, "issues": 2, "approvals": 0, "routines": 1 }));
        let c = ok(get(&t, "company", ""));
        assert_eq!((c["name"].as_str(), c["prefix"].as_str(), c["counters"]["issue"].as_u64(), c["importedBy"].as_str()), (Some("Acme"), Some("ACME"), Some(2), Some("mills")));
        assert_eq!(ok(post(&t, "issue", json!({ "title": "Next", "parent": "ACME-1" }), "mills"))["id"], "ACME-3", "the counters carry on");
        assert_eq!(ok(get(&t, "export", ""))["issues"].as_array().map(Vec::len), Some(3));
        let _ = std::fs::remove_dir_all(&s.root);
        let _ = std::fs::remove_dir_all(&t.root);
    }

    #[test]
    fn an_agent_never_approves_pauses_or_touches_money() {
        let s = acme("forbidden");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        let a = ok(post(&s, "approval", json!({ "title": "May I?", "summary": "Please" }), "agent:dev"));
        assert_eq!(a["type"], "board_approval");
        for (path, body) in [("approval/decide", json!({ "id": a["id"], "decision": "approve" })), ("agent/pause", json!({ "name": "dev" })), ("agent/resume", json!({ "name": "dev" })), ("agent/terminate", json!({ "name": "dev" })),
            ("agent/wake", json!({ "name": "ceo" })), ("agent/update", json!({ "name": "dev", "monthlyUsd": 1000 })), ("company/update", json!({ "budget": { "monthlyUsd": 1000 } })), ("company/pause", json!({})), ("company/resume", json!({})),
            ("cost", json!({ "agent": "dev", "usd": 0 })), ("routine", json!({ "title": "x", "instructions": "y", "agent": "dev", "schedule": { "every": { "n": 1, "unit": "days" } } })), ("run/cancel", json!({ "id": "r1" })), ("tick", json!({}))] {
            let r = post(&s, path, body, "agent:dev");
            assert_eq!(r.status(), 403, "{path}: {r:?}");
            assert!(r.json()["error"].as_str().unwrap().starts_with("an agent may not"), "{path}: {r:?}");
        }
        assert_eq!(ok(get(&s, "approvals", "status=pending"))["approvals"][0]["status"], "pending");
        assert_eq!(ok(post(&s, "agent/pause", json!({ "name": "dev" }), "sponge"))["pausedReason"], "board");
        assert_eq!(post(&s, "agent/wake", json!({ "name": "dev" }), "sponge").status(), 409, "a paused agent is not woken");
        assert_eq!(ok(post(&s, "agent/resume", json!({ "name": "dev" }), "sponge"))["status"], "active");
        assert_eq!(s.handle("PUT", "company", "", b"", "sponge").status(), 405);
        assert_eq!(get(&s, "nothing", "").status(), 404);
        assert_eq!(s.handle("POST", "issue", "", b"{ not json", "sponge").status(), 400);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn the_tools_act_as_the_agent_and_answer_the_routes_json() {
        let s = acme("tools");
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        let me = crate::tools::call_tool(&s, "company_me", &json!({}), "agent:dev");
        assert_eq!((me["name"].as_str(), me["who"].as_str(), me["company"]["name"].as_str(), me["openIssues"].as_u64()), (Some("dev"), Some("agent:dev"), Some("Acme"), Some(1)), "{me}");
        assert_eq!(crate::tools::call_tool(&s, "company_issues", &json!({ "mine": true }), "agent:dev")["issues"][0]["id"], "ACME-2");
        let co = crate::tools::call_tool(&s, "company_checkout", &json!({ "id": "ACME-2", "run": "r7" }), "agent:dev");
        assert_eq!(co["checkout"]["run"], "r7");
        let busy = crate::tools::call_tool(&s, "company_checkout", &json!({ "id": "ACME-2" }), "agent:ceo");
        assert_eq!((busy["status"].as_u64(), busy["holder"].as_str()), (Some(409), Some("dev")), "{busy}");
        assert_eq!(crate::tools::call_tool(&s, "company_checkout", &json!({ "id": "ACME-2" }), "sponge")["error"], "`agent` is required");
        assert_eq!(crate::tools::call_tool(&s, "company_update", &json!({ "id": "ACME-2", "status": "in_review", "comment": "look" }), "agent:dev")["status"], "in_review");
        assert_eq!(crate::tools::call_tool(&s, "company_comment", &json!({ "id": "ACME-2", "text": "more" }), "agent:dev")["comments"].as_array().map(Vec::len), Some(2));
        let made = crate::tools::call_tool(&s, "company_create", &json!({ "title": "Sub", "parent": "ACME-2", "assignee": "ceo", "priority": "low" }), "agent:dev");
        assert_eq!((made["id"].as_str(), made["priority"].as_str()), (Some("ACME-3"), Some("low")), "{made}");
        assert!(queue_of(&s, "ceo").iter().any(|r| r["reason"] == "assigned" && r["issue"] == "ACME-3"));
        let ap = crate::tools::call_tool(&s, "company_approval", &json!({ "title": "Go?", "summary": "Yes or no", "recommended": "go", "risks": "none", "issues": ["ACME-2"] }), "agent:dev");
        assert_eq!((ap["type"].as_str(), ap["payload"]["recommended"].as_str(), ap["issues"][0].as_str()), (Some("board_approval"), Some("go"), Some("ACME-2")), "{ap}");
        let hire = crate::tools::call_tool(&s, "company_hire", &json!({ "name": "qa", "title": "QA", "role": "Tests.", "monthlyUsd": 3, "runtime": { "model": "small" } }), "agent:dev");
        assert_eq!((hire["status"].as_str(), hire["reportsTo"].as_str(), hire["budget"]["monthlyUsd"].as_f64(), hire["runtime"]["model"].as_str(), hire["approval"]["type"].as_str()), (Some("pending_approval"), Some("dev"), Some(3.0), Some("small"), Some("hire_agent")), "{hire}");
        assert_eq!(crate::tools::call_tool(&s, "company_costs", &json!({}), "agent:dev")["budgets"][0]["scope"], "company");
        assert_eq!(crate::tools::call_tool(&s, "company_agents", &json!({}), "agent:dev")["agents"].as_array().map(Vec::len), Some(3));
        assert_eq!(crate::tools::call_tool(&s, "company_issue", &json!({ "id": "ACME-3" }), "agent:dev")["ancestors"][1]["id"], "ACME-1");
        assert_eq!(crate::tools::call_tool(&s, "company_release", &json!({ "id": "ACME-2" }), "agent:dev")["checkout"], Value::Null);
        assert_eq!(crate::tools::call_tool(&s, "company_nope", &json!({}), "agent:dev")["error"], "no such tool: company_nope");
        let _ = std::fs::remove_dir_all(&s.root);
    }
}
