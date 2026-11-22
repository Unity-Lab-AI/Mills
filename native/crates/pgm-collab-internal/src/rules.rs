//! Rules and knowledge (board T-396): what every AI run of the team follows (rules) and knows (knowledge), as hub
//! data the team sees and manages, instead of files nobody browses (LAWS.md) or one AI's private notes.
//! - **Kinds:** `rule` (to follow) and `knowledge` (facts and know-how). **Scopes:** `team` (every run of everyone),
//!   `project` (runs in one project), `person` (one person's runs only, seen by that person only).
//! - **History:** every change of a rule keeps the earlier version (who, when, why), so any version can be brought
//!   back; a removed rule is a tombstone with its history.
//! - **Proposals:** anyone, or their AI, proposes an addition, a change or a removal. An editor (the hub decides who:
//!   the configured `rulesEditors`, and admins) applies it; the approver may switch its kind and scope first.
//!   A person's own personal rules are theirs to change without anyone else.
//! - **One JSON file** (`Rules/rules.json`), written atomically; records are synced between hubs one by one
//!   (`sync_*`, stamped by `rev` then time). On first start the team laws are imported from the hub's LAWS.md
//!   (one rule per `## ` section), which stays in the repo as the JavaScript fallback's copy.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const KINDS: [&str; 2] = ["rule", "knowledge"];
pub const SCOPES: [&str; 3] = ["team", "project", "person"];
/// Earlier versions kept per rule (the newest ones).
const HISTORY_KEEP: usize = 100;
/// Decided proposals kept (the newest ones); open ones are always kept.
const DECIDED_KEEP: usize = 500;

pub struct Rules { dir: PathBuf, data: Mutex<Value>, pub ver: tokio::sync::watch::Sender<u64> }
#[derive(Debug)]
pub struct Err { pub status: u16, pub msg: String }
fn e(status: u16, m: impl Into<String>) -> Err { Err { status, msg: m.into() } }
fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").trim().to_string() }
fn now() -> i64 { pgm_core_internal::now_ms() as i64 }

/// Who is acting: the account (`user`), the name shown (`actor`: "Sponge", "Sponge · Claude"), whether an AI acts
/// for them, and whether they may change team and project rules directly (the hub's decision).
#[derive(Clone, Debug)]
pub struct Who { pub user: String, pub actor: String, pub ai: bool, pub editor: bool }

/// What a rule says and where it applies (an edit, a proposal, an approval's switches).
#[derive(Clone, Debug, Default)]
pub struct Draft { pub kind: String, pub scope: String, pub project: String, pub owner: String, pub title: String, pub text: String }
impl Draft {
    pub fn from(v: &Value) -> Draft { Draft { kind: s(v, "kind"), scope: s(v, "scope"), project: s(v, "project"), owner: s(v, "owner"), title: s(v, "title"), text: v["text"].as_str().unwrap_or("").trim().replace("\r\n", "\n") } }
    /// Fill what is missing from `base` (a change keeps what it does not name).
    fn over(mut self, base: &Value) -> Draft {
        for (k, f) in [("kind", &mut self.kind), ("scope", &mut self.scope), ("project", &mut self.project), ("owner", &mut self.owner), ("title", &mut self.title), ("text", &mut self.text)] { if f.is_empty() { *f = s(base, k); } }
        self
    }
    /// The draft checked and made whole: kind, scope, the project for a project rule, the owner of a personal one.
    fn checked(mut self, who: &Who) -> Result<Draft, Err> {
        if self.kind.is_empty() { self.kind = "rule".into(); }
        if self.scope.is_empty() { self.scope = "team".into(); }
        if !KINDS.contains(&self.kind.as_str()) { return Err(e(400, format!("kind is one of {}", KINDS.join(", ")))); }
        if !SCOPES.contains(&self.scope.as_str()) { return Err(e(400, format!("scope is one of {}", SCOPES.join(", ")))); }
        match self.scope.as_str() {
            "project" => { if self.project.is_empty() { return Err(e(400, "A project rule names its project.")); } self.owner.clear(); }
            "person" => { if self.owner.is_empty() { self.owner = who.user.clone(); } self.project.clear(); }
            _ => { self.project.clear(); self.owner.clear(); }
        }
        if self.title.is_empty() { return Err(e(400, "Give the rule a title (one line).")); }
        if self.title.chars().count() > 200 { return Err(e(400, "Keep the title to one line (200 characters at most).")); }
        if self.title.contains('\n') { self.title = self.title.lines().next().unwrap_or("").trim().to_string(); }
        if self.text.is_empty() { return Err(e(400, "Say what the rule is (its text is empty).")); }
        if self.text.len() > 64 * 1024 { return Err(e(400, "A rule's text is at most 64 KB; split it.")); }
        Ok(self)
    }
}

/// May `who` change a rule of this scope and owner directly?
fn may_change(who: &Who, scope: &str, owner: &str) -> bool { if scope == "person" { owner == who.user && !who.ai } else { who.editor && !who.ai } }
/// May `who` see a rule or proposal of this scope and owner? Personal ones are their owner's (and the proposer's).
fn may_see(viewer: &str, scope: &str, owner: &str) -> bool { scope != "person" || owner == viewer }

fn rule_summary(r: &Value) -> Value {
    json!({ "id": r["id"], "kind": r["kind"], "scope": r["scope"], "project": r["project"], "owner": r["owner"], "title": r["title"], "rev": r["rev"], "at": r["at"], "by": r["by"], "order": r["order"], "deleted": r["deleted"].as_bool().unwrap_or(false), "size": r["text"].as_str().map(str::len).unwrap_or(0) })
}

