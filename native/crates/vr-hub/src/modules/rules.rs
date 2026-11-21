//! Rules and knowledge (T-396): pgm-collab-internal's store at VibeRoller/Rules, the page's routes and who may do
//! what. Editors (config `rulesEditors`, by default sponge, mills and gee, and every admin) change team and project
//! rules directly and decide proposals; anyone proposes; a personal rule is its owner's own. Every change goes into
//! the security log.
//! - GET  /api/rules → { ver, editor, rules, proposals } (`?kind=&scope=&project=&q=&deleted=1`)
//! - GET  /api/rules/read?id= → the rule with its history · GET /api/rules/proposals?session=&all=1
//! - GET  /api/rules/export → the team laws as markdown (the copy kept as LAWS.md)
//! - POST /api/rules/save { id?, kind, scope, project, owner, title, text, why, baseRev } · /remove { id, why }
//!   · /revert { id, rev, why } · /reorder { id, before } · /propose { action, id, …draft, why }
//!   · /decide { id, approve, kind, scope, project, title, text, note } · /import-memory { dir, project } (admins)
pub use pgm_collab_internal::rules::*;
use serde_json::{json, Value};
use std::sync::Arc;

use super::{answer, Routed};
use crate::front::{Hub, Req};

/// The accounts that edit team and project rules when config names none (Sponge, 2026-11-21).
pub const DEFAULT_EDITORS: [&str; 3] = ["sponge", "mills", "gee"];

/// May `u` change team and project rules directly and decide proposals?
pub fn is_editor(hub: &Hub, u: &str) -> bool {
    let listed = match hub.cfg.get("rulesEditors").and_then(Value::as_array) {
        Some(a) => a.iter().any(|x| x.as_str().map(|s| s.eq_ignore_ascii_case(u)).unwrap_or(false)),
        None => DEFAULT_EDITORS.iter().any(|x| x.eq_ignore_ascii_case(u)),
    };
    listed || hub.mods.auth.is_admin(u)
}
/// Who acts: the account, the name shown (with " · Claude" for its AI), and whether they are an editor.
pub fn who(hub: &Hub, u: &str, ai: bool) -> Who {
    let name = hub.mods.name_of(u);
    Who { user: u.to_string(), actor: if ai { format!("{name} · Claude") } else { name }, ai, editor: is_editor(hub, u) }
}
fn logged(u: &str, action: &str, out: &Result<Value, Err>) {
    if let Ok(v) = out { pgm_core_internal::audit::record(u, action, v["id"].as_str().unwrap_or(""), json!({ "title": v["title"], "scope": v["scope"], "kind": v["kind"], "rev": v["rev"], "state": v["state"] }), ""); }
}

pub fn http(hub: &Arc<Hub>, r: &Req, u: &str) -> Routed {
    let st = &hub.mods.rules;
    let res = |x: Result<Value, Err>| match x { Ok(v) => answer(200, v), Err(e) => answer(e.status, json!({ "error": e.msg })) };
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/rules") => {
            let f = json!({ "kind": r.param("kind"), "scope": r.param("scope"), "project": r.param("project"), "q": r.param("q"), "deleted": r.param("deleted").map(|d| d == "1").unwrap_or(false) });
            answer(200, json!({ "ver": st.version(), "editor": is_editor(hub, u), "me": u, "rules": st.list(u, &f), "proposals": st.proposals(u, true, "") }))
        }
        ("GET", "/api/rules/read") => res(st.get(u, &r.param("id").unwrap_or_default())),
        ("GET", "/api/rules/proposals") => answer(200, json!({ "proposals": st.proposals(u, r.param("all").as_deref() != Some("1"), &r.param("session").unwrap_or_default()) })),
        ("GET", "/api/rules/export") => answer(200, json!({ "markdown": st.export_markdown() })),
        ("POST", p) => {
            let b = r.json();
            let s = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
            let me = who(hub, u, false);
            match p {
                "/api/rules/save" => { let out = st.put(&me, &s("id"), Draft::from(&b), &s("why"), b["baseRev"].as_i64()); logged(u, "rules.save", &out); res(out) }
                "/api/rules/remove" => { let out = st.remove(&me, &s("id"), &s("why")); logged(u, "rules.remove", &out); res(out) }
                "/api/rules/revert" => { let out = st.revert(&me, &s("id"), b["rev"].as_i64().unwrap_or(0), &s("why")); logged(u, "rules.revert", &out); res(out) }
                "/api/rules/reorder" => res(st.reorder(&me, &s("id"), &s("before"))),
                "/api/rules/propose" => { let out = st.propose(&me, &s("action"), &s("id"), Draft::from(&b), &s("why"), "", ""); logged(u, "rules.propose", &out); res(out) }
                "/api/rules/decide" => {
                    let out = st.decide(&me, &s("id"), b["approve"].as_bool().unwrap_or(false), Draft::from(&b), &s("note"));
                    logged(u, "rules.decide", &out);
                    if let Ok(p) = &out { hub.mods.work.rule_decided(p); }
                    res(out)
                }
                "/api/rules/import-memory" => {
                    if !hub.mods.auth.is_admin(u) { return answer(403, json!({ "error": "Only an admin imports Claude's memory notes (they are files on the hub's machine)." })); }
                    let project = if s("project").is_empty() { "VibeRoller".to_string() } else { s("project") };
                    match st.import_memory(&me, std::path::Path::new(&s("dir")), &project) {
                        Ok(made) => { pgm_core_internal::audit::record(u, "rules.import-memory", &s("dir"), json!({ "proposals": made.len() }), ""); answer(200, json!({ "proposals": made })) }
                        Err(e) => answer(e.status, json!({ "error": e.msg })),
                    }
                }
                _ => answer(404, json!({ "error": "Unknown endpoint" })),
            }
        }
        _ => answer(404, json!({ "error": "Unknown endpoint" })),
    }
}
