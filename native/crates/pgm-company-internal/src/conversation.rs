//! Round 2's routes (5.96.0, spec "PGM Company, round 2"): the chat between the board and the orchestrator, the
//! questions that go up the chain (and their answers that flow back down), the inbox, and an issue's documents. The
//! board (any person) always talks to the orchestrator in the chat; an agent asks its boss with a question, a peer when
//! another specialist knows, and the board directly only with a reason (capped per day). Mounted by
//! [`crate::service::Service::handle`] like every other route:
//! - `GET chat?limit=` (the tail, default 100; `{ messages, orchestrator, running }`), `POST chat { text }`;
//! - `POST question { text, to?, options?, issue?, direct? }`, `POST question/answer { id, text, choice? }`,
//!   `POST question/escalate { id, note? }`, `POST question/withdraw { id }`, `GET questions?to=&from=&status=&issue=`,
//!   `GET question?id=` (with `chain`);
//! - `GET inbox` (a person: the board's open questions, pending approvals, reviews waiting for a person and
//!   `chatUnread`; an agent: the questions to it and the reviews it owes);
//! - `POST issue/document { id, key, text, baseRev? }`.
use crate::model::{self, Who, BOARD, DEFAULT_DIRECT_PER_DAY, QUESTION_STATUSES};
use crate::service::{bad, err_reply, forbidden, need, opt_str, q_opt, qs, strs_of, Reply, Service, Q, R};
use crate::store::{self, Store};
use pgm_core_internal::{now_ms, Result};
use serde_json::{json, Value};

fn live(r: &Value) -> bool { matches!(r["status"].as_str(), Some("queued") | Some("running")) }
fn not_found(what: &str, id: &str) -> Reply { Reply::error(404, format!("no such {what}: {id}")) }
fn name_of(a: &Value) -> String { a["name"].as_str().unwrap_or("").to_string() }
/// The orchestrator's name among the store's agents (None when there is none).
pub(crate) fn orchestrator_name(s: &Store) -> Option<String> { model::orchestrator(&s.agents()).map(name_of) }

/// Appends a chat message as `who` (with the run it came from, when known): `{ id: m<n>, at, by, who, text, run? }`.
pub(crate) fn append_message(s: &Store, who: &Who, text: &str, run: Option<&str>, now: u64) -> Result<Value> {
    let n = s.next("message")?;
    let mut m = json!({ "id": model::message_id(n), "at": now, "by": who.text(), "who": if who.is_person() { "person" } else { "agent" }, "text": text.trim() });
    if let Some(r) = run { m["run"] = json!(r); }
    s.append_chat(&m)?;
    Ok(m)
}

/// How many agent messages the chat has after the last person message.
pub(crate) fn chat_unread(s: &Store) -> usize { s.chat(0).iter().rev().take_while(|m| m["who"] != "person").filter(|m| m["who"] == "agent").count() }

/// The question ids of a chain, from the first asker's question to the last one passed up (`escalatedFrom` down,
/// `escalatedTo` up; a loop or a missing record ends it).
pub(crate) fn chain_of(s: &Store, q: &Value) -> Vec<String> {
    let mut down: Vec<String> = vec![];
    let mut cur = q["escalatedFrom"].as_str().map(str::to_string);
    while let Some(id) = cur {
        if down.len() > 50 || down.contains(&id) || q["id"] == id.as_str() { break; }
        cur = s.question(&id).and_then(|x| x["escalatedFrom"].as_str().map(str::to_string));
        down.push(id);
    }
    down.reverse();
    down.push(q["id"].as_str().unwrap_or("").to_string());
    let mut up = q["escalatedTo"].as_str().map(str::to_string);
    while let Some(id) = up {
        if down.len() > 100 || down.contains(&id) { break; }
        up = s.question(&id).and_then(|x| x["escalatedTo"].as_str().map(str::to_string));
        down.push(id);
    }
    down
}

/// Clears an issue's `waitingOn` when it names this question.
fn clear_waiting(s: &Store, q: &Value) -> Result<()> {
    if let Some(mut i) = q["issue"].as_str().and_then(|i| s.issue(i)) {
        if i["waitingOn"] == q["id"] { if let Some(o) = i.as_object_mut() { o.remove("waitingOn"); } s.write_issue(&i)?; }
    }
    Ok(())
}

/// The agent a question's `from` names, when it is an agent that exists.
fn asking_agent(s: &Store, q: &Value) -> Option<String> { Who::parse(q["from"].as_str().unwrap_or("")).agent().map(str::to_string).filter(|a| s.agent(a).is_some()) }

/// Answers question `top` and flows the answer down its chain (`escalatedFrom`), waking every asker that is an agent
/// with `answered` `{ question }`. The ids answered, top first.
fn answer_down(s: &Store, top: &str, answer: &Value, now: u64) -> Result<Vec<String>> {
    let mut done: Vec<String> = vec![];
    let mut cur = Some(top.to_string());
    while let Some(id) = cur {
        if done.len() > 50 || done.contains(&id) { break; }
        let Some(mut q) = s.question(&id) else { break };
        cur = q["escalatedFrom"].as_str().map(str::to_string);
        if !matches!(q["status"].as_str(), Some("open") | Some("escalated")) { continue; }
        q["status"] = json!("answered");
        q["answer"] = answer.clone();
        q["answeredAt"] = json!(now);
        s.write_question(&q)?;
        clear_waiting(s, &q)?;
        if let Some(a) = asking_agent(s, &q) { s.enqueue_with(&a, "answered", q["issue"].as_str(), json!({ "question": id }))?; }
        done.push(id);
    }
    Ok(done)
}

