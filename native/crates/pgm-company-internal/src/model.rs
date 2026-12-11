//! The words of the company (spec plans/company.md): the statuses of issues, agents, runs and approvals, the status
//! moves an agent may make (a person may make any), the id makers, the agent name check, `who` (a person's username or
//! an agent run `agent:<name>`) and the rules of the spec's "Who" section as plain functions. Round 2 (5.96.0) adds the
//! orchestrator (the root agent the board talks to in the chat), the question statuses and who may answer, escalate or
//! withdraw a question, who may write an issue's documents, and the reviewer's two moves.
use serde_json::{json, Value};

/// An issue's statuses, in the order of a normal life.
pub const ISSUE_STATUSES: &[&str] = &["backlog", "todo", "in_progress", "in_review", "blocked", "done", "cancelled"];
/// The statuses an issue is finished in (fail closed: no checkout, no work).
pub const TERMINAL_STATUSES: &[&str] = &["done", "cancelled"];
/// The statuses that count as actionable work for a timer with `skipTimerWhenNoActionableWork`.
pub const ACTIONABLE_STATUSES: &[&str] = &["todo", "in_progress", "in_review"];
/// An agent's statuses.
pub const AGENT_STATUSES: &[&str] = &["active", "paused", "pending_approval", "terminated"];
/// A run's statuses (`queued` and `running` are the live ones).
pub const RUN_STATUSES: &[&str] = &["queued", "running", "succeeded", "failed", "cancelled", "timed_out"];
/// An approval's statuses.
pub const APPROVAL_STATUSES: &[&str] = &["pending", "approved", "rejected", "revision_requested", "cancelled"];
/// The approval types.
pub const APPROVAL_TYPES: &[&str] = &["hire_agent", "strategy", "budget_override", "board_approval"];
/// The priorities, most urgent first.
pub const PRIORITIES: &[&str] = &["critical", "high", "medium", "low"];
/// The kinds of an issue record.
pub const ISSUE_KINDS: &[&str] = &["goal", "issue"];
/// Why an agent wakes.
pub const WAKE_REASONS: &[&str] = &["assigned", "commented", "on_demand", "approval_decided", "children_completed", "blockers_resolved", "timer", "routine", "chat", "question", "answered", "review_requested", "changes_requested"];
/// A question's statuses (`open` waits for its recipient; `escalated` waits for the question it was passed up as).
pub const QUESTION_STATUSES: &[&str] = &["open", "answered", "escalated", "withdrawn"];
/// The recipient of a question to the board (the people), in a question's `to`.
pub const BOARD: &str = "board";
/// How many direct questions to the board an agent that is not the orchestrator may ask per UTC day when
/// `company.directPerDay` is not set.
pub const DEFAULT_DIRECT_PER_DAY: u64 = 1;
/// A routine's concurrency rules: `coalesce` and `skip` hold a due run while the last issue is open, `enqueue` always creates.
pub const CONCURRENCY: &[&str] = &["coalesce", "skip", "enqueue"];

/// The rank of a priority (0 = critical); unknown ones sort last.
pub fn priority_rank(p: &str) -> usize { PRIORITIES.iter().position(|x| *x == p).unwrap_or(PRIORITIES.len()) }

/// Is this status one an issue is finished in?
pub fn is_terminal(status: &str) -> bool { TERMINAL_STATUSES.contains(&status) }

/// May an agent move an issue from `from` to `to`? backlog → todo → in_progress → in_review → done (in_progress may go
/// straight to done when the work is verified); todo / in_progress ↔ blocked; backlog / todo / in_progress → cancelled.
/// Staying put is always fine. A person is not bound by this: see [`check_transition`].
pub fn agent_may_transition(from: &str, to: &str) -> bool {
    if from == to { return true; }
    matches!((from, to),
        ("backlog", "todo") | ("todo", "in_progress") | ("in_progress", "in_review") | ("in_review", "done") | ("in_progress", "done")
        | ("todo", "blocked") | ("in_progress", "blocked") | ("blocked", "todo") | ("blocked", "in_progress")
        | ("backlog", "cancelled") | ("todo", "cancelled") | ("in_progress", "cancelled"))
}

