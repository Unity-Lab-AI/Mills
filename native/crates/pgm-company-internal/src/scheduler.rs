//! The scheduler (spec "The scheduler" and "RunSpec"): plain code, no model in the loop. One [`tick`] first resumes
//! the scopes a new month put back under their budget, then fires the routines that are due (an issue each, unless
//! their concurrency rule holds it while the last one is open), then walks the active agents in org order and starts
//! one run for each that has queued wakes (coalesced into one run with `reasons`) or a due timer, unless the company
//! is paused, a `strategy` approval is pending and it is not the CEO, it has as many live runs as it may, it is within
//! its cooldown, or its budget (or the company's) is at the hard stop. The host runs each RunSpec and reports back
//! through [`run_started`], [`run_line`] (the jcode `run --ndjson` events: `start` / `session` for the session id,
//! `tokens` and `usage_cost` for usage and cost, `done` for the text, `error`) and [`run_finished`], which records the
//! cost event, releases the agent's checkouts, applies the budgets (warn once, pause + `budget_override` approval),
//! notes the agent's `session` and `lastRunAt`, and queues the follow-up wakes (`children_completed`,
//! `blockers_resolved`). Round 2: the root agent's prompt is the orchestrator's (with the chat since its last run), every
//! prompt lists the questions to the agent, the answers that woke it and the roster; a run woken by `chat` that ends
//! without a `company_chat` reply leaves its final text in the chat, so a reply is never lost.
use crate::model::{self, Who};
use crate::service::{self, err_reply, Reply, Service};
use crate::store::{self, Store};
use crate::{budget, prompt};
use pgm_context_internal::ledger::{parse_usage, Prices, Usage};
use pgm_core_internal::{now_ms, Error, Result};
use serde_json::{json, Value};

/// Who the scheduler is in the activity log and as the requester of a budget approval.
pub const SCHEDULER: &str = "scheduler";

fn lim(v: &Value, k: &str, default: u64) -> u64 { v[k].as_u64().or_else(|| v[k].as_f64().map(|f| f.max(0.0) as u64)).unwrap_or(default) }
fn live(r: &Value) -> bool { matches!(r["status"].as_str(), Some("queued") | Some("running")) }

