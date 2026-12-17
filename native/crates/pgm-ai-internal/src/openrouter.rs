//! OpenRouter and the split routing of Work (T-370, team note plans/split-routing.md).
//!
//! **The provider.** A provider of kind `openrouter` (admins only, like an `openai` endpoint) is an OpenAI-compatible
//! provider whose address is fixed (`https://openrouter.ai/api/v1`), with the team's key (stored like every provider key,
//! never shown back) and an allow-list of **pairs**: `{ id, label, model, providers, allowFallbacks }` = what people pick
//! (`id`, also the `model` on /v1/*), the OpenRouter model id, OpenRouter's `provider.order` and whether OpenRouter may
//! fall back to other providers (default false). The provider's `models` are the pair ids, so only pairs are offered and
//! routed. Every request to OpenRouter ([`post`]) carries the pair's model, `provider: { order, allow_fallbacks }`,
//! `usage: { include: true }` (OpenRouter then puts the answer's cost in `usage.cost`), `HTTP-Referer` (the hub's public
//! address) and `X-Title: VibeRoller`. The gateway's raw passthrough, its translations and the hub's own text paths all
//! send through [`post`].
//!
//! **The month budget.** Per person per calendar month (UTC) in USD, added up from `usage.cost` of each answer (streamed
//! or not; [`note_cost`]); the cap is config `openrouter.monthlyUsd` (default 20) unless an admin set the person's own.
//! At or over it the next request is refused ([`refusal`]: 429 in the caller's shape, naming the cap and when it resets).
//! Kept in `<root>/profiles/<user>/openrouter.json` `{ capUsd?, fallback?: { on, provider, pair }, months: { "YYYY-MM":
//! { usd, calls } } }`: written by the Rust hub only (the frozen JS hub neither reads nor needs it), in the person's
//! profile folder, which is data in every deploy / pack / restore / hand-off list already.
//!
//! **The router (Work).** The engine follows the provider: a Claude provider (an AI host's login, this hub's Claude, an
//! Anthropic key, a Claude Code login) runs Claude Code as before; an `openrouter` provider, or another one the hub calls
//! itself over chat completions (`openai`, `host-openai`), runs **Jcode PGM on this server** ([`work_plan`]): config
//! `jcode.command` (+ optional `jcode.args`; empty = this path is off and such providers are not offered for Work, with
//! the reason), in the session's worktree through the shared jcode harness (harness.rs / jcode.rs, the same code the AI
//! host's jcode Work runs with: private jcode home, the team MCP servers as its mcp.json, the system prompt as its
//! overlay, pgm-proxy's shared pool off). jcode's OpenRouter provider is pointed at this hub's **run relay**
//! (`/or-relay/<run token>`, this machine only, for the run's life): the relay sends the call on through [`post`] with the
//! hub's key, so the key never enters the run (not its command line, not its environment, where the AI's own shell could
//! read it), the pair's model and routing are enforced whatever jcode asks for, and the cost lands in the budget.
//!
//! **Fallback (opt-in).** A person may turn on "use OpenRouter when Claude is unavailable" with a pair: when the session's
//! Claude (an AI host) is offline or at its usage cap, the run uses that pair through Jcode PGM and the transcript says so
//! in one line ([`fallback_for`]). Off by default (OpenRouter costs money).
//!
//! **Named keys, a person's own or the team's (T-383, plans/openrouter-keys-and-jcode-provider.md; before it T-372).**
//! Anyone may add an OpenRouter key under a name of their choosing (a provider of kind `openrouter` in providers.json,
//! the key never returned: the page only learns `hasKey` and the last four characters). Kept to themselves (`shared:
//! false`) it is theirs alone: it shows in their dropdown under its name, is routed on /v1/* as `my/<entry id>` (and by
//! the plain entry id when no team key has it), runs Work through the same per-run relay, and carries no hub budget (they
//! pay): its answers add to the `mine` counter of the month file. Put into the team's keys (`shared: true`) the whole team
//! may use it, each person within their month budget. Every key may carry optional limits for everyone together (5 h,
//! 7 d, month: openrouter_team.rs) and its own management key. A request OpenRouter refuses with 401 / 403 on a person's
//! own key says so in plain words ([`REFUSED`]) and nothing falls back to another key. There is no switch for personal keys
//! any more: people may always use their own. Before T-383 a person's key lived in `<root>/profiles/<user>/openrouter-key.json`;
//! [`migrate`] makes it the key `or-me:<user>` ("my OpenRouter") once, and gives the team key the team's old caps.
//!
//! **Shared with chosen people (T-460, openrouter_share.rs).** A key's owner may also let named people use it, a teammate
//! or an account outside the team: the key's record lists them (`users: [{ user, pairs | null, limits, addedBy, addedAt }]`),
//! each with the entries they may use and caps of their own (5 h, 7 d, month) on top of the key's limits. Who may use a
//! key is one rule everywhere (`openrouter_share::may_use`): the owner; a listed person, their entries; a team key, every
//! account in the team (an account outside it never gets a team key). Work's provider lookups hand out the record narrowed
//! to the person's share, so the dropdown, a Work run and its relay, /v1, [`pgm_pairs`] / [`pgm_route`] / the charge of the
//! Jcode PGM Server only ever see and reach those entries ([`shape`] forces each entry's model and providers, a session's
//! pin included), [`guard`] refuses past a cap naming the owner to ask, and the ledger line of every answer carries the
//! person, which is what their caps count. They never get the key or the management key back, and cannot change the key.
use chrono::Datelike;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use crate::hub::{answer, AiHub, Resp};
use pgm_core_internal::json::{read_json, s, write_json_private as write_json};
use pgm_core_internal::now_ms;
use pgm_identity_internal::Account;
use pgm_net_internal::http::Req;

/// The provider kind (bridge/providers.json).
pub const KIND: &str = "openrouter";
/// OpenRouter's API (the only address an `openrouter` provider talks to; config `openrouter.baseUrl` is for the
/// regression runner's fake).
pub const BASE: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_MONTHLY_USD: f64 = 20.0;
/// What Work says when the server has no Jcode PGM to run these providers with.
pub const NO_JCODE: &str = "OpenRouter models (and the other API models this hub calls itself) run Work through Jcode PGM on the server, and this hub has none set up: an admin installs jcodepgm and sets jcode.command in the hub's config. Pick a Claude in the dropdown, or use this model through Settings → API access.";
const RELAY: &str = "/or-relay/";
/// What a person gets when OpenRouter refused their own key (revoked, wrong, out of credit): never the team's key instead.
pub const REFUSED: &str = "Your own OpenRouter key was refused by OpenRouter (revoked, or out of credit?). Nothing was sent with the team's key instead: replace your key in AI Admin → Yours → My OpenRouter keys, or pick one of the team's models.";
const PERSONAL: &str = "or-me:";
const MAX_PAIRS: usize = 100;
const MAX_STEPS: usize = 24;

/// Where OpenRouter is: `https://openrouter.ai/api/v1`, or config `openrouter.baseUrl` (the regression runner's fake).
pub fn base_url(hub: &dyn AiHub) -> String {
    hub.cfg().get("openrouter").and_then(|o| o["baseUrl"].as_str()).map(|b| b.trim().trim_end_matches('/').to_string()).filter(|b| b.starts_with("http://") || b.starts_with("https://")).unwrap_or_else(|| BASE.into())
}
/// The provider kinds a Work run reaches through Jcode PGM on this hub: the ones the hub calls itself over chat completions.
pub fn direct_kind(kind: &str) -> bool { kind == KIND }
fn list_of(v: &Value) -> Vec<String> {
    match v { Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|t| t.trim().to_string())).filter(|t| !t.is_empty()).collect(), Value::String(t) => t.split(',').map(|x| x.trim().to_string()).filter(|t| !t.is_empty()).collect(), _ => vec![] }
}