/// A question's options from a body: strings, trimmed, empty ones left out.
fn options_of(b: &Value) -> std::result::Result<Vec<String>, Reply> {
    match b.get("options") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(a)) => Ok(a.iter().filter_map(|v| v.as_str().map(str::trim).map(str::to_string).or_else(|| (!v.is_null()).then(|| v.to_string()))).filter(|s| !s.is_empty()).collect()),
        Some(_) => Err(bad("`options` is a list of strings")),
    }
}

/// The reason of a direct question: `direct: "<reason>"` or `direct: { reason }`.
fn direct_of(b: &Value) -> Option<String> {
    let r = b["direct"].as_str().or_else(|| b["direct"]["reason"].as_str()).unwrap_or("").trim().to_string();
    (!r.is_empty()).then_some(r)
}

impl Service {
    /// `GET chat?limit=`: the chat's tail, the orchestrator's name and whether it has a live run.
    pub(crate) fn chat_get(&self, s: &Store, q: &Q) -> R {
        self.company_of(s)?;
        let limit = q.get("limit").and_then(|l| l.parse::<usize>().ok()).unwrap_or(100).max(1);
        let orch = orchestrator_name(s);
        let running = orch.as_ref().map(|o| s.runs().iter().any(|r| r["agent"] == o.as_str() && live(r))).unwrap_or(false);
        Ok(Reply::ok(json!({ "messages": s.chat(limit), "orchestrator": orch, "running": running, "unread": chat_unread(s) })))
    }

    /// `POST chat { text }`: a person's message (wakes the orchestrator with `chat`), or the orchestrator's reply
    /// (`company_chat`, tagged with its live run). Any other agent: 403.
    pub(crate) fn chat_post(&self, s: &Store, b: &Value, who: &Who) -> R {
        let text = need(b, "text")?;
        let orch = orchestrator_name(s);
        let now = now_ms();
        match who {
            Who::Agent(me) => {
                if orch.as_deref() != Some(me.as_str()) { return Err(forbidden("only the orchestrator talks to the board in the chat; ask your boss with company_ask")); }
                let run = s.runs().into_iter().rev().find(|r| r["agent"] == me.as_str() && live(r)).and_then(|r| r["id"].as_str().map(str::to_string));
                let m = append_message(s, who, &text, run.as_deref(), now).map_err(err_reply)?;
                Ok(Reply::ok(m))
            }
            Who::Person(_) => {
                let Some(o) = orch else { return Err(Reply::error(404, "no orchestrator yet: hire the first agent")) };
                let m = append_message(s, who, &text, None, now).map_err(err_reply)?;
                s.enqueue_with(&o, "chat", None, json!({ "message": m["id"] })).map_err(err_reply)?;
                s.append_activity(&who.text(), "chat", "agent", &o, Some(json!({ "message": m["id"] }))).map_err(err_reply)?;
                Ok(Reply::ok(m))
            }
        }
    }

    /// `POST question`: see the module header; the record made.
    pub(crate) fn question_post(&self, s: &Store, c: &Value, b: &Value, who: &Who) -> R {
        let text = need(b, "text")?;
        let options = options_of(b)?;
        let issue = opt_str(b, "issue");
        let issue_rec = if issue.is_empty() { None } else { Some(s.issue(&issue).ok_or_else(|| bad(format!("`issue`: no such issue: {issue}")))?) };
        let agents = s.agents();
        let given = opt_str(b, "to");
        let now = now_ms();
        let active = |n: &str| agents.iter().any(|a| a["name"] == n && a["status"] == "active");
        let mut direct: Option<String> = None;
        let to = match who {
            Who::Person(_) => {
                if given.is_empty() || given == BOARD { return Err(bad("a person asks an agent: give `to` (an agent's name)")); }
                if !active(&given) { return Err(bad(format!("`to`: no active agent named {given}"))); }
                given
            }
            Who::Agent(me) => {
                if !agents.iter().any(|a| a["name"] == me.as_str()) { return Err(bad(format!("no such agent: {me}"))); }
                let up = model::up_of(&agents, me);
                let to = if given.is_empty() { up.clone() } else { given };
                if to == BOARD {
                    if !model::is_orchestrator(&agents, me) && up != BOARD {
                        let Some(reason) = direct_of(b) else { return Err(bad(format!("questions go to your boss ({up}) first; ask the board directly only with a reason"))) };
                        let cap = c["directPerDay"].as_u64().unwrap_or(DEFAULT_DIRECT_PER_DAY);
                        let today = store::date_of(now);
                        let used = s.questions().iter().filter(|x| x["from"] == who.text().as_str() && x["direct"].is_object() && store::date_of(x["createdAt"].as_u64().unwrap_or(0)) == today).count() as u64;
                        if used >= cap { return Err(Reply::error(429, format!("you asked the board directly today already; ask {up}"))); }
                        direct = Some(reason);
                    }
                } else {
                    if to == *me { return Err(bad("an agent does not ask itself: ask your boss, a peer or the board")); }
                    if !active(&to) { return Err(bad(format!("`to`: no active agent named {to} (or \"board\")"))); }
                }
                to
            }
        };
        let n = s.next("question").map_err(err_reply)?;
        let id = model::question_id(n);
        let mut q = json!({ "id": id, "from": who.text(), "to": to, "text": text, "status": "open", "createdAt": now });
        if !issue.is_empty() { q["issue"] = json!(issue); }
        if !options.is_empty() { q["options"] = json!(options); }
        if let Some(r) = direct { q["direct"] = json!({ "reason": r }); }
        s.write_question(&q).map_err(err_reply)?;
        if let (Some(me), Some(mut i)) = (who.agent(), issue_rec) {
            if i["checkout"]["agent"].as_str() == Some(me) { i["waitingOn"] = json!(id); s.write_issue(&i).map_err(err_reply)?; }
        }
        if to != BOARD { s.enqueue_with(&to, "question", q["issue"].as_str(), json!({ "question": id })).map_err(err_reply)?; }
        s.append_activity(&who.text(), "ask", "question", &id, Some(json!({ "to": to, "issue": q["issue"], "direct": q["direct"] }))).map_err(err_reply)?;
        Ok(Reply::ok(q))
    }