/// One tick at `now`: the RunSpecs to start (empty when nothing is due or there is no company).
pub fn tick(svc: &Service, now: u64) -> Vec<Value> {
    let s = svc.store();
    let Some(mut c) = s.company() else { return vec![] };
    let month = store::month_of(now);
    let totals = budget::month_totals(&s, &month);
    let wa = service::warn_at(&c);
    // the month rolled over: what was paused for its budget and is under it again resumes
    if c["pausedReason"] == "budget" && budget::state(budget::limit_of(&c["budget"]), totals.total_usd, wa) != "hard_stop" {
        service::set_paused(&mut c, false, "budget");
        let _ = s.write_company(&c);
        let _ = s.append_activity(SCHEDULER, "resume", "company", c["prefix"].as_str().unwrap_or(""), Some(json!({ "reason": "budget", "month": month })));
    }
    let mut agents = s.agents();
    for a in agents.iter_mut() {
        let name = a["name"].as_str().unwrap_or("").to_string();
        if a["pausedReason"] == "budget" && budget::state(budget::limit_of(&a["budget"]), budget::spent_by(&totals, &name), wa) != "hard_stop" {
            service::set_paused(a, false, "budget");
            let _ = s.write_agent(a);
            let _ = s.append_activity(SCHEDULER, "resume", "agent", &name, Some(json!({ "reason": "budget", "month": month })));
        }
    }
    if c["status"] == "paused" { return vec![]; }
    for r in s.routines() {
        if r["enabled"].as_bool().unwrap_or(true) && r["nextAt"].as_u64().map(|t| t <= now).unwrap_or(false) { let _ = fire_routine(svc, &s, &c, &r, now, false); }
    }
    let strategy_pending = s.approvals().iter().any(|a| a["type"] == "strategy" && a["status"] == "pending");
    let ceo = model::ceo(&agents).and_then(|a| a["name"].as_str()).unwrap_or("").to_string();
    let company_stop = budget::state(budget::limit_of(&c["budget"]), totals.total_usd, wa) == "hard_stop";
    let runs = s.runs();
    let queue = s.queue();
    let mut started = vec![];
    for a in model::org_order(&agents) {
        let name = a["name"].as_str().unwrap_or("").to_string();
        if a["status"] != "active" || company_stop { continue; }
        if strategy_pending && name != ceo { continue; }
        if budget::state(budget::limit_of(&a["budget"]), budget::spent_by(&totals, &name), wa) == "hard_stop" { continue; }
        let hb = &a["heartbeat"];
        if runs.iter().filter(|r| r["agent"] == name.as_str() && live(r)).count() as u64 >= lim(hb, "maxConcurrentRuns", 1).max(1) { continue; }
        let last = a["lastRunAt"].as_u64();
        if last.map(|l| now < l + lim(hb, "cooldownSec", 10) * 1000).unwrap_or(false) { continue; }
        let queued = queue.get(&name).and_then(|e| e["reasons"].as_array()).map(|a| !a.is_empty()).unwrap_or(false);
        let timer_due = hb["enabled"] == json!(true) && last.map(|l| l + lim(hb, "intervalSec", 3600) * 1000 <= now).unwrap_or(true)
            && (hb["skipTimerWhenNoActionableWork"] == json!(false) || service::has_actionable_work(&s, &name));
        if !queued && !timer_due { continue; }
        let mut reasons = s.take_queue(&name).unwrap_or_default();
        if timer_due { reasons.push(json!({ "reason": "timer", "at": now })); }
        let Ok(n) = s.next("run") else { continue };
        let id = model::run_id(n);
        let issue = reasons.iter().find_map(|r| r["issue"].as_str()).map(str::to_string);
        let reason = reasons.first().and_then(|r| r["reason"].as_str()).unwrap_or("timer").to_string();
        let is_ceo_first = name == ceo && c["strategyApproved"] != json!(true) && !strategy_pending;
        let text = heartbeat_prompt(&s, &c, &a, &agents, &reasons, &budget_line(&c, &a, &totals, &month), is_ceo_first);
        let mut run = json!({ "id": id, "agent": name, "issue": issue, "reason": reason, "reasons": reasons, "status": "queued", "createdAt": now, "prompt": text });
        if run["issue"].is_null() { if let Some(o) = run.as_object_mut() { o.remove("issue"); } }
        if s.write_run(&run).is_err() { continue; }
        let _ = s.append_activity(SCHEDULER, "queue", "run", &id, Some(json!({ "agent": name, "reason": run["reason"], "issue": run["issue"] })));
        let rt = &a["runtime"];
        let mut env = json!({ "COMPANY_ROOT": svc.root.display().to_string(), "COMPANY_AGENT": name, "COMPANY_RUN": id, "COMPANY_WAKE_REASON": run["reason"] });
        if let Some(i) = run["issue"].as_str() { env["COMPANY_ISSUE"] = json!(i); }
        let mut spec = json!({ "run": id, "agent": name, "issue": run["issue"], "reason": run["reason"], "reasons": run["reasons"], "prompt": run["prompt"],
            "timeoutSec": lim(rt, "timeoutSec", 1800), "runtime": { "provider": rt["provider"], "model": rt["model"], "profile": rt["profile"], "permissionMode": rt["permissionMode"], "tools": rt["tools"], "toolProfile": rt["toolProfile"], "skills": rt["skills"] }, "env": env });
        if let Some(sess) = a["session"].as_str().filter(|x| !x.is_empty()) { spec["resume"] = json!(sess); }
        if spec["issue"].is_null() { if let Some(o) = spec.as_object_mut() { o.remove("issue"); } }
        started.push(spec);
    }
    started
}

/// The month's budget sentence for an agent's prompt.
pub fn budget_line(c: &Value, a: &Value, totals: &budget::Totals, month: &str) -> String {
    let name = a["name"].as_str().unwrap_or("");
    let part = |spent: f64, limit: Option<f64>| match limit { Some(l) if l > 0.0 => format!("${spent:.2} of ${l:.2} ({:.0} %)", spent / l * 100.0), _ => format!("${spent:.2} (no limit)") };
    let mut line = format!("this month ({month}) you spent {}; the company {}.", part(budget::spent_by(totals, name), budget::limit_of(&a["budget"])), part(totals.total_usd, budget::limit_of(&c["budget"])));
    if totals.unpriced_runs > 0 { line.push_str(&format!(" {} run(s) had no price (counted as tokens).", totals.unpriced_runs)); }
    line
}