/// The status move checked for `who`: a person may set any known status, an agent follows [`agent_may_transition`].
/// Err: the sentence why not.
pub fn check_transition(from: &str, to: &str, who: &Who) -> Result<(), String> {
    if !ISSUE_STATUSES.contains(&to) { return Err(format!("\"{to}\" is not an issue status ({})", ISSUE_STATUSES.join(", "))); }
    if who.is_person() || agent_may_transition(from, to) { Ok(()) } else { Err(format!("an agent may not move an issue from {from} to {to}")) }
}

/// `<PREFIX>-<n>`: an issue id.
pub fn issue_id(prefix: &str, n: u64) -> String { format!("{prefix}-{n}") }
/// `r<n>`: a run id.
pub fn run_id(n: u64) -> String { format!("r{n}") }
/// `a<n>`: an approval id.
pub fn approval_id(n: u64) -> String { format!("a{n}") }
/// `rt<n>`: a routine id.
pub fn routine_id(n: u64) -> String { format!("rt{n}") }
/// `q<n>`: a question id.
pub fn question_id(n: u64) -> String { format!("q{n}") }
/// `m<n>`: a chat message id.
pub fn message_id(n: u64) -> String { format!("m{n}") }

/// A document key of an issue is a slug like an agent name (`plan`, `notes`, `result`).
pub fn check_doc_key(key: &str) -> Result<(), String> {
    check_slug(key).map_err(|_| format!("\"{key}\" is not a document key: 1 to 40 of a-z, 0-9 and - (plan, notes, result)"))
}

/// An agent name is a slug: 1 to 40 of a-z, 0-9 and -, starting with a letter or digit.
pub fn check_slug(name: &str) -> Result<(), String> {
    let ok = !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !name.starts_with('-');
    if ok { Ok(()) } else { Err(format!("\"{name}\" is not an agent name: 1 to 40 of a-z, 0-9 and -")) }
}

/// A company prefix is 1 to 10 of A-Z and 0-9 (`ACME`).
pub fn check_prefix(prefix: &str) -> Result<(), String> {
    let ok = !prefix.is_empty() && prefix.len() <= 10 && prefix.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if ok { Ok(()) } else { Err(format!("\"{prefix}\" is not an issue prefix: 1 to 10 of A-Z and 0-9")) }
}

/// A record id as a file name: letters, digits, `-` and `_` only (so an id never leaves its folder).
pub fn check_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty() && id.len() <= 60 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok { Ok(()) } else { Err(format!("\"{id}\" is not an id")) }
}

/// Who is acting: a person (their username, possibly empty for the host itself) or an agent run (`agent:<name>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who { Person(String), Agent(String) }

impl Who {
    /// `agent:<name>` is an agent; anything else is a person.
    pub fn parse(who: &str) -> Who {
        let w = who.trim();
        match w.strip_prefix("agent:") { Some(n) if !n.trim().is_empty() => Who::Agent(n.trim().to_string()), _ => Who::Person(w.to_string()) }
    }
    /// Is this a person (the board)?
    pub fn is_person(&self) -> bool { matches!(self, Who::Person(_)) }
    /// The agent's name when this is an agent.
    pub fn agent(&self) -> Option<&str> { match self { Who::Agent(n) => Some(n), Who::Person(_) => None } }
    /// The text as `who` fields hold it (`sponge`, `agent:ceo`).
    pub fn text(&self) -> String { match self { Who::Person(p) => p.clone(), Who::Agent(n) => format!("agent:{n}") } }
    /// The text an assignee field holds for this actor: the agent's name, or `@username`.
    pub fn as_assignee(&self) -> String { match self { Who::Person(p) => format!("@{p}"), Who::Agent(n) => n.clone() } }
}

/// The things only a person (the board) may do, for the 403 sentence: Err("an agent may not <what>") for an agent.
pub fn person_only(who: &Who, what: &str) -> Result<(), String> {
    if who.is_person() { Ok(()) } else { Err(format!("an agent may not {what}")) }
}

/// May `who` cancel this issue? A person always; an agent only an issue it created.
pub fn may_cancel(who: &Who, issue: &Value) -> bool { who.is_person() || issue["createdBy"].as_str() == Some(who.text().as_str()) }

