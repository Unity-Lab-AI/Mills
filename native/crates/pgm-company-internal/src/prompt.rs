//! The heartbeat prompt (spec "The heartbeat prompt"): who the agent is (name, title, boss, reports, the company and
//! its goal, the month's budget line), why it is awake (the reasons, the issue and comment that woke it), its issues
//! (assigned and open, priority first, each with its goal ancestry and the last comments), the contract as a numbered
//! list, and the tools by name. The CEO's first heartbeat adds the ask to file a `strategy` approval. Plain text, no
//! markdown headings: the model reads it once per run.
use crate::model::{priority_rank, Who};
use serde_json::Value;

/// The tools a heartbeat may use, by name (the `company_*` set of [`crate::tools`]).
pub const TOOL_NAMES: &[&str] = &["company_me", "company_agents", "company_issues", "company_issue", "company_checkout", "company_release", "company_update", "company_comment", "company_create", "company_approval", "company_hire", "company_costs"];

/// At most this many issues go into a prompt (the rest are counted).
pub const MAX_ISSUES: usize = 20;
/// How many of an issue's last comments the prompt shows.
pub const LAST_COMMENTS: usize = 3;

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
        out.push_str(&line);
        out.push('\n');
    }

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
        if let Some(c) = i["comments"].as_array() {
            let start = c.len().saturating_sub(LAST_COMMENTS);
            for m in &c[start..] { out.push_str(&format!("  comment by {}: {}\n", str_of(m, "by"), one_line(str_of(m, "text"), 300))); }
        }
    }
    if sorted.len() > MAX_ISSUES { out.push_str(&format!("- and {} more (company_issues with mine: true lists them all).\n", sorted.len() - MAX_ISSUES)); }

    out.push_str("\nThe contract:\n");
    out.push_str("1. Check an issue out (company_checkout) before you work on it. A refused checkout (409) means someone else holds it: never retry it, move on.\n");
    out.push_str("2. Work in this folder: the project is here, the company's files are in .company/.\n");
    out.push_str("3. Comment on the issue (company_comment) before you stop: what you did, what is left, what you need.\n");
    out.push_str("4. Update the status with a comment (company_update): done only when you verified the result; blocked with blockedBy or a comment that says what is needed; in_review when a person must decide.\n");
    out.push_str("5. Create sub-issues (company_create) with a parent and an assignee instead of doing another agent's job.\n");
    out.push_str("6. A hire is company_hire: it waits for the board's approval. Approvals you need are company_approval.\n");
    out.push_str("7. Stop when there is nothing to do: your checkouts are released when this run ends.\n");
    if is_ceo_first { out.push_str("8. This is your first heartbeat as CEO: end by filing a strategy approval (company_approval with type \"strategy\") with your plan for the company's goal and the hires you propose (name, title, role, monthly budget). Only you run until the board decides it.\n"); }
    out.push_str(&format!("\nYour tools: {}. You act as {}.\n", TOOL_NAMES.join(", "), Who::Agent(name.to_string()).text()));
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