/// The agent's prompt for a run: its open issues with their ancestry, the wakes (a timer is said by their absence),
/// the questions to it, the answers that woke it and the roster; the orchestrator's also the chat since its last run.
fn heartbeat_prompt(s: &Store, c: &Value, a: &Value, agents: &[Value], reasons: &[Value], costs_line: &str, is_ceo_first: bool) -> String {
    let name = a["name"].as_str().unwrap_or("");
    let all_issues = s.issues();
    let open = |i: &Value| !model::is_terminal(i["status"].as_str().unwrap_or(""));
    let issues: Vec<Vec<Value>> = all_issues.iter().filter(|i| i["assignee"] == name && open(i)).map(|i| s.ancestry(i)).collect();
    let wake: Vec<Value> = reasons.iter().filter(|r| r["reason"] != "timer").cloned().collect();
    let roster: Vec<Value> = agents.iter().map(|x| { let mut x = x.clone(); let n = all_issues.iter().filter(|i| i["assignee"] == x["name"] && open(i)).count(); x["openIssues"] = json!(n); x }).collect();
    let questions: Vec<Value> = s.questions().into_iter().filter(|q| q["to"] == name && q["status"] == "open").collect();
    let answers: Vec<Value> = reasons.iter().filter(|r| r["reason"] == "answered").filter_map(|r| r["question"].as_str()).filter_map(|q| s.question(q)).collect();
    let mut extras = prompt::Extras { roster, questions, answers, ..Default::default() };
    if !model::is_orchestrator(agents, name) { return prompt::heartbeat_with(c, a, agents, &issues, &wake, costs_line, is_ceo_first, &extras); }
    let chat = s.chat(0);
    let last = a["lastRunAt"].as_u64().unwrap_or(0);
    let first_new = chat.iter().position(|m| m["at"].as_u64().unwrap_or(0) > last).unwrap_or(chat.len());
    extras.chat_new = chat[first_new..].to_vec();
    extras.chat_before = chat[first_new.saturating_sub(prompt::CHAT_CONTEXT)..first_new].to_vec();
    prompt::orchestrator(c, a, agents, &issues, &wake, costs_line, is_ceo_first, &extras)
}

// ---------------------------------------------------------------------------------------------------------------------
// routines

fn unit_ms(unit: &str) -> Option<u64> { match unit { "minutes" => Some(60_000), "hours" => Some(3_600_000), "days" => Some(86_400_000), _ => None } }

/// Is this a schedule: `{ every: { n, unit: minutes|hours|days } }` or `{ recur: daily|weekly|monthly, at: "HH:MM" }`?
pub fn check_schedule(sch: &Value) -> std::result::Result<(), String> {
    if let Some(e) = sch.get("every") {
        let n = e["n"].as_f64().unwrap_or(0.0);
        if n < 1.0 || n.fract() != 0.0 { return Err("`schedule.every.n` must be a whole number of at least 1".into()); }
        if unit_ms(e["unit"].as_str().unwrap_or("")).is_none() { return Err("`schedule.every.unit` must be minutes, hours or days".into()); }
        return Ok(());
    }
    if let Some(r) = sch.get("recur").and_then(Value::as_str) {
        if !["daily", "weekly", "monthly"].contains(&r) { return Err("`schedule.recur` must be daily, weekly or monthly".into()); }
        if parse_at(sch["at"].as_str().unwrap_or("09:00")).is_none() { return Err("`schedule.at` is HH:MM (UTC)".into()); }
        return Ok(());
    }
    Err("`schedule` is { every: { n, unit } } or { recur, at }".into())
}

fn parse_at(s: &str) -> Option<u64> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<u64>().ok()?, m.parse::<u64>().ok()?);
    if h > 23 || m > 59 { return None; }
    Some(h * 3600 + m * 60)
}