/// Does `who` hold this issue (its checkout names the agent)? A person counts as holding everything.
pub fn holds(who: &Who, issue: &Value) -> bool {
    match who { Who::Person(_) => true, Who::Agent(n) => issue["checkout"]["agent"].as_str() == Some(n.as_str()) }
}

/// Is the issue assigned to `who` (an agent by name, a person as `@username`)?
pub fn assigned_to(who: &Who, issue: &Value) -> bool { issue["assignee"].as_str() == Some(who.as_assignee().as_str()) }

/// May `who` update this issue: a person always; an agent one it holds (checked out), or one assigned to it that nobody
/// else holds.
pub fn may_update(who: &Who, issue: &Value) -> bool {
    who.is_person() || holds(who, issue) || (assigned_to(who, issue) && issue["checkout"].is_null())
}

/// May `who` comment on this issue: a person always; an agent one it holds, is assigned, created, or reviews.
pub fn may_comment(who: &Who, issue: &Value) -> bool {
    who.is_person() || holds(who, issue) || assigned_to(who, issue) || issue["createdBy"].as_str() == Some(who.text().as_str()) || reviews(who, issue)
}

/// Is `who` the issue's reviewer (an agent by name, a person as `@username`)?
pub fn reviews(who: &Who, issue: &Value) -> bool { issue["reviewer"].as_str().map(|r| !r.is_empty() && r == who.as_assignee()).unwrap_or(false) }

/// The reviewer's two moves on an issue in review, allowed although it does not hold the issue: `done` (approved) and
/// `in_progress` (changes requested, with a comment).
pub fn reviewer_may_transition(from: &str, to: &str) -> bool { from == "in_review" && (to == "done" || to == "in_progress") }

/// May `who` write one of the issue's documents: a person, the assignee, the holder, the reviewer or the orchestrator
/// (`orchestrator` is its name, empty when there is none).
pub fn may_document(who: &Who, issue: &Value, orchestrator: &str) -> bool {
    who.is_person() || holds(who, issue) || assigned_to(who, issue) || reviews(who, issue) || (!orchestrator.is_empty() && who.agent() == Some(orchestrator))
}

/// May `who` answer this question: any person (the board, who may also override an agent's answer); an agent only a
/// question sent to it.
pub fn may_answer(who: &Who, question: &Value) -> bool {
    match who { Who::Person(_) => true, Who::Agent(n) => question["to"].as_str() == Some(n.as_str()) }
}

/// May `who` escalate this question: only the agent it was sent to.
pub fn may_escalate(who: &Who, question: &Value) -> bool { who.agent().map(|n| question["to"].as_str() == Some(n)).unwrap_or(false) }

/// May `who` withdraw this question: its asker or a person.
pub fn may_withdraw(who: &Who, question: &Value) -> bool { who.is_person() || question["from"].as_str() == Some(who.text().as_str()) }

/// Is this issue in the agent's own tree: it, or an ancestor, is assigned to the agent or was created by it?
/// `ancestry` is the issue followed by its parent, grandparent ... (any order works).
pub fn in_tree(agent: &str, ancestry: &[Value]) -> bool {
    let me = format!("agent:{agent}");
    ancestry.iter().any(|i| i["assignee"].as_str() == Some(agent) || i["createdBy"].as_str() == Some(me.as_str()))
}

fn is_top(a: &Value) -> bool { a["reportsTo"].as_str().map(|r| r.is_empty()).unwrap_or(true) }
fn created_key(a: &Value) -> (u64, String) { (a["createdAt"].as_u64().unwrap_or(0), a["name"].as_str().unwrap_or("").to_string()) }

/// The orchestrator: the company's root agent the board talks to, the first active agent with no `reportsTo` (by
/// `createdAt`, then name; a record without a status counts as active). None when there is no such agent.
pub fn orchestrator(agents: &[Value]) -> Option<&Value> {
    agents.iter().filter(|a| is_top(a) && a["status"].as_str().map(|s| s == "active").unwrap_or(true)).min_by_key(|a| created_key(a))
}

