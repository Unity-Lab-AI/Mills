//! The `company_*` tool set (spec "Tools") as data and one dispatcher, so Jcode PGM's plugin and the hub's Work tools
//! wrap the same code: [`tool_specs`] gives every tool's name, a one-sentence description written for the model and
//! its input schema (MCP shape); [`call_tool`] runs one against a [`Service`] as `by` (`agent:<name>` inside an
//! agent's run, a username for a person) and answers the route's JSON as it is, with `error` (and `status`) on a
//! refusal. An agent's checkout is always as itself; a person names the agent. Round 2 adds six: `company_chat` (the
//! orchestrator's reply to the board), `company_ask`, `company_inbox`, `company_answer`, `company_escalate` and
//! `company_document`; `company_update` gains `reviewer`, `company_hire` `capabilities` and `skills`, `company_me`
//! `isOrchestrator`, `boss` and `openQuestions`.
use crate::model::Who;
use crate::service::{Reply, Service};
pub use pgm_storyboard_internal::tools::ToolSpec;
use serde_json::{json, Map, Value};

fn spec(name: &str, description: &str, props: Value, required: &[&str]) -> ToolSpec {
    ToolSpec { name: name.into(), description: description.into(), input_schema: json!({ "type": "object", "properties": props, "required": required }) }
}
fn s(d: &str) -> Value { json!({ "type": "string", "description": d }) }
fn n(d: &str) -> Value { json!({ "type": "number", "description": d }) }
fn list(d: &str) -> Value { json!({ "type": "array", "items": { "type": "string" }, "description": d }) }
fn en(d: &str, values: &[&str]) -> Value { json!({ "type": "string", "enum": values, "description": d }) }

/// The eighteen tools: round 1's twelve, then round 2's six, in the spec's order.
pub fn tool_specs() -> Vec<ToolSpec> {
    let id = s("The issue id, like ACME-12");
    vec![
        spec("company_me", "Who you are in the company: your agent record (title, role, boss, budget), your open issues count and the company's name and goal.", json!({}), &[]),
        spec("company_agents", "Every agent of the company: name, title, status, who they report to. Assign and create issues for them by name.", json!({}), &[]),
        spec("company_issues", "List issues, newest priority first; narrow by status (comma-separated: backlog, todo, in_progress, in_review, blocked, done, cancelled), by assignee, or mine: true for yours.",
            json!({ "status": s("Only these statuses, comma-separated"), "assignee": s("Only this agent's (or @username's)"), "mine": { "type": "boolean", "description": "Only the issues assigned to you" } }), &[]),
        spec("company_issue", "One issue in full: description, status, comments, its ancestors (up to its goal), children and blockers.", json!({ "id": id }), &["id"]),
        spec("company_checkout", "Check an issue out before working on it: you hold it until this run ends. A 409 means someone else holds it: do not retry, move on.",
            json!({ "id": id, "agent": s("The agent to check out as (only a person gives this; an agent is always itself)") }), &["id"]),
        spec("company_release", "Release an issue you hold without finishing it (your checkouts are also released when the run ends).", json!({ "id": id }), &["id"]),
        spec("company_update", "Change an issue you hold: status (done only when verified; blocked with blockedBy or a comment saying what is needed; in_review with a reviewer when a review fits), a comment, title, description, priority, assignee, reviewer, blockedBy, labels; as its reviewer, set done to approve or in_progress with a comment to ask for changes.",
            json!({ "id": id, "status": en("The new status", crate::model::ISSUE_STATUSES), "comment": s("What you did, what is left, what you need"), "title": s("A new title"), "description": s("A new description (markdown)"),
                "priority": en("The priority", crate::model::PRIORITIES), "assignee": s("An agent name, or @username for a person"), "reviewer": s("Who reviews it: an agent name, or @username for a person (empty to clear)"), "blockedBy": list("The issue ids this one waits for"), "labels": list("Labels") }), &["id"]),
        spec("company_comment", "Comment on an issue (markdown). The assignee is woken by it.", json!({ "id": id, "text": s("The comment") }), &["id", "text"]),
        spec("company_create", "Create an issue under a parent (a goal or an issue in your tree), assigned to an agent, instead of doing another agent's job yourself.",
            json!({ "title": s("A short title"), "description": s("What is to be done and how it is verified (markdown)"), "parent": s("The parent issue or goal id"), "assignee": s("An agent name, or @username"), "priority": en("The priority (default medium)", crate::model::PRIORITIES), "kind": en("goal (no parent needed) or issue", crate::model::ISSUE_KINDS) }), &["title", "parent"]),
        spec("company_approval", "Ask the board (a person) to decide something: a strategy, a budget override, or any decision; say what you recommend and the risks. You are woken when it is decided.",
            json!({ "type": en("The kind of approval (default board_approval)", crate::model::APPROVAL_TYPES), "title": s("One line"), "summary": s("The question and the context (markdown)"), "recommended": s("What you recommend"), "risks": s("The risks"), "issues": list("The issue ids it is about") }), &["title", "summary"]),
        spec("company_hire", "Propose a new agent (name, title, role, capabilities, skills, who it reports to, its monthly budget): the board must approve the hire before it works.",
            json!({ "name": s("A slug: a-z, 0-9 and -"), "title": s("The job title"), "role": s("The job description (markdown)"), "capabilities": s("What it is good at, in one short text"), "skills": list("Its skills, e.g. rust, design, testing"), "reportsTo": s("Its boss (default: you)"), "monthlyUsd": n("Its monthly budget in USD"), "runtime": { "type": "object", "description": "provider, model, profile, permissionMode, tools, toolProfile, skills, timeoutSec, prices" } }), &["name", "title", "role"]),
        spec("company_costs", "This month's spend: total, by agent, by model, and every budget's state (open, healthy, warning, hard_stop).", json!({ "month": s("YYYY-MM (default: this month)") }), &[]),
        spec("company_chat", "Reply to the board in the chat (only the orchestrator): short and plain, what you understood, what you set in motion, what you need from them.", json!({ "text": s("The message (markdown)") }), &["text"]),
        spec("company_ask", "Ask a question: by default your boss (the orchestrator: the board); to a peer by name when another specialist knows; to \"board\" directly only with a reason in direct, at most once a day. Stop working on the issue until the answer wakes you.",
            json!({ "text": s("The question, with what you need to know and why"), "to": s("Who: an agent's name, or \"board\" (default: your boss)"), "options": list("The choices, when the answer is one of them"), "issue": s("The issue it is about"), "direct": s("Why only a person can answer this (needed to ask the board directly)") }), &["text"]),
        spec("company_inbox", "Your inbox: the open questions sent to you and the issues in review you are the reviewer of (for a person: the board's questions, pending approvals and reviews).", json!({}), &[]),
        spec("company_answer", "Answer a question sent to you; with options, give choice as one of them. The asker (and everyone it was passed up from) is woken with your answer.",
            json!({ "id": s("The question id, like q3"), "text": s("The answer"), "choice": s("One of the question's options") }), &["id", "text"]),
        spec("company_escalate", "Pass a question sent to you up to your boss (the orchestrator: to the board) when you cannot decide it; the answer flows back down to the asker.",
            json!({ "id": s("The question id, like q3"), "note": s("What you add for the one above") }), &["id"]),
        spec("company_document", "Write a document of an issue (key plan, notes or result): the whole text; give baseRev (the rev you read) so a change by someone else is not overwritten (409).",
            json!({ "id": id.clone(), "key": s("The document key: plan, notes, result or another slug"), "text": s("The whole document (markdown)"), "baseRev": n("The rev you read (0 for a new document)") }), &["id", "key", "text"]),
    ]
}