/// The next time (ms) a schedule is due after `from`: `every` adds its period; `recur` finds the next `at` (UTC) of
/// the next day / week / month. None for a schedule that is not one.
pub fn next_at(sch: &Value, from: u64) -> Option<u64> {
    if let Some(e) = sch.get("every") { return Some(from + e["n"].as_u64().unwrap_or(1).max(1) * unit_ms(e["unit"].as_str().unwrap_or(""))?); }
    let recur = sch["recur"].as_str()?;
    let secs = parse_at(sch["at"].as_str().unwrap_or("09:00"))?;
    let day = (from / 1000 / 86400) as i64;
    let at = |d: i64| (d as u64 * 86400 + secs) * 1000;
    match recur {
        "daily" => Some(if at(day) > from { at(day) } else { at(day + 1) }),
        "weekly" => Some(if at(day) > from { at(day) } else { at(day + 7) }),
        "monthly" => {
            let (y, m, d) = pgm_core_internal::time::civil(day);
            if at(day) > from { return Some(at(day)); }
            let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            Some(at(store::days_from_civil(ny, nm, d.min(store::days_in_month(ny, nm)))))
        }
        _ => None,
    }
}

/// A routine's due run: `nextAt` advances (saved first), then its issue is made (`<title> · <date>`, the instructions
/// as description, under `parent`, assigned to `agent`, origin routine) unless `coalesce` / `skip` hold it while the
/// last issue is open (`force` ignores that: `POST routine/run`). The issue made, or None when held.
pub fn fire_routine(svc: &Service, s: &Store, c: &Value, routine: &Value, now: u64, force: bool) -> std::result::Result<Option<Value>, Reply> {
    let mut r = routine.clone();
    let id = r["id"].as_str().unwrap_or("").to_string();
    r["nextAt"] = json!(next_at(&r["schedule"], now));
    r["lastRunAt"] = json!(now);
    s.write_routine(&r).map_err(err_reply)?;
    let concurrency = r["concurrency"].as_str().unwrap_or("coalesce");
    let open = r["lastIssue"].as_str().and_then(|i| s.issue(i)).filter(|i| !model::is_terminal(i["status"].as_str().unwrap_or("")));
    if let (false, Some(mut last)) = (force || concurrency == "enqueue", open) {
        if concurrency == "coalesce" {
            service::push_comment(&mut last, &Who::Person(format!("routine:{id}")), &format!("Due again ({}); held into this issue while it is open.", store::date_of(now)), now);
            s.write_issue(&last).map_err(err_reply)?;
        }
        s.append_activity(SCHEDULER, "hold", "routine", &id, Some(json!({ "concurrency": concurrency, "issue": last["id"] }))).map_err(err_reply)?;
        return Ok(None);
    }
    let mut body = json!({ "title": format!("{} · {}", r["title"].as_str().unwrap_or("Routine"), store::date_of(now)), "description": r["instructions"].as_str().unwrap_or(""), "assignee": r["agent"], "labels": ["routine"], "parent": Value::Null });
    if let Some(p) = r["parent"].as_str().filter(|p| !p.is_empty()) { body["parent"] = json!(p); }
    let issue = svc.create_issue(s, c, &body, &Who::Person(format!("routine:{id}")), now, Some(json!({ "kind": "routine", "id": id })))?;
    r["lastIssue"] = issue["id"].clone();
    s.write_routine(&r).map_err(err_reply)?;
    s.append_activity(SCHEDULER, "fire", "routine", &id, Some(json!({ "issue": issue["id"] }))).map_err(err_reply)?;
    Ok(Some(issue))
}

// ---------------------------------------------------------------------------------------------------------------------
// runs

fn run_of(s: &Store, id: &str) -> Result<Value> { s.run(id).ok_or_else(|| Error::status(404, format!("no such run: {id}"))) }

/// The host started the run: `running`, `startedAt`, `pid`.
pub fn run_started(svc: &Service, id: &str, pid: Option<u64>) -> Result<Value> {
    let s = svc.store();
    let mut r = run_of(&s, id)?;
    if r["status"] == "queued" { r["status"] = json!("running"); }
    r["startedAt"] = json!(now_ms());
    if let Some(p) = pid { r["pid"] = json!(p); }
    s.write_run(&r)?;
    Ok(r)
}

fn usage_value(u: &Usage) -> Value { json!({ "input": u.input, "output": u.output, "cacheRead": u.cache_read, "cacheWrite": u.cache_write }) }
fn usage_of(v: &Value) -> Usage { Usage { input: v["input"].as_u64().unwrap_or(0), output: v["output"].as_u64().unwrap_or(0), cache_read: v["cacheRead"].as_u64().unwrap_or(0), cache_write: v["cacheWrite"].as_u64().unwrap_or(0) } }
fn ev_usage(ev: &Value) -> Option<Usage> { parse_usage(ev).or_else(|| parse_usage(&ev["usage"])) }

