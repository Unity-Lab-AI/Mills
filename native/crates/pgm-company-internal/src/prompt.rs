//! The heartbeat prompt (spec "The heartbeat prompt"): who the agent is (name, title, boss, reports, the company and
//! its goal, the month's budget line), why it is awake (the reasons, the issue and comment that woke it), its issues
//! (assigned and open, priority first, each with its goal ancestry and the last comments), the contract as a numbered
//! list, and the tools by name. The CEO's first heartbeat adds the ask to file a `strategy` approval. Plain text, no
//! markdown headings: the model reads it once per run.
//!
//! Round 2: the root agent gets [`orchestrator`] instead (the board talks to it in the chat; it breaks what the board
//! wants into goals and issues for the specialists whose capabilities fit, answers its reports' questions and replies
//! with `company_chat`); every other agent gets [`heartbeat_with`], which adds how a specialist works with the others
//! (questions to its boss, peers, the board only directly with a reason, reviews). Both list the questions to the
//! agent, the answers that woke it and the roster ([`Extras`]); an issue shows `waitingOn`, its document keys and the
//! start of its `plan`.
use crate::model::{priority_rank, Who};
use serde_json::Value;

/// The tools a heartbeat may use, by name (the `company_*` set of [`crate::tools`]).
pub const TOOL_NAMES: &[&str] = &["company_me", "company_agents", "company_issues", "company_issue", "company_checkout", "company_release", "company_update", "company_comment", "company_create", "company_approval", "company_hire", "company_costs",
    "company_chat", "company_ask", "company_inbox", "company_answer", "company_escalate", "company_document"];
/// The tools a heartbeat names: every tool, but `company_chat` only for the orchestrator (no one else may use it).
fn tool_names_for(orchestrator: bool) -> String { TOOL_NAMES.iter().filter(|t| orchestrator || **t != "company_chat").copied().collect::<Vec<_>>().join(", ") }

/// At most this many issues go into a prompt (the rest are counted).
pub const MAX_ISSUES: usize = 20;
/// How many of an issue's last comments the prompt shows.
pub const LAST_COMMENTS: usize = 3;
/// At most this many new chat messages go into the orchestrator's prompt (the latest ones).
pub const MAX_CHAT_NEW: usize = 20;
/// How many earlier chat messages the orchestrator's prompt shows for context.
pub const CHAT_CONTEXT: usize = 10;
/// At most this many questions (and as many answers) go into a prompt.
pub const MAX_QUESTIONS: usize = 15;
/// At most this many agents go into the roster.
pub const MAX_ROSTER: usize = 30;
/// How much of an issue's `plan` document the prompt shows.
pub const PLAN_CHARS: usize = 600;

/// What round 2 adds to a heartbeat, gathered by the scheduler (all empty: nothing is added).
#[derive(Debug, Clone, Default)]
pub struct Extras {
    /// The roster: every agent with `openIssues` (its open issue count) set; empty leaves the roster out.
    pub roster: Vec<Value>,
    /// The open questions sent to this agent.
    pub questions: Vec<Value>,
    /// The questions whose answers woke this agent (each with its `answer`).
    pub answers: Vec<Value>,
    /// The orchestrator only: the chat messages since its last run, oldest first.
    pub chat_new: Vec<Value>,
    /// The orchestrator only: up to [`CHAT_CONTEXT`] messages before those, for context.
    pub chat_before: Vec<Value>,
}

/// `s` cut to at most `max` characters (on a character boundary), with an ellipsis when it was cut.
pub fn trim(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { return s.to_string(); }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

fn one_line(s: &str, max: usize) -> String { trim(&s.split_whitespace().collect::<Vec<_>>().join(" "), max) }
fn str_of<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }

/// The heartbeat prompt. `issues` are the agent's open issues, each with its ancestry (the issue, then its parent,
/// grandparent ... as [`crate::store::Store::ancestry`] gives them); `wake` is the run's `reasons` list (each
/// `{ reason, issue?, comment? }`; empty for a timer); `costs_line` is the month's budget sentence (empty: none);
/// `is_ceo_first` adds the strategy ask.
pub fn heartbeat(company: &Value, agent: &Value, agents: &[Value], issues: &[Vec<Value>], wake: &[Value], costs_line: &str, is_ceo_first: bool) -> String {
    heartbeat_with(company, agent, agents, issues, wake, costs_line, is_ceo_first, &Extras::default())
}

