//! A run's agents, followed as they live (T-490 / T-513). A Work run is not one AI: Claude Code spawns subagents, runs
//! shell and MCP tasks in the background and reports each of them on its stream as a `system` event. This module turns
//! those events into one small record per agent, so the hub (and the page's "My agents" panel) can show a card per agent
//! instead of one bouncing context bar:
//!
//! `{"type":"agent","agent":{"id","name","role","model","status","tool","tokens","startedAt","endedAt"}}`
//!
//! Read off the installed Claude Code binary (`tools/bin/claude`, the stream-json schema of 5.100.x):
//! - `task_started`: `task_id`, `description`, `subagent_type`, `prompt`, `parent_task_id`, `task_type`,
//!   `workflow_name`, `is_backgrounded`, `uuid`, `session_id`
//! - `task_progress`: the same, plus `last_tool_name`, `summary`, `usage{total_tokens,tool_uses,duration_ms}`
//! - `task_updated`: `patch{status,description,end_time,total_paused_ms,error,is_backgrounded}`
//! - `task_notification`: `status` (`completed` / `failed` / `stopped`), `summary`, `usage`, `output_file`, `reason`
//! - `background_tasks_changed`: `tasks[]{task_id, task_type, subagent_type, description, parent_task_id, ambient,
//!   awaited}`, a level signal that replaces the whole live set
//!
//! The record is additive to the run's journal; the raw events stay where they were. `from_event` maps one edge event
//! (`task_started` / `task_progress` / `task_updated` / `task_notification`); `agents_from_background` maps the level
//! signal, and `from_event` answers it as one `{"type":"agents","agents":[…]}` value so a caller can also just call
//! `from_event` for every line. Status words are only `running`, `waiting`, `done`, `failed`; a `task_notification`
//! closes the agent (its status is `done` or `failed`).
//!
//! The harness's per-task events carry no timestamp and no model: `startedAt` / `endedAt` pass through a `timestamp`
//! when a harness sends one, and the hub stamps what is missing when it ingests the record; `model` is passed through
//! when present (Claude Code's tasks share the run's model).
use serde_json::{json, Value};

/// The status words the page and the hub agree on.
pub const STATUSES: [&str; 4] = ["running", "waiting", "done", "failed"];

/// Map one stream-json line to an agent record. A `task_*` edge event gives
/// `{"type":"agent","agent":{…}}`; the `background_tasks_changed` level signal gives
/// `{"type":"agents","agents":[{…}, …]}` (the whole live set, replacing any earlier one); every other line, the
/// `assistant` / `result` / `user` events included, gives `None`.
pub fn from_event(ev: &Value) -> Option<Value> {
    if ev["type"].as_str() != Some("system") {
        return None;
    }
    let subtype = ev["subtype"].as_str().unwrap_or("");
    match subtype {
        "task_started" => Some(agent_value(started(ev))),
        "task_progress" => Some(agent_value(progress(ev))),
        "task_updated" => Some(agent_value(updated(ev))),
        "task_notification" => Some(agent_value(notified(ev))),
        "background_tasks_changed" => {
            let list = agents_from_background(ev);
            if list.is_empty() { None } else { Some(json!({ "type": "agents", "agents": list })) }
        }
        _ => None,
    }
}

/// Every live task of a `background_tasks_changed` payload, as `{"type":"agent","agent":{…}}` records, all `running`.
/// The payload REPLACES the live set: a caller that keeps a list swaps its background agents for these.
pub fn agents_from_background(ev: &Value) -> Vec<Value> {
    ev["tasks"]
        .as_array()
        .map(|tasks| tasks.iter().map(|task| agent_value(background(task))).collect())
        .unwrap_or_default()
}

/// One agent record without the wrapper, the fields every event shares.
#[derive(Default)]
struct Agent {
    id: String,
    name: String,
    role: String,
    model: String,
    status: String,
    tool: String,
    tokens: Value,
    started: Value,
    ended: Value,
}

/// A task has started and is running; it is on no tool yet.
fn started(ev: &Value) -> Agent {
    Agent {
        id: text(ev, "task_id"),
        name: text(ev, "description"),
        role: role_of(ev),
        model: text(ev, "model"),
        status: "running".into(),
        tool: String::new(),
        tokens: Value::Null,
        started: stamp(ev, "timestamp"),
        ended: Value::Null,
    }
}

/// A task reports where it is: its current tool and its tokens so far. `status` is left empty (unchanged) so a hub
/// that merges records keeps whatever `task_updated` last said.
fn progress(ev: &Value) -> Agent {
    Agent {
        id: text(ev, "task_id"),
        name: text(ev, "description"),
        role: role_of(ev),
        model: text(ev, "model"),
        status: String::new(),
        tool: text(ev, "last_tool_name"),
        tokens: tokens(ev),
        started: Value::Null,
        ended: Value::Null,
    }
}