fn out(r: Reply) -> Value {
    match r {
        Reply::Json(status, mut v) => { if !(200..300).contains(&status) { if let Some(o) = v.as_object_mut() { o.insert("status".into(), json!(status)); } } v }
        Reply::Bytes { status, .. } => json!({ "error": format!("unexpected bytes with status {status}"), "status": status }),
    }
}
fn fail(msg: impl Into<String>) -> Value { json!({ "error": msg.into(), "status": 400 }) }
fn str_arg(args: &Value, key: &str) -> String { args.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string() }
fn need(args: &Value, key: &str) -> Result<String, Value> { let v = str_arg(args, key); if v.is_empty() { Err(fail(format!("`{key}` is required"))) } else { Ok(v) } }
fn query(pairs: &[(&str, &str)]) -> String { pairs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", pgm_core_internal::text::urlencode(v))).collect::<Vec<_>>().join("&") }
fn get(svc: &Service, path: &str, q: &str, by: &str) -> Value { out(svc.handle("GET", path, q, b"", by)) }
fn post(svc: &Service, path: &str, body: Value, by: &str) -> Value { out(svc.handle("POST", path, "", body.to_string().as_bytes(), by)) }
/// The given keys of `args` as a body (absent ones left out).
fn pick(args: &Value, keys: &[&str]) -> Value {
    let mut m = Map::new();
    for k in keys { if let Some(v) = args.get(*k).filter(|v| !v.is_null()) { m.insert((*k).to_string(), v.clone()); } }
    Value::Object(m)
}

/// Runs one tool as `by` (`agent:<name>` in an agent's run, else a username).
pub fn call_tool(svc: &Service, name: &str, args: &Value, by: &str) -> Value {
    let by = by.trim();
    let who = Who::parse(by);
    match name {
        "company_me" => {
            let c = get(svc, "company", "", by);
            if c.get("error").is_some() { return c; }
            let mut me = match &who { Who::Agent(n) => get(svc, "agent", &query(&[("name", n)]), by), Who::Person(p) => json!({ "person": p }) };
            if let (Who::Agent(n), Some(o)) = (&who, me.as_object_mut()) {
                let agents = get(svc, "agents", "", by);
                let list = agents["agents"].as_array().cloned().unwrap_or_default();
                let is_orch = crate::model::is_orchestrator(&list, n);
                o.insert("isOrchestrator".into(), json!(is_orch));
                o.insert("boss".into(), json!(crate::model::up_of(&list, n)));
                let open = get(svc, "questions", &query(&[("to", n), ("status", "open")]), by);
                o.insert("openQuestions".into(), json!(open["questions"].as_array().map(Vec::len).unwrap_or(0)));
            }
            if let Some(o) = me.as_object_mut() {
                o.insert("who".into(), json!(who.text()));
                o.insert("company".into(), json!({ "name": c["name"], "goal": c["goal"], "prefix": c["prefix"], "status": c["status"], "strategyApproved": c["strategyApproved"], "summary": c["summary"] }));
            }
            me
        }
        "company_agents" => get(svc, "agents", "", by),
        "company_issues" => {
            let assignee = if args["mine"] == json!(true) { who.as_assignee() } else { str_arg(args, "assignee") };
            get(svc, "issues", &query(&[("status", &str_arg(args, "status")), ("assignee", &assignee)]), by)
        }
        "company_issue" => (|| { let id = need(args, "id")?; Ok(get(svc, "issue", &query(&[("id", &id)]), by)) })().unwrap_or_else(|e| e),
        "company_checkout" => (|| {
            let id = need(args, "id")?;
            let agent = match &who { Who::Agent(n) => n.clone(), Who::Person(_) => need(args, "agent")? };
            let mut body = json!({ "id": id, "agent": agent });
            if let Some(r) = args["run"].as_str().filter(|r| !r.is_empty()) { body["run"] = json!(r); }
            Ok(post(svc, "issue/checkout", body, by))
        })().unwrap_or_else(|e| e),
        "company_release" => (|| { let id = need(args, "id")?; Ok(post(svc, "issue/release", json!({ "id": id }), by)) })().unwrap_or_else(|e| e),
        "company_update" => (|| { need(args, "id")?; Ok(post(svc, "issue/update", pick(args, &["id", "status", "comment", "title", "description", "priority", "assignee", "reviewer", "blockedBy", "labels"]), by)) })().unwrap_or_else(|e| e),
        "company_comment" => (|| { let (id, text) = (need(args, "id")?, need(args, "text")?); Ok(post(svc, "issue/comment", json!({ "id": id, "text": text }), by)) })().unwrap_or_else(|e| e),
        "company_create" => (|| { need(args, "title")?; Ok(post(svc, "issue", pick(args, &["title", "description", "parent", "assignee", "priority", "kind", "labels", "blockedBy"]), by)) })().unwrap_or_else(|e| e),
        "company_approval" => (|| {
            let title = need(args, "title")?;
            let mut body = json!({ "title": title, "summary": str_arg(args, "summary"), "payload": pick(args, &["recommended", "risks"]) });
            let kind = str_arg(args, "type");
            if !kind.is_empty() { body["type"] = json!(kind); }
            if let Some(i) = args.get("issues") { body["issues"] = i.clone(); }
            Ok(post(svc, "approval", body, by))
        })().unwrap_or_else(|e| e),
        "company_hire" => (|| { need(args, "name")?; need(args, "title")?; Ok(post(svc, "agent", pick(args, &["name", "title", "role", "capabilities", "skills", "reportsTo", "monthlyUsd", "runtime", "heartbeat", "budget"]), by)) })().unwrap_or_else(|e| e),
        "company_costs" => get(svc, "costs", &query(&[("month", &str_arg(args, "month"))]), by),
        "company_chat" => (|| { let text = need(args, "text")?; Ok(post(svc, "chat", json!({ "text": text }), by)) })().unwrap_or_else(|e| e),
        "company_ask" => (|| { need(args, "text")?; Ok(post(svc, "question", pick(args, &["text", "to", "options", "issue", "direct"]), by)) })().unwrap_or_else(|e| e),
        "company_inbox" => get(svc, "inbox", "", by),
        "company_answer" => (|| { need(args, "id")?; Ok(post(svc, "question/answer", pick(args, &["id", "text", "choice"]), by)) })().unwrap_or_else(|e| e),
        "company_escalate" => (|| { need(args, "id")?; Ok(post(svc, "question/escalate", pick(args, &["id", "note"]), by)) })().unwrap_or_else(|e| e),
        "company_document" => (|| { need(args, "id")?; need(args, "key")?; Ok(post(svc, "issue/document", pick(args, &["id", "key", "text", "baseRev"]), by)) })().unwrap_or_else(|e| e),
        other => fail(format!("no such tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_specs_cover_the_spec() {
        let names: Vec<String> = tool_specs().iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, ["company_me", "company_agents", "company_issues", "company_issue", "company_checkout", "company_release", "company_update", "company_comment", "company_create", "company_approval", "company_hire", "company_costs",
            "company_chat", "company_ask", "company_inbox", "company_answer", "company_escalate", "company_document"]);
        assert_eq!(names, crate::prompt::TOOL_NAMES, "the prompt names the same tools");
        for t in tool_specs() { assert!(t.input_schema["type"] == "object" && t.description.ends_with('.') && t.description.len() < 400, "{}", t.name); }
    }
}