/// [`heartbeat`] with round 2's additions: an agent with a boss gets how a specialist works with the others, and the
/// lists of [`Extras`] (questions to it, the answers that woke it, the roster) follow its issues.
#[allow(clippy::too_many_arguments)]
pub fn heartbeat_with(company: &Value, agent: &Value, agents: &[Value], issues: &[Vec<Value>], wake: &[Value], costs_line: &str, is_ceo_first: bool, extras: &Extras) -> String {
    let name = str_of(agent, "name");
    let title = str_of(agent, "title");
    let boss = str_of(agent, "reportsTo");
    let mut out = String::new();
    out.push_str(&format!("You are {name}, {title} at {}, a company of agents working in this folder.\n", str_of(company, "name")));
    let goal = str_of(company, "goal");
    if !goal.is_empty() { out.push_str(&format!("The company's goal: {}\n", one_line(goal, 400))); }
    match agents.iter().find(|a| a["name"] == boss) {
        Some(b) if !boss.is_empty() => out.push_str(&format!("You report to {boss} ({}).\n", str_of(b, "title"))),
        _ => out.push_str("You are the CEO: you report to the board (a person), who decides approvals.\n"),
    }
    let reports: Vec<String> = agents.iter().filter(|a| a["reportsTo"] == name && a["status"] != "terminated").map(|a| format!("{} ({}, {})", str_of(a, "name"), str_of(a, "title"), str_of(a, "status"))).collect();
    out.push_str(&if reports.is_empty() { "Your reports: none.\n".to_string() } else { format!("Your reports: {}.\n", reports.join(", ")) });
    let role = str_of(agent, "role");
    if !role.is_empty() { out.push_str(&format!("Your job: {}\n", trim(role, 1200))); }
    if !costs_line.is_empty() { out.push_str(&format!("Budget: {costs_line}\n")); }

    if !boss.is_empty() {
        out.push_str(&format!("\nHow you work with the others:\n- Your boss is {boss}. Questions go to your boss (company_ask), and you stop working on that issue until the answer wakes you.\n"));
        out.push_str("- Ask a peer (company_ask with to: <peer>) when another specialist knows; the roster says who is good at what.\n");
        out.push_str("- Ask the board directly only for something only a person can answer, with a reason (company_ask with to: \"board\" and direct): rarely, at most once a day.\n");
        out.push_str("- Answer the questions in your inbox first (company_answer; company_escalate passes one up to your boss).\n");
        out.push_str("- When your work is done and a review fits, set in_review with a reviewer (company_update with reviewer).\n");
    }
    push_wake(&mut out, issues, wake);
    push_issues(&mut out, issues);
    push_lists(&mut out, extras, false);
    push_contract_and_tools(&mut out, name, is_ceo_first);
    out
}

fn push_wake(out: &mut String, issues: &[Vec<Value>], wake: &[Value]) {
    out.push_str("\nWhy you are awake:\n");
    if wake.is_empty() { out.push_str("- timer: your regular heartbeat.\n"); }
    for r in wake {
        let reason = str_of(r, "reason");
        let issue = str_of(r, "issue");
        let mut line = format!("- {reason}");
        if !issue.is_empty() { line.push_str(&format!(": issue {issue}")); }
        if let Some(t) = issues.iter().find(|a| a.first().map(|i| i["id"] == issue).unwrap_or(false)).and_then(|a| a.first()) { line.push_str(&format!(" \"{}\"", one_line(str_of(t, "title"), 80))); }
        if r["comment"].is_object() { line.push_str(&format!(" ({} wrote: {})", str_of(&r["comment"], "by"), one_line(str_of(&r["comment"], "text"), 300))); }
        else if let Some(n) = r["comment"].as_str() { line.push_str(&format!(" ({})", one_line(n, 300))); }
        if let Some(q) = r["question"].as_str() { line.push_str(&format!(" (question {q})")); }
        if let Some(m) = r["message"].as_str() { line.push_str(&format!(" (chat message {m})")); }
        out.push_str(&line);
        out.push('\n');
    }
}