/// Is `name` the orchestrator among `agents`?
pub fn is_orchestrator(agents: &[Value], name: &str) -> bool { orchestrator(agents).map(|a| a["name"] == name).unwrap_or(false) }

/// Where an agent's question goes up: its boss (`reportsTo`, when that agent exists), else the orchestrator (when it is
/// not the agent itself), else the board.
pub fn up_of(agents: &[Value], name: &str) -> String {
    let me = agents.iter().find(|a| a["name"] == name);
    if let Some(b) = me.and_then(|a| a["reportsTo"].as_str()).filter(|b| !b.is_empty() && agents.iter().any(|a| a["name"] == *b)) { return b.to_string(); }
    match orchestrator(agents).and_then(|o| o["name"].as_str()) { Some(o) if o != name => o.to_string(), _ => BOARD.to_string() }
}

/// The CEO: an alias of [`orchestrator`]; when no root agent is active it falls back to round 1's choice (the first
/// agent with no `reportsTo`, else the first agent), so the org order always has a top. None without agents.
pub fn ceo(agents: &[Value]) -> Option<&Value> {
    if let Some(o) = orchestrator(agents) { return Some(o); }
    let mut tops: Vec<&Value> = agents.iter().filter(|a| a["reportsTo"].as_str().map(|r| r.is_empty()).unwrap_or(true)).collect();
    tops.sort_by_key(|a| (a["createdAt"].as_u64().unwrap_or(0), a["name"].as_str().unwrap_or("").to_string()));
    tops.first().copied().or_else(|| { let mut all: Vec<&Value> = agents.iter().collect(); all.sort_by_key(|a| (a["createdAt"].as_u64().unwrap_or(0), a["name"].as_str().unwrap_or("").to_string())); all.first().copied() })
}

/// The agents in org order: the CEO, then each level of reports (by `createdAt`, then name).
pub fn org_order(agents: &[Value]) -> Vec<Value> {
    let mut rest: Vec<Value> = agents.to_vec();
    rest.sort_by_key(|a| (a["createdAt"].as_u64().unwrap_or(0), a["name"].as_str().unwrap_or("").to_string()));
    let mut out: Vec<Value> = vec![];
    if let Some(c) = ceo(agents) { out.push(c.clone()); rest.retain(|a| a["name"] != c["name"]); }
    let mut i = 0;
    while i < out.len() {
        let boss = out[i]["name"].as_str().unwrap_or("").to_string();
        let (mine, others): (Vec<Value>, Vec<Value>) = rest.into_iter().partition(|a| a["reportsTo"].as_str() == Some(boss.as_str()));
        out.extend(mine);
        rest = others;
        i += 1;
    }
    out.extend(rest); // anyone whose boss is gone still gets a turn
    out
}

/// The heartbeat settings an agent starts with.
pub fn default_heartbeat() -> Value { json!({ "enabled": false, "intervalSec": 3600, "wakeOnDemand": true, "skipTimerWhenNoActionableWork": true, "cooldownSec": 10, "maxConcurrentRuns": 1 }) }
/// The runtime settings an agent starts with.
pub fn default_runtime() -> Value { json!({ "timeoutSec": 1800 }) }
/// The company's budget settings when none are given.
pub fn default_budget() -> Value { json!({ "warnAt": 0.8, "blockUnpriced": false }) }