/// A task's state changed: `patch.status` (`pending` / `running` / `completed` / `failed` / `killed` / `paused`) says
/// what to show, `patch.end_time` (ms) closes it. A patch without a status changes nothing visible.
fn updated(ev: &Value) -> Agent {
    let patch = &ev["patch"];
    Agent {
        id: text(ev, "task_id"),
        name: patch.get("description").and_then(Value::as_str).unwrap_or("").into(),
        role: role_of(ev),
        model: text(ev, "model"),
        status: status_word(patch["status"].as_str()).into(),
        tool: String::new(),
        tokens: Value::Null,
        started: Value::Null,
        ended: patch.get("end_time").cloned().filter(|v| v.is_i64() || v.is_u64()).unwrap_or(Value::Null),
    }
}

/// A task reports its outcome and ends: `completed` is done, `failed` is failed, `stopped` (killed, a worker restart)
/// is done, since it no longer runs. Its summary becomes the name when it has none yet.
fn notified(ev: &Value) -> Agent {
    let status = status_word(ev["status"].as_str());
    Agent {
        id: text(ev, "task_id"),
        name: text(ev, "summary"),
        role: role_of(ev),
        model: text(ev, "model"),
        // a notification always closes the agent; an unknown status is treated as failed, never left open
        status: if status.is_empty() || status == "running" || status == "waiting" { "done".into() } else { status.into() },
        tool: String::new(),
        tokens: usage_tokens(&ev["usage"]),
        started: Value::Null,
        ended: stamp(ev, "timestamp"),
    }
}

/// One entry of the live background set: it is running, on no known tool, with no usage in the payload.
fn background(task: &Value) -> Agent {
    Agent {
        id: text(task, "task_id"),
        name: text(task, "description"),
        role: role_of(task),
        model: text(task, "model"),
        status: "running".into(),
        tool: String::new(),
        tokens: Value::Null,
        started: Value::Null,
        ended: Value::Null,
    }
}

/// A task's role: its `subagent_type` (`general-purpose`, a custom agent's name, `main-session` for a backgrounded main
/// session), else its `task_type` (`local_bash`, `mcp_task`, `local_workflow`, …), else empty.
fn role_of(ev: &Value) -> String {
    let sub = text(ev, "subagent_type");
    if !sub.is_empty() { sub } else { text(ev, "task_type") }
}

/// Claude Code's task status mapped onto the four words the page knows. `pending` and `paused` are waiting, `killed` is
/// failed, and an unknown word is left empty (no change).
fn status_word(status: Option<&str>) -> &'static str {
    match status.unwrap_or("") {
        "pending" | "paused" => "waiting",
        "running" => "running",
        "completed" => "done",
        "failed" | "killed" => "failed",
        _ => "",
    }
}

/// A string field as it is, `""` when absent (the hub merges: an empty field changes nothing it already shows).
fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// A numeric timestamp (ms) under `key`, else null.
fn stamp(v: &Value, key: &str) -> Value {
    v.get(key).cloned().filter(|x| x.is_i64() || x.is_u64()).unwrap_or(Value::Null)
}

/// `usage.total_tokens` as a number, else null.
fn tokens(ev: &Value) -> Value { usage_tokens(&ev["usage"]) }

fn usage_tokens(usage: &Value) -> Value {
    usage.get("total_tokens").cloned().filter(|x| x.is_i64() || x.is_u64()).unwrap_or(Value::Null)
}