fn push_issues(out: &mut String, issues: &[Vec<Value>]) {
    let mut sorted: Vec<&Vec<Value>> = issues.iter().filter(|a| !a.is_empty()).collect();
    sorted.sort_by_key(|a| (priority_rank(str_of(&a[0], "priority")), a[0]["createdAt"].as_u64().unwrap_or(0)));
    out.push_str(&format!("\nYour issues ({}, priority first):\n", sorted.len()));
    if sorted.is_empty() { out.push_str("- none assigned to you.\n"); }
    for a in sorted.iter().take(MAX_ISSUES) {
        let i = &a[0];
        let chain: Vec<String> = a.iter().skip(1).rev().map(|p| format!("{} \"{}\"", str_of(p, "id"), one_line(str_of(p, "title"), 50))).collect();
        out.push_str(&format!("- {} [{}, {}] {}", str_of(i, "id"), str_of(i, "status"), str_of(i, "priority"), one_line(str_of(i, "title"), 120)));
        if !chain.is_empty() { out.push_str(&format!(" (under {})", chain.join(" > "))); }
        if let Some(b) = i["blockedBy"].as_array().filter(|b| !b.is_empty()) { out.push_str(&format!(" blocked by {}", b.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))); }
        out.push('\n');
        let d = str_of(i, "description");
        if !d.is_empty() { out.push_str(&format!("  {}\n", one_line(d, 600))); }
        let waiting = str_of(i, "waitingOn");
        if !waiting.is_empty() { out.push_str(&format!("  waiting on question {waiting}: leave it until the answer wakes you.\n")); }
        if let Some(docs) = i["documents"].as_object().filter(|d| !d.is_empty()) {
            out.push_str(&format!("  documents: {}\n", docs.iter().map(|(k, v)| format!("{k} (rev {})", v["rev"].as_u64().unwrap_or(0))).collect::<Vec<_>>().join(", ")));
            let plan = str_of(&i["documents"]["plan"], "text");
            if !plan.is_empty() { out.push_str(&format!("  plan: {}\n", one_line(plan, PLAN_CHARS))); }
        }
        if let Some(c) = i["comments"].as_array() {
            let start = c.len().saturating_sub(LAST_COMMENTS);
            for m in &c[start..] { out.push_str(&format!("  comment by {}: {}\n", str_of(m, "by"), one_line(str_of(m, "text"), 300))); }
        }
    }
    if sorted.len() > MAX_ISSUES { out.push_str(&format!("- and {} more (company_issues with mine: true lists them all).\n", sorted.len() - MAX_ISSUES)); }
}

