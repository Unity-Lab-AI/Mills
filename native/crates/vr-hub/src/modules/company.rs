//! PGM Company on the hub (T-461 phases 5–6; the spec: team note plans/company.md): `/api/company/<rest>` mounts
//! `pgm_company_internal::Service` on a worktree of the signed-in account, so a company lives as `<worktree>/.company/`
//! next to the project's files (committed with it), never in the hub's data. Every route of the library passes through as
//! it is (`company`, `agents`, `issues`, `approvals`, `runs`, `costs`, `routines`, `activity`, `tick`, `board/sync`,
//! `export` …); the hub adds `GET tools` (the tool set the Work tools and the native MCP server list) and `GET` / `POST hub`
//! (whether THIS hub runs the company's heartbeats).
//!
//! Which worktree: as the storyboard (5.93.0): `?project=<name>` (or the body's `project`) is the person's own worktree of
//! that project (`work/<username>`, made when it is missing), else the request names a Work session (`?session=`, "" = the
//! first). A path never comes from the request; a project not shared with the account is 403.
//!
//! **Heartbeats on the hub.** A company switched on here (`POST hub { on: true }`, kept in `<data>/Company/hub.json` as
//! `<owner>/<project>`) is ticked every 15 s by `start`: the library's scheduler says which agents wake (queued wakes,
//! due timers, due routines, budgets), and each run is a **Work run of the owner**: one Work session per agent (titled
//! `Company · <agent>`, on the project, with the agent's provider and model; resumed on every heartbeat, made again when
//! it is gone), fed the library's heartbeat prompt through `POST /api/chat`, so the agent has the hub's tools (the
//! `company_*` ones act as `agent:<name>`, the rest as the owner) and the owner's providers, limits and ledgers. The run's
//! events are translated into jcode's `run --ndjson` lines for the library (`start`, `tokens`, `text_delta`, `tool_start`,
//! `done`), so the same records, costs, budgets and follow-up wakes come out as on a local daemon. A run longer than the
//! agent's `timeoutSec` is stopped (`/api/stop`) and recorded `timed_out`. On the dev hub the loop is off unless config
//! `devAllow` names `company` (one-hub jobs run on live only).
//!
//! **A run's `company_*` tools** (`tool`, through `AiHub::company_tool`): the session's worktree is the company's folder;
//! when the session is an agent's own (the agent record's `session` names it) the call is the agent's (`agent:<name>`),
//! else the person's own. The library refuses what an agent may not do (approve, pause, change budgets).
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

use super::{answer, Routed};
use crate::front::{Hub, Req};
use pgm_ai_internal::sessions;
use pgm_ai_internal::work::Caller;
use pgm_company_internal::{call_tool, tool_specs, Reply, Service};
use pgm_core_internal::json::{read_json, s, write_json};
use pgm_core_internal::now_ms;
use pgm_identity_internal::Account;

/// How often the hub asks every switched-on company's scheduler what is due.
const TICK_SECS: u64 = 15;
/// The longest a heartbeat may run when the agent names no `timeoutSec`.
const DEFAULT_TIMEOUT_SECS: u64 = 1800;

fn registry_path(hub: &Hub) -> PathBuf { hub.mods.mills_dir().join("Company").join("hub.json") }
/// `{ "<owner>/<project>": { on, since, by } }`.
fn registry(hub: &Hub) -> Value { read_json(&registry_path(hub)).filter(Value::is_object).unwrap_or_else(|| json!({})) }
fn set_registry(hub: &Hub, owner: &str, project: &str, on: bool, by: &str) -> bool {
    let p = registry_path(hub);
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let mut r = registry(hub);
    r[format!("{owner}/{project}")] = json!({ "on": on, "since": now_ms(), "by": by });
    write_json(&p, &r);
    on
}
fn is_on(hub: &Hub, owner: &str, project: &str) -> bool { registry(hub)[format!("{owner}/{project}")]["on"] == json!(true) }

