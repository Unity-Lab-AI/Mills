//! The package (spec `GET export` / `POST import`): the company, its agents, issues, approvals and routines as one JSON
//! value without this machine's state (no runs, no queue, no warning marks; an agent's `session` and an issue's
//! `checkout` are this machine's too and are dropped), and the import of such a package into a folder that has no
//! company yet (409 when it has).
use crate::store::Store;
use pgm_core_internal::{now_ms, Error, Result};
use serde_json::{json, Value};

fn without(mut v: Value, keys: &[&str]) -> Value { if let Some(o) = v.as_object_mut() { for k in keys { o.remove(*k); } } v }

/// The package: `{ schema, exportedAt, company, agents, issues, approvals, routines }`.
pub fn export(s: &Store) -> Value {
    json!({
        "schema": crate::SCHEMA, "exportedAt": now_ms(),
        "company": s.company().map(|c| without(c, &["summary"])),
        "agents": s.agents().into_iter().map(|a| without(a, &["session"])).collect::<Vec<_>>(),
        "issues": s.issues().into_iter().map(|i| without(i, &["checkout"])).collect::<Vec<_>>(),
        "approvals": s.approvals(),
        "routines": s.routines(),
    })
}

/// Imports a package into an empty folder: the counts written. 409 when a company is already there, 400 when the
/// package has no company.
pub fn import(s: &Store, pkg: &Value, who: &str) -> Result<Value> {
    if s.exists() { return Err(Error::status(409, "there is already a company here: import into an empty folder")); }
    let mut company = pkg["company"].as_object().cloned().map(Value::Object).ok_or_else(|| Error::status(400, "the package has no `company`"))?;
    if !company["counters"].is_object() { company["counters"] = json!({ "issue": 0, "run": 0, "approval": 0, "routine": 0 }); }
    if company["prefix"].as_str().map(str::is_empty).unwrap_or(true) { return Err(Error::status(400, "the package's company has no `prefix`")); }
    company["importedAt"] = json!(now_ms());
    company["importedBy"] = json!(who);
    s.create(&company)?;
    let list = |k: &str| pkg[k].as_array().cloned().unwrap_or_default().into_iter().filter(|v| v.is_object());
    let mut counts = json!({ "agents": 0, "issues": 0, "approvals": 0, "routines": 0 });
    for a in list("agents") { s.write_agent(&without(a, &["session"]))?; counts["agents"] = json!(counts["agents"].as_u64().unwrap_or(0) + 1); }
    for i in list("issues") { s.write_issue(&without(i, &["checkout"]))?; counts["issues"] = json!(counts["issues"].as_u64().unwrap_or(0) + 1); }
    for a in list("approvals") { s.write_approval(&a)?; counts["approvals"] = json!(counts["approvals"].as_u64().unwrap_or(0) + 1); }
    for r in list("routines") { s.write_routine(&r)?; counts["routines"] = json!(counts["routines"].as_u64().unwrap_or(0) + 1); }
    s.append_activity(who, "import", "company", company["prefix"].as_str().unwrap_or(""), Some(counts.clone()))?;
    Ok(json!({ "ok": true, "company": company, "counts": counts }))
}