    /// `POST question/answer { id, text, choice? }`: answers the question (a person also one that was escalated: then
    /// the whole chain from its top) and flows the answer down, waking each asker. The question answered.
    pub(crate) fn question_answer(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let q = s.question(&id).ok_or_else(|| not_found("question", &id))?;
        if !model::may_answer(who, &q) { return Err(forbidden(format!("an agent answers only a question sent to it: {id} is to {}", q["to"].as_str().unwrap_or("?")))); }
        match q["status"].as_str().unwrap_or("") {
            "open" => {}
            "escalated" if who.is_person() => {}
            st => return Err(Reply::error(409, format!("{id} is already {st}"))),
        }
        let (text, choice) = (opt_str(b, "text"), opt_str(b, "choice"));
        if text.is_empty() && choice.is_empty() { return Err(bad("`text` is required")); }
        let options = strs_of(&q, "options");
        if !choice.is_empty() && !options.is_empty() && !options.contains(&choice) { return Err(bad(format!("`choice` must be one of the options: {}", options.join(", ")))); }
        let now = now_ms();
        let mut answer = json!({ "by": who.text(), "text": if text.is_empty() { choice.clone() } else { text }, "at": now });
        if !choice.is_empty() { answer["choice"] = json!(choice); }
        let top = chain_of(s, &q).last().cloned().unwrap_or_else(|| id.clone());
        let answered = answer_down(s, &top, &answer, now).map_err(err_reply)?;
        s.append_activity(&who.text(), "answer", "question", &id, Some(json!({ "answered": answered }))).map_err(err_reply)?;
        let mut out = s.question(&id).unwrap_or(q);
        out["chain"] = json!(chain_of(s, &out));
        Ok(Reply::ok(out))
    }

    /// `POST question/escalate { id, note? }`: the recipient passes the question up to its boss (the orchestrator to
    /// the board). The new question.
    pub(crate) fn question_escalate(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let mut q = s.question(&id).ok_or_else(|| not_found("question", &id))?;
        if !model::may_escalate(who, &q) { return Err(forbidden(format!("only the agent {id} was sent to ({}) escalates it", q["to"].as_str().unwrap_or("?")))); }
        if q["status"] != "open" { return Err(Reply::error(409, format!("{id} is already {}", q["status"].as_str().unwrap_or("?")))); }
        let me = who.agent().unwrap_or("").to_string();
        let up = model::up_of(&s.agents(), &me);
        let from = q["from"].as_str().unwrap_or("");
        let asker = from.strip_prefix("agent:").unwrap_or(from);
        let note = opt_str(b, "note");
        let text = format!("{}\n\n(from {asker}{})", q["text"].as_str().unwrap_or(""), if note.is_empty() { String::new() } else { format!(": {note}") });
        let now = now_ms();
        let nid = model::question_id(s.next("question").map_err(err_reply)?);
        let mut nq = json!({ "id": nid, "from": who.text(), "to": up, "text": text, "status": "open", "escalatedFrom": id, "createdAt": now });
        if let Some(i) = q.get("issue").filter(|v| v.is_string()) { nq["issue"] = i.clone(); }
        if let Some(o) = q.get("options").filter(|v| v.is_array()) { nq["options"] = o.clone(); }
        s.write_question(&nq).map_err(err_reply)?;
        q["status"] = json!("escalated");
        q["escalatedTo"] = json!(nid);
        s.write_question(&q).map_err(err_reply)?;
        if up != BOARD { s.enqueue_with(&up, "question", nq["issue"].as_str(), json!({ "question": nid })).map_err(err_reply)?; }
        s.append_activity(&who.text(), "escalate", "question", &id, Some(json!({ "to": up, "question": nid }))).map_err(err_reply)?;
        Ok(Reply::ok(nq))
    }

    /// `POST question/withdraw { id }`: the asker or a person; an escalated question takes the questions it was passed
    /// up as with it. The question withdrawn.
    pub(crate) fn question_withdraw(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let q = s.question(&id).ok_or_else(|| not_found("question", &id))?;
        if !model::may_withdraw(who, &q) { return Err(forbidden(format!("only the asker of {id} (or a person) withdraws it"))); }
        if !matches!(q["status"].as_str(), Some("open") | Some("escalated")) { return Err(Reply::error(409, format!("{id} is already {}", q["status"].as_str().unwrap_or("?")))); }
        let mut cur = Some(id.clone());
        let mut seen: Vec<String> = vec![];
        while let Some(x) = cur {
            if seen.len() > 50 || seen.contains(&x) { break; }
            let Some(mut r) = s.question(&x) else { break };
            cur = r["escalatedTo"].as_str().map(str::to_string);
            if matches!(r["status"].as_str(), Some("open") | Some("escalated")) {
                r["status"] = json!("withdrawn");
                r["withdrawnAt"] = json!(now_ms());
                s.write_question(&r).map_err(err_reply)?;
                clear_waiting(s, &r).map_err(err_reply)?;
            }
            seen.push(x);
        }
        s.append_activity(&who.text(), "withdraw", "question", &id, Some(json!({ "withdrawn": seen }))).map_err(err_reply)?;
        Ok(Reply::ok(s.question(&id).unwrap_or(q)))
    }

    /// `GET questions?to=&from=&status=&issue=` (`from` matches `agent:<name>` given just the name).
    pub(crate) fn questions_get(&self, s: &Store, q: &Q) -> R {
        self.company_of(s)?;
        let (to, from, status, issue) = (qs(q, "to"), qs(q, "from"), qs(q, "status"), qs(q, "issue"));
        if !status.is_empty() && !QUESTION_STATUSES.contains(&status) { return Err(bad(format!("`status` must be one of {}", QUESTION_STATUSES.join(", ")))); }
        let agent_from = format!("agent:{from}");
        let list: Vec<Value> = s.questions().into_iter().filter(|x| {
            (to.is_empty() || x["to"] == to) && (from.is_empty() || x["from"] == from || x["from"] == agent_from.as_str())
                && (status.is_empty() || x["status"] == status) && (issue.is_empty() || x["issue"] == issue)
        }).collect();
        Ok(Reply::ok(json!({ "questions": list })))
    }