/// The storyboard status a card gets for an issue status: backlog / todo → idea, in_progress / in_review / blocked →
/// doing, done → decided, cancelled → dropped.
pub fn board_status(status: &str) -> &'static str {
    match status { "backlog" | "todo" => "idea", "in_progress" | "in_review" | "blocked" => "doing", "done" => "decided", "cancelled" => "dropped", _ => "idea" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_follows_the_status_rules_and_a_person_does_not() {
        let agent = Who::parse("agent:ceo");
        let person = Who::parse("sponge");
        assert!(check_transition("backlog", "todo", &agent).is_ok());
        assert!(check_transition("in_progress", "blocked", &agent).is_ok() && check_transition("blocked", "in_progress", &agent).is_ok());
        assert!(check_transition("in_progress", "cancelled", &agent).is_ok());
        assert_eq!(check_transition("done", "todo", &agent).unwrap_err(), "an agent may not move an issue from done to todo");
        assert!(check_transition("in_review", "cancelled", &agent).is_err(), "an issue under review is the board's");
        assert!(check_transition("done", "todo", &person).is_ok());
        assert!(check_transition("todo", "flying", &person).is_err());
        assert_eq!((agent.agent(), person.is_person(), agent.text(), person.as_assignee()), (Some("ceo"), true, "agent:ceo".into(), "@sponge".into()));
        assert_eq!(Who::parse("agent:"), Who::Person("agent:".into()), "an empty agent name is not an agent");
    }

    #[test]
    fn ids_names_and_the_org_order() {
        assert_eq!((issue_id("ACME", 3), run_id(1), approval_id(2), routine_id(4)), ("ACME-3".into(), "r1".into(), "a2".into(), "rt4".into()));
        assert!(check_slug("ceo-2").is_ok() && check_slug("Ceo").is_err() && check_slug("-x").is_err() && check_slug("").is_err());
        assert!(check_prefix("ACME").is_ok() && check_prefix("acme").is_err());
        assert!(check_id("ACME-1").is_ok() && check_id("../x").is_err());
        let agents = vec![json!({ "name": "dev", "reportsTo": "ceo", "createdAt": 2 }), json!({ "name": "ceo", "createdAt": 1 }), json!({ "name": "qa", "reportsTo": "dev", "createdAt": 3 }), json!({ "name": "late-top", "createdAt": 4 })];
        assert_eq!(ceo(&agents).unwrap()["name"], "ceo");
        assert_eq!(org_order(&agents).iter().map(|a| a["name"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["ceo", "dev", "qa", "late-top"]);
        assert_eq!(board_status("in_review"), "doing");
        assert!(in_tree("dev", &[json!({ "id": "A-2", "assignee": "qa" }), json!({ "id": "A-1", "createdBy": "agent:dev" })]));
        assert!(!in_tree("dev", &[json!({ "id": "A-2", "assignee": "qa" })]));
    }

    #[test]
    fn the_orchestrator_is_the_first_active_root_and_questions_go_up_to_it() {
        let agents = vec![json!({ "name": "old", "status": "terminated", "createdAt": 0 }), json!({ "name": "ceo", "status": "active", "createdAt": 1 }),
            json!({ "name": "lead", "reportsTo": "ceo", "status": "active", "createdAt": 2 }), json!({ "name": "dev", "reportsTo": "lead", "status": "active", "createdAt": 3 }), json!({ "name": "stray", "reportsTo": "gone", "status": "active", "createdAt": 4 })];
        assert_eq!(orchestrator(&agents).unwrap()["name"], "ceo");
        assert_eq!(ceo(&agents).unwrap()["name"], "ceo", "the alias");
        assert!(is_orchestrator(&agents, "ceo") && !is_orchestrator(&agents, "dev"));
        assert_eq!((up_of(&agents, "dev"), up_of(&agents, "lead"), up_of(&agents, "ceo"), up_of(&agents, "stray")), ("lead".into(), "ceo".into(), "board".into(), "ceo".into()));
        assert_eq!((question_id(3), message_id(4)), ("q3".into(), "m4".into()));
        let q = json!({ "from": "agent:dev", "to": "lead" });
        let (dev, lead, person) = (Who::parse("agent:dev"), Who::parse("agent:lead"), Who::parse("sponge"));
        assert!(may_answer(&lead, &q) && !may_answer(&dev, &q) && may_answer(&person, &q));
        assert!(may_escalate(&lead, &q) && !may_escalate(&person, &q));
        assert!(may_withdraw(&dev, &q) && !may_withdraw(&lead, &q) && may_withdraw(&person, &q));
        let issue = json!({ "assignee": "dev", "reviewer": "lead", "status": "in_review" });
        assert!(reviews(&lead, &issue) && may_document(&lead, &issue, "ceo") && may_document(&Who::parse("agent:ceo"), &issue, "ceo") && !may_document(&Who::parse("agent:qa"), &issue, "ceo"));
        assert!(reviewer_may_transition("in_review", "in_progress") && !reviewer_may_transition("todo", "done"));
        assert!(check_doc_key("plan").is_ok() && check_doc_key("../x").is_err());
    }
}