// ---------- pairs ----------
/// The allow-list as an admin typed it, checked: `[{ id, label, model, providers, allowFallbacks }]`.
pub fn clean_pairs(v: &Value) -> Result<Vec<Value>, String> {
    let Some(a) = v.as_array() else { return Err("pairs must be a list of { id, label, model, providers, allowFallbacks }.".into()) };
    if a.len() > MAX_PAIRS { return Err(format!("At most {MAX_PAIRS} pairs.")); }
    let id_ok = |t: &str| !t.is_empty() && t.len() <= 120 && t.chars().all(|c| c.is_ascii_alphanumeric() || "-._/:@".contains(c));
    let mut out: Vec<Value> = vec![];
    for x in a {
        let id = s(x, "id").trim().to_string();
        if !id_ok(&id) { return Err(format!("A pair's id is what people pick (e.g. or/sonnet): 1 to 120 letters, digits and - . _ / : @ (got \"{}\").", id.chars().take(60).collect::<String>())); }
        if out.iter().any(|p| p["id"] == json!(id)) { return Err(format!("The pair id \"{id}\" is there twice.")); }
        let model = { let m = s(x, "model").trim().to_string(); if m.is_empty() { s(&x["steps"][0], "model").trim().to_string() } else { m } }; // an entry given as its chain: step 1 is its model
        if model.is_empty() || model.len() > 120 || model.chars().any(|c| c.is_whitespace() || c.is_control()) { return Err(format!("The pair \"{id}\" needs its OpenRouter model id (e.g. anthropic/claude-sonnet-4.5).")); }
        let label: String = { let l = s(x, "label").trim().chars().take(60).collect::<String>(); if l.is_empty() { id.clone() } else { l } };
        let providers = list_of(&x["providers"]);
        if providers.len() > 10 || providers.iter().any(|p| p.len() > 60 || !p.chars().all(|c| c.is_ascii_alphanumeric() || "-._/ ".contains(c))) { return Err(format!("The pair \"{id}\": providers are OpenRouter provider names (at most 10, e.g. anthropic, amazon-bedrock).")); }
        let mut e = json!({ "id": id, "label": label, "model": model, "providers": providers, "allowFallbacks": x["allowFallbacks"] == json!(true) });
        // T-390: vr-auto-cheap picks the providers itself (the cheapest green one, every ~15 minutes): no ticked ones, no chain
        match s(x, "route").trim() {
            "" => {}
            crate::openrouter_cheap::ROUTE => { e["route"] = json!(crate::openrouter_cheap::ROUTE); e["providers"] = json!([]); e["allowFallbacks"] = json!(false); out.push(e); continue; }
            other => return Err(format!("The entry \"{id}\": its route is \"{}\" or nothing (got \"{}\").", crate::openrouter_cheap::ROUTE, other.chars().take(40).collect::<String>())),
        }
        // T-381: an entry's chain (model 1, its fallbacks): each step a model and the one endpoint to use (its tag, e.g.
        // deepinfra/fp4; empty = any); step 1 is the entry's model and first provider, so older code still runs it
        if let Some(st) = x["steps"].as_array().filter(|a| !a.is_empty()) {
            if st.len() > MAX_STEPS { return Err(format!("The entry \"{id}\": at most {MAX_STEPS} models in its chain.")); }
            let mut steps = vec![];
            for (i, t) in st.iter().enumerate() {
                let m = s(t, "model").trim().to_string(); let pv = s(t, "provider").trim().to_string();
                if m.is_empty() || m.len() > 120 || m.chars().any(|c| c.is_whitespace() || c.is_control()) { return Err(format!("The entry \"{id}\": model {} needs its OpenRouter model id.", i + 1)); }
                if pv.len() > 80 || !pv.chars().all(|c| c.is_ascii_alphanumeric() || "-._/".contains(c)) { return Err(format!("The entry \"{id}\": model {}'s provider is an OpenRouter endpoint (e.g. deepinfra/fp4).", i + 1)); }
                let lab: String = s(t, "label").trim().chars().take(80).collect();
                steps.push(json!({ "model": m, "provider": pv, "label": lab }));
            }
            e["model"] = steps[0]["model"].clone(); e["providers"] = if s(&steps[0], "provider").is_empty() { json!([]) } else { json!([steps[0]["provider"]]) }; e["allowFallbacks"] = json!(false);
            e["steps"] = json!(steps);
        }
        out.push(e);
    }
    Ok(out)
}
pub fn pairs_of(p: &Value) -> Vec<Value> { p["pairs"].as_array().cloned().unwrap_or_default() }
/// An entry's chain: its steps, else the one step its model and providers make.
pub fn steps_of(pr: &Value) -> Vec<Value> {
    if let Some(a) = pr["steps"].as_array().filter(|a| !a.is_empty()) { return a.clone(); }
    vec![json!({ "model": pr["model"], "provider": list_of(&pr["providers"]).first().cloned().unwrap_or_default(), "label": "" })]
}
/// How a step is named in a switch notice: its label, else "<model> via <provider>".
pub fn step_name(st: &Value) -> String { let l = s(st, "label"); if !l.is_empty() { return l; } let (m, p) = (s(st, "model"), s(st, "provider")); if p.is_empty() { m } else { format!("{m} via {p}") } }
/// Whether a step that failed this way may give way to the next one: the endpoint is missing, busy or down (404, 408,
/// 429, 5xx) or could not be reached (0). Never for credits or budgets (402, 403: every step is on the same account), a
/// refused key (401) or a bad request (400): another model would fail the same way.
pub fn may_switch(status: u16) -> bool { matches!(status, 0 | 404 | 408 | 429 | 500 | 502 | 503 | 504 | 520..=529) }
/// The words of a switch: "model 1: deepseek via stepfun unavailable (503: …), switching to model 2: deepseek via cloudflare".
pub fn switch_line(from: usize, a: &Value, why: &str, b: &Value) -> String { format!("model {}: {} unavailable ({why}), switching to model {}: {}", from + 1, step_name(a), from + 2, step_name(b)) }
/// One OpenRouter answer the chain settled on: the response, and what was read of its stream to see that it had started
/// (to be sent on before the rest; empty when nothing was read).
pub struct Chained { pub resp: reqwest::Response, pub head: bytes::Bytes,
    /// An auto-cheap answer that came (2xx) to a request whose `provider.order[0]` is known: the watch that notes who
    /// served it (the reader of the answer pushes its bytes through it; [`crate::openrouter_cheap::Served`]). None else.
    pub served: Option<crate::openrouter_cheap::Served> }
/// A request to OpenRouter along its entry's chain (T-381): step 1, then each fallback while a step fails before it answers:
/// a status [`may_switch`] allows, not reached, or, with `peek` (a stream), an error as the stream's first event (OpenRouter
/// sends a failure after the 200 that way). Returns the answer it settled on (or why none came) and the switch lines, in
/// order. An entry without a chain is one plain request. `headers` go along (the content type is OpenRouter's own).
pub async fn send_chain(hub: &dyn AiHub, p: &Value, path: &str, body: &[u8], headers: &[(String, String)], peek: bool) -> (Result<Chained, String>, Vec<String>) {
    let bv: Value = serde_json::from_slice(body).unwrap_or_else(|_| json!({}));
    if let Err(e) = ensure_cheap(hub, p, &s(&bv, "model")).await { return (Err(e), vec![]); }
    let chain = pair(p, &s(&bv, "model")).map(|pr| steps_of(&pr)).filter(|st| st.len() > 1).unwrap_or_default();
    let auto_model = { let ps = pairs_of(p); let asked = s(&bv, "model"); ps.iter().find(|x| s(x, "id") == asked).or(ps.first()).filter(|pr| crate::openrouter_cheap::is_auto(pr)).map(|pr| s(pr, "model")) };
    let n = chain.len().max(1);
    let (mut lines, mut step) = (vec![], 0usize);
    loop {
        let mut b2 = bv.clone(); if !chain.is_empty() && b2.is_object() { b2["_vr_step"] = json!(step); }
        let sent = shaped(p, &serde_json::to_vec(&b2).unwrap_or_default());
        // T-449: who an auto-cheap request named first, as it was really sent (a session's pin may have changed the
        // order): an answer served by another provider counts as a skip of that one (only when it is known)
        let watch = || served_watch(auto_model.as_deref(), &sent);
        let mut rb = post_shaped(hub, p, path, &sent);
        for (k, v) in headers { if !k.eq_ignore_ascii_case("content-type") { rb = rb.header(k.as_str(), v.as_str()); } }
        let more = step + 1 < n;
        let why = match rb.send().await {
            Err(e) => { if !more { return (Err(e.to_string()), lines); } why_of(0, b"") }
            Ok(r) => {
                let st = r.status().as_u16();
                if !(200..300).contains(&st) {
                    // T-449: an auto-cheap request that failed: the endpoint OpenRouter names backs off (its body is read
                    // here and sent on ahead of the now empty rest)
                    if let (Some(model), true, false) = (auto_model.as_deref(), may_switch(st), more) {
                        let mut r = r; let mut head = Vec::new();
                        while head.len() < 1 << 20 { match r.chunk().await { Ok(Some(c)) => head.extend_from_slice(&c), _ => break } }
                        crate::openrouter_cheap::note_failure(model, st, &head);
                        return (Ok(Chained { resp: r, head: bytes::Bytes::from(head), served: None }), lines);
                    }
                    if !(more && may_switch(st)) { return (Ok(Chained { resp: r, head: bytes::Bytes::new(), served: None }), lines); }
                    let t = r.bytes().await.unwrap_or_default(); why_of(st, &t)
                } else if peek && more {
                    let mut r = r; let (mut head, mut first) = (Vec::new(), None);
                    while first.is_none() && head.len() < 65_536 { match r.chunk().await { Ok(Some(c)) => { head.extend_from_slice(&c); first = first_event(&head); } _ => break } }
                    match first.filter(|e| e["error"].is_object()) {
                        Some(e) => { let code = e["error"]["code"].as_u64().map(|c| c as u16).unwrap_or(502); if !may_switch(code) { return (Ok(Chained { resp: r, head: bytes::Bytes::from(head), served: None }), lines); } why_of(code, &serde_json::to_vec(&e).unwrap_or_default()) }
                        None => return (Ok(Chained { resp: r, head: bytes::Bytes::from(head), served: watch() }), lines),
                    }
                } else { return (Ok(Chained { resp: r, head: bytes::Bytes::new(), served: watch() }), lines); }
            }
        };
        lines.push(switch_line(step, &chain[step], &why, &chain[step + 1]));
        step += 1;
    }
}
/// The watch for an auto-cheap answer (T-449): `model` the entry's OpenRouter model when it is an auto-cheap one, `sent`
/// the body as sent. None when it is not auto-cheap or the order sent has no first endpoint (nothing is guessed).
pub fn served_watch(model: Option<&str>, sent: &Value) -> Option<crate::openrouter_cheap::Served> {
    let model = model.filter(|m| !m.is_empty())?;
    let first = sent["provider"]["order"][0].as_str().filter(|f| !f.is_empty())?;
    Some(crate::openrouter_cheap::Served::new(model, first))
}
/// The first data event of an SSE stream read so far, once its line is complete (comments and blank lines skipped; [DONE] or
/// a line that is not JSON is an empty object).
pub fn first_event(buf: &[u8]) -> Option<Value> {
    let t = String::from_utf8_lossy(buf);
    let mut parts: Vec<&str> = t.split('\n').collect(); parts.pop(); // the last piece is not a whole line yet
    for line in parts { let l = line.trim_end_matches('\r'); if let Some(d) = l.strip_prefix("data:") { let d = d.trim(); return Some(if d == "[DONE]" { json!({}) } else { serde_json::from_str(d).unwrap_or_else(|_| json!({})) }); } }
    None
}
/// A failed step's reason in a few words: OpenRouter's error message, else the status.
pub fn why_of(status: u16, body: &[u8]) -> String {
    let j: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let m: String = j["error"]["message"].as_str().unwrap_or("").chars().take(120).collect();
    if status == 0 { return "could not be reached".into(); }
    if m.is_empty() { format!("{status}") } else { format!("{status}: {m}") }
}
/// The pair with this id (exactly).
pub fn pair(p: &Value, id: &str) -> Option<Value> { pairs_of(p).into_iter().find(|x| x["id"] == json!(id)) }
/// Before a request on an entry with vr-auto-cheap: its choice, made or refreshed (T-390). The entry is the one [`shape`]
/// will use (the asked one, else the provider's first). Err = the plain reason nothing may be sent.
pub async fn ensure_cheap(hub: &dyn AiHub, p: &Value, asked: &str) -> Result<(), String> {
    let ps = pairs_of(p);
    match ps.iter().find(|x| s(x, "id") == asked).or(ps.first()) {
        Some(pr) if crate::openrouter_cheap::is_auto(pr) => crate::openrouter_cheap::ensure(hub, &s(pr, "model")).await,
        _ => Ok(()),
    }
}
/// A request body as OpenRouter gets it: the pair's model (the one `model` names, else the first: nothing outside the
/// allow-list ever goes), its provider routing, and the usage with the cost.
pub fn shape(p: &Value, body: &mut Value) {
    if !body.is_object() { return; }
    let step = body["_vr_step"].as_u64().unwrap_or(0) as usize; if let Some(o) = body.as_object_mut() { o.remove("_vr_step"); }
    let ps = pairs_of(p); let asked = s(body, "model");
    use pgm_context_internal::wire;
    // T-401: the provider this session was served by (jcode pins the one it saw answer). Its prompt cache is warm there,
    // so it stays first, but only among the providers the key allows (wire::keep_pin, the same in the Jcode PGM Server)
    let pin = wire::pinned(body);
    if let Some(pr) = ps.iter().find(|x| s(x, "id") == asked).or(ps.first()) {
        if crate::openrouter_cheap::is_auto(pr) {
            // T-390: the cheapest green endpoints in order, as vr-auto-cheap chose them (the async callers choose first);
            // a session already on one of them stays there when a later choice reorders the list (T-401), unless that
            // endpoint is backing off or moving pays for the cold start (T-449)
            let model = s(pr, "model");
            let mut route = crate::openrouter_cheap::provider_for(&model);
            let pin = pin.filter(|p| crate::openrouter_cheap::keep_session(&model, p, body));
            body["model"] = pr["model"].clone();
            if route["order"].as_array().is_some_and(|o| !o.is_empty()) { wire::keep_pin(&mut route, pin.as_deref()); }
            body["provider"] = route;
            body["usage"] = json!({ "include": true });
            wire::cache_ready(body);
            return;
        }
        let st = steps_of(pr); let one = st.get(step).or(st.first()).cloned().unwrap_or_else(|| json!({}));
        // one step of the entry's chain: its model, and exactly its endpoint (no fallback of OpenRouter's own: the chain is ours)
        body["model"] = if s(&one, "model").is_empty() { pr["model"].clone() } else { one["model"].clone() };
        let chained = pr["steps"].is_array();
        let mut route = json!({ "allow_fallbacks": !chained && pr["allowFallbacks"] == json!(true) });
        let order: Vec<String> = if chained { list_of(&one["provider"]) } else { list_of(&pr["providers"]) };
        if !order.is_empty() { route["order"] = json!(order); }
        // a key that allows any provider: the pin goes first and may still fall back (a pin is about the cache)
        if !chained { wire::keep_pin(&mut route, pin.as_deref()); }
        body["provider"] = route;
    }
    body["usage"] = json!({ "include": true });
    // T-401: the conversation's sticky session_id and the system prompt's breakpoint, for every chat request whoever
    // built it (an older Jcode PGM, the hub's own asks); a caller's own are kept
    wire::cache_ready(body);
}
/// A POST to OpenRouter at `path` (under its API base) with the provider's key, the hub's referer and title, the body
/// shaped by [`shape`].
pub fn post(hub: &dyn AiHub, p: &Value, path: &str, body: &[u8]) -> reqwest::RequestBuilder { post_shaped(hub, p, path, &shaped(p, body)) }
/// A request body as [`shape`] makes it, from its bytes (what [`post`] sends).
pub fn shaped(p: &Value, body: &[u8]) -> Value { let mut b: Value = serde_json::from_slice(body).unwrap_or_else(|_| json!({})); shape(p, &mut b); b }
/// [`post`] of a body already shaped (so the caller knows the order it sent).
fn post_shaped(hub: &dyn AiHub, p: &Value, path: &str, b: &Value) -> reqwest::RequestBuilder {
    crate::openai::self_http(hub).post(format!("{}{path}", base_url(hub))).header("content-type", "application/json").header("authorization", format!("Bearer {}", s(p, "apiKey")))
        .header("HTTP-Referer", hub.public_url()).header("X-Title", "VibeRoller").body(serde_json::to_vec(b).unwrap_or_default())
}