/// One ndjson line of the run: appended raw to `runs/<id>.ndjson`; `start` / `session` / `init` give the session id,
/// `tokens` adds usage, `usage_cost` adds `usd`, `done` gives the text (and its usage / `cost_usd` / session when it
/// has them, which win over the sums), `error` the error. Answers the run record.
pub fn run_line(svc: &Service, id: &str, line: &str) -> Result<Value> {
    let s = svc.store();
    let mut r = run_of(&s, id)?;
    s.append_run_line(id, line)?;
    let Ok(ev) = serde_json::from_str::<Value>(line) else { return Ok(r) };
    let kind = ev["type"].as_str().or(ev["event"].as_str()).unwrap_or("");
    let mut changed = true;
    match kind {
        "start" | "session" | "init" => { if let Some(sid) = ev["session_id"].as_str().or(ev["session"].as_str()).or(ev["sessionId"].as_str()) { r["session"] = json!(sid); } }
        "tokens" | "usage" => { if let Some(u) = ev_usage(&ev) { let mut sum = usage_of(&r["usage"]); sum.add(&u); r["usage"] = usage_value(&sum); } }
        "usage_cost" | "cost" => { if let Some(usd) = ev["usd"].as_f64().or(ev["cost_usd"].as_f64()) { r["usd"] = json!(r["usd"].as_f64().unwrap_or(0.0) + usd); } }
        "done" | "result" => {
            if let Some(t) = ev["text"].as_str().or(ev["result"].as_str()) { r["text"] = json!(prompt::trim(t, 20_000)); }
            if let Some(u) = ev["usage"].as_object().and_then(|_| parse_usage(&ev["usage"])) { r["usage"] = usage_value(&u); }
            if let Some(usd) = ev["cost_usd"].as_f64().or(ev["usd"].as_f64()) { r["usd"] = json!(usd); }
            if let Some(sid) = ev["session_id"].as_str() { r["session"] = json!(sid); }
        }
        "error" => { r["error"] = json!(ev["message"].as_str().or(ev["error"].as_str()).or(ev["text"].as_str()).unwrap_or("the run reported an error")); }
        _ => changed = false,
    }
    if changed { s.write_run(&r)?; }
    Ok(r)
}

/// The run ended (see [`Service::run_finished`]): the final record.
pub fn run_finished(svc: &Service, id: &str, exit: Option<i32>, error: Option<&str>, status: Option<&str>) -> Result<Value> {
    let s = svc.store();
    let mut r = run_of(&s, id)?;
    let now = now_ms();
    let final_status = match status.filter(|st| service::run_status_known(st) && !live(&json!({ "status": st }))) {
        Some(st) => st.to_string(),
        None if r["status"] == "cancelled" => "cancelled".into(),
        None if error.is_some() || exit.map(|e| e != 0).unwrap_or(false) || !r["error"].is_null() => "failed".into(),
        None => "succeeded".into(),
    };
    r["status"] = json!(final_status);
    r["finishedAt"] = json!(now);
    if let Some(e) = exit { r["exit"] = json!(e); }
    if let Some(e) = error { r["error"] = json!(e); }
    let agent_name = r["agent"].as_str().unwrap_or("").to_string();
    let agent = s.agent(&agent_name);
    // the cost event: priced by the run's own cost, else by the agent's prices, else unpriced (never $0)
    let usage = usage_of(&r["usage"]);
    let has_usage = usage.total_input() + usage.output > 0;
    let mut usd = r["usd"].as_f64();
    if usd.is_none() && has_usage {
        if let Some(a) = &agent { if let (Some(i), Some(o)) = (a["runtime"]["prices"]["inputPerM"].as_f64(), a["runtime"]["prices"]["outputPerM"].as_f64()) { usd = Some(Prices::anthropic_style(i, o).cost(&usage)); } }
    }
    if has_usage || usd.is_some() {
        let rt = agent.as_ref().map(|a| a["runtime"].clone()).unwrap_or(Value::Null);
        let mut e = json!({ "at": now, "agent": agent_name, "run": id, "provider": rt["provider"].as_str().unwrap_or(""), "model": rt["model"].as_str().unwrap_or(""), "usage": usage_value(&usage), "usd": usd });
        if let Some(i) = r["issue"].as_str() { e["issue"] = json!(i); }
        if usd.is_none() { e["unpriced"] = json!(true); r["unpriced"] = json!(true); }
        r["usd"] = json!(usd);
        s.append_cost(&e)?;
    }
    // the checkout lock goes with the run, always (the issue stays in_progress; the next heartbeat takes it again)
    let released = service::release_all(&s, &agent_name, None).map_err(|e| Error::status(e.status(), e.json()["error"].as_str().unwrap_or("the checkouts could not be released").to_string()))?;
    r["released"] = json!(released);
    // a run woken by the chat that never answered with company_chat: its final text is the reply
    if r["reasons"].as_array().map(|rs| rs.iter().any(|x| x["reason"] == "chat")).unwrap_or(false)
        && !s.chat(0).iter().any(|m| m["run"] == id && m["who"] == "agent") {
        if let Some(text) = r["text"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
            let m = crate::conversation::append_message(&s, &Who::Agent(agent_name.clone()), text, Some(id), now)?;
            r["chatFallback"] = m["id"].clone();
        }
    }
    s.write_run(&r)?;
    if let Some(mut a) = agent {
        if let Some(sess) = r["session"].as_str() { a["session"] = json!(sess); }
        a["lastRunAt"] = json!(now);
        s.write_agent(&a)?;
    }
    let budgets = apply_budgets(svc, &s, &agent_name, now)?;
    let since = r["startedAt"].as_u64().or(r["createdAt"].as_u64()).unwrap_or(0);
    for i in s.issues() { if i["status"] == "done" && i["completedAt"].as_u64().unwrap_or(0) >= since { follow_ups_for(&s, &i)?; } }
    s.append_activity(SCHEDULER, "finish", "run", id, Some(json!({ "agent": agent_name, "status": r["status"], "usd": r["usd"], "released": released, "budgets": budgets })))?;
    Ok(r)
}