impl Rules {
    /// The store in `dir`; when it has no file yet, the team laws are imported from the first of `laws` that exists.
    pub fn new(dir: PathBuf, laws: &[PathBuf]) -> Rules {
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("rules.json");
        let fresh = !f.exists();
        let mut data = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
        for k in ["rules", "proposals"] { if !data[k].is_object() { data[k] = json!({}); } }
        let (ver, _) = tokio::sync::watch::channel(1u64);
        let r = Rules { dir, data: Mutex::new(data), ver };
        if fresh {
            for p in laws { if let Ok(text) = std::fs::read_to_string(p) { r.import_markdown(&text, &format!("import:{}", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())); } }
            r.save();
        }
        r
    }
    pub fn version(&self) -> u64 { *self.ver.borrow() }
    fn lock(&self) -> std::sync::MutexGuard<'_, Value> { self.data.lock().unwrap_or_else(|x| x.into_inner()) }
    fn save_locked(&self, d: &Value) {
        let f = self.dir.join("rules.json"); let tmp = self.dir.join("rules.json.tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(d).unwrap_or_default()).is_ok() { let _ = std::fs::rename(&tmp, &f); }
        self.ver.send_modify(|v| *v += 1);
    }
    fn save(&self) { let d = self.lock().clone(); self.save_locked(&d); }
    fn new_id(d: &Value, prefix: &str, table: &str) -> String {
        loop { let id = format!("{prefix}-{}", pgm_core_internal::crypto::random_hex(3)); if d[table].get(&id).is_none() { return id; } }
    }

    /// LAWS.md (or any markdown of laws) as team rules: the text before the first `## ` heading is one rule ("About
    /// these laws"), and every `## ` section another, titled by its heading. Returns how many it added.
    pub fn import_markdown(&self, text: &str, source: &str) -> usize {
        let mut parts: Vec<(String, String)> = vec![];
        let mut title = String::new(); let mut body: Vec<&str> = vec![];
        let push = |parts: &mut Vec<(String, String)>, t: &str, b: &[&str]| { let b = b.join("\n").trim().to_string(); if !b.is_empty() { parts.push((t.to_string(), b)); } };
        let text = text.replace("\r\n", "\n");
        for line in text.lines() {
            if let Some(h) = line.strip_prefix("## ") { push(&mut parts, if title.is_empty() { "About these laws" } else { &title }, &body); title = h.trim().to_string(); body.clear(); }
            else if line.starts_with("# ") && title.is_empty() && body.is_empty() { continue; }
            else { body.push(line); }
        }
        push(&mut parts, if title.is_empty() { "About these laws" } else { &title }, &body);
        let mut d = self.lock(); let t = now(); let n = parts.len();
        let base = d["rules"].as_object().map(|m| m.len()).unwrap_or(0);
        for (i, (title, text)) in parts.into_iter().enumerate() {
            // the same law gets the same id on every hub that imports it (live and dev each import their LAWS.md; the
            // data bridge then sees one record, not two)
            let id = format!("R-{}", &pgm_core_internal::crypto::sha256_hex(format!("{source}|{title}").as_bytes())[..6]);
            if d["rules"].get(&id).is_some() { continue; }
            d["rules"][&id] = json!({ "id": id, "kind": "rule", "scope": "team", "project": "", "owner": "", "title": title, "text": text, "order": (base + i + 1) as f64, "rev": 1, "at": t, "by": "LAWS.md (import)", "source": source, "deleted": false, "history": [] });
        }
        n
    }

    /// The rules `viewer` may see, newest order first within kind and scope; `filter` = { kind, scope, project, q, deleted }.
    pub fn list(&self, viewer: &str, filter: &Value) -> Vec<Value> {
        let d = self.lock();
        let (kind, scope, project, q) = (s(filter, "kind"), s(filter, "scope"), s(filter, "project"), s(filter, "q").to_lowercase());
        let deleted = filter["deleted"].as_bool().unwrap_or(false);
        let mut out: Vec<Value> = d["rules"].as_object().map(|m| m.values().filter(|r| {
            may_see(viewer, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))
                && (deleted || !r["deleted"].as_bool().unwrap_or(false))
                && (kind.is_empty() || r["kind"] == json!(kind)) && (scope.is_empty() || r["scope"] == json!(scope))
                && (project.is_empty() || r["project"] == json!(project))
                && (q.is_empty() || s(r, "title").to_lowercase().contains(&q) || s(r, "text").to_lowercase().contains(&q))
        }).cloned().collect()).unwrap_or_default();
        out.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()).then(scope_rank(a).cmp(&scope_rank(b))).then(a["order"].as_f64().unwrap_or(0.0).total_cmp(&b["order"].as_f64().unwrap_or(0.0))));
        out.iter().map(rule_summary).collect()
    }
    /// One rule with its text and its history.
    pub fn get(&self, viewer: &str, id: &str) -> Result<Value, Err> {
        let d = self.lock();
        let r = d["rules"].get(id).filter(|r| may_see(viewer, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))).ok_or_else(|| e(404, format!("No rule {id}.")))?;
        Ok(r.clone())
    }

    /// Add (`id` empty) or change a rule directly. `base_rev` (optional) refuses a change made on a stale copy.
    pub fn put(&self, who: &Who, id: &str, draft: Draft, why: &str, base_rev: Option<i64>) -> Result<Value, Err> {
        let mut d = self.lock();
        let out = Self::apply(&mut d, who, id, draft, why, base_rev, false)?;
        self.save_locked(&d);
        Ok(out)
    }
    fn apply(d: &mut Value, who: &Who, id: &str, draft: Draft, why: &str, base_rev: Option<i64>, approved: bool) -> Result<Value, Err> {
        let t = now();
        if id.is_empty() {
            let draft = draft.checked(who)?;
            if !approved && !may_change(who, &draft.scope, &draft.owner) { return Err(e(403, deny(who, &draft.scope))); }
            let id = Self::new_id(d, "R", "rules");
            let order = d["rules"].as_object().map(|m| m.values().filter_map(|r| r["order"].as_f64()).fold(0.0, f64::max)).unwrap_or(0.0) + 1.0;
            d["rules"][&id] = json!({ "id": id, "kind": draft.kind, "scope": draft.scope, "project": draft.project, "owner": draft.owner, "title": draft.title, "text": draft.text, "order": order, "rev": 1, "at": t, "by": who.actor, "why": why, "deleted": false, "history": [] });
            return Ok(d["rules"][&id].clone());
        }
        let Some(cur) = d["rules"].get(id).cloned() else { return Err(e(404, format!("No rule {id}."))) };
        if !may_see(&who.user, cur["scope"].as_str().unwrap_or(""), cur["owner"].as_str().unwrap_or("")) { return Err(e(404, format!("No rule {id}."))); }
        if let Some(b) = base_rev { if cur["rev"].as_i64() != Some(b) { return Err(e(409, format!("{id} changed meanwhile (now rev {}, yours {b}); reload it and change it again.", cur["rev"]))); } }
        let draft = draft.over(&cur).checked(who)?;
        // moving a rule needs the right to change it where it was and where it goes
        if !approved && !(may_change(who, cur["scope"].as_str().unwrap_or(""), cur["owner"].as_str().unwrap_or("")) && may_change(who, &draft.scope, &draft.owner)) { return Err(e(403, deny(who, &draft.scope))); }
        let mut r = cur.clone();
        push_history(&mut r);
        for (k, v) in [("kind", &draft.kind), ("scope", &draft.scope), ("project", &draft.project), ("owner", &draft.owner), ("title", &draft.title), ("text", &draft.text)] { r[k] = json!(v); }
        r["rev"] = json!(cur["rev"].as_i64().unwrap_or(1) + 1); r["at"] = json!(t); r["by"] = json!(who.actor); r["why"] = json!(why); r["deleted"] = json!(false);
        d["rules"][id] = r.clone();
        Ok(r)
    }
    /// Remove a rule (a tombstone that keeps its history, so it can be brought back).
    pub fn remove(&self, who: &Who, id: &str, why: &str) -> Result<Value, Err> {
        let mut d = self.lock();
        let out = Self::remove_in(&mut d, who, id, why, false)?;
        self.save_locked(&d);
        Ok(out)
    }
    fn remove_in(d: &mut Value, who: &Who, id: &str, why: &str, approved: bool) -> Result<Value, Err> {
        let Some(mut r) = d["rules"].get(id).cloned().filter(|r| may_see(&who.user, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))) else { return Err(e(404, format!("No rule {id}."))) };
        if !approved && !may_change(who, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or("")) { return Err(e(403, deny(who, r["scope"].as_str().unwrap_or("")))); }
        if r["deleted"].as_bool().unwrap_or(false) { return Ok(r); }
        push_history(&mut r);
        r["deleted"] = json!(true); r["rev"] = json!(r["rev"].as_i64().unwrap_or(1) + 1); r["at"] = json!(now()); r["by"] = json!(who.actor); r["why"] = json!(why);
        d["rules"][id] = r.clone();
        Ok(r)
    }
    /// Bring back the version `rev` of a rule (it becomes the newest version; the current one goes into the history).
    pub fn revert(&self, who: &Who, id: &str, rev: i64, why: &str) -> Result<Value, Err> {
        let mut d = self.lock();
        let Some(cur) = d["rules"].get(id).cloned().filter(|r| may_see(&who.user, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))) else { return Err(e(404, format!("No rule {id}."))) };
        let Some(old) = cur["history"].as_array().and_then(|h| h.iter().find(|v| v["rev"].as_i64() == Some(rev))).cloned() else { return Err(e(404, format!("{id} has no version {rev} in its history."))) };
        if !(may_change(who, cur["scope"].as_str().unwrap_or(""), cur["owner"].as_str().unwrap_or("")) && may_change(who, old["scope"].as_str().unwrap_or(""), old["owner"].as_str().unwrap_or(""))) { return Err(e(403, deny(who, cur["scope"].as_str().unwrap_or("")))); }
        let why = if why.is_empty() { format!("brought back version {rev}") } else { why.to_string() };
        let draft = Draft::from(&old);
        let out = Self::apply(&mut d, who, id, draft, &why, None, false)?;
        self.save_locked(&d);
        Ok(out)
    }
    /// Move a rule up or down within its list (`before` = the id it goes before; empty = to the end).
    pub fn reorder(&self, who: &Who, id: &str, before: &str) -> Result<Value, Err> {
        let mut d = self.lock();
        let Some(cur) = d["rules"].get(id).cloned() else { return Err(e(404, format!("No rule {id}."))) };
        if !may_change(who, cur["scope"].as_str().unwrap_or(""), cur["owner"].as_str().unwrap_or("")) { return Err(e(403, deny(who, cur["scope"].as_str().unwrap_or("")))); }
        let order = if before.is_empty() { d["rules"].as_object().map(|m| m.values().filter_map(|r| r["order"].as_f64()).fold(0.0, f64::max)).unwrap_or(0.0) + 1.0 } else {
            let Some(b) = d["rules"].get(before).and_then(|r| r["order"].as_f64()) else { return Err(e(404, format!("No rule {before}."))) };
            let prev = d["rules"].as_object().map(|m| m.values().filter(|r| r["id"] != json!(id)).filter_map(|r| r["order"].as_f64()).filter(|o| *o < b).fold(f64::MIN, f64::max)).unwrap_or(f64::MIN);
            if prev == f64::MIN { b - 1.0 } else { (prev + b) / 2.0 }
        };
        let r = &mut d["rules"][id];
        r["order"] = json!(order); r["rev"] = json!(r["rev"].as_i64().unwrap_or(1) + 1); r["at"] = json!(now());
        let out = r.clone();
        self.save_locked(&d);
        Ok(out)
    }

    /// Propose adding (`rule` empty), changing or removing a rule. `session` = the Work session the AI proposed it in
    /// (its pop-up). An identical open proposal is not made twice.
    pub fn propose(&self, who: &Who, action: &str, rule: &str, draft: Draft, why: &str, session: &str, source: &str) -> Result<Value, Err> {
        let mut d = self.lock();
        let action = if action.is_empty() { if rule.is_empty() { "add" } else { "change" } } else { action };
        if !["add", "change", "remove"].contains(&action) { return Err(e(400, "action is add, change or remove")); }
        let draft = if action == "add" { draft.checked(who)? } else {
            let Some(cur) = d["rules"].get(rule).cloned().filter(|r| may_see(&who.user, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))) else { return Err(e(404, format!("No rule {rule}."))) };
            if action == "remove" { Draft::from(&cur) } else { draft.over(&cur).checked(who)? }
        };
        if !source.is_empty() && d["proposals"].as_object().map(|m| m.values().any(|p| p["source"] == json!(source))).unwrap_or(false) { return Err(e(409, format!("{source} was proposed already."))); }
        if let Some(p) = d["proposals"].as_object().and_then(|m| m.values().find(|p| p["state"] == json!("open") && p["action"] == json!(action) && p["rule"] == json!(rule) && p["title"] == json!(draft.title) && p["text"] == json!(draft.text) && p["scope"] == json!(draft.scope))) { return Ok(p.clone()); }
        let id = Self::new_id(&d, "P", "proposals");
        let p = json!({ "id": id, "action": action, "rule": rule, "kind": draft.kind, "scope": draft.scope, "project": draft.project, "owner": draft.owner, "title": draft.title, "text": draft.text, "why": why, "user": who.user, "by": who.actor, "ai": who.ai, "session": session, "source": source, "at": now(), "rev": 1, "state": "open" });
        d["proposals"][&id] = p.clone();
        self.save_locked(&d);
        Ok(p)
    }
    /// The proposals `viewer` may see (`open` = only those still waiting for a decision), newest first.
    pub fn proposals(&self, viewer: &str, open: bool, session: &str) -> Vec<Value> {
        let d = self.lock();
        let mut out: Vec<Value> = d["proposals"].as_object().map(|m| m.values().filter(|p| {
            (may_see(viewer, p["scope"].as_str().unwrap_or(""), p["owner"].as_str().unwrap_or("")) || p["user"] == json!(viewer))
                && (!open || p["state"] == json!("open") || p["state"] == json!("endorsed"))
                && (session.is_empty() || p["session"] == json!(session))
        }).cloned().collect()).unwrap_or_default();
        out.sort_by(|a, b| b["at"].as_i64().cmp(&a["at"].as_i64()));
        out
    }
    /// Decide a proposal. `approve` with `switch` (kind, scope, project, owner, title, text to use instead): it is
    /// applied when `who` may change rules there, else it is "endorsed" (the person agreed, an editor still decides).
    /// A rejection is the proposer's own (withdrawing it) or an editor's.
    pub fn decide(&self, who: &Who, id: &str, approve: bool, switch: Draft, note: &str) -> Result<Value, Err> {
        let mut d = self.lock();
        let Some(mut p) = d["proposals"].get(id).cloned() else { return Err(e(404, format!("No proposal {id}."))) };
        if !(may_see(&who.user, p["scope"].as_str().unwrap_or(""), p["owner"].as_str().unwrap_or("")) || p["user"] == json!(who.user)) { return Err(e(404, format!("No proposal {id}."))); }
        let state = s(&p, "state");
        if state != "open" && state != "endorsed" { return Err(e(409, format!("{id} was {state} already."))); }
        if who.ai { return Err(e(403, "An AI proposes rules; a person decides them.")); }
        let t = now();
        if !approve {
            if !(who.editor || p["user"] == json!(who.user)) { return Err(e(403, "Only an editor of the rules, or whoever proposed it, may turn a proposal down.")); }
            p["state"] = json!("rejected");
        } else {
            // switched to personal: it becomes the proposer's own rule (only they may then apply it), not the approver's
            let mut switch = switch;
            if switch.scope == "person" && switch.owner.is_empty() && p["scope"] != json!("person") { switch.owner = s(&p, "user"); }
            let draft = switch.over(&p).checked(who)?;
            for (k, v) in [("kind", &draft.kind), ("scope", &draft.scope), ("project", &draft.project), ("owner", &draft.owner), ("title", &draft.title), ("text", &draft.text)] { p[k] = json!(v); }
            let action = s(&p, "action"); let rule = s(&p, "rule");
            let target_ok = may_change(who, &draft.scope, &draft.owner);
            let source_ok = rule.is_empty() || d["rules"].get(&rule).map(|r| may_change(who, r["scope"].as_str().unwrap_or(""), r["owner"].as_str().unwrap_or(""))).unwrap_or(true);
            if target_ok && source_ok {
                let why = format!("{} ({id}{}{})", if p["why"].as_str().unwrap_or("").is_empty() { "proposal".to_string() } else { s(&p, "why") }, if p["by"].as_str().is_some() { format!(", proposed by {}", s(&p, "by")) } else { String::new() }, if note.is_empty() { String::new() } else { format!("; {note}") });
                let out = if action == "remove" { Self::remove_in(&mut d, who, &rule, &why, true)? } else { Self::apply(&mut d, who, if action == "add" { "" } else { &rule }, draft, &why, None, true)? };
                p["state"] = json!("approved"); p["result"] = out["id"].clone();
            } else {
                if state == "endorsed" && p["endorsedBy"] == json!(who.actor) { return Ok(p); }
                p["state"] = json!("endorsed"); p["endorsedBy"] = json!(who.actor); p["endorsedAt"] = json!(t);
            }
        }
        if p["state"] != json!("endorsed") { p["decidedBy"] = json!(who.actor); p["decidedAt"] = json!(t); }
        p["note"] = json!(note); p["rev"] = json!(p["rev"].as_i64().unwrap_or(1) + 1); p["updatedAt"] = json!(t);
        d["proposals"][id] = p.clone();
        prune_proposals(&mut d);
        self.save_locked(&d);
        Ok(p)
    }

    /// What a run of `user` in `project` is given: the team's rules in full and an index of its knowledge (the same for
    /// everyone, so a provider's prompt cache can hit), and the project's and the person's own. Rules are always read
    /// whole; knowledge can grow large, so the prompt names each piece (id and title) and its text comes with a
    /// message it matters for (the hub's lookup, T-398) or with `knowledge_read`. `None` when the store has no team
    /// rules at all (the caller then keeps its LAWS.md fallback).
    pub fn prompt(&self, user: &str, project: &str) -> (Option<String>, String) {
        let d = self.lock();
        let mut live: Vec<&Value> = d["rules"].as_object().map(|m| m.values().filter(|r| !r["deleted"].as_bool().unwrap_or(false)).collect()).unwrap_or_default();
        live.sort_by(|a, b| a["order"].as_f64().unwrap_or(0.0).total_cmp(&b["order"].as_f64().unwrap_or(0.0)));
        let pick = |kind: &str, scope: &str, f: &dyn Fn(&Value) -> bool| -> Vec<&Value> { live.iter().copied().filter(|r| r["kind"] == json!(kind) && r["scope"] == json!(scope) && f(r)).collect() };
        let block = |head: &str, rs: &[&Value]| -> String {
            if rs.is_empty() { return String::new(); }
            let mut out = format!("# {head}\n");
            for r in rs { out.push_str(&format!("\n## {} [{}]\n\n{}\n", s(r, "title"), s(r, "id"), r["text"].as_str().unwrap_or("").trim())); }
            out
        };
        let index = |head: &str, rs: &[&Value]| -> String {
            if rs.is_empty() { return String::new(); }
            let mut out = format!("# {head}\n\n");
            for r in rs { out.push_str(&format!("- [{}] {}\n", s(r, "id"), s(r, "title"))); }
            out
        };
        let team_rules = pick("rule", "team", &|_| true);
        let team = if team_rules.is_empty() { None } else {
            let head = "Team laws (VibeRoller Rules: the team manages them on the Rules page; rules_list / rules_read show them, rules_propose proposes a change, a person approves it)";
            Some([block(head, &team_rules), index("Team knowledge (an index: the text of a piece comes with a message it matters for, or with knowledge_read; knowledge_search looks through it, the vault and the team notes)", &pick("knowledge", "team", &|_| true))].into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n"))
        };
        let in_project = |r: &Value| !project.is_empty() && r["project"].as_str().map(|p| p.eq_ignore_ascii_case(project)).unwrap_or(false);
        let mine = |r: &Value| r["owner"] == json!(user);
        let scoped = [
            block(&format!("Rules of the project {project}"), &pick("rule", "project", &in_project)),
            index(&format!("Knowledge of the project {project} (an index, as above)"), &pick("knowledge", "project", &in_project)),
            block(&format!("{user}'s own rules (personal: only their runs get them)"), &pick("rule", "person", &mine)),
            index(&format!("{user}'s own knowledge (an index, as above)"), &pick("knowledge", "person", &mine)),
        ].into_iter().filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n");
        (team, scoped)
    }
    /// The team laws as one markdown file (the record kept in the repo: LAWS.md).
    pub fn export_markdown(&self) -> String {
        let d = self.lock();
        let mut laws: Vec<&Value> = d["rules"].as_object().map(|m| m.values().filter(|r| !r["deleted"].as_bool().unwrap_or(false) && r["kind"] == json!("rule") && r["scope"] == json!("team")).collect()).unwrap_or_default();
        laws.sort_by(|a, b| a["order"].as_f64().unwrap_or(0.0).total_cmp(&b["order"].as_f64().unwrap_or(0.0)));
        let mut out = "# VibeRoller team laws\n".to_string();
        for r in laws { out.push_str(&format!("\n## {}\n\n{}\n", s(r, "title"), r["text"].as_str().unwrap_or("").trim())); }
        out
    }
    /// Every live piece of knowledge and every live rule (with who may see it: `owner` for a personal one), for the
    /// lookup's index (T-398).
    pub fn entries(&self) -> Vec<Value> {
        self.lock()["rules"].as_object().map(|m| m.values().filter(|r| !r["deleted"].as_bool().unwrap_or(false)).map(|r| json!({ "id": r["id"], "kind": r["kind"], "scope": r["scope"], "project": r["project"], "owner": r["owner"], "title": r["title"], "text": r["text"] })).collect()).unwrap_or_default()
    }

    /// Claude Code's private memory notes (`*.md` with a front matter of name / description / metadata.type) as
    /// proposals for `who` to review: `feedback` and `user` notes as their personal rules / knowledge, `project` notes
    /// as knowledge of `project`, `reference` as team knowledge. MEMORY.md (the index) is skipped; a note proposed
    /// once is not proposed again. Returns the proposals made.
    pub fn import_memory(&self, who: &Who, dir: &Path, project: &str) -> Result<Vec<Value>, Err> {
        let Ok(rd) = std::fs::read_dir(dir) else { return Err(e(404, format!("No folder {}.", dir.display()))) };
        let mut files: Vec<PathBuf> = rd.filter_map(|x| x.ok()).map(|x| x.path()).filter(|p| p.extension().map(|x| x == "md").unwrap_or(false) && p.file_name().map(|n| n != "MEMORY.md").unwrap_or(false)).collect();
        files.sort();
        let mut made = vec![];
        let importer = Who { ai: true, editor: false, ..who.clone() };
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let (meta, body) = front_matter(&text);
            let name = meta.get("name").cloned().unwrap_or_else(|| f.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            let kind_of = meta.get("type").cloned().unwrap_or_default();
            let (kind, scope) = match kind_of.as_str() { "feedback" => ("rule", "person"), "user" => ("knowledge", "person"), "reference" => ("knowledge", "team"), _ => ("knowledge", "project") };
            let title = meta.get("description").cloned().filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
            let title: String = title.chars().take(200).collect();
            let draft = Draft { kind: kind.into(), scope: scope.into(), project: if scope == "project" { project.to_string() } else { String::new() }, owner: if scope == "person" { who.user.clone() } else { String::new() }, title, text: body.trim().to_string() };
            if draft.text.is_empty() { continue; }
            match self.propose(&importer, "add", "", draft, &format!("from Claude's private memory note \"{name}\""), "", &format!("memory:{name}")) { Ok(p) => made.push(p), Err(x) if x.status == 409 => {}, Err(x) => return Err(x) }
        }
        Ok(made)
    }

    // ---- the AI's tools (team MCP): it reads and proposes, a person decides
    /// `rules_list` / `rules_read` / `rules_propose`; `{ ok, result }` / `{ ok: false, error }`.
    pub fn tool(&self, name: &str, args: &Value, who: &Who, session: &str, project: &str) -> Value {
        let r = match name {
            "rules_list" => {
                let mut f = args.clone(); if f["project"].as_str().map(|p| p == "current").unwrap_or(false) { f["project"] = json!(project); }
                Ok(json!({ "rules": self.list(&who.user, &f), "proposals": self.proposals(&who.user, true, "").iter().map(|p| json!({ "id": p["id"], "action": p["action"], "rule": p["rule"], "title": p["title"], "scope": p["scope"], "state": p["state"], "by": p["by"] })).collect::<Vec<_>>() }))
            }
            "rules_read" => self.get(&who.user, &s(args, "id")),
            "rules_propose" => {
                let mut v = args.clone();
                if v["scope"] == json!("project") && s(&v, "project").is_empty() { v["project"] = json!(project); }
                self.propose(who, &s(&v, "action"), &s(&v, "id"), Draft::from(&v), &s(&v, "why"), session, "")
            }
            _ => return json!({ "ok": false, "error": format!("Unknown rules tool: {name}") }),
        };
        match r { Ok(v) => json!({ "ok": true, "result": v }), Err(x) => json!({ "ok": false, "error": x.msg }) }
    }

    // ---- one record at a time between hubs (live ⇄ dev): "rule:<id>" / "proposal:<id>"
    /// Every record as (key, value).
    pub fn sync_snapshot(&self) -> Vec<(String, Value)> {
        let d = self.lock();
        let mut out = vec![];
        for (table, pre) in [("rules", "rule"), ("proposals", "proposal")] {
            if let Some(m) = d[table].as_object() { for (id, r) in m { out.push((format!("{pre}:{id}"), r.clone())); } }
        }
        out
    }
    /// (rev, time) of a record: the newer one wins between hubs.
    pub fn sync_stamp(v: &Value) -> (i64, i64) { (v["rev"].as_i64().unwrap_or(1), v["at"].as_i64().unwrap_or(0).max(v["updatedAt"].as_i64().unwrap_or(0))) }
    /// A record from the other hub is the right shape for its key.
    pub fn sync_check(key: &str, v: &Value) -> Result<(), String> {
        let (_, id) = Self::table_of(key).ok_or("not a rules record")?;
        if !v.is_object() || v["id"].as_str() != Some(id) { return Err("a rules record carries its own id".into()); }
        if key.starts_with("rule:") && (!KINDS.contains(&v["kind"].as_str().unwrap_or("")) || !SCOPES.contains(&v["scope"].as_str().unwrap_or("")) || !v["text"].is_string() || !v["title"].is_string()) { return Err("a rule has a kind, a scope, a title and a text".into()); }
        Ok(())
    }
    fn table_of(key: &str) -> Option<(&'static str, &str)> {
        if let Some(id) = key.strip_prefix("rule:") { Some(("rules", id)) } else { key.strip_prefix("proposal:").map(|id| ("proposals", id)) }
    }
    pub fn sync_get(&self, key: &str) -> Option<Value> { let (t, id) = Self::table_of(key)?; self.lock()[t].get(id).cloned() }
    pub fn sync_put(&self, key: &str, v: &Value) -> Result<(), String> {
        Self::sync_check(key, v)?;
        let (t, id) = Self::table_of(key).ok_or("not a rules record")?;
        let mut d = self.lock();
        d[t][id] = v.clone();
        self.save_locked(&d);
        Ok(())
    }
}