// ---------- named keys: a person's own (shared: false) or the team's (shared: true) ----------
/// The id a person's key from before T-383 has (their "my OpenRouter"); new keys get the usual `p-…` ids.
pub fn personal_id(u: &str) -> String { format!("{PERSONAL}{u}") }
/// Is this key a person's own (theirs alone, no hub budget, they pay)? Every OpenRouter key not put into the team's.
pub fn is_personal(p: &Value) -> bool { p["personal"] == json!(true) || (p["kind"] == json!(KIND) && p["shared"] != json!(true)) }
/// Personal keys are always allowed (T-383: the switch is gone; older pages still read the field).
pub fn personal_on(_root: &Path) -> bool { true }
fn old_key_file(root: &Path, u: &str) -> PathBuf { root.join("profiles").join(u).join("openrouter-key.json") }
/// A key as OpenRouter issues them: `sk-or-…`, letters, digits, - and _, a plausible length. No call is made.
pub fn key_ok(k: &str) -> bool { k.starts_with("sk-or-") && (20..=400).contains(&k.len()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') }
/// `…abcd`: the last four characters, all the page ever learns of a key.
pub fn last4(k: &str) -> String { let n: Vec<char> = k.chars().collect(); format!("…{}", n[n.len().saturating_sub(4)..].iter().collect::<String>()) }

static MIGRATED: LazyLock<Mutex<std::collections::HashSet<PathBuf>>> = LazyLock::new(Mutex::default);
/// T-383, once per hub (every read of the providers runs it; it does its work the first time): the team key of before
/// (the first shared OpenRouter key without `limits`) gets the team's old caps (or the old defaults 10 / 20 / 20 USD) and
/// the hub-wide management key, and the old ledger lines become its; every other key of before gets no limits; a person's
/// key in `profiles/<user>/openrouter-key.json` becomes the key `or-me:<user>` ("my OpenRouter", theirs alone, with their
/// own entries else a copy of the team's), and the old file is kept as `openrouter-key.json.migrated`. Add-only for
/// providers.json (the JavaScript hub reads it: new fields, nothing renamed).
pub fn migrate(root: &Path) {
    if !MIGRATED.lock().unwrap_or_else(|e| e.into_inner()).insert(root.to_path_buf()) { return; }
    let f = root.join("providers.json");
    let mut list: Vec<Value> = read_json(&f).and_then(|v| v["providers"].as_array().cloned()).unwrap_or_default();
    let mut changed = false;
    let (caps, mk) = crate::openrouter_team::old_settings(root);
    let mut team_done = list.iter().any(|p| p["kind"] == json!(KIND) && p["shared"] == json!(true) && p["limits"].is_object());
    for p in list.iter_mut().filter(|p| p["kind"] == json!(KIND) && !p["limits"].is_object()) {
        if !team_done && p["shared"] == json!(true) {
            team_done = true; p["limits"] = caps.clone();
            if !mk.is_empty() && s(p, "managementKey").is_empty() { p["managementKey"] = json!(mk); }
            crate::openrouter_team::set_legacy_key(root, &s(p, "id"));
        } else { p["limits"] = json!({}); }
        changed = true;
    }
    let team_pairs = list.iter().find(|p| p["kind"] == json!(KIND) && p["shared"] == json!(true) && !pairs_of(p).is_empty()).map(pairs_of).unwrap_or_default();
    for d in std::fs::read_dir(root.join("profiles")).map(|r| r.filter_map(|e| e.ok()).collect::<Vec<_>>()).unwrap_or_default() {
        let u = d.file_name().to_string_lossy().to_string();
        if !pgm_identity_internal::valid_username(&u) { continue; }
        let kf = old_key_file(root, &u);
        let Some(rec) = read_json(&kf).filter(Value::is_object) else { continue };
        let k = s(&rec, "apiKey");
        if !k.is_empty() && !list.iter().any(|p| p["id"] == json!(personal_id(&u))) {
            let own = pairs_of(&rec); let ps = if own.is_empty() { team_pairs.clone() } else { own };
            list.push(json!({ "id": personal_id(&u), "kind": KIND, "label": "my OpenRouter", "owner": u, "shared": false, "apiKey": k, "models": ps.iter().map(|x| x["id"].clone()).collect::<Vec<_>>(), "pairs": ps, "limits": {}, "createdAt": rec["createdAt"] }));
            changed = true;
        }
        let _ = std::fs::rename(&kf, kf.with_file_name("openrouter-key.json.migrated"));
    }
    if changed { write_json(&f, &json!({ "providers": list })); }
}
/// A 401 / 403 from OpenRouter on a person's own key: the plain message (None for a team key and other statuses).
pub fn refused(p: &Value, status: u16) -> Option<String> { (is_personal(p) && (status == 401 || status == 403)).then(|| REFUSED.to_string()) }
/// The person's own key from before T-383 (`or-me:<user>`, the one the older pages' "My OpenRouter" shows), never the key.
fn mykey_rec(hub: &dyn AiHub, u: &str) -> Option<Value> { hub.work().provider_get(hub.ai(), &personal_id(u), u).filter(|p| p["owner"] == json!(u)) }
/// The person's key settings as the older pages show them (never the key).
pub fn mykey_view(hub: &dyn AiHub, u: &str) -> Value {
    let rec = mykey_rec(hub, u).unwrap_or_else(|| json!({})); let k = s(&rec, "apiKey");
    let team = hub.work().team_provider().filter(|_| !hub.work().outside(u)); // T-460: the team's entries are the team's
    json!({ "personalKeys": true, "hasKey": !k.is_empty(), "last4": if k.is_empty() { Value::Null } else { json!(last4(&k)) }, "providerId": personal_id(u),
        "pairs": pairs_of(&rec), "teamPairs": team.map(|t| pairs_of(&t)).unwrap_or_default(), "offered": !k.is_empty() })
}
/// The older pages' "My OpenRouter": the key `or-me:<user>`, made or changed.
fn set_mykey(hub: &dyn AiHub, u: &str, b: &Value) -> Result<(), (u16, String)> {
    let mut rec = mykey_rec(hub, u).unwrap_or_else(|| json!({ "id": personal_id(u), "kind": KIND, "label": "my OpenRouter", "owner": u, "shared": false, "models": [], "pairs": [], "limits": {}, "createdAt": pgm_core_internal::time::iso_now() }));
    if let Some(k) = b.get("apiKey").filter(|v| !v.is_null()) {
        let k = k.as_str().unwrap_or("").trim().to_string();
        if !key_ok(&k) { return Err((400, "That does not look like an OpenRouter key (sk-or-…, letters, digits, - and _).".into())); }
        rec["apiKey"] = json!(k);
    }
    if s(&rec, "apiKey").is_empty() { return Err((400, "Paste your OpenRouter key (sk-or-…) first.".into())); }
    if let Some(p) = b.get("pairs") { let ps = if p.is_null() { vec![] } else { clean_pairs(p).map_err(|e| (400, e))? }; rec["pairs"] = json!(ps); }
    // the older pages' promise: no entries of their own = the team's (a copy, made now)
    if pairs_of(&rec).is_empty() { rec["pairs"] = json!(hub.work().team_provider().filter(|_| !hub.work().outside(u)).map(|t| pairs_of(&t)).unwrap_or_default()); }
    rec["models"] = json!(pairs_of(&rec).iter().map(|x| x["id"].clone()).collect::<Vec<_>>());
    crate::openai::put_provider(hub, rec);
    Ok(())
}
fn remove_mykey(hub: &dyn AiHub, u: &str) { if mykey_rec(hub, u).is_some() { let _ = crate::openai::remove_provider(hub, u, &personal_id(u)); } }
/// GET OpenRouter's key endpoint (through the configurable base) with one of the person's keys (`key`, else their
/// `or-me:` one): the optional "test" button.
pub async fn test_mykey(hub: &Arc<dyn AiHub>, u: &str, id: &str) -> Resp {
    let id = if id.is_empty() { personal_id(u) } else { id.to_string() };
    let k = hub.work().provider_get(hub.ai(), &id, u).filter(|p| p["kind"] == json!(KIND) && crate::openrouter_team::may_edit(&**hub, u, p)).map(|p| s(&p, "apiKey")).unwrap_or_default();
    if k.is_empty() { return answer(400, json!({ "error": "No such key of yours is stored." })); }
    let r = crate::openai::self_http(&**hub).get(format!("{}/key", base_url(&**hub))).header("authorization", format!("Bearer {k}")).header("HTTP-Referer", hub.public_url()).header("X-Title", "VibeRoller").send().await;
    match r {
        Err(e) => answer(502, json!({ "ok": false, "error": format!("OpenRouter could not be reached: {}", e.to_string().replace(&k, "…")) })),
        Ok(x) if matches!(x.status().as_u16(), 401 | 403) => answer(200, json!({ "ok": false, "error": REFUSED })),
        Ok(x) if !x.status().is_success() => answer(502, json!({ "ok": false, "error": format!("OpenRouter answered {}.", x.status().as_u16()) })),
        Ok(x) => { let j: Value = x.json().await.unwrap_or(Value::Null); let d = &j["data"]; answer(200, json!({ "ok": true, "label": d["label"].as_str().map(|l| l.chars().take(60).collect::<String>().replace(&k, "…")), "usage": d["usage"], "limit": d["limit"] })) }
    }
}
/// The plain refusal before a request on this key: the key at one of its own limits (any key, T-383), then the person at
/// a cap of their share of it (a key shared with them by name, T-460: openrouter_share.rs), then, for a team key, the
/// person at their month budget. None = it may go.
pub fn guard(hub: &dyn AiHub, u: &str, p: &Value) -> Option<String> {
    if let Some(m) = crate::openrouter_team::refusal(hub, p) { return Some(m); }
    if let Some(m) = crate::openrouter_share::refusal(hub, u, p) { return Some(m); }
    if is_personal(p) { None } else { refusal(hub, u) }
}
/// An answer's cost: a team key's counts against the person's month budget, a person's own in their `mine` counter; both
/// go into the key's ledger (its limits, and a session's spend in Work).
pub fn note_for(hub: &dyn AiHub, u: &str, p: &Value, usage: &Value) { note_for_in(hub, u, &s(p, "id"), is_personal(p), usage, "") }
/// The same by the key's id, for an answer made in a Work session (the ledger keeps the session; T-381).
pub fn note_for_in(hub: &dyn AiHub, u: &str, key: &str, personal: bool, usage: &Value, session: &str) {
    if !pgm_identity_internal::valid_username(u) || !usage.is_object() { return; }
    crate::openrouter_team::record(hub, u, cost_of(usage), session, key);
    // T-460: a person's own key used by someone it is shared with: its owner pays, so it is not the user's "own keys"
    // counter (their spend on it is the ledger line above, which their share's caps count)
    if personal { if key_owner(hub, key).is_none_or(|o| o == u) { note_mine(hub, u, usage) } } else { note_cost(hub, u, usage) }
}
/// Who added the OpenRouter key with this id (None when it is not there any more, or has no owner on record).
fn key_owner(hub: &dyn AiHub, key: &str) -> Option<String> { hub.work().openrouter_records().into_iter().find(|p| p["id"] == json!(key)).map(|p| s(&p, "owner")).filter(|o| !o.is_empty()) }
fn cost_of(usage: &Value) -> f64 { usage["cost"].as_f64().or_else(|| usage["cost"].as_str().and_then(|t| t.trim().parse().ok())).filter(|c: &f64| c.is_finite() && *c > 0.0).unwrap_or(0.0) }
/// Adds one answer of the person's own key to their month's `mine` counter (information only: no cap applies).
pub fn note_mine(hub: &dyn AiHub, u: &str, usage: &Value) {
    if !pgm_identity_internal::valid_username(u) || !usage.is_object() { return; }
    let cost = cost_of(usage); let m = month();
    edit(hub, u, |r| { let e = &mut r["months"][m.as_str()]["mine"]; e["usd"] = json!(usd(e["usd"].as_f64().unwrap_or(0.0) + cost)); e["calls"] = json!(e["calls"].as_u64().unwrap_or(0) + 1); });
}
/// (this month's USD on the person's own key, answers)
pub fn mine_of(hub: &dyn AiHub, u: &str) -> (f64, u64) { let r = rec(hub, u); let m = &r["months"][month()]["mine"]; (m["usd"].as_f64().unwrap_or(0.0), m["calls"].as_u64().unwrap_or(0)) }

// ---------- the month budget: <root>/profiles/<user>/openrouter.json ----------
static LOCK: Mutex<()> = Mutex::new(());
fn rec_file(hub: &dyn AiHub, u: &str) -> PathBuf { hub.root().join("profiles").join(u).join("openrouter.json") }
fn rec(hub: &dyn AiHub, u: &str) -> Value { read_json(&rec_file(hub, u)).filter(Value::is_object).unwrap_or_else(|| json!({})) }
fn save(hub: &dyn AiHub, u: &str, v: &Value) { let f = rec_file(hub, u); if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); } write_json(&f, v); }
fn edit(hub: &dyn AiHub, u: &str, f: impl FnOnce(&mut Value)) { let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner()); let mut r = rec(hub, u); f(&mut r); save(hub, u, &r); }
/// This month (UTC), "YYYY-MM".
pub fn month() -> String { chrono::Utc::now().format("%Y-%m").to_string() }
/// When this month's budget resets: the first of next month, 00:00 UTC.
pub fn resets_on() -> String { let t = chrono::Utc::now().date_naive(); let (y, m) = if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) }; format!("{y:04}-{m:02}-01") }
fn month_name(m: &str) -> String {
    const N: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (y, mm) = m.split_once('-').unwrap_or(("", "")); mm.parse::<usize>().ok().filter(|n| (1..=12).contains(n)).map(|n| format!("{} {y}", N[n - 1])).unwrap_or_else(|| m.to_string())
}
fn usd(x: f64) -> f64 { (x * 1_000_000.0).round() / 1_000_000.0 }
/// The cap everyone has unless an admin set their own: config `openrouter.monthlyUsd`, else 20 USD.
pub fn default_cap(hub: &dyn AiHub) -> f64 { hub.cfg().get("openrouter").and_then(|o| o["monthlyUsd"].as_f64()).filter(|n| *n >= 0.0).unwrap_or(DEFAULT_MONTHLY_USD) }
/// (the person's cap in USD, whether it is their own)
pub fn cap_of(hub: &dyn AiHub, u: &str) -> (f64, bool) { match rec(hub, u)["capUsd"].as_f64().filter(|n| *n >= 0.0) { Some(c) => (c, true), None => (default_cap(hub), false) } }
/// (spent this month in USD, answers this month)
pub fn spent_of(hub: &dyn AiHub, u: &str) -> (f64, u64) { let r = rec(hub, u); let m = &r["months"][month()]; (m["usd"].as_f64().unwrap_or(0.0), m["calls"].as_u64().unwrap_or(0)) }
/// The plain refusal when the person is at or over this month's cap (None = they may go on).
pub fn refusal(hub: &dyn AiHub, u: &str) -> Option<String> {
    let (spent, _) = spent_of(hub, u); let (cap, _) = cap_of(hub, u);
    (spent >= cap).then(|| format!("Your OpenRouter budget for {} is used up: {:.2} of {:.2} USD. It resets on {} (00:00 UTC); an admin can raise your cap in AI Admin → Team OpenRouter keys.", month_name(&month()), spent, cap, resets_on()))
}
/// Adds one answer's cost (`usage.cost`, OpenRouter's own number in USD) to the person's month (a team key's answer; the
/// key's ledger is [`note_for_in`]'s).
pub fn note_cost(hub: &dyn AiHub, u: &str, usage: &Value) {
    if !pgm_identity_internal::valid_username(u) || !usage.is_object() { return; }
    let cost = cost_of(usage);
    let m = month();
    edit(hub, u, |r| {
        let e = &mut r["months"][m.as_str()];
        e["usd"] = json!(usd(e["usd"].as_f64().unwrap_or(0.0) + cost)); e["calls"] = json!(e["calls"].as_u64().unwrap_or(0) + 1);
        // a year and a month of history is plenty
        if let Some(ms) = r["months"].as_object_mut() { let mut keys: Vec<String> = ms.keys().cloned().collect(); keys.sort(); let n = keys.len(); for k in keys.into_iter().take(n.saturating_sub(13)) { ms.remove(&k); } }
    });
}
/// The person's month as the page shows it.
pub fn month_view(hub: &dyn AiHub, u: &str) -> Value {
    let (spent, calls) = spent_of(hub, u); let (cap, own) = cap_of(hub, u); let (mine, mine_calls) = mine_of(hub, u);
    json!({ "mineUsd": usd(mine), "mineCalls": mine_calls, "personalKeys": true, "hasOwnKey": usable(hub, u).iter().any(|p| is_personal(p) && p["owner"] == json!(u)), "month": month(), "spentUsd": usd(spent), "capUsd": cap, "ownCap": own, "defaultCapUsd": default_cap(hub), "calls": calls, "leftUsd": usd((cap - spent).max(0.0)), "over": spent >= cap, "resetsAt": format!("{}T00:00:00Z", resets_on()), "fallback": fallback_of(hub, u) })
}
/// Everyone's month (admins).
pub fn all_view(hub: &dyn AiHub) -> Value {
    let mut people: Vec<Value> = hub.accounts().iter().map(|a| { let (spent, calls) = spent_of(hub, &a.username); let (cap, own) = cap_of(hub, &a.username); json!({ "username": a.username, "name": hub.name_of(&a.username), "spentUsd": usd(spent), "capUsd": cap, "ownCap": own, "calls": calls, "over": spent >= cap }) }).collect();
    people.sort_by(|a, b| b["spentUsd"].as_f64().unwrap_or(0.0).total_cmp(&a["spentUsd"].as_f64().unwrap_or(0.0)).then(s(a, "username").cmp(&s(b, "username"))));
    json!({ "month": month(), "resetsAt": format!("{}T00:00:00Z", resets_on()), "defaultCapUsd": default_cap(hub), "people": people })
}