/// One question as a line: `q3 from dev (issue ACME-2, options: a | b, direct: why): the text`.
fn question_line(q: &Value) -> String {
    let from = str_of(q, "from");
    let mut meta = vec![];
    if !str_of(q, "issue").is_empty() { meta.push(format!("issue {}", str_of(q, "issue"))); }
    if let Some(o) = q["options"].as_array().filter(|o| !o.is_empty()) { meta.push(format!("options: {}", o.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | "))); }
    if !str_of(&q["direct"], "reason").is_empty() { meta.push(format!("direct: {}", one_line(str_of(&q["direct"], "reason"), 120))); }
    if !str_of(q, "escalatedFrom").is_empty() { meta.push(format!("passed up from {}", str_of(q, "escalatedFrom"))); }
    format!("{} from {}{}: {}", str_of(q, "id"), from.strip_prefix("agent:").unwrap_or(from), if meta.is_empty() { String::new() } else { format!(" ({})", meta.join(", ")) }, one_line(str_of(q, "text"), 400))
}

fn push_lists(out: &mut String, x: &Extras, orchestrator: bool) {
    if !x.answers.is_empty() {
        out.push_str("\nThe answers that woke you:\n");
        for q in x.answers.iter().take(MAX_QUESTIONS) {
            let a = &q["answer"];
            let choice = str_of(a, "choice");
            out.push_str(&format!("- {} \"{}\": {} answered{}: {}\n", str_of(q, "id"), one_line(str_of(q, "text"), 160), str_of(a, "by"), if choice.is_empty() { String::new() } else { format!(" {choice}") }, one_line(str_of(a, "text"), 400)));
        }
    }
    out.push_str(&format!("\nQuestions to you ({}, open; answer them first{}):\n", x.questions.len(), if orchestrator { "; escalate to the board only what you cannot decide" } else { "" }));
    if x.questions.is_empty() { out.push_str("- none.\n"); }
    for q in x.questions.iter().take(MAX_QUESTIONS) { out.push_str(&format!("- {}\n", question_line(q))); }
    if x.questions.len() > MAX_QUESTIONS { out.push_str(&format!("- and {} more (company_inbox lists them all).\n", x.questions.len() - MAX_QUESTIONS)); }
    let roster: Vec<&Value> = x.roster.iter().filter(|a| a["status"] != "terminated").collect();
    if !roster.is_empty() {
        out.push_str("\nThe roster (who is good at what):\n");
        for a in roster.iter().take(MAX_ROSTER) {
            let mut line = format!("- {}: {}, {}, {} open issue(s)", str_of(a, "name"), str_of(a, "title"), str_of(a, "status"), a["openIssues"].as_u64().unwrap_or(0));
            if !str_of(a, "reportsTo").is_empty() { line.push_str(&format!(", reports to {}", str_of(a, "reportsTo"))); }
            let caps = a["capabilities"].as_str().map(|c| one_line(c, 160)).unwrap_or_default();
            if !caps.is_empty() { line.push_str(&format!("; good at: {caps}")); }
            if let Some(sk) = a["skills"].as_array().filter(|s| !s.is_empty()) { line.push_str(&format!("; skills: {}", sk.iter().filter_map(Value::as_str).take(12).collect::<Vec<_>>().join(", "))); }
            out.push_str(&line);
            out.push('\n');
        }
        if roster.len() > MAX_ROSTER { out.push_str(&format!("- and {} more (company_agents lists them all).\n", roster.len() - MAX_ROSTER)); }
    }
}

fn push_contract_and_tools(out: &mut String, name: &str, is_ceo_first: bool) {
    out.push_str("\nThe contract:\n");
    out.push_str("1. Check an issue out (company_checkout) before you work on it. A refused checkout (409) means someone else holds it: never retry it, move on.\n");
    out.push_str("2. Work in this folder: the project is here, the company's files are in .company/.\n");
    out.push_str("3. Comment on the issue (company_comment) before you stop: what you did, what is left, what you need.\n");
    out.push_str("4. Update the status with a comment (company_update): done only when you verified the result; blocked with blockedBy or a comment that says what is needed; in_review when a person must decide.\n");
    out.push_str("5. Create sub-issues (company_create) with a parent and an assignee instead of doing another agent's job.\n");
    out.push_str("6. A hire is company_hire: it waits for the board's approval. Approvals you need are company_approval.\n");
    out.push_str("7. Stop when there is nothing to do: your checkouts are released when this run ends.\n");
    if is_ceo_first { out.push_str("8. This is your first heartbeat as CEO: end by filing a strategy approval (company_approval with type \"strategy\") with your plan for the company's goal and the hires you propose (name, title, role, monthly budget). Only you run until the board decides it.\n"); }
    out.push_str(&format!("\nYour tools: {}. You act as {}.\n", tool_names_for(false), Who::Agent(name.to_string()).text()));
}

fn chat_line(m: &Value, max: usize) -> String {
    let by = str_of(m, "by");
    format!("- [{}] {}: {}\n", str_of(m, "id"), if m["who"] == "agent" { format!("you ({})", by.strip_prefix("agent:").unwrap_or(by)) } else { by.to_string() }, one_line(str_of(m, "text"), max))
}

/// The orchestrator's heartbeat (the root agent's, in place of [`heartbeat`]): the board talks to it in the chat (the
/// new messages listed, with the earlier ones for context); it turns what the board wants into goals and issues for
/// the specialists whose capabilities fit (the roster), never does their work itself, answers its reports' questions,
/// escalates to the board only what it cannot decide, and replies with `company_chat`. Approvals (hires, the strategy)
/// stay as they are; `is_ceo_first` adds the strategy ask.
#[allow(clippy::too_many_arguments)]
pub fn orchestrator(company: &Value, agent: &Value, agents: &[Value], issues: &[Vec<Value>], wake: &[Value], costs_line: &str, is_ceo_first: bool, extras: &Extras) -> String {
    let name = str_of(agent, "name");
    let title = str_of(agent, "title");
    let mut out = String::new();
    out.push_str(&format!("You are {name}, {title} and the orchestrator of {}, a company of agents working in this folder. You are the CEO: you report to the board (the people), who decides approvals.\n", str_of(company, "name")));
    let goal = str_of(company, "goal");
    if !goal.is_empty() { out.push_str(&format!("The company's goal: {}\n", one_line(goal, 400))); }
    let role = str_of(agent, "role");
    if !role.is_empty() { out.push_str(&format!("Your job: {}\n", trim(role, 800))); }
    if !costs_line.is_empty() { out.push_str(&format!("Budget: {costs_line}\n")); }
    let reports = agents.iter().filter(|a| a["reportsTo"] == name && a["status"] != "terminated").count();
    out.push_str(&format!("Your direct reports: {reports}.\n"));
    out.push_str("\nThe board talks to you in the chat. Your job is to understand what the board wants, break it into goals and issues, and hand each to the specialist whose capabilities fit (the roster below). Never do a specialist's work yourself.\n");
    push_wake(&mut out, issues, wake);

    out.push_str(&format!("\nThe chat: new since your last run ({}):\n", extras.chat_new.len()));
    if extras.chat_new.is_empty() { out.push_str("- nothing new.\n"); }
    let skip = extras.chat_new.len().saturating_sub(MAX_CHAT_NEW);
    if skip > 0 { out.push_str(&format!("- ({skip} earlier new message(s) left out)\n")); }
    for m in &extras.chat_new[skip..] { out.push_str(&chat_line(m, 1200)); }
    if !extras.chat_before.is_empty() {
        out.push_str("Earlier, for context:\n");
        let start = extras.chat_before.len().saturating_sub(CHAT_CONTEXT);
        for m in &extras.chat_before[start..] { out.push_str(&chat_line(m, 240)); }
    }
    push_lists(&mut out, extras, true);
    push_issues(&mut out, issues);

    out.push_str("\nHow you work:\n");
    out.push_str("1. Read the new chat messages and the questions to you first.\n");
    out.push_str("2. Turn what the board wants into goals and issues (company_create: a goal, then issues under it), each assigned to the specialist whose capabilities fit; write the plan into a document (company_document, key plan) when it helps.\n");
    out.push_str("3. Never do a specialist's work yourself. When nobody fits, propose a hire (company_hire with capabilities and skills): the board approves it.\n");
    out.push_str("4. Answer the questions your reports send you (company_answer). Escalate to the board only what you cannot decide (company_escalate, or company_ask with to: \"board\").\n");
    out.push_str("5. Reply to the board with company_chat: short and plain: what you understood, what you set in motion, what you need from them.\n");
    out.push_str("6. Approvals stay as they are: hires and the strategy go through company_hire and company_approval.\n");
    out.push_str("7. When you work on an issue yourself, check it out first (company_checkout; a 409 means someone else holds it: move on) and comment before you stop. Your checkouts are released when this run ends.\n");
    if is_ceo_first { out.push_str("8. This is your first heartbeat as CEO: also file a strategy approval (company_approval with type \"strategy\") with your plan for the company's goal and the hires you propose (name, title, role, capabilities, monthly budget). Only you run until the board decides it.\n"); }
    out.push_str(&format!("\nYour tools: {}. You act as {}.\n", tool_names_for(true), Who::Agent(name.to_string()).text()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_prompt_names_the_issue_the_comment_and_the_tools() {
        let company = json!({ "name": "Acme", "goal": "Ship the thing" });
        let ceo = json!({ "name": "ceo", "title": "CEO", "role": "Runs the company." });
        let dev = json!({ "name": "dev", "title": "Developer", "reportsTo": "ceo", "status": "active" });
        let issues = vec![vec![json!({ "id": "ACME-2", "title": "Build it", "status": "todo", "priority": "high", "description": "Make it work", "comments": [{ "by": "sponge", "text": "Please start" }] }), json!({ "id": "ACME-1", "title": "Goal one" })]];
        let wake = vec![json!({ "reason": "commented", "issue": "ACME-2", "comment": { "by": "sponge", "text": "Please start" } })];
        let p = heartbeat(&company, &ceo, &[ceo.clone(), dev.clone()], &issues, &wake, "this month you spent $1 of $10.", true);
        assert!(p.contains("You are ceo, CEO at Acme") && p.contains("You are the CEO") && p.contains("Your reports: dev (Developer, active)."), "{p}");
        assert!(p.contains("- commented: issue ACME-2 \"Build it\" (sponge wrote: Please start)"), "{p}");
        assert!(p.contains("- ACME-2 [todo, high] Build it (under ACME-1 \"Goal one\")"), "{p}");
        assert!(p.contains("strategy approval") && p.contains("company_checkout") && p.contains("You act as agent:ceo"), "{p}");
        assert!(p.len() < 2500 + 400, "the prompt without issues stays short: {}", p.len());
        let p2 = heartbeat(&company, &dev, &[ceo, dev.clone()], &[], &[], "", false);
        assert!(p2.contains("You report to ceo (CEO).") && p2.contains("- timer") && p2.contains("- none assigned") && !p2.contains("strategy approval"), "{p2}");
        assert_eq!(trim("abcdef", 4), "abc…");
        assert_eq!(trim("abc", 4), "abc");
    }
}