    /// `GET question?id=`: the record with `chain` (ids from the first asker to the last).
    pub(crate) fn question_get(&self, s: &Store, q: &Q) -> R {
        self.company_of(s)?;
        let id = q_opt(q, "id").ok_or_else(|| bad("`id` is required"))?;
        let mut x = s.question(id).ok_or_else(|| not_found("question", id))?;
        x["chain"] = json!(chain_of(s, &x));
        Ok(Reply::ok(x))
    }

    /// `GET inbox`: for a person the board's inbox `{ questions, approvals, reviews, chatUnread }`; for an agent
    /// `{ questions, reviews }` (the open questions to it, the issues in review it is the reviewer of).
    pub(crate) fn inbox_get(&self, s: &Store, who: &Who) -> R {
        self.company_of(s)?;
        let target = match who { Who::Person(_) => BOARD.to_string(), Who::Agent(n) => n.clone() };
        let questions: Vec<Value> = s.questions().into_iter().filter(|x| x["status"] == "open" && x["to"] == target.as_str()).map(|mut x| { x["chain"] = json!(chain_of(s, &x)); x }).collect();
        let reviews: Vec<Value> = s.issues().into_iter().filter(|i| i["status"] == "in_review" && match who {
            Who::Person(_) => i["reviewer"].as_str().map(|r| r.starts_with('@')).unwrap_or(false),
            Who::Agent(n) => i["reviewer"] == n.as_str(),
        }).collect();
        Ok(Reply::ok(match who {
            Who::Person(_) => json!({ "questions": questions, "approvals": s.approvals().into_iter().filter(|a| a["status"] == "pending").collect::<Vec<_>>(), "reviews": reviews, "chatUnread": chat_unread(s) }),
            Who::Agent(_) => json!({ "questions": questions, "reviews": reviews }),
        }))
    }