// ---------- fallback (opt-in) ----------
/// The person's setting: `{ on, provider, pair }`.
pub fn fallback_of(hub: &dyn AiHub, u: &str) -> Value { let f = rec(hub, u)["fallback"].clone(); json!({ "on": f["on"] == json!(true), "provider": s(&f, "provider"), "pair": s(&f, "pair") }) }
fn set_fallback(hub: &dyn AiHub, u: &str, b: &Value) -> Result<Value, String> {
    let on = b["on"] == json!(true);
    let (prov, pr) = (s(b, "provider"), s(b, "pair"));
    if on {
        let Some(p) = hub.work().provider_get(hub.ai(), &prov, u).filter(|p| p["kind"] == json!(KIND)) else { return Err("Pick an OpenRouter provider you may use.".into()) };
        if pair(&p, &pr).is_none() { return Err(format!("\"{pr}\" is not one of that provider's models.")); }
    }
    edit(hub, u, |r| { r["fallback"] = json!({ "on": on, "provider": prov, "pair": pr }); });
    Ok(fallback_of(hub, u))
}
/// When the session's Claude cannot run now (its AI host is offline or at its usage cap, or there is no AI at all) and
/// the person turned the fallback on: (the OpenRouter provider, the pair id, the line for the transcript). None = run as
/// chosen (the usual refusal then says why it cannot).
pub fn fallback_for(hub: &dyn AiHub, u: &str, chosen: Option<&Value>) -> Option<(Value, String, String)> {
    let why = match chosen {
        None => "No Claude is available right now".to_string(),
        Some(p) if p["kind"] == json!("host-claude") => {
            let n = { let x = s(p, "nickname"); if x.is_empty() { s(p, "label") } else { x } };
            if !hub.ai().online(&s(p, "hostId")) { format!("Claude ({n}) is offline") } else if !s(p, "capped").is_empty() { format!("Claude ({n}) is at its usage cap") } else { return None }
        }
        _ => return None,
    };
    let f = fallback_of(hub, u);
    if f["on"] != json!(true) { return None; }
    let p = hub.work().provider_get(hub.ai(), &s(&f, "provider"), u).filter(|p| p["kind"] == json!(KIND))?;
    let pr = pair(&p, &s(&f, "pair"))?;
    if (jcode_cmd(hub).is_err() && hub.pgm_server().is_none()) || guard(hub, u, &p).is_some() { return None; }
    Some((p, s(&pr, "id"), format!("{why}, so this run uses OpenRouter ({}) through Jcode PGM on the server, as your setting \"use OpenRouter when Claude is unavailable\" says.", s(&pr, "label"))))
}