/// The follow-up wakes after an issue became done: its parent's assignee when every child of the parent is finished
/// (`children_completed`), and the assignee of every issue it blocked whose blockers are now all finished
/// (`blockers_resolved`). Persons as assignees are not woken.
pub fn follow_ups_for(s: &Store, issue: &Value) -> Result<()> {
    let id = issue["id"].as_str().unwrap_or("");
    let fin = |i: &Value| model::is_terminal(i["status"].as_str().unwrap_or(""));
    let agent_of = |i: &Value| i["assignee"].as_str().filter(|a| !a.is_empty() && !a.starts_with('@')).map(str::to_string).filter(|a| s.agent(a).is_some());
    if let Some(p) = issue["parent"].as_str().and_then(|p| s.issue(p)) {
        if !fin(&p) { if let Some(a) = agent_of(&p) { let kids = s.children(p["id"].as_str().unwrap_or("")); if !kids.is_empty() && kids.iter().all(fin) { s.enqueue(&a, "children_completed", p["id"].as_str(), None)?; } } }
    }
    for b in s.issues().into_iter().filter(|b| !fin(b) && b["blockedBy"].as_array().map(|x| x.iter().any(|y| y == id)).unwrap_or(false)) {
        let Some(a) = agent_of(&b) else { continue };
        let all = b["blockedBy"].as_array().map(|x| x.iter().filter_map(Value::as_str).all(|bid| s.issue(bid).map(|i| fin(&i)).unwrap_or(true))).unwrap_or(true);
        if all { s.enqueue(&a, "blockers_resolved", b["id"].as_str(), None)?; }
    }
    Ok(())
}