/// `{"type":"agent","agent":{…}}` for one record.
fn agent_value(a: Agent) -> Value {
    json!({
        "type": "agent",
        "agent": {
            "id": a.id,
            "name": a.name,
            "role": a.role,
            "model": a.model,
            "status": a.status,
            "tool": a.tool,
            "tokens": a.tokens,
            "startedAt": a.started,
            "endedAt": a.ended,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: &str) -> Value { serde_json::from_str(s).expect("a JSON line") }

    // a start line as Claude Code writes it (fields from the 5.100.x stream schema)
    fn start_line() -> Value {
        line(r#"{"type":"system","subtype":"task_started","task_id":"task_01H8Z3","run_id":"run_01H8Z2","tool_use_id":"toolu_01AbC","description":"Review the auth change","subagent_type":"code-reviewer","task_type":"local_agent","is_backgrounded":true,"parent_task_id":"task_01H8Z0","spawn_depth":1,"uuid":"b1f0c3e2-1b7d-4a54-9f0e-7a6a1f2c3d4e","session_id":"0f5e6a1c-2d3b-4c5d-8e9f-0a1b2c3d4e5f"}"#)
    }

    #[test]
    fn a_started_task_is_running_with_its_name_and_role() {
        let out = from_event(&start_line()).expect("an agent record");
        assert_eq!(out["type"], "agent");
        let a = &out["agent"];
        assert_eq!(a["id"], "task_01H8Z3");
        assert_eq!(a["name"], "Review the auth change");
        assert_eq!(a["role"], "code-reviewer");
        assert_eq!(a["status"], "running");
        assert_eq!(a["tool"], "");
        assert!(a["tokens"].is_null());
        assert!(a["endedAt"].is_null());
    }

    #[test]
    fn a_progress_line_carries_the_tool_and_the_tokens() {
        let ev = line(r#"{"type":"system","subtype":"task_progress","task_id":"task_01H8Z3","run_id":"run_01H8Z2","description":"Review the auth change","subagent_type":"code-reviewer","usage":{"total_tokens":18422,"tool_uses":7,"duration_ms":51234},"last_tool_name":"Read","summary":"Reading work.rs","uuid":"c2a1d4f3-2c8e-4b65-a0f1-8b7b2a3d4e5f","session_id":"0f5e6a1c-2d3b-4c5d-8e9f-0a1b2c3d4e5f"}"#);
        let out = from_event(&ev).expect("an agent record");
        let a = &out["agent"];
        assert_eq!(a["id"], "task_01H8Z3");
        assert_eq!(a["tool"], "Read");
        assert_eq!(a["tokens"], 18422);
        assert_eq!(a["status"], ""); // unchanged: the hub keeps what task_updated last said
        assert_eq!(a["role"], "code-reviewer");
    }

    #[test]
    fn a_notification_closes_the_agent() {
        let ev = line(r#"{"type":"system","subtype":"task_notification","task_id":"task_01H8Z3","run_id":"run_01H8Z2","status":"completed","summary":"Reviewed the auth change: one finding","output_file":"/tmp/task_01H8Z3.out","usage":{"total_tokens":27103,"tool_uses":11,"duration_ms":184200},"uuid":"d3b2e5a4-3d9f-4c76-b1a2-9c8c3b4e5f60","session_id":"0f5e6a1c-2d3b-4c5d-8e9f-0a1b2c3d4e5f"}"#);
        let out = from_event(&ev).expect("an agent record");
        let a = &out["agent"];
        assert_eq!(a["status"], "done");
        assert_eq!(a["tokens"], 27103);
        assert_eq!(a["name"], "Reviewed the auth change: one finding");
        // the stream carries no timestamp: the hub stamps the end (endedAt stays null here)
        assert!(a["endedAt"].is_null());
    }

    #[test]
    fn a_failed_notification_is_failed_and_a_kill_is_failed_too() {
        let failed = line(r#"{"type":"system","subtype":"task_notification","task_id":"task_9","status":"failed","summary":"build failed"}"#);
        assert_eq!(from_event(&failed).unwrap()["agent"]["status"], "failed");
        let stopped = line(r#"{"type":"system","subtype":"task_notification","task_id":"task_9","status":"stopped","reason":"worker_restart"}"#);
        assert_eq!(from_event(&stopped).unwrap()["agent"]["status"], "done");
    }

    #[test]
    fn an_updated_task_reports_its_patch_and_closes_on_end_time() {
        let ev = line(r#"{"type":"system","subtype":"task_updated","task_id":"task_01H8Z3","patch":{"status":"completed","description":"Review the auth change","end_time":1766000012345}}"#);
        let a = &from_event(&ev).expect("an agent record")["agent"];
        assert_eq!(a["status"], "done");
        assert_eq!(a["endedAt"], 1766000012345i64);
        let paused = line(r#"{"type":"system","subtype":"task_updated","task_id":"task_01H8Z3","patch":{"status":"paused"}}"#);
        assert_eq!(from_event(&paused).unwrap()["agent"]["status"], "waiting");
    }

    #[test]
    fn the_background_set_is_the_whole_live_list() {
        let ev = line(r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"task_a","task_type":"local_bash","description":"Run the suite"},{"task_id":"task_b","task_type":"local_agent","subagent_type":"code-reviewer","description":"Review"}]}"#);
        let out = from_event(&ev).expect("an agent set");
        assert_eq!(out["type"], "agents");
        let list = out["agents"].as_array().expect("a list");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["agent"]["id"], "task_a");
        assert_eq!(list[0]["agent"]["role"], "local_bash"); // no subagent_type: the task type names its role
        assert_eq!(list[1]["agent"]["role"], "code-reviewer");
        assert_eq!(list[1]["agent"]["status"], "running");
        let empty = line(r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#);
        assert!(from_event(&empty).is_none());
    }

    #[test]
    fn everything_else_is_ignored() {
        for s in [
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"hi"}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#,
            r#"{"type":"user","message":{"role":"user","content":"go"}}"#,
            r#"{"type":"system","subtype":"task_summary","summary":"x"}"#,
            r#"{"type":"system","subtype":"init","tools":[]}"#,
        ] {
            assert!(from_event(&line(s)).is_none(), "{s}");
        }
    }
}