fn scope_rank(r: &Value) -> usize { SCOPES.iter().position(|x| r["scope"] == json!(x)).unwrap_or(9) }
fn deny(who: &Who, scope: &str) -> String {
    if who.ai { return "An AI proposes rules (rules_propose); a person approves them.".into(); }
    if scope == "person" { "A personal rule is its owner's own.".into() } else { "Only the rules' editors change team and project rules directly; propose it instead.".into() }
}
fn push_history(r: &mut Value) {
    let mut old = Map::new();
    for k in ["rev", "at", "by", "why", "kind", "scope", "project", "owner", "title", "text", "deleted"] { old.insert(k.into(), r[k].clone()); }
    let mut h = r["history"].as_array().cloned().unwrap_or_default();
    h.insert(0, Value::Object(old));
    h.truncate(HISTORY_KEEP);
    r["history"] = json!(h);
}
fn prune_proposals(d: &mut Value) {
    let Some(m) = d["proposals"].as_object_mut() else { return };
    let mut decided: Vec<(String, i64)> = m.iter().filter(|(_, p)| p["state"] == json!("approved") || p["state"] == json!("rejected")).map(|(k, p)| (k.clone(), p["decidedAt"].as_i64().unwrap_or(0))).collect();
    if decided.len() <= DECIDED_KEEP { return; }
    decided.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, _) in decided.into_iter().skip(DECIDED_KEEP) { m.remove(&k); }
}
/// A markdown note's YAML-ish front matter (`---` … `---`): flat `key: value` lines, nested keys flattened by their
/// last name (`metadata: type: feedback` → `type`), and the body after it.
fn front_matter(text: &str) -> (std::collections::HashMap<String, String>, String) {
    let mut meta = std::collections::HashMap::new();
    let t = text.replace("\r\n", "\n");
    let Some(rest) = t.strip_prefix("---\n") else { return (meta, t) };
    let Some(end) = rest.find("\n---") else { return (meta, t) };
    for line in rest[..end].lines() {
        if let Some((k, v)) = line.trim().split_once(':') { let v = v.trim().trim_matches('"'); if !v.is_empty() { meta.insert(k.trim().to_string(), v.to_string()); } }
    }
    let body = rest[end + 4..].trim_start_matches(|c| c == '-' || c == '\n').to_string();
    (meta, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn store(name: &str, laws: Option<&str>) -> (Rules, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pgm-rules-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let laws_file = dir.join("LAWS.md");
        if let Some(t) = laws { std::fs::write(&laws_file, t).unwrap(); }
        (Rules::new(dir.join("Rules"), &[laws_file]), dir)
    }
    fn who(u: &str, editor: bool, ai: bool) -> Who { Who { user: u.into(), actor: if ai { format!("{u} · Claude") } else { u.into() }, ai, editor } }
    fn draft(kind: &str, scope: &str, title: &str, text: &str) -> Draft { Draft { kind: kind.into(), scope: scope.into(), title: title.into(), text: text.into(), ..Default::default() } }

    #[test]
    fn the_team_laws_are_imported_once_one_rule_per_section_and_reach_every_run() {
        let (r, dir) = store("import", Some("# VibeRoller team laws\n\nIntro line.\n\n## Worktree law\n\nCheck first.\n\n## Testing law\n\nTest behaviour.\n"));
        let all = r.list("ann", &json!({}));
        assert_eq!(all.iter().map(|x| x["title"].as_str().unwrap()).collect::<Vec<_>>(), ["About these laws", "Worktree law", "Testing law"]);
        let (team, scoped) = r.prompt("ann", "VibeRoller");
        let team = team.expect("team laws");
        assert!(team.contains("## Worktree law [R-") && team.contains("Check first.") && team.contains("Intro line."), "{team}");
        assert!(scoped.is_empty());
        // a second start does not import again
        drop(r);
        let again = Rules::new(dir.join("Rules"), &[dir.join("LAWS.md")]);
        assert_eq!(again.list("ann", &json!({})).len(), 3);
        // the other hub (dev) imports the same LAWS.md under the same ids: the bridge sees one law, not two
        let (other, odir) = store("import-other", Some("# VibeRoller team laws\n\nIntro line.\n\n## Worktree law\n\nCheck first.\n\n## Testing law\n\nTest behaviour.\n"));
        let ids = |x: &Rules| { let mut v: Vec<String> = x.list("ann", &json!({})).iter().map(|r| r["id"].as_str().unwrap().to_string()).collect(); v.sort(); v };
        assert_eq!(ids(&again), ids(&other));
        let _ = std::fs::remove_dir_all(odir);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn editors_change_team_rules_others_propose_and_personal_rules_are_their_owners_own() {
        let (r, dir) = store("perm", None);
        assert!(r.prompt("ann", "").0.is_none(), "no team rules: the caller keeps its LAWS.md");
        let x = r.put(&who("bob", false, false), "", draft("rule", "team", "No Fridays", "Never deploy on Fridays."), "", None).unwrap_err();
        assert_eq!(x.status, 403);
        let rule = r.put(&who("sponge", true, false), "", draft("rule", "team", "No Fridays", "Never deploy on Fridays."), "safety", None).unwrap();
        let id = rule["id"].as_str().unwrap().to_string();
        // an AI never edits directly, not even for an editor
        assert_eq!(r.put(&who("sponge", true, true), &id, draft("", "", "", "Deploy whenever."), "", None).unwrap_err().status, 403);
        // a personal rule: its owner's own, invisible to anyone else, only in their runs
        let mine = r.put(&who("bob", false, false), "", draft("knowledge", "person", "My editor", "Bob uses vim."), "", None).unwrap();
        assert_eq!(mine["owner"], "bob");
        assert!(r.list("ann", &json!({})).iter().all(|x| x["owner"] != "bob"));
        assert_eq!(r.get("ann", mine["id"].as_str().unwrap()).unwrap_err().status, 404);
        // knowledge is an index in the prompt (its text comes with the messages it matters for, T-398)
        let bobs = r.prompt("bob", "").1;
        assert!(bobs.contains(&format!("- [{}] My editor", mine["id"].as_str().unwrap())) && !bobs.contains("Bob uses vim."), "{bobs}");
        assert!(!r.prompt("ann", "").1.contains("My editor"));
        // a change on a stale copy is refused; history keeps every version and brings one back
        r.put(&who("mills", true, false), &id, draft("", "", "", "Never deploy on Fridays or weekends."), "weekends too", Some(1)).unwrap();
        assert_eq!(r.put(&who("gee", true, false), &id, draft("", "", "", "x"), "", Some(1)).unwrap_err().status, 409);
        let back = r.revert(&who("gee", true, false), &id, 1, "").unwrap();
        assert_eq!(back["text"], "Never deploy on Fridays.");
        assert_eq!(back["rev"], 3);
        let hist = r.get("ann", &id).unwrap()["history"].clone();
        assert_eq!(hist.as_array().unwrap().iter().map(|h| h["rev"].as_i64().unwrap()).collect::<Vec<_>>(), [2, 1]);
        // removing keeps a tombstone with its history; the run no longer gets it
        r.remove(&who("sponge", true, false), &id, "obsolete").unwrap();
        assert!(r.prompt("ann", "").0.is_none());
        assert_eq!(r.list("ann", &json!({})).len(), 0);
        let gone = r.list("ann", &json!({ "deleted": true }));
        assert_eq!((gone.len(), gone[0]["deleted"].as_bool()), (1, Some(true)), "the tombstone, and still not Bob's personal one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_ais_proposal_waits_for_a_person_who_may_switch_its_scope_before_it_applies() {
        let (r, dir) = store("propose", None);
        let ai = who("bob", false, true);
        let p = r.propose(&ai, "add", "", draft("rule", "team", "Board first", "Found bugs go on the board."), "Bob said so", "s-1", "").unwrap();
        assert_eq!((p["state"].as_str(), p["session"].as_str(), p["ai"].as_bool()), (Some("open"), Some("s-1"), Some(true)));
        assert_eq!(r.propose(&ai, "add", "", draft("rule", "team", "Board first", "Found bugs go on the board."), "", "s-1", "").unwrap()["id"], p["id"], "the same proposal is not made twice");
        let id = p["id"].as_str().unwrap();
        // the AI cannot decide; Bob (no editor) agreeing to a team rule only endorses it
        assert_eq!(r.decide(&ai, id, true, Draft::default(), "").unwrap_err().status, 403);
        let endorsed = r.decide(&who("bob", false, false), id, true, Draft::default(), "").unwrap();
        assert_eq!(endorsed["state"], "endorsed");
        assert!(r.prompt("bob", "").0.is_none(), "nothing applied yet");
        // an editor approves it as a project rule of Jcode-PGM instead
        let done = r.decide(&who("sponge", true, false), id, true, Draft { scope: "project".into(), project: "Jcode-PGM".into(), ..Default::default() }, "only there").unwrap();
        assert_eq!(done["state"], "approved");
        let rule = r.get("bob", done["result"].as_str().unwrap()).unwrap();
        assert_eq!((rule["scope"].as_str(), rule["project"].as_str()), (Some("project"), Some("Jcode-PGM")));
        assert!(r.prompt("bob", "Jcode-PGM").1.contains("Found bugs go on the board.") && !r.prompt("bob", "VibeRoller").1.contains("Found bugs"));
        assert_eq!(r.decide(&who("sponge", true, false), id, false, Draft::default(), "").unwrap_err().status, 409, "decided once");
        // switched to personal on approval: Bob's own, so Bob's agreement applies it at once
        let p2 = r.propose(&ai, "add", "", draft("rule", "team", "Short answers", "Bob wants short answers."), "", "s-1", "").unwrap();
        let mine = r.decide(&who("bob", false, false), p2["id"].as_str().unwrap(), true, Draft { scope: "person".into(), ..Default::default() }, "").unwrap();
        assert_eq!(mine["state"], "approved");
        assert!(r.prompt("bob", "").1.contains("Bob wants short answers."));
        // a proposal to change or remove names the rule; the proposer may withdraw it
        let rid = rule["id"].as_str().unwrap();
        let p3 = r.propose(&ai, "remove", rid, Draft::default(), "done with it", "", "").unwrap();
        assert_eq!(r.decide(&who("bob", false, false), p3["id"].as_str().unwrap(), false, Draft::default(), "").unwrap()["state"], "rejected");
        assert_eq!(r.proposals("bob", true, "").len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn claudes_private_memory_notes_become_proposals_once_and_the_index_is_skipped() {
        let (r, dir) = store("memory", None);
        let mem = dir.join("memory"); std::fs::create_dir_all(&mem).unwrap();
        std::fs::write(mem.join("MEMORY.md"), "- [a](a.md)\n").unwrap();
        std::fs::write(mem.join("found-bugs.md"), "---\nname: found-bugs\ndescription: A found bug goes on the board\nmetadata:\n  type: feedback\n---\n\nPick it up next.\n").unwrap();
        std::fs::write(mem.join("tmp.md"), "---\nname: tmp-ram\ndescription: /tmp is a RAM disk\nmetadata:\n  type: project\n---\n\n16 GB tmpfs.\n").unwrap();
        let made = r.import_memory(&who("sponge", true, false), &mem, "VibeRoller").unwrap();
        assert_eq!(made.len(), 2);
        let fb = made.iter().find(|p| p["title"] == "A found bug goes on the board").unwrap();
        assert_eq!((fb["kind"].as_str(), fb["scope"].as_str(), fb["owner"].as_str(), fb["text"].as_str(), fb["ai"].as_bool()), (Some("rule"), Some("person"), Some("sponge"), Some("Pick it up next."), Some(true)));
        let tmp = made.iter().find(|p| p["title"] == "/tmp is a RAM disk").unwrap();
        assert_eq!((tmp["kind"].as_str(), tmp["scope"].as_str(), tmp["project"].as_str()), (Some("knowledge"), Some("project"), Some("VibeRoller")));
        assert!(r.import_memory(&who("sponge", true, false), &mem, "VibeRoller").unwrap().is_empty(), "once");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_record_from_the_other_hub_lands_whole_and_is_listed_with_its_stamp() {
        let (r, dir) = store("sync", None);
        let rec = json!({ "id": "R-abc123", "kind": "rule", "scope": "team", "project": "", "owner": "", "title": "From dev", "text": "Made on dev.", "order": 1.0, "rev": 4, "at": 1_700_000_000_000i64, "by": "Mills", "deleted": false, "history": [] });
        r.sync_put("rule:R-abc123", &rec).unwrap();
        assert_eq!(r.sync_get("rule:R-abc123").unwrap(), rec);
        assert!(r.sync_snapshot().contains(&("rule:R-abc123".to_string(), rec.clone())));
        assert_eq!(Rules::sync_stamp(&rec), (4, 1_700_000_000_000));
        assert!(r.sync_put("rule:R-other", &rec).is_err(), "the key and the record agree");
        assert!(r.sync_put("rule:R-abc123", &json!({ "id": "R-abc123", "kind": "law", "scope": "team", "title": "x", "text": "y" })).is_err(), "a known kind");
        assert!(r.prompt("x", "").0.unwrap().contains("Made on dev."));
        let _ = std::fs::remove_dir_all(dir);
    }
}