// ---------- Jcode PGM on this server (Work) ----------
/// The Jcode PGM this server runs Work with: config `jcode.command` (a path, or a name on PATH) and `jcode.args`. Err =
/// why this path is off (empty, or not there).
pub fn jcode_cmd(hub: &dyn AiHub) -> Result<(String, Vec<String>), String> {
    // read fresh: an admin who sets jcode.command in the hub's config needs no restart (config.json, config.local.json over it)
    let j = pgm_core_internal::config::Config::load(hub.root()).get("jcode").cloned().unwrap_or(Value::Null);
    let c = s(&j, "command").trim().to_string();
    if c.is_empty() { return Err(NO_JCODE.into()); }
    let found = if c.contains('/') || c.contains('\\') { Path::new(&c).is_file() } else { std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(&c).is_file() || d.join(format!("{c}.exe")).is_file())).unwrap_or(false) };
    if !found { return Err(format!("OpenRouter models run Work through Jcode PGM on the server, and the jcodepgm this hub is set up with ({c}) is not there: an admin installs it or fixes jcode.command. Pick a Claude in the dropdown meanwhile.")); }
    Ok((c, list_of(&j["args"])))
}
/// Can this provider run Work here? Some(reason) when it cannot (a direct kind with no Jcode PGM). None = it can, or it is
/// not a direct kind.
/// With a Jcode PGM Server next to the hub (T-376 stage 3) the server runs it: on.
pub fn work_off(hub: &dyn AiHub, p: &Value) -> Option<String> { if direct_kind(p["kind"].as_str().unwrap_or("")) && hub.pgm_server().is_none() { jcode_cmd(hub).err() } else { None } }
/// How a Work run of a direct-kind provider goes: the jcode harness's provider entry (jcode.rs `command`: the binary, its
/// args, `-p openrouter`, the model), the model jcode runs, the model id the relay routes to (a pair id for OpenRouter),
/// the environment (no key in it: the relay's address is added once the run has its token, [`relay_env`]).
pub struct WorkPlan { pub prov: Value, pub model: String, pub routed: String, pub env: Vec<(String, String)>, pub label: String }
pub fn work_plan(hub: &dyn AiHub, u: &str, p: &Value, state_model: &str) -> Result<WorkPlan, String> {
    let (cmd, args) = jcode_cmd(hub)?;
    if let Some(m) = guard(hub, u, p) { return Err(m); }
    if s(p, "apiKey").is_empty() { return Err("This OpenRouter provider has no key set; an admin adds it in AI Admin → Team OpenRouter.".into()); }
    let ps = pairs_of(p);
    let Some(pr) = ps.iter().find(|x| s(x, "id") == state_model).or(ps.first()).cloned() else { return Err("This OpenRouter provider offers no models.".into()) };
    let (routed, model, label, order, fallbacks) = (s(&pr, "id"), s(&pr, "model"), format!("{} · {}", key_word(p), s(&pr, "label")), list_of(&pr["providers"]), pr["allowFallbacks"] == json!(true));
    let mut env: Vec<(String, String)> = vec![
        // jcode needs a key to start its OpenRouter provider; this is not one: the run's relay adds the hub's own, so the key
        // never enters the run's command line or environment
        ("OPENROUTER_API_KEY".into(), "viberoller-relay".into()),
        ("JCODE_OPENROUTER_MODEL_CATALOG".into(), "0".into()),
        ("JCODE_OPENROUTER_MODEL".into(), model.clone()),
        // the routing as jcode names it (the relay applies the same on every call whatever jcode asks for)
        ("JCODE_OPENROUTER_ALLOW_FALLBACKS".into(), fallbacks.to_string()),
        // one person's cached answer must never reach another's session: pgm-proxy's shared pool stays off for hub runs
        ("JCODE_PGM_PROXY_SHARED".into(), "off".into()),
    ];
    if !order.is_empty() { env.push(("JCODE_OPENROUTER_PROVIDER_ORDER".into(), order.join(","))); }
    let prov = json!({ "kind": crate::jcode::KIND, "label": label, "command": cmd, "args": args, "provider": "openrouter", "models": [model] });
    Ok(WorkPlan { prov, model, routed, env, label })
}
struct RelayEnt { user: String, prov: String, routed: String, session: String, run: String, exp: u64 }
static RELAYS: LazyLock<Mutex<HashMap<String, RelayEnt>>> = LazyLock::new(Mutex::default);
/// A run's own relay token (for its life; 12 hours at most).
pub fn relay_token(user: &str, prov: &str, routed: &str, session: &str, run: &str) -> String {
    let t = pgm_core_internal::crypto::random_hex(24); let now = now_ms();
    let mut m = RELAYS.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|_, e| e.exp > now);
    m.insert(t.clone(), RelayEnt { user: user.into(), prov: prov.into(), routed: routed.into(), session: session.into(), run: run.into(), exp: now + 12 * 3_600_000 });
    t
}
pub fn relay_forget(t: &str) { RELAYS.lock().unwrap_or_else(|e| e.into_inner()).remove(t); }
/// The run's jcode reaches OpenRouter (or the provider) through this hub: its API base.
pub fn relay_env(port: u16, token: &str) -> Vec<(String, String)> { vec![("JCODE_OPENROUTER_API_BASE".into(), format!("http://127.0.0.1:{port}{RELAY}{token}"))] }
fn work_key(session: &str) -> crate::openai::KeyCtx { crate::openai::KeyCtx { id: "work-run".into(), label: "Work run".into(), named: true, session: session.into(), ..Default::default() } }
/// `/or-relay/<token>/chat/completions` (and `/models`): a Work run's jcode reaching its provider, from this machine only.
/// The call goes on through the gateway's raw chat passthrough as the run's person, to the run's provider and model
/// (whatever model the call names), so the key, the routing, the budget and the usage are the hub's.
pub async fn relay(hub: &Arc<dyn AiHub>, r: &Req) -> Resp {
    let rest = &r.path[RELAY.len().min(r.path.len())..];
    let (tok, sub) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let behind = hub.cfg().get("behindProxy") == Some(&json!(true));
    let outside = r.header("cf-connecting-ip").is_some() || (behind && (r.header("x-forwarded-for").is_some() || r.header("x-real-ip").is_some()));
    let ent = if tok.len() == 48 && r.peer.ip().is_loopback() && !outside { RELAYS.lock().unwrap_or_else(|e| e.into_inner()).get(tok).filter(|e| e.exp > now_ms()).map(|e| (e.user.clone(), e.prov.clone(), e.routed.clone(), e.session.clone(), e.run.clone())) } else { None };
    let Some((user, pid, routed, session, run)) = ent else { return crate::openai::oa_error(401, "Unknown relay.", "authentication_error") };
    let Some(p) = hub.work().provider_get(hub.ai(), &pid, &user) else { return crate::openai::oa_error(503, "The provider of this run is gone.", "service_unavailable") };
    let real = if p["kind"] == json!(KIND) { pair(&p, &routed).map(|x| s(&x, "model")).unwrap_or_else(|| routed.clone()) } else { routed.clone() };
    match (r.method.as_str(), sub) {
        ("GET", "/models") => answer(200, json!({ "object": "list", "data": [{ "id": real, "object": "model", "created": 0, "owned_by": s(&p, "label") }] })),
        ("POST", "/chat/completions") => {
            let Ok(mut b) = serde_json::from_slice::<Value>(&r.body) else { return crate::openai::oa_error(400, "Body is not JSON.", "invalid_request_error") };
            if !b.is_object() { return crate::openai::oa_error(400, "Body is not a JSON object.", "invalid_request_error"); }
            b["model"] = json!(routed);
            let resp = crate::gateway::chat_raw(hub, &user, &work_key(&session), &p, &routed, b).await;
            // an entry's chain switched models (T-381): said in the run's transcript, in the words of the switch
            for v in resp.headers().get_all("x-vr-openrouter-switch") { if let Ok(t) = v.to_str() { hub.work().info_line(&run, t); } }
            resp
        }
        _ => crate::openai::oa_error(404, "This relay serves POST /chat/completions and GET /models.", "not_found_error"),
    }
}