/// The library's service over the worktree the request names, with the project's name (empty for a session's scratch
/// folder). Err: the answer to give instead (404, 403, 400 as the storyboard's).
fn service_for(hub: &Arc<Hub>, a: &Account, r: &Req, body: &Value) -> Result<(Service, String), Routed> {
    let project = r.param("project").filter(|p| !p.trim().is_empty()).or_else(|| body["project"].as_str().filter(|p| !p.trim().is_empty()).map(str::to_string));
    let w = &hub.mods.work;
    if let Some(p) = project {
        let pj = match w.wt.project(p.trim()) { Ok(pj) => pj, Err(e) => return Err(answer(404, json!({ "error": e }))) };
        if !w.may_open(a, &pj.name) { return Err(answer(403, pgm_ai_internal::work::Work::not_shared(&pj.name))); }
        return match tokio::task::block_in_place(|| w.wt.ensure(&a.username, &pj.name)) {
            Ok(wd) => { pgm_ai_internal::projects::used(a, &pj.name); Ok((Service::new(wd.dir), pj.name.clone())) }
            Err(e) => Err(answer(500, json!({ "error": format!("Could not prepare your worktree of {}: {e}", pj.name) }))),
        };
    }
    let want = sessions::wanted(r, body);
    let Some(sx) = sessions::resolve(a, &want) else { return Err(answer(404, json!({ "error": "No such session." }))) };
    match w.session_wt(a, &sx) {
        Ok(wd) => Ok((Service::new(wd.dir), wd.project.clone())),
        Err(e) => Err(answer(400, json!({ "error": format!("This session has no worktree to keep a company in: {e}") }))),
    }
}

fn to_routed(reply: Reply) -> Routed {
    match reply {
        Reply::Json(status, v) => answer(status, v),
        Reply::Bytes { status, mime, headers, bytes } => {
            let mut b = hyper::Response::builder().status(status).header("content-type", mime).header("content-length", bytes.len()).header("x-content-type-options", "nosniff");
            for (k, v) in headers { b = b.header(k, v); }
            Routed::Answer(b.body(crate::front::full(bytes)).expect("response"))
        }
    }
}

/// `/api/company/<rest>` for a signed-in account.
pub async fn route(hub: &Arc<Hub>, r: &Req, a: &Account, rest: &str) -> Routed {
    let rest = rest.trim_matches('/');
    let body = if r.method == hyper::Method::POST && !r.body.is_empty() { r.json() } else { Value::Null };
    if r.method == hyper::Method::POST && !r.body.is_empty() && body.is_null() { return answer(400, json!({ "error": "That request is not valid JSON." })); }
    if rest == "tools" && r.method == hyper::Method::GET { return answer(200, json!({ "tools": tool_specs() })); }
    let (svc, project) = match service_for(hub, a, r, &body) { Ok(x) => x, Err(x) => return x };
    if rest == "hub" {
        if project.is_empty() { return answer(400, json!({ "error": "Only a company in a project can run on the hub (not one in a scratch folder)." })); }
        if r.method == hyper::Method::POST {
            let on = body["on"] == json!(true);
            if on && !hub.mods.instance.allows("company") { return answer(409, json!({ "error": "This hub does not run company heartbeats (the dev hub leaves one-hub jobs to live).", "on": false })); }
            set_registry(hub, &a.username, &project, on, &a.username);
            return answer(200, json!({ "on": on, "project": project, "owner": a.username, "everySec": TICK_SECS }));
        }
        return answer(200, json!({ "on": is_on(hub, &a.username, &project), "project": project, "owner": a.username, "everySec": TICK_SECS, "allowed": hub.mods.instance.allows("company") }));
    }
    // one scheduler step by hand (the screen's Tick): what is due starts here and now, as the hub's loop would start it
    if rest == "tick" && r.method == hyper::Method::POST {
        let root = svc.root.clone();
        let specs = { let root = root.clone(); tokio::task::spawn_blocking(move || Service::new(root).tick(now_ms())).await.unwrap_or_default() };
        for spec in &specs {
            let (h, a2, root, project, spec) = (hub.clone(), a.clone(), root.clone(), project.clone(), spec.clone());
            tokio::spawn(async move { run_one(h, a2, project, root, spec).await; });
        }
        return answer(200, json!({ "started": specs.iter().map(|x| json!({ "run": x["run"], "agent": x["agent"], "issue": x["issue"], "reasons": x["reasons"] })).collect::<Vec<_>>(), "runner": "hub" }));
    }
    let (method, path, query, bytes, who) = (r.method.as_str().to_string(), rest.to_string(), r.query.clone(), r.body.to_vec(), a.username.clone());
    match tokio::task::spawn_blocking(move || svc.handle(&method, &path, &query, &bytes, &who)).await {
        Ok(reply) => to_routed(reply),
        Err(_) => answer(500, json!({ "error": "The company request failed." })),
    }
}

