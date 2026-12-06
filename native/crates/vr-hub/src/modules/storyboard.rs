//! PGM Storyboard on the hub (T-461; the contract: team note plans/storyboard-contract.md § 4 and § 6): `/api/storyboard/<rest>`
//! mounts `pgm_storyboard_internal::Service` on the signed-in account's Work session worktree, so a board lives as
//! `<worktree>/.storyboard/<name>.board.json` next to the files it talks about, never in the hub's data. Every route of the
//! library passes through as it is (`boards`, `board`, `board/apply`, `board/watch`, `file`, `files`, `breakdown`, `search`,
//! `outline`, `export/*`); the hub adds `GET tools` (the tool set the Work tools and the native MCP server list) and
//! `POST ask` (the person's AI on a selection: the library writes the prompt and reads the answer, the hub runs the model
//! the way Hyper Workflows' side chat does, and the answer's commands are only dry-run: the UI proposes them as ghosts).
//!
//! The request names the session like every other Work route (`?session=` or the body's `session`; "" = the first session)
//! and the hub resolves it to a worktree itself (`sessions::resolve` + `Work::session_wt`): a path never comes from the
//! request. Any signed-in account may use it, one outside the team too (its boards are in its own worktree or scratch
//! folder); a session with no worktree is 400. Everything is in the Rust hub only: the frozen JavaScript hub answers 404.
use serde_json::{json, Value};
use std::sync::Arc;

use super::{answer, Routed};
use crate::front::{Hub, Req};
use pgm_ai_internal::sessions;
use pgm_identity_internal::Account;
use pgm_storyboard_internal::{ask, ops, tool_specs, Reply, Service};

/// The library's service over the session the request names (`?session=` / body `session`), with the worktree it stands on.
/// Err: the answer to give instead (404 no such session of theirs, 400 when it has no worktree).
fn service_for(hub: &Arc<Hub>, a: &Account, r: &Req, body: &Value) -> Result<Service, Routed> {
    let want = sessions::wanted(r, body);
    let Some(sx) = sessions::resolve(a, &want) else { return Err(answer(404, json!({ "error": "No such session." }))) };
    match hub.mods.work.session_wt(a, &sx) {
        Ok(wd) => Ok(Service::new(wd.dir)),
        Err(e) => Err(answer(400, json!({ "error": format!("This session has no worktree to keep a storyboard in: {e}") }))),
    }
}

/// A library reply as an HTTP answer: JSON with its status, or a file's bytes with its content type and the library's headers
/// (`x-sb-kind`, `cache-control`).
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

/// `/api/storyboard/<rest>` for a signed-in account.
pub async fn route(hub: &Arc<Hub>, r: &Req, a: &Account, rest: &str) -> Routed {
    let rest = rest.trim_matches('/');
    let body = if r.method == hyper::Method::POST && !r.body.is_empty() { r.json() } else { Value::Null };
    if r.method == hyper::Method::POST && !r.body.is_empty() && body.is_null() { return answer(400, json!({ "error": "That request is not valid JSON." })); }
    if rest == "tools" && r.method == hyper::Method::GET { return answer(200, json!({ "tools": tool_specs() })); }
    let svc = match service_for(hub, a, r, &body) { Ok(s) => s, Err(x) => return x };
    if rest == "ask" && r.method == hyper::Method::POST { return ask_ai(hub, a, &svc, &body).await; }
    // every library route, on a blocking thread: `board/watch` waits up to 25 s for the file to change, the rest read and
    // write files
    let (method, path, query, bytes, who) = (r.method.as_str().to_string(), rest.to_string(), r.query.clone(), r.body.to_vec(), a.username.clone());
    match tokio::task::spawn_blocking(move || svc.handle(&method, &path, &query, &bytes, &who)).await {
        Ok(reply) => to_routed(reply),
        Err(_) => answer(500, json!({ "error": "The storyboard request failed." })),
    }
}

/// `POST ask { session, name, selection: [ids], message }`: the person's AI reads the board (the library's prompt: the kinds,
/// the commands, the outline, the selection, the message) and answers `{ text, commands, problems, by, model, etag }`. The
/// commands are dry-run as that model's proposal on the board as it is (`problems` says what would be refused); nothing is
/// written: the UI proposes them as ghosts signed `by`. With no AI for this person: `{ noAi: true, text, commands: [] }`.
async fn ask_ai(hub: &Arc<Hub>, a: &Account, svc: &Service, b: &Value) -> Routed {
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() { return answer(400, json!({ "error": "`name` is required" })); }
    let message = b["message"].as_str().unwrap_or("").trim().to_string();
    if message.is_empty() { return answer(400, json!({ "error": "Ask something." })); }
    let selection: Vec<String> = b["selection"].as_array().map(|x| x.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let (doc, etag) = match svc.read(&name) { Ok(x) => x, Err(e) => return answer(if e.code() == 502 { 500 } else { e.code() }, json!({ "error": e.to_string() })) };
    let (system, user) = ask::prompt_parts(&doc, &selection, &message);
    let Some(ai) = hub.me() else { return answer(503, json!({ "error": "The hub is stopping." })) };
    // the person's AI, as Hyper Workflows' side chat asks it (their default provider: the host's Claude, a key or endpoint of
    // their own, a shared one); the provider's id and harness name the model on the board
    let prov = hub.mods.work.effective(&hub.mods.ai, &a.username, "");
    let cancel = Arc::new(pgm_ai_internal::openai::Cancel::default());
    let (text, model) = match pgm_ai_internal::openai::answer_for(&ai, &a.username, "", "", &system, &[("user".to_string(), user)], cancel, None).await {
        Ok((text, model, _)) => (text, model),
        Err(e) if e.status == 503 || e.status == 429 => return answer(200, json!({ "noAi": true, "text": format!("No AI is available to you right now ({}); the board works without it.", e.msg), "commands": [], "problems": [], "etag": etag })),
        Err(e) => return answer(502, json!({ "error": e.msg })),
    };
    let harness = prov.as_ref().and_then(pgm_ai_internal::work::Work::harness_of).unwrap_or("claude");
    let provider = prov.as_ref().and_then(|p| p["id"].as_str()).filter(|x| !x.is_empty()).unwrap_or("host");
    let by = pgm_ai_internal::work::storyboard_by_name(harness, &model, provider);
    let (text, commands, mut problems) = match ask::parse(&text) {
        Ok((t, c)) => (t, c, vec![]),
        Err(why) => (text.clone(), vec![], vec![json!({ "index": 0, "error": why })]),
    };
    if !commands.is_empty() { if let Err(p) = ops::propose(&doc, &commands, &ops::Stamp::now(&by)) { problems.push(serde_json::to_value(&p).unwrap_or(Value::Null)); } }
    answer(200, json!({ "text": text, "commands": commands, "problems": problems, "by": by, "model": model, "etag": etag }))
}