// ---------- the Jcode PGM Server (T-376, team note plans/jcode-pgm-server.md B.1) ----------
// The server next to the hub serves these same pairs to jcode clients: it asks the hub (/__pgm/*) what a person may use,
// the key for one request, and charges each answer here, so keys, pairs and budgets have one source of truth.
/// The OpenRouter providers a person may pick (the Work dropdown's: the team's / shared ones, then their own key's, then
/// people's own keys shared with them by name, T-460), as full records narrowed to their share (the key is in them: never
/// hand one on but through [`pgm_route`]).
fn usable(hub: &dyn AiHub, u: &str) -> Vec<Value> {
    let w = hub.work();
    let mut out: Vec<Value> = crate::work::providers_list(hub, u).into_iter().filter(|p| p["kind"] == json!(KIND)).filter_map(|p| w.provider_get(hub.ai(), &s(&p, "id"), u)).collect();
    out.sort_by_key(|p| (is_personal(p), is_personal(p) && p["owner"] != json!(u)));
    out
}
/// The pair a Work session of this provider runs (the person's pick, else the provider's first) as the server's clients name
/// it (`my/<id>` for their own key's), and its label; Err = the plain reason it cannot run (over the budget, no key, no pairs).
pub fn pgm_work_pair(hub: &dyn AiHub, u: &str, p: &Value, state_model: &str) -> Result<(String, String), String> {
    if let Some(m) = guard(hub, u, p) { return Err(m); }
    if s(p, "apiKey").is_empty() { return Err("This OpenRouter provider has no key set; an admin adds it in AI Admin → Team OpenRouter.".into()); }
    let ps = pairs_of(p);
    let Some(pr) = ps.iter().find(|x| s(x, "id") == state_model).or(ps.first()).cloned() else { return Err("This OpenRouter provider offers no models.".into()) };
    Ok((pgm_id(p, &pr), format!("{} · {}", key_word(p), s(&pr, "label"))))
}
/// How a run names the key it goes through: a person's own by its name (T-383), a team key "OpenRouter".
fn key_word(p: &Value) -> String { if is_personal(p) { let l = s(p, "label"); if l.is_empty() { "my OpenRouter".into() } else { l } } else { "OpenRouter".into() } }
/// The pair ids as the server's clients pick them: a team pair by its id, a pair of the person's own key as `my/<id>` (as on /v1).
fn pgm_id(p: &Value, pr: &Value) -> String { if is_personal(p) { format!("my/{}", s(pr, "id")) } else { s(pr, "id") } }
/// The pairs a person may use (team and their own key's, and exactly the entries of keys shared with them, T-460): `{ id,
/// label, model, providers, allowFallbacks, source, provider, sharedBy? }`. A person's own key shared with them is routed
/// like their own (`my/<id>`, source mine); `sharedBy` (add-only) names its owner.
pub fn pgm_pairs(hub: &dyn AiHub, u: &str) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for p in usable(hub, u) { for pr in pairs_of(&p) {
        let id = pgm_id(&p, &pr);
        if out.iter().any(|x| x["id"] == json!(id)) { continue; }
        let mut e = json!({ "id": id, "label": pr["label"], "model": pr["model"], "providers": pr["providers"], "allowFallbacks": pr["allowFallbacks"] == json!(true), "source": if is_personal(&p) { "mine" } else { "team" }, "provider": p["id"] });
        if crate::openrouter_cheap::is_auto(&pr) { e["route"] = json!(crate::openrouter_cheap::ROUTE); } // T-390, add-only
        if crate::openrouter_share::entry_of(&p, u).is_some() && p["owner"] != json!(u) { e["sharedBy"] = p["owner"].clone(); } // T-460, add-only
        out.push(e);
    } }
    out
}
/// The person's month as the server's clients see it.
pub fn pgm_budget(hub: &dyn AiHub, u: &str) -> Value { let m = month_view(hub, u); json!({ "capUsd": m["capUsd"], "spentUsd": m["spentUsd"], "resetsAt": m["resetsAt"] }) }
/// The provider and pair an id names for that person: `my/<id>` = their own key's; a plain id = the team's pair, else their
/// own pair with that id (as /v1 routes it).
pub fn pgm_resolve(hub: &dyn AiHub, u: &str, asked: &str) -> Option<(Value, Value)> {
    let all = usable(hub, u);
    let find = |own: bool, id: &str| all.iter().filter(|p| is_personal(p) == own).find_map(|p| pair(p, id).map(|pr| (p.clone(), pr)));
    match asked.strip_prefix("my/") { Some(id) => find(true, id).or_else(|| find(false, asked)), None => find(false, asked).or_else(|| find(true, asked)) }
}
/// The key and routing for exactly one request of that person on that pair: `{ baseUrl, apiKey, model, provider, kind,
/// pair, headers }` (`provider` exactly as the hub itself sends it to OpenRouter: [`shape`]). Err((403 | 503, the plain
/// reason)) when it is not a pair they may use, a team pair over their month budget, or a provider without a key.
pub async fn pgm_route(hub: &dyn AiHub, u: &str, asked: &str) -> Result<Value, (u16, String)> {
    let Some((p, pr)) = pgm_resolve(hub, u, asked) else {
        // T-460: say which ones they do have (a key shared with them is only the entries its owner picked)
        let have: Vec<String> = pgm_pairs(hub, u).iter().map(|x| s(x, "id")).collect();
        return Err((403, format!("\"{}\" is not one of the OpenRouter models you may use ({}).", asked.chars().take(80).collect::<String>(), if have.is_empty() { "you have none".to_string() } else { format!("yours: {}", have.join(", ")) })));
    };
    if let Some(m) = guard(hub, u, &p) { return Err((403, m)); }
    if s(&p, "apiKey").is_empty() { return Err((503, "This OpenRouter provider has no key set; an admin adds it in AI Admin → Team OpenRouter.".into())); }
    ensure_cheap(hub, &p, &s(&pr, "id")).await.map_err(|e| (503, e))?; // T-390: the server gets the green endpoints as chosen now
    let mut b = json!({ "model": pr["id"] });
    shape(&p, &mut b);
    Ok(json!({ "baseUrl": base_url(hub), "apiKey": s(&p, "apiKey"), "model": b["model"], "provider": b["provider"], "kind": if is_personal(&p) { "mine" } else { "team" }, "pair": pgm_id(&p, &pr),
        "headers": { "HTTP-Referer": hub.public_url(), "X-Title": "VibeRoller" },
        // T-381 (add-only): the entry's chain, each step's model and provider routing exactly as above, with the words a
        // switch is said in ("model N: … unavailable (…), switching to model N+1: …"); the server walks it while a step fails
        // before any answer (may_switch); an older server reads model / provider (step 1) only
        "steps": steps_of(&pr).iter().enumerate().map(|(i, st)| { let mut x = json!({ "model": pr["id"], "_vr_step": i }); shape(&p, &mut x); json!({ "model": x["model"], "provider": x["provider"], "name": step_name(st) }) }).collect::<Vec<_>>(),
        "switchOn": [404, 408, 429, 500, 502, 503, 504] }))
}
/// The provider an answer the server made is charged to: the pair's (when it still resolves), else a stand-in of the
/// right kind (a key removed between the request and its charge still counts).
pub fn pgm_charge_provider(hub: &dyn AiHub, u: &str, asked: &str, mine: bool) -> (Value, String) {
    let plain = asked.strip_prefix("my/").unwrap_or(asked).to_string();
    let want = if mine { format!("my/{plain}") } else { plain.clone() };
    match pgm_resolve(hub, u, &want).filter(|(p, _)| is_personal(p) == mine) {
        Some((p, pr)) => (p, s(&pr, "id")),
        None => (json!({ "id": if mine { personal_id(u) } else { "pgm-server".to_string() }, "kind": KIND, "personal": mine }), plain),
    }
}