    /// `POST issue/document { id, key, text, baseRev? }`: writes one document of an issue (`rev` counts up); a stale
    /// `baseRev` is 409 with the current document. `{ id, key, document }`.
    pub(crate) fn document_post(&self, s: &Store, b: &Value, who: &Who) -> R {
        let id = need(b, "id")?;
        let key = need(b, "key")?;
        model::check_doc_key(&key).map_err(bad)?;
        let text = b["text"].as_str().ok_or_else(|| bad("`text` is required"))?.to_string();
        let mut i = s.issue(&id).ok_or_else(|| not_found("issue", &id))?;
        let orch = orchestrator_name(s).unwrap_or_default();
        if !model::may_document(who, &i, &orch) { return Err(forbidden(format!("an agent writes the documents of an issue it holds, is assigned or reviews (or as the orchestrator): {id} is not one"))); }
        let cur = i["documents"][key.as_str()].clone();
        let rev = cur["rev"].as_u64().unwrap_or(0);
        if let Some(base) = b.get("baseRev").filter(|v| !v.is_null()) {
            let base = base.as_u64().ok_or_else(|| bad("`baseRev` is a whole number"))?;
            if base != rev { return Err(Reply::Json(409, json!({ "error": format!("the document {key} of {id} changed since rev {base} (it is rev {rev} now): merge and write again with baseRev {rev}"), "document": cur }))); }
        }
        let doc = json!({ "text": text, "by": who.text(), "at": now_ms(), "rev": rev + 1 });
        if !i["documents"].is_object() { i["documents"] = json!({}); }
        i["documents"][key.as_str()] = doc.clone();
        s.write_issue(&i).map_err(err_reply)?;
        s.append_activity(&who.text(), "document", "issue", &id, Some(json!({ "key": key, "rev": rev + 1 }))).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "id": id, "key": key, "document": doc })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::call_tool;

    fn post(s: &Service, path: &str, body: Value, who: &str) -> Reply { s.handle("POST", path, "", body.to_string().as_bytes(), who) }
    fn get(s: &Service, path: &str, query: &str, who: &str) -> Reply { s.handle("GET", path, query, b"", who) }
    fn ok(r: Reply) -> Value { assert_eq!(r.status(), 200, "{:?}", r); r.json().clone() }
    fn queue_of(s: &Service, agent: &str) -> Vec<Value> { s.store().queue().get(agent).and_then(|e| e["reasons"].as_array().cloned()).unwrap_or_default() }
    fn clear_queues(s: &Service) { for a in ["ceo", "lead", "dev", "qa"] { s.store().take_queue(a).unwrap(); } }
    /// A company: ceo (the orchestrator) > lead > dev and qa, with a goal ACME-1 and dev's issue ACME-2.
    fn acme(tag: &str) -> Service {
        let d = std::env::temp_dir().join(format!("pgm-company-talk-{tag}-{}-{}", std::process::id(), now_ms()));
        crate::service::ensure_root(&d).unwrap();
        let s = Service::new(d);
        ok(post(&s, "company", json!({ "name": "Acme", "goal": "Ship the thing", "prefix": "ACME" }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "ceo", "title": "CEO", "role": "Runs the company.", "capabilities": "planning and delegation" }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "lead", "title": "Tech lead", "reportsTo": "ceo", "capabilities": "architecture and code review", "skills": ["rust", "review"] }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "dev", "title": "Developer", "reportsTo": "lead", "capabilities": "writes Rust", "skills": "rust, tests" }), "sponge"));
        ok(post(&s, "agent", json!({ "name": "qa", "title": "Tester", "reportsTo": "lead", "capabilities": "finds bugs" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Goal", "kind": "goal" }), "sponge"));
        ok(post(&s, "issue", json!({ "title": "Build it", "parent": "ACME-1", "assignee": "dev" }), "sponge"));
        clear_queues(&s);
        s
    }
    fn done(s: &Service) { let _ = std::fs::remove_dir_all(&s.root); }

    #[test]
    fn a_persons_chat_message_wakes_the_orchestrator_and_its_company_chat_reply_lands_in_the_chat() {
        let s = acme("chat");
        let m = ok(post(&s, "chat", json!({ "text": "Please build a landing page" }), "sponge"));
        assert_eq!((m["id"].as_str(), m["who"].as_str(), m["by"].as_str()), (Some("m1"), Some("person"), Some("sponge")));
        let q = queue_of(&s, "ceo");
        assert_eq!((q.len(), q[0]["reason"].as_str(), q[0]["message"].as_str()), (1, Some("chat"), Some("m1")), "{q:?}");
        let started = s.tick(now_ms());
        assert_eq!((started.len(), started[0]["agent"].as_str(), started[0]["reason"].as_str()), (1, Some("ceo"), Some("chat")));
        let run = started[0]["run"].as_str().unwrap().to_string();
        s.run_started(&run, None).unwrap();
        let reply = call_tool(&s, "company_chat", &json!({ "text": "Understood: a landing page. I gave it to lead." }), "agent:ceo");
        assert_eq!((reply["id"].as_str(), reply["who"].as_str(), reply["run"].as_str()), (Some("m2"), Some("agent"), Some(run.as_str())), "{reply}");
        s.run_line(&run, r#"{"type":"done","text":"Final words that are not a chat reply."}"#).unwrap();
        let f = s.run_finished(&run, Some(0), None, None).unwrap();
        assert!(f["chatFallback"].is_null(), "it replied itself");
        let chat = ok(get(&s, "chat", "", "sponge"));
        assert_eq!(chat["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect::<Vec<_>>(), ["Please build a landing page", "Understood: a landing page. I gave it to lead."]);
        assert_eq!((chat["orchestrator"].as_str(), chat["running"].as_bool(), chat["unread"].as_u64()), (Some("ceo"), Some(false), Some(1)));
        assert_eq!(ok(get(&s, "chat", "limit=1", "sponge"))["messages"].as_array().map(Vec::len), Some(1));
        done(&s);
    }

    #[test]
    fn a_chat_woken_run_that_never_called_company_chat_gets_its_final_text_appended() {
        let s = acme("fallback");
        ok(post(&s, "chat", json!({ "text": "Status?" }), "sponge"));
        let run = s.tick(now_ms())[0]["run"].as_str().unwrap().to_string();
        s.run_line(&run, r#"{"type":"done","text":"Everything is on track."}"#).unwrap();
        let f = s.run_finished(&run, Some(0), None, None).unwrap();
        assert_eq!(f["chatFallback"], "m2");
        let msgs = ok(get(&s, "chat", "", "sponge"))["messages"].clone();
        assert_eq!((msgs[1]["by"].as_str(), msgs[1]["who"].as_str(), msgs[1]["text"].as_str(), msgs[1]["run"].as_str()), (Some("agent:ceo"), Some("agent"), Some("Everything is on track."), Some(run.as_str())));
        // a run not woken by the chat leaves nothing there
        ok(post(&s, "agent/wake", json!({ "name": "ceo" }), "sponge"));
        let r2 = s.tick(now_ms() + 20_000)[0]["run"].as_str().unwrap().to_string();
        s.run_line(&r2, r#"{"type":"done","text":"Did my rounds."}"#).unwrap();
        s.run_finished(&r2, Some(0), None, None).unwrap();
        assert_eq!(s.store().chat(0).len(), 2);
        done(&s);
    }

    #[test]
    fn only_the_orchestrator_talks_in_the_chat_and_without_one_there_is_nobody_to_talk_to() {
        let s = acme("chat-who");
        let r = post(&s, "chat", json!({ "text": "hi board" }), "agent:dev");
        assert_eq!((r.status(), r.json()["error"].as_str()), (403, Some("only the orchestrator talks to the board in the chat; ask your boss with company_ask")));
        assert_eq!(call_tool(&s, "company_chat", &json!({ "text": "hi" }), "agent:lead")["status"], 403);
        let empty = Service::new(s.root.join("empty"));
        crate::service::ensure_root(&empty.root).unwrap();
        ok(post(&empty, "company", json!({ "name": "Empty" }), "sponge"));
        let r = post(&empty, "chat", json!({ "text": "anyone?" }), "sponge");
        assert_eq!((r.status(), r.json()["error"].as_str()), (404, Some("no orchestrator yet: hire the first agent")));
        done(&s);
    }

    #[test]
    fn a_specialists_question_goes_to_its_boss_by_default_and_wakes_the_boss() {
        let s = acme("ask-boss");
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev"));
        let q = call_tool(&s, "company_ask", &json!({ "text": "Which database?", "issue": "ACME-2" }), "agent:dev");
        assert_eq!((q["id"].as_str(), q["from"].as_str(), q["to"].as_str(), q["status"].as_str(), q["issue"].as_str()), (Some("q1"), Some("agent:dev"), Some("lead"), Some("open"), Some("ACME-2")), "{q}");
        assert_eq!(ok(get(&s, "issue", "id=ACME-2", "sponge"))["waitingOn"], "q1", "the asker held the issue");
        let lq = queue_of(&s, "lead");
        assert_eq!((lq[0]["reason"].as_str(), lq[0]["question"].as_str(), lq[0]["issue"].as_str()), (Some("question"), Some("q1"), Some("ACME-2")));
        assert_eq!(ok(get(&s, "inbox", "", "agent:lead"))["questions"][0]["id"], "q1");
        assert_eq!(call_tool(&s, "company_inbox", &json!({}), "agent:lead")["questions"][0]["id"], "q1");
        assert_eq!(post(&s, "question/answer", json!({ "id": "q1", "text": "me" }), "agent:qa").status(), 403, "not qa's question");
        ok(post(&s, "question/answer", json!({ "id": "q1", "text": "Postgres" }), "agent:lead"));
        assert!(ok(get(&s, "issue", "id=ACME-2", "sponge"))["waitingOn"].is_null(), "the answer clears waitingOn");
        assert_eq!(ok(get(&s, "issue", "id=ACME-2", "sponge"))["questions"][0]["answer"]["text"], "Postgres");
        assert_eq!(post(&s, "question/answer", json!({ "id": "q1", "text": "again" }), "agent:lead").status(), 409);
        // a person asks an agent; the orchestrator's own default is the board
        assert_eq!(post(&s, "question", json!({ "text": "x?" }), "sponge").status(), 400);
        assert_eq!(ok(post(&s, "question", json!({ "text": "How far is it?", "to": "dev" }), "sponge"))["from"], "sponge");
        assert_eq!(ok(post(&s, "question", json!({ "text": "Budget?" }), "agent:ceo"))["to"], "board");
        assert_eq!(post(&s, "question", json!({ "text": "me?", "to": "dev" }), "agent:dev").status(), 400, "not itself");
        done(&s);
    }

    #[test]
    fn the_answer_flows_down_the_whole_escalation_chain_waking_each_asker_in_turn() {
        let s = acme("chain");
        let q1 = ok(post(&s, "question", json!({ "text": "Can we spend $500 on a font?", "options": ["yes", "no"] }), "agent:dev"));
        assert_eq!(q1["to"], "lead");
        assert_eq!(post(&s, "question/escalate", json!({ "id": "q1" }), "agent:dev").status(), 403, "only the recipient escalates");
        let q2 = ok(post(&s, "question/escalate", json!({ "id": "q1", "note": "over my budget" }), "agent:lead"));
        assert_eq!((q2["id"].as_str(), q2["from"].as_str(), q2["to"].as_str(), q2["escalatedFrom"].as_str(), q2["options"].clone()), (Some("q2"), Some("agent:lead"), Some("ceo"), Some("q1"), json!(["yes", "no"])));
        assert_eq!(q2["text"], "Can we spend $500 on a font?\n\n(from dev: over my budget)");
        assert!(queue_of(&s, "ceo").iter().any(|r| r["reason"] == "question" && r["question"] == "q2"));
        let q3 = call_tool(&s, "company_escalate", &json!({ "id": "q2" }), "agent:ceo");
        assert_eq!((q3["to"].as_str(), q3["direct"].is_null()), (Some("board"), true), "the orchestrator escalates to the board, no cap: {q3}");
        assert_eq!(ok(get(&s, "question", "id=q1", "sponge"))["status"], "escalated");
        assert_eq!(ok(get(&s, "question", "id=q2", "sponge"))["chain"], json!(["q1", "q2", "q3"]));
        assert_eq!(ok(get(&s, "questions", "to=board&status=open", "sponge"))["questions"][0]["id"], "q3");
        clear_queues(&s);
        let a = ok(post(&s, "question/answer", json!({ "id": "q3", "text": "Yes, go ahead", "choice": "yes" }), "sponge"));
        assert_eq!((a["status"].as_str(), a["chain"].clone()), (Some("answered"), json!(["q1", "q2", "q3"])));
        for (q, asker) in [("q3", "ceo"), ("q2", "lead"), ("q1", "dev")] {
            let r = ok(get(&s, "question", &format!("id={q}"), "sponge"));
            assert_eq!((r["status"].as_str(), r["answer"]["choice"].as_str(), r["answer"]["by"].as_str()), (Some("answered"), Some("yes"), Some("sponge")), "{q}");
            assert!(queue_of(&s, asker).iter().any(|w| w["reason"] == "answered" && w["question"] == q), "{asker} wakes for {q}");
        }
        // the woken asker sees the answer in its prompt
        let started = s.tick(now_ms());
        let dev = started.iter().find(|r| r["agent"] == "dev").unwrap()["prompt"].as_str().unwrap().to_string();
        assert!(dev.contains("The answers that woke you:") && dev.contains("q1 \"Can we spend $500 on a font?\": sponge answered yes: Yes, go ahead"), "{dev}");
        done(&s);
    }

    #[test]
    fn a_specialists_direct_question_to_the_board_needs_a_reason_and_is_capped_per_day() {
        let s = acme("direct");
        let r = post(&s, "question", json!({ "text": "Can I have admin rights?", "to": "board" }), "agent:dev");
        assert_eq!((r.status(), r.json()["error"].as_str()), (400, Some("questions go to your boss (lead) first; ask the board directly only with a reason")));
        let q = call_tool(&s, "company_ask", &json!({ "text": "Can I have admin rights?", "to": "board", "direct": "only a person can grant them" }), "agent:dev");
        assert_eq!((q["to"].as_str(), q["direct"]["reason"].as_str()), (Some("board"), Some("only a person can grant them")), "{q}");
        assert!(queue_of(&s, "ceo").is_empty() && queue_of(&s, "lead").is_empty(), "a question to the board wakes nobody");
        let again = post(&s, "question", json!({ "text": "And the keys?", "to": "board", "direct": "again" }), "agent:dev");
        assert_eq!((again.status(), again.json()["error"].as_str()), (429, Some("you asked the board directly today already; ask lead")));
        ok(post(&s, "question", json!({ "text": "Mine too?", "to": "board", "direct": "qa has its own" }), "agent:qa"));
        ok(post(&s, "company/update", json!({ "directPerDay": 2 }), "sponge"));
        ok(post(&s, "question", json!({ "text": "And the keys?", "to": "board", "direct": "again" }), "agent:dev"));
        done(&s);
    }

    #[test]
    fn a_peer_question_wakes_the_peer_and_its_answer_wakes_the_asker() {
        let s = acme("peer");
        let q = ok(post(&s, "question", json!({ "text": "Is the login page tested?", "to": "qa" }), "agent:dev"));
        assert!(queue_of(&s, "qa").iter().any(|r| r["reason"] == "question" && r["question"] == q["id"]));
        assert!(queue_of(&s, "lead").is_empty(), "the boss is not bothered");
        ok(post(&s, "question/answer", json!({ "id": q["id"], "text": "Yes, all green" }), "agent:qa"));
        assert!(queue_of(&s, "dev").iter().any(|r| r["reason"] == "answered" && r["question"] == q["id"]));
        // withdraw: the asker or a person, not the recipient
        let w = ok(post(&s, "question", json!({ "text": "Never mind?", "to": "qa" }), "agent:dev"));
        assert_eq!(post(&s, "question/withdraw", json!({ "id": w["id"] }), "agent:qa").status(), 403);
        assert_eq!(ok(post(&s, "question/withdraw", json!({ "id": w["id"] }), "agent:dev"))["status"], "withdrawn");
        assert_eq!(ok(get(&s, "questions", "from=dev", "sponge"))["questions"].as_array().map(Vec::len), Some(2));
        done(&s);
    }

    #[test]
    fn a_choice_outside_the_options_is_refused() {
        let s = acme("options");
        let q = ok(post(&s, "question", json!({ "text": "Blue or green?", "options": ["blue", "green"] }), "agent:ceo"));
        let r = post(&s, "question/answer", json!({ "id": q["id"], "text": "red!", "choice": "red" }), "sponge");
        assert_eq!((r.status(), r.json()["error"].as_str()), (400, Some("`choice` must be one of the options: blue, green")));
        let a = ok(post(&s, "question/answer", json!({ "id": q["id"], "choice": "green" }), "sponge"));
        assert_eq!((a["answer"]["choice"].as_str(), a["answer"]["text"].as_str()), (Some("green"), Some("green")));
        done(&s);
    }

    #[test]
    fn the_boards_inbox_lists_questions_approvals_reviews_and_chat_unread() {
        let s = acme("inbox");
        ok(post(&s, "question", json!({ "text": "Which market first?" }), "agent:ceo"));
        ok(post(&s, "approval", json!({ "title": "May I?", "summary": "Please" }), "agent:dev"));
        ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_progress" }), "agent:dev"));
        ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_review", "reviewer": "@sponge" }), "agent:dev"));
        ok(post(&s, "chat", json!({ "text": "hello" }), "sponge"));
        ok(post(&s, "chat", json!({ "text": "Hi! Working on it." }), "agent:ceo"));
        ok(post(&s, "chat", json!({ "text": "Also: the plan is filed." }), "agent:ceo"));
        let inbox = ok(get(&s, "inbox", "", "sponge"));
        assert_eq!((inbox["questions"][0]["text"].as_str(), inbox["approvals"][0]["title"].as_str(), inbox["reviews"][0]["id"].as_str(), inbox["chatUnread"].as_u64()), (Some("Which market first?"), Some("May I?"), Some("ACME-2"), Some(2)), "{inbox}");
        assert_eq!(ok(get(&s, "company", "", "sponge"))["summary"]["boardQuestions"], 1);
        assert_eq!(call_tool(&s, "company_inbox", &json!({}), "sponge")["approvals"].as_array().map(Vec::len), Some(1));
        done(&s);
    }

    #[test]
    fn a_review_wakes_the_agent_reviewer_who_approves_or_asks_for_changes() {
        let s = acme("review");
        ok(post(&s, "issue/checkout", json!({ "id": "ACME-2", "agent": "dev" }), "agent:dev"));
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "reviewer": "nobody" }), "agent:dev").status(), 400);
        let r = call_tool(&s, "company_update", &json!({ "id": "ACME-2", "status": "in_review", "reviewer": "lead", "comment": "Ready" }), "agent:dev");
        assert_eq!((r["status"].as_str(), r["reviewer"].as_str()), (Some("in_review"), Some("lead")), "{r}");
        assert!(queue_of(&s, "lead").iter().any(|w| w["reason"] == "review_requested" && w["issue"] == "ACME-2"));
        assert_eq!(ok(get(&s, "inbox", "", "agent:lead"))["reviews"][0]["id"], "ACME-2");
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_progress" }), "agent:lead").status(), 400, "changes need a comment");
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_progress", "title": "mine now" }), "agent:lead").status(), 403, "the reviewer makes only its two moves");
        assert_eq!(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "done" }), "agent:qa").status(), 403, "not the reviewer");
        clear_queues(&s);
        let back = ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_progress", "comment": "Add the tests" }), "agent:lead"));
        assert_eq!(back["status"], "in_progress");
        let dq = queue_of(&s, "dev");
        assert_eq!((dq[0]["reason"].as_str(), dq[0]["comment"]["text"].as_str(), dq[0]["comment"]["by"].as_str()), (Some("changes_requested"), Some("Add the tests"), Some("agent:lead")), "{dq:?}");
        ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "in_review" }), "agent:dev"));
        assert!(queue_of(&s, "lead").iter().any(|w| w["reason"] == "review_requested"), "back in review: the reviewer wakes again");
        let ok_done = ok(post(&s, "issue/update", json!({ "id": "ACME-2", "status": "done", "comment": "Approved" }), "agent:lead"));
        assert_eq!((ok_done["status"].as_str(), ok_done["checkout"].is_null()), (Some("done"), true));
        done(&s);
    }

    #[test]
    fn documents_count_revisions_and_a_stale_base_rev_is_409() {
        let s = acme("docs");
        let d = call_tool(&s, "company_document", &json!({ "id": "ACME-2", "key": "plan", "text": "1. Build\n2. Test" }), "agent:dev");
        assert_eq!((d["document"]["rev"].as_u64(), d["document"]["by"].as_str()), (Some(1), Some("agent:dev")), "{d}");
        assert_eq!(ok(post(&s, "issue/document", json!({ "id": "ACME-2", "key": "plan", "text": "1. Build\n2. Test\n3. Ship", "baseRev": 1 }), "agent:ceo"))["document"]["rev"], 2, "the orchestrator may write it");
        let stale = post(&s, "issue/document", json!({ "id": "ACME-2", "key": "plan", "text": "old", "baseRev": 1 }), "agent:dev");
        assert_eq!((stale.status(), stale.json()["document"]["rev"].as_u64(), stale.json()["document"]["text"].as_str()), (409, Some(2), Some("1. Build\n2. Test\n3. Ship")));
        assert_eq!(post(&s, "issue/document", json!({ "id": "ACME-2", "key": "plan", "text": "x" }), "agent:qa").status(), 403, "qa has nothing to do with it");
        assert_eq!(post(&s, "issue/document", json!({ "id": "ACME-2", "key": "Bad Key", "text": "x" }), "sponge").status(), 400);
        ok(post(&s, "issue/document", json!({ "id": "ACME-2", "key": "notes", "text": "n", "baseRev": 0 }), "sponge"));
        let i = ok(get(&s, "issue", "id=ACME-2", "sponge"));
        assert_eq!((i["documents"]["plan"]["rev"].as_u64(), i["documents"]["notes"]["rev"].as_u64()), (Some(2), Some(1)));
        ok(post(&s, "agent/wake", json!({ "name": "dev" }), "sponge"));
        let p = s.tick(now_ms()).into_iter().find(|r| r["agent"] == "dev").unwrap()["prompt"].as_str().unwrap().to_string();
        assert!(p.contains("documents: plan (rev 2), notes (rev 1)") && p.contains("plan: 1. Build 2. Test 3. Ship"), "{p}");
        done(&s);
    }

    #[test]
    fn the_orchestrators_prompt_has_the_roster_with_capabilities_the_new_chat_and_the_questions_to_it() {
        let s = acme("orch-prompt");
        ok(post(&s, "chat", json!({ "text": "Build a landing page for the launch" }), "sponge"));
        ok(post(&s, "question", json!({ "text": "Which hosting?", "options": ["fly", "vps"] }), "agent:lead"));
        let started = s.tick(now_ms());
        let p = started.iter().find(|r| r["agent"] == "ceo").unwrap()["prompt"].as_str().unwrap().to_string();
        assert!(p.contains("the orchestrator of Acme") && p.contains("The board talks to you in the chat"), "{p}");
        assert!(p.contains("- [m1] sponge: Build a landing page for the launch"), "{p}");
        assert!(p.contains("- lead: Tech lead, active, 0 open issue(s), reports to ceo; good at: architecture and code review; skills: rust, review"), "{p}");
        assert!(p.contains("- dev: Developer, active, 1 open issue(s), reports to lead; good at: writes Rust; skills: rust, tests"), "{p}");
        assert!(p.contains("- q1 from lead (options: fly | vps): Which hosting?"), "{p}");
        assert!(p.contains("company_chat") && p.contains("Never do a specialist's work yourself") && p.contains("- chat (chat message m1)"), "{p}");
        let fixed = crate::prompt::orchestrator(&json!({ "name": "Acme", "goal": "Ship the thing" }), &json!({ "name": "ceo", "title": "CEO", "role": "Runs the company." }), &[], &[], &[], "this month you spent $1.", true, &crate::prompt::Extras::default());
        assert!(fixed.len() < 3500, "the orchestrator's prompt without lists stays under ~3500 chars: {}", fixed.len());
        done(&s);
    }

    #[test]
    fn a_specialists_prompt_says_questions_go_to_its_boss() {
        let s = acme("spec-prompt");
        ok(post(&s, "question", json!({ "text": "Did you push?", "to": "dev" }), "agent:qa"));
        let p = s.tick(now_ms()).into_iter().find(|r| r["agent"] == "dev").unwrap()["prompt"].as_str().unwrap().to_string();
        assert!(p.contains("Your boss is lead. Questions go to your boss (company_ask)") && p.contains("stop working on that issue until the answer wakes you"), "{p}");
        assert!(p.contains("- q1 from qa: Did you push?") && p.contains("- question (question q1)"), "{p}");
        assert!(p.contains("The roster (who is good at what):") && !p.contains("company_chat") && !p.contains("strategy approval"), "{p}");
        done(&s);
    }

    #[test]
    fn the_tools_know_the_orchestrator_the_boss_and_the_new_hire_fields() {
        let s = acme("tools2");
        ok(post(&s, "question", json!({ "text": "Q?", "to": "lead" }), "agent:dev"));
        let me = call_tool(&s, "company_me", &json!({}), "agent:lead");
        assert_eq!((me["isOrchestrator"].as_bool(), me["boss"].as_str(), me["openQuestions"].as_u64()), (Some(false), Some("ceo"), Some(1)), "{me}");
        let ceo = call_tool(&s, "company_me", &json!({}), "agent:ceo");
        assert_eq!((ceo["isOrchestrator"].as_bool(), ceo["boss"].as_str()), (Some(true), Some("board")));
        let hire = call_tool(&s, "company_hire", &json!({ "name": "designer", "title": "Designer", "role": "Designs.", "capabilities": "visual design", "skills": ["figma", "css"] }), "agent:ceo");
        assert_eq!((hire["capabilities"].as_str(), hire["skills"].clone(), hire["status"].as_str()), (Some("visual design"), json!(["figma", "css"]), Some("pending_approval")), "{hire}");
        assert_eq!(ok(get(&s, "agents", "", "sponge"))["orchestrator"], "ceo");
        done(&s);
    }
}