/// The heartbeats going on this hub right now: the agent's Work session id → its name. The library writes the agent's
/// `session` only when the run has ended, so while it runs the hub itself remembers whose session it is (a tool call in
/// the run's first seconds is already the agent's).
fn running() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// The agent whose own Work session this is: a heartbeat going right now, else the agent record whose `session` names it.
fn agent_of(svc: &Service, sid: &str) -> Option<String> {
    if sid.is_empty() { return None; }
    if let Some(n) = running().lock().unwrap_or_else(|e| e.into_inner()).get(sid) { return Some(n.clone()); }
    let Reply::Json(200, v) = svc.handle("GET", "agents", "", b"", "hub") else { return None };
    v["agents"].as_array()?.iter().find(|a| a["session"].as_str() == Some(sid)).map(|a| s(a, "name"))
}

/// A Work run's `company_*` tool (`AiHub::company_tool`): on the session's worktree, as the agent whose session it is, else
/// as the person. Answers in the team tools' shape (`{ ok, result }` / `{ ok: false, error }`).
pub fn tool(hub: &Hub, caller: &Caller, a: &Account, name: &str, args: &Value) -> Value {
    let Some(sx) = sessions::resolve(a, &caller.session) else { return json!({ "ok": false, "error": "No such session." }) };
    let wd = match hub.mods.work.session_wt(a, &sx) { Ok(wd) => wd, Err(e) => return json!({ "ok": false, "error": format!("This session has no worktree to keep a company in: {e}") }) };
    let svc = Service::new(wd.dir);
    let who = match agent_of(&svc, &sx.sid) { Some(n) => format!("agent:{n}"), None => a.username.clone() };
    let v = call_tool(&svc, name, args, &who);
    if v["error"].is_null() { json!({ "ok": true, "result": v }) } else { json!({ "ok": false, "error": v["error"].as_str().unwrap_or("the company tool failed").to_string() }) }
}

// ----- heartbeats as Work runs of the owner -----

/// The background loop: every switched-on company ticked every 15 s, each due run started as a Work run of its owner.
pub fn start(hub: &Arc<Hub>) {
    if !hub.mods.instance.allows("company") { println!("[vr-hub] company heartbeats are off on this hub (dev; config devAllow \"company\" turns them on)"); return; }
    let h = hub.clone();
    super::forever("company heartbeats", move || { let h = h.clone(); async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        loop { tick_all(&h).await; tokio::time::sleep(std::time::Duration::from_secs(TICK_SECS)).await; }
    } });
}

/// One tick of every company switched on here.
async fn tick_all(hub: &Arc<Hub>) {
    let reg = registry(hub);
    let Some(entries) = reg.as_object() else { return };
    for (key, v) in entries {
        if v["on"] != json!(true) { continue; }
        let Some((owner, project)) = key.split_once('/') else { continue };
        let Some(a) = hub.mods.auth.account(owner) else { continue };
        let w = hub.mods.work.clone(); let (u, p) = (owner.to_string(), project.to_string());
        let Ok(Ok(wd)) = tokio::task::spawn_blocking(move || w.wt.ensure(&u, &p)).await else { continue };
        let root = wd.dir.clone();
        let specs = { let root = root.clone(); tokio::task::spawn_blocking(move || Service::new(root).tick(now_ms())).await.unwrap_or_default() };
        for spec in specs {
            let (h, a, root, project) = (hub.clone(), a.clone(), root.clone(), project.to_string());
            tokio::spawn(async move { run_one(h, a, project, root, spec).await; });
        }
    }
}