// ---------- routes (signed in) ----------
/// The team's OpenRouter (its budgets, the personal-keys switch, an OpenRouter provider) is the Manage AI permission's
/// (T-379, pgm-identity-internal siteroles: every admin holds it), not just the admin flag's.
pub fn manages_ai(hub: &dyn AiHub, u: &str) -> bool { pgm_identity_internal::siteroles::has_perm(hub.root(), hub.cfg().get("defaultUsername").and_then(Value::as_str).unwrap_or("mills"), u, pgm_identity_internal::siteroles::MANAGE_AI) }
fn no_ai() -> String { pgm_identity_internal::siteroles::needs(pgm_identity_internal::siteroles::MANAGE_AI) }
/// `GET /api/openrouter/budget` (the person's month and fallback), `GET /api/openrouter/budget/all` (Manage AI: everyone's
/// month), `POST /api/openrouter/budget/cap { username, capUsd | null }` (Manage AI), `POST /api/openrouter/fallback { on,
/// provider, pair }` (the person's own).
pub fn route(hub: &Arc<dyn AiHub>, r: &Req, a: &Account) -> Option<Resp> {
    // T-460: sharing a key with people (GET /api/openrouter/shares, POST /api/openrouter/share, /unshare)
    if let Some(x) = crate::openrouter_share::route(hub, r, a) { return Some(x); }
    let (get, post) = (r.method == hyper::Method::GET, r.method == hyper::Method::POST);
    let u = &a.username;
    Some(match r.path.as_str() {
        "/api/openrouter/budget" if get => answer(200, month_view(&**hub, u)),
        "/api/openrouter/budget/all" if get => if manages_ai(&**hub, u) { answer(200, all_view(&**hub)) } else { answer(403, json!({ "error": no_ai() })) },
        "/api/openrouter/budget/cap" if post => {
            if !manages_ai(&**hub, u) { return Some(answer(403, json!({ "error": no_ai() }))); }
            let b = r.json(); let who = s(&b, "username");
            if hub.account(&who).is_none() { return Some(answer(400, json!({ "error": "No such account." }))); }
            let cap = match &b["capUsd"] { Value::Null => None, v => match v.as_f64().filter(|n| n.is_finite() && *n >= 0.0 && *n <= 100_000.0) { Some(n) => Some(usd(n)), None => return Some(answer(400, json!({ "error": "capUsd is a number of US dollars from 0 to 100000, or null for the default." }))) } };
            edit(&**hub, &who, |rc| { match cap { Some(c) => { rc["capUsd"] = json!(c); } None => { if let Some(o) = rc.as_object_mut() { o.remove("capUsd"); } } } });
            pgm_core_internal::audit::record(u, "openrouter.cap", &who, json!({ "capUsd": cap }), "");
            answer(200, all_view(&**hub))
        }
        // T-372: the person's own key. The key itself is never in an answer: hasKey and the last four characters.
        "/api/openrouter/mykey" if get => answer(200, mykey_view(&**hub, u)),
        "/api/openrouter/mykey" if post => match set_mykey(&**hub, u, &r.json()) {
            Ok(()) => { pgm_core_internal::audit::record(u, "openrouter.mykey.set", u, json!({}), ""); answer(200, mykey_view(&**hub, u)) }
            Err((st, e)) => answer(st, json!({ "error": e })),
        },
        "/api/openrouter/mykey/remove" if post => { remove_mykey(&**hub, u); pgm_core_internal::audit::record(u, "openrouter.mykey.remove", u, json!({}), ""); answer(200, mykey_view(&**hub, u)) }
        "/api/openrouter/mykey" if r.method == hyper::Method::DELETE => { remove_mykey(&**hub, u); pgm_core_internal::audit::record(u, "openrouter.mykey.remove", u, json!({}), ""); answer(200, mykey_view(&**hub, u)) }
        // T-383: the switch is gone (people may always use their own keys); an older page that still sends it is told so
        "/api/openrouter/personal" if post => answer(200, json!({ "personalKeys": true, "note": "Personal OpenRouter keys are always allowed now." })),
        "/api/openrouter/fallback" if post => match set_fallback(&**hub, u, &r.json()) { Ok(v) => answer(200, json!({ "fallback": v })), Err(e) => answer(400, json!({ "error": e })) },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_auto_cheap_entry_sends_only_its_green_endpoints_in_the_chosen_order() {
        let pairs = clean_pairs(&json!([{ "id": "z-ai/glm-5", "model": "z-ai/glm-5", "route": "vr-auto-cheap", "providers": ["red"], "allowFallbacks": true, "steps": [{ "model": "z-ai/glm-5", "provider": "red/x" }] }])).unwrap();
        assert_eq!(pairs[0]["route"], "vr-auto-cheap");
        assert_eq!(pairs[0]["providers"], json!([]), "auto-cheap chooses its providers itself");
        assert!(pairs[0]["steps"].is_null() && pairs[0]["allowFallbacks"] == json!(false));
        assert!(clean_pairs(&json!([{ "id": "a/b", "model": "a/b", "route": "openrouter-auto" }])).unwrap_err().contains("vr-auto-cheap"));
        let p = json!({ "pairs": pairs });
        crate::openrouter_cheap::hold_for_test("z-ai/glm-5", vec![crate::openrouter_cheap::Pick::plain("green/a", "green", 0.1, 0.2)], std::time::Duration::ZERO);
        let mut b = json!({ "model": "z-ai/glm-5" });
        shape(&p, &mut b);
        assert_eq!(b["model"], "z-ai/glm-5");
        assert_eq!(b["provider"], json!({ "order": ["green/a"], "allow_fallbacks": false, "zdr": true, "data_collection": "deny" }));
        assert_eq!(b["usage"], json!({ "include": true }));
    }
    #[test]
    fn pairs_are_checked_and_cleaned() {
        let ok = clean_pairs(&json!([{ "id": "or/sonnet", "label": "Sonnet", "model": "anthropic/claude-sonnet-4.5", "providers": "anthropic, amazon-bedrock" }, { "id": "or/qwen", "model": "qwen/qwen3-coder", "providers": ["cerebras"], "allowFallbacks": true }])).unwrap();
        assert_eq!(ok[0], json!({ "id": "or/sonnet", "label": "Sonnet", "model": "anthropic/claude-sonnet-4.5", "providers": ["anthropic", "amazon-bedrock"], "allowFallbacks": false }));
        assert_eq!(ok[1]["label"], "or/qwen"); assert_eq!(ok[1]["allowFallbacks"], true);
        assert_eq!(clean_pairs(&json!([])).unwrap(), Vec::<Value>::new()); // T-381: the team starts with no entries
        for bad in [json!("x"), json!([{ "id": "", "model": "m" }]), json!([{ "id": "a b", "model": "m" }]), json!([{ "id": "a", "model": "" }]), json!([{ "id": "a", "model": "m" }, { "id": "a", "model": "n" }]), json!([{ "id": "a", "model": "m", "providers": ["x;y"] }])] {
            assert!(clean_pairs(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn an_entrys_chain_is_checked_and_each_step_goes_to_exactly_its_model_and_endpoint() {
        let ok = clean_pairs(&json!([{ "id": "deepseek", "label": "deepseek", "steps": [{ "model": "deepseek/deepseek-chat-v3.1", "provider": "stepfun" }, { "model": "deepseek/deepseek-chat-v3.1", "provider": "cloudflare", "label": "deepseek via cloudflare" }, { "model": "qwen/qwen3-coder", "provider": "" }] }])).unwrap();
        let e = &ok[0];
        assert_eq!((s(e, "model"), e["providers"].clone(), e["allowFallbacks"].clone()), ("deepseek/deepseek-chat-v3.1".into(), json!(["stepfun"]), json!(false))); // step 1 for older code
        assert_eq!(steps_of(e).len(), 3);
        let p = json!({ "kind": "openrouter", "pairs": ok });
        let at = |i: Option<u64>| { let mut b = json!({ "model": "deepseek" }); if let Some(i) = i { b["_vr_step"] = json!(i); } shape(&p, &mut b); b };
        let (b0, b1, b2) = (at(None), at(Some(1)), at(Some(2)));
        assert_eq!((s(&b0, "model"), b0["provider"].clone()), ("deepseek/deepseek-chat-v3.1".into(), json!({ "allow_fallbacks": false, "order": ["stepfun"] })));
        assert_eq!((s(&b1, "model"), b1["provider"].clone()), ("deepseek/deepseek-chat-v3.1".into(), json!({ "allow_fallbacks": false, "order": ["cloudflare"] })));
        assert_eq!((s(&b2, "model"), b2["provider"].clone()), ("qwen/qwen3-coder".into(), json!({ "allow_fallbacks": false })));
        assert!(b1.get("_vr_step").is_none(), "the step marker never goes to OpenRouter");
        assert_eq!(s(&at(Some(9)), "model"), "deepseek/deepseek-chat-v3.1"); // past the end: step 1
        assert_eq!(switch_line(0, &steps_of(e)[0], "503: no capacity", &steps_of(e)[1]), "model 1: deepseek/deepseek-chat-v3.1 via stepfun unavailable (503: no capacity), switching to model 2: deepseek via cloudflare");
        for bad in [json!([{ "id": "x", "steps": [{ "model": "", "provider": "a" }] }]), json!([{ "id": "x", "steps": [{ "model": "m/n", "provider": "a b" }] }]), json!([{ "id": "x", "steps": (0..25).map(|_| json!({ "model": "m/n" })).collect::<Vec<_>>() }])] {
            assert!(clean_pairs(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn a_streams_first_event_is_found_once_its_line_is_whole() {
        assert_eq!(first_event(b": OPENROUTER PROCESSING\n\n"), None);
        assert_eq!(first_event(b": OPENROUTER PROCESSING\n\ndata: {\"error\":{\"code\":503"), None, "not a whole line yet");
        assert_eq!(first_event(b": x\n\ndata: {\"error\":{\"code\":503,\"message\":\"down\"}}\n"), Some(json!({ "error": { "code": 503, "message": "down" } })));
        assert_eq!(first_event(b"data: {\"choices\":[]}\r\n"), Some(json!({ "choices": [] })));
        assert_eq!(first_event(b"data: [DONE]\n"), Some(json!({})));
    }
    #[test]
    fn a_step_gives_way_only_when_its_endpoint_is_missing_busy_or_down() {
        for st in [0u16, 404, 408, 429, 500, 502, 503, 504, 524] { assert!(may_switch(st), "{st}"); }
        for st in [200u16, 400, 401, 402, 403, 413, 422] { assert!(!may_switch(st), "{st}: credits, budgets, the key and a bad request stay as they are on every step"); }
        assert_eq!(why_of(503, br#"{"error":{"code":503,"message":"No instances available"}}"#), "503: No instances available");
        assert_eq!(why_of(502, b"<html>"), "502"); assert_eq!(why_of(0, b""), "could not be reached");
    }
    #[test]
    fn a_request_gets_the_pairs_model_routing_and_usage_and_nothing_outside_the_list() {
        let p = json!({ "kind": "openrouter", "pairs": [{ "id": "or/sonnet", "model": "anthropic/claude-sonnet-4.5", "providers": ["anthropic"], "allowFallbacks": false }, { "id": "or/qwen", "model": "qwen/qwen3-coder", "providers": [], "allowFallbacks": true }] });
        let mut b = json!({ "model": "or/sonnet", "messages": [{ "role": "user", "content": "hi" }], "stream": true, "tools": [{ "type": "function" }] });
        shape(&p, &mut b);
        assert_eq!(b["model"], "anthropic/claude-sonnet-4.5"); assert_eq!(b["provider"], json!({ "allow_fallbacks": false, "order": ["anthropic"] })); assert_eq!(b["usage"], json!({ "include": true }));
        assert_eq!(b["tools"][0]["type"], "function"); assert_eq!(b["stream"], true); // everything else as it came
        let mut q = json!({ "model": "or/qwen" }); shape(&p, &mut q); assert_eq!(q["provider"], json!({ "allow_fallbacks": true })); assert_eq!(q["model"], "qwen/qwen3-coder");
        let mut other = json!({ "model": "openai/gpt-5" }); shape(&p, &mut other); assert_eq!(other["model"], "anthropic/claude-sonnet-4.5"); // an unlisted model never goes
    }
    /// T-401: a session that was served by one provider stays on it (its prompt cache is warm there). jcode pins the
    /// provider it saw answer (`provider.order` = [it]); the hub keeps that pin first as long as the key allows that
    /// provider, and never lets a pin reach a provider outside the key's list.
    #[test]
    fn a_sessions_pinned_provider_stays_first_within_what_the_key_allows() {
        let p = json!({ "kind": "openrouter", "pairs": [
            { "id": "or/sonnet", "model": "anthropic/claude-sonnet-4.5", "providers": ["anthropic", "amazon-bedrock", "google-vertex"], "allowFallbacks": false },
            { "id": "or/qwen", "model": "qwen/qwen3-coder", "providers": [], "allowFallbacks": false }] });
        let pinned = |model: &str, pin: &str| { let mut b = json!({ "model": model, "provider": { "order": [pin], "allow_fallbacks": false } }); shape(&p, &mut b); b["provider"].clone() };
        // the session landed on Bedrock: it stays on Bedrock, the rest of the key's list behind it
        assert_eq!(pinned("or/sonnet", "amazon-bedrock"), json!({ "allow_fallbacks": false, "order": ["amazon-bedrock", "anthropic", "google-vertex"] }));
        // a provider the key does not allow is never reached by a pin: the key's own order stands
        assert_eq!(pinned("or/sonnet", "some-other-host"), json!({ "allow_fallbacks": false, "order": ["anthropic", "amazon-bedrock", "google-vertex"] }));
        // a key that allows any provider: the pin goes first, and a down provider may still fall back (no hard pin)
        assert_eq!(pinned("or/qwen", "deepinfra"), json!({ "allow_fallbacks": true, "order": ["deepinfra"] }));
        // without a pin, as before
        let mut b = json!({ "model": "or/sonnet" }); shape(&p, &mut b);
        assert_eq!(b["provider"]["order"], json!(["anthropic", "amazon-bedrock", "google-vertex"]));
        // the session's sticky key (jcode's `session_id`) and its cache markers reach OpenRouter untouched
        let mut b = json!({ "model": "or/qwen", "session_id": "jc-abc", "messages": [{ "role": "system", "content": [{ "type": "text", "text": "laws", "cache_control": { "type": "ephemeral" } }] }] });
        shape(&p, &mut b);
        assert_eq!(b["session_id"], json!("jc-abc"));
        assert_eq!(b["messages"][0]["content"][0]["cache_control"], json!({ "type": "ephemeral" }));
        // an older Jcode PGM (or the hub's own ask) sends neither: the hub adds the conversation's key, and a breakpoint
        // after a system prompt big enough to be cached, for a model that takes markers
        let laws = "Test what the code does. ".repeat(400);
        let older = |model: &str, turns: Value| { let mut b = json!({ "model": model, "messages": turns }); shape(&p, &mut b); b };
        let t1 = older("or/sonnet", json!([{ "role": "system", "content": laws }, { "role": "user", "content": "build it" }]));
        assert_eq!(t1["messages"][0]["content"][0]["cache_control"], json!({ "type": "ephemeral" }), "{}", t1["messages"][0]);
        assert_eq!(t1["messages"][0]["content"][0]["text"], json!(laws));
        let key = t1["session_id"].as_str().expect("a sticky key").to_string();
        let t2 = older("or/sonnet", json!([{ "role": "system", "content": format!("{laws} changed") }, { "role": "user", "content": "build it" }, { "role": "assistant", "content": "ok" }, { "role": "user", "content": "now test" }]));
        assert_eq!(t2["session_id"].as_str(), Some(key.as_str()), "the next turn keeps the key");
        let q = older("or/qwen", json!([{ "role": "system", "content": laws }, { "role": "user", "content": "build it" }]));
        assert_eq!(q["messages"][0]["content"], json!(laws), "a model that caches by itself gets no marker");
        assert!(q["session_id"].is_string());
    }
    #[test]
    fn a_personal_key_is_checked_shown_as_four_characters_and_its_refusal_is_plain() {
        assert!(key_ok("sk-or-v1-abcdef0123456789abcd") && key_ok("sk-or-v1-r606_mine-0123456789"));
        for bad in ["", "sk-ant-api03-abcdefghijklmnop", "sk-or-short", "sk-or-v1-has space-0123456789", "sk-or-v1-0123456789abcdef\n", "sk-or-v1-ünï-0123456789abcdef"] { assert!(!key_ok(bad), "{bad:?}"); }
        assert_eq!(last4("sk-or-v1-abcdef0123456789wxyz"), "…wxyz");
        let mine = json!({ "kind": "openrouter", "personal": true }); let team = json!({ "kind": "openrouter", "shared": true });
        assert!(is_personal(&json!({ "kind": "openrouter", "shared": false })) && is_personal(&json!({ "kind": "openrouter" })), "a key not put into the team's is its owner's alone");
        assert!(refused(&mine, 401).is_some() && refused(&mine, 403).is_some() && refused(&mine, 429).is_none() && refused(&mine, 200).is_none() && refused(&team, 401).is_none());
        assert!(refused(&mine, 401).unwrap().contains("Your own OpenRouter key was refused"));
        assert_eq!(personal_id("mills"), "or-me:mills"); assert!(is_personal(&mine) && !is_personal(&team));
    }
    #[test]
    fn the_keys_of_before_move_over_once_the_team_key_with_its_old_caps_and_each_persons_key_as_their_own() {
        let dir = std::env::temp_dir().join(format!("vr-or-migrate-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir);
        for u in ["ann", "bob", "cy"] { std::fs::create_dir_all(dir.join("profiles").join(u)).unwrap(); }
        let team = json!({ "id": "p-team", "kind": "openrouter", "label": "Team", "owner": "mills", "shared": true, "apiKey": "sk-or-v1-team-0123456789abcdef", "models": ["or/sonnet"], "pairs": [{ "id": "or/sonnet", "model": "anthropic/claude-sonnet-4.5", "providers": [], "allowFallbacks": false }] });
        let other = json!({ "id": "p-x", "kind": "openai", "label": "x", "owner": "mills" });
        std::fs::write(dir.join("providers.json"), json!({ "providers": [team, other] }).to_string()).unwrap();
        std::fs::write(dir.join("openrouter-team.json"), r#"{"caps":{"fiveHourUsd":3,"weekUsd":7,"monthUsd":15},"managementKey":"sk-or-v1-mgmt-0123456789abcdef"}"#).unwrap();
        std::fs::write(old_key_file(&dir, "ann"), r#"{"apiKey":"sk-or-v1-ann-0123456789abcdef"}"#).unwrap();
        std::fs::write(old_key_file(&dir, "bob"), r#"{"apiKey":"sk-or-v1-bob-0123456789abcdef","pairs":[{"id":"mine/q","model":"qwen/qwen3-coder","providers":[],"allowFallbacks":false}]}"#).unwrap();
        migrate(&dir);
        let list = read_json(&dir.join("providers.json")).unwrap()["providers"].as_array().cloned().unwrap();
        let by = |id: &str| list.iter().find(|p| p["id"] == json!(id)).cloned().unwrap_or(Value::Null);
        assert_eq!(by("p-team")["limits"], json!({ "fiveHourUsd": 3.0, "weekUsd": 7.0, "monthUsd": 15.0 }), "the team key keeps the team's caps as its limits");
        assert_eq!(s(&by("p-team"), "managementKey"), "sk-or-v1-mgmt-0123456789abcdef");
        assert_eq!(by("p-x").get("limits"), None, "other kinds are not touched");
        let ann = by("or-me:ann");
        assert_eq!((s(&ann, "owner"), ann["shared"].clone(), ann["models"].clone()), ("ann".into(), json!(false), json!(["or/sonnet"])), "no entries of her own: a copy of the team's");
        assert!(is_personal(&ann));
        assert_eq!(by("or-me:bob")["models"], json!(["mine/q"]));
        assert_eq!(by("or-me:cy"), Value::Null, "no key, no record");
        assert!(!old_key_file(&dir, "ann").exists() && old_key_file(&dir, "ann").with_file_name("openrouter-key.json.migrated").exists(), "the old file is kept aside");
        assert_eq!(s(&read_json(&dir.join("openrouter-team.json")).unwrap(), "legacyKey"), "p-team", "the old ledger lines are the team key's");
        // once: a second hub start finds it done (and a key made since keeps having no limits)
        MIGRATED.lock().unwrap().remove(&dir);
        let before = std::fs::read_to_string(dir.join("providers.json")).unwrap();
        migrate(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("providers.json")).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn without_team_caps_set_the_team_key_gets_the_old_defaults() {
        let dir = std::env::temp_dir().join(format!("vr-or-migrate2-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("providers.json"), json!({ "providers": [{ "id": "p-t", "kind": "openrouter", "shared": true, "apiKey": "sk-or-v1-team-0123456789abcdef", "pairs": [] }, { "id": "p-u", "kind": "openrouter", "shared": true, "apiKey": "sk-or-v1-two-0123456789abcdef", "pairs": [] }] }).to_string()).unwrap();
        migrate(&dir);
        let list = read_json(&dir.join("providers.json")).unwrap()["providers"].clone();
        assert_eq!(list[0]["limits"], json!({ "fiveHourUsd": 10.0, "weekUsd": 20.0, "monthUsd": 20.0 }));
        assert_eq!(list[1]["limits"], json!({}), "only the team key of before gets the caps; another has none");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn months_and_names() {
        assert_eq!(month_name("2026-11"), "November 2026"); assert_eq!(month_name("x"), "x");
        assert_eq!(month().len(), 7); assert!(resets_on().ends_with("-01")); assert!(resets_on() > month());
        assert!(direct_kind("openrouter") && !direct_kind("openai") && !direct_kind("host-openai") && !direct_kind("host-claude") && !direct_kind("host-codex") && !direct_kind("jcode"));
        assert_eq!(list_of(&json!("a, b,,c")), ["a", "b", "c"]);
    }
}