/// Applies the budgets after a cost of `agent`: the company's scope and the agent's. At the warning share (once per
/// scope and month) an activity event; at the hard stop the scope is paused (`pausedReason: budget`) and a
/// `budget_override` approval is opened when none is pending for it. Answers what happened: `[{ scope, state, action }]`.
pub fn apply_budgets(svc: &Service, s: &Store, agent: &str, now: u64) -> Result<Vec<Value>> {
    let mut c = s.company().ok_or_else(|| Error::status(404, "there is no company here yet"))?;
    let month = store::month_of(now);
    let t = budget::month_totals(s, &month);
    let wa = service::warn_at(&c);
    let pending = s.approvals();
    let mut out = vec![];
    let mut scopes: Vec<(String, Option<f64>, f64, Value)> = vec![("company".into(), budget::limit_of(&c["budget"]), t.total_usd, c.clone())];
    if let Some(a) = s.agent(agent) { scopes.push((agent.to_string(), budget::limit_of(&a["budget"]), budget::spent_by(&t, agent), a)); }
    for (scope, limit, spent, mut rec) in scopes {
        let st = budget::state(limit, spent, wa);
        match st {
            "warning" => if budget::warn_once(s, &scope, &month) {
                s.append_activity(SCHEDULER, "budget_warning", if scope == "company" { "company" } else { "agent" }, &scope, Some(json!({ "month": month, "limitUsd": limit, "spentUsd": spent })))?;
                out.push(json!({ "scope": scope, "state": st, "action": "warned" }));
            },
            "hard_stop" => {
                budget::warn_once(s, &scope, &month);
                let mut actions = vec![];
                if rec["status"] == "active" {
                    service::set_paused(&mut rec, true, "budget");
                    if scope == "company" { c = rec.clone(); s.write_company(&c)?; } else { s.write_agent(&rec)?; }
                    s.append_activity(SCHEDULER, "pause", if scope == "company" { "company" } else { "agent" }, &scope, Some(json!({ "reason": "budget", "month": month, "limitUsd": limit, "spentUsd": spent })))?;
                    actions.push("paused");
                }
                if !pending.iter().any(|a| a["type"] == "budget_override" && a["status"] == "pending" && a["payload"]["scope"] == scope.as_str()) {
                    let title = if scope == "company" { "Budget exceeded: the company".to_string() } else { format!("Budget exceeded: {scope}") };
                    let summary = format!("{} spent ${spent:.2} of ${:.2} in {month} and is paused. Approve with a new monthly limit (newLimitUsd) to raise it and resume, or reject to keep it paused.", if scope == "company" { "The company".to_string() } else { format!("The agent {scope}") }, limit.unwrap_or(0.0));
                    svc.open_approval(s, "budget_override", &title, &summary, &Who::Person(SCHEDULER.into()), vec![], json!({ "scope": scope, "limitUsd": limit, "spentUsd": spent, "month": month }), now).map_err(|e| Error::status(e.status(), e.json()["error"].as_str().unwrap_or("the approval could not be opened").to_string()))?;
                    actions.push("approval_opened");
                }
                out.push(json!({ "scope": scope, "state": st, "action": actions.join("+") }));
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_advance_as_expected() {
        let from = 1792645859919u64; // 2026-10-22T05:10:59.919Z
        assert_eq!(next_at(&json!({ "every": { "n": 2, "unit": "hours" } }), from), Some(from + 7_200_000));
        let daily = next_at(&json!({ "recur": "daily", "at": "09:30" }), from).unwrap();
        assert_eq!(pgm_core_internal::time::iso_at(daily as i64), "2026-10-22T09:30:00.000Z", "later today");
        let daily2 = next_at(&json!({ "recur": "daily", "at": "05:00" }), from).unwrap();
        assert_eq!(pgm_core_internal::time::iso_at(daily2 as i64), "2026-10-23T05:00:00.000Z", "tomorrow");
        let weekly = next_at(&json!({ "recur": "weekly", "at": "05:00" }), from).unwrap();
        assert_eq!(pgm_core_internal::time::iso_at(weekly as i64), "2026-10-29T05:00:00.000Z");
        let monthly = next_at(&json!({ "recur": "monthly", "at": "05:00" }), from).unwrap();
        assert_eq!(pgm_core_internal::time::iso_at(monthly as i64), "2026-11-22T05:00:00.000Z");
        let jan31 = (store::days_from_civil(2026, 1, 31) as u64 * 86400 + 10 * 3600) * 1000;
        assert_eq!(pgm_core_internal::time::iso_at(next_at(&json!({ "recur": "monthly", "at": "09:00" }), jan31).unwrap() as i64), "2026-02-28T09:00:00.000Z", "a short month clamps the day");
        assert!(check_schedule(&json!({ "every": { "n": 0, "unit": "hours" } })).is_err());
        assert!(check_schedule(&json!({ "recur": "daily", "at": "25:00" })).is_err());
        assert!(check_schedule(&json!({ "recur": "weekly" })).is_ok());
        assert!(check_schedule(&json!({})).is_err());
    }
}