/// A request of the owner's own, as if their page sent it.
fn req(method: hyper::Method, path: &str, body: Value) -> Req {
    Req { method, path: path.into(), query: String::new(), headers: hyper::HeaderMap::new(), body: bytes::Bytes::from(body.to_string()), peer: std::net::SocketAddr::from(([127, 0, 0, 1], 0)) }
}
async fn body_json(resp: hyper::Response<crate::front::Body>) -> Value {
    use http_body_util::BodyExt;
    match resp.into_body().collect().await { Ok(b) => serde_json::from_slice(&b.to_bytes()).unwrap_or(Value::Null), Err(_) => Value::Null }
}

/// The agent's own Work session on the project, made when it has none (or its old one is gone): `Company · <agent>`, in
/// the background (it never opens on the owner's screen), with the agent's provider and model.
async fn session_for(hub: &Arc<Hub>, a: &Account, project: &str, agent: &str, runtime: &Value, resume: &str) -> Result<String, String> {
    if !resume.is_empty() && sessions::resolve(a, resume).is_some() { return Ok(resume.to_string()); }
    // `home`: on the owner's own worktree of the project, where the company's files are (a session of its own would be another
    // checkout, without the uncommitted .company/)
    let mut b = json!({ "project": project, "title": format!("Company · {agent}"), "background": true, "home": true });
    let (prov, model) = (s(runtime, "provider"), s(runtime, "model"));
    if !prov.is_empty() { b["provider"] = json!(prov); }
    if !model.is_empty() { b["model"] = json!(model); }
    let Some(Routed::Answer(resp)) = super::work::route(hub, &req(hyper::Method::POST, "/api/work/sessions/new", b), a).await else { return Err("The hub could not make a Work session for the agent.".into()) };
    let status = resp.status().as_u16();
    let v = body_json(resp).await;
    if status != 200 { return Err(format!("The hub refused a Work session for the agent: {}", v["error"].as_str().unwrap_or("no reason given"))); }
    let sid = s(&v, "id");
    if sid.is_empty() { Err("The hub made a Work session without an id.".into()) } else { Ok(sid) }
}

/// One heartbeat: the agent's Work session gets the library's prompt; the run's events become ndjson lines for the library.
async fn run_one(hub: Arc<Hub>, a: Account, project: String, root: PathBuf, spec: Value) {
    let svc = Service::new(root.clone());
    let (run, agent) = (s(&spec, "run"), s(&spec, "agent"));
    let line = |svc: &Service, v: Value| { let _ = svc.run_line(&run, &v.to_string()); };
    let sid = match session_for(&hub, &a, &project, &agent, &spec["runtime"], &s(&spec, "resume")).await {
        Ok(sid) => sid,
        Err(e) => { let _ = svc.run_started(&run, None); line(&svc, json!({ "type": "error", "message": e })); let _ = svc.run_finished(&run, None, Some(&e), Some("failed")); return; }
    };
    let _ = svc.run_started(&run, None);
    running().lock().unwrap_or_else(|e| e.into_inner()).insert(sid.clone(), agent.clone());
    line(&svc, json!({ "type": "start", "session_id": sid, "provider": spec["runtime"]["provider"], "model": spec["runtime"]["model"] }));
    let prompt = s(&spec, "prompt");
    let resp = match super::work::route(&hub, &req(hyper::Method::POST, "/api/chat", json!({ "message": prompt, "session": sid })), &a).await {
        Some(Routed::Answer(r)) => r,
        _ => { running().lock().unwrap_or_else(|e| e.into_inner()).remove(&sid); let e = "The hub did not start the agent's Work run."; line(&svc, json!({ "type": "error", "message": e })); let _ = svc.run_finished(&run, None, Some(e), Some("failed")); return; }
    };
    if resp.status().as_u16() != 200 {
        let v = body_json(resp).await;
        let e = format!("The agent's Work run was refused: {}", v["error"].as_str().unwrap_or("busy or no AI"));
        running().lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
        line(&svc, json!({ "type": "error", "message": e })); let _ = svc.run_finished(&run, None, Some(&e), Some("failed")); return;
    }
    let timeout = std::time::Duration::from_secs(spec["timeoutSec"].as_u64().filter(|t| *t > 0).unwrap_or(DEFAULT_TIMEOUT_SECS));
    let streamed = tokio::time::timeout(timeout, stream_run(&svc, &run, &sid, resp)).await;
    running().lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
    match streamed {
        Ok(Ok(())) => { let _ = svc.run_finished(&run, Some(0), None, None); }
        Ok(Err(e)) => { line(&svc, json!({ "type": "error", "message": e })); let _ = svc.run_finished(&run, None, Some(&e), Some("failed")); }
        Err(_) => {
            let _ = super::work::route(&hub, &req(hyper::Method::POST, "/api/stop", json!({ "session": sid })), &a).await;
            let e = format!("The heartbeat ran longer than {} s and was stopped.", timeout.as_secs());
            line(&svc, json!({ "type": "error", "message": e })); let _ = svc.run_finished(&run, None, Some(&e), Some("timed_out"));
        }
    }
}

/// Reads the Work run's event stream (the page's shape) and feeds the library jcode-shaped lines. Ok when the run ended.
async fn stream_run(svc: &Service, run: &str, sid: &str, resp: hyper::Response<crate::front::Body>) -> Result<(), String> {
    use http_body_util::BodyExt;
    let mut body = resp.into_body(); let mut buf = String::new();
    let (mut last_text, mut usage, mut cost, mut started, mut ended) = (String::new(), Value::Null, None::<f64>, false, false);
    let line = |v: Value| { let _ = svc.run_line(run, &v.to_string()); };
    while let Some(fr) = body.frame().await {
        let Ok(fr) = fr else { break };
        let Ok(data) = fr.into_data() else { continue };
        buf.push_str(&String::from_utf8_lossy(&data));
        while let Some(i) = buf.find('\n') {
            let l: String = buf.drain(..=i).collect();
            let Ok(ev) = serde_json::from_str::<Value>(l.trim()) else { continue };
            match ev["type"].as_str().unwrap_or("") {
                "bridge_run" => { started = true; }
                "bridge_error" if !started => return Err(s(&ev, "text")),
                "assistant" => {
                    for c in ev["message"]["content"].as_array().into_iter().flatten() {
                        if c["type"] == json!("text") { let t = s(c, "text"); if !t.trim().is_empty() { last_text = t.clone(); line(json!({ "type": "text_delta", "text": t })); } }
                        else if c["type"] == json!("tool_use") { line(json!({ "type": "tool_start", "id": c["id"], "name": c["name"] })); }
                    }
                    if ev["message"]["usage"].is_object() { usage = ev["message"]["usage"].clone(); line(tokens(&usage)); }
                }
                "result" => {
                    ended = true;
                    if ev["usage"].is_object() { usage = ev["usage"].clone(); line(tokens(&usage)); }
                    if let Some(c) = ev["total_cost_usd"].as_f64().or(ev["cost_usd"].as_f64()) { cost = Some(c); line(json!({ "type": "usage_cost", "usd": c })); }
                    // the agent's own last words (what the model said) before the harness's summary line
                    let text = if last_text.is_empty() { s(&ev, "result") } else { last_text.clone() };
                    let mut done = json!({ "type": "done", "session_id": sid, "text": text, "usage": tokens(&usage) });
                    done["cost_usd"] = match cost { Some(c) => json!(c), None => Value::Null };
                    line(done);
                    if ev["is_error"] == json!(true) { return Err(if text.is_empty() { "The run ended with an error.".into() } else { text }); }
                }
                _ => {}
            }
        }
    }
    if !started { return Err("The run never started.".into()); }
    if !ended { line(json!({ "type": "done", "session_id": sid, "text": last_text, "usage": tokens(&usage), "cost_usd": cost })); }
    Ok(())
}

/// Claude-shaped usage as jcode's `tokens` line (the same field names).
fn tokens(u: &Value) -> Value {
    json!({ "type": "tokens", "input_tokens": u["input_tokens"].as_u64().unwrap_or(0), "output_tokens": u["output_tokens"].as_u64().unwrap_or(0), "cache_read_input_tokens": u["cache_read_input_tokens"].as_u64().unwrap_or(0), "cache_creation_input_tokens": u["cache_creation_input_tokens"].as_u64().unwrap_or(0) })
}
