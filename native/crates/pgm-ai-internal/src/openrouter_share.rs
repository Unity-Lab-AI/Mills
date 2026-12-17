//! Sharing one OpenRouter key with chosen people (T-460): a person who bought credits on their own key lets someone else
//! (a teammate, or a buddy outside the team) use some of it, locked to the entries they pick, within caps of their own.
//!
//! **The record** (add-only on the key's record in bridge/providers.json; the frozen JavaScript hub ignores the field):
//! `users: [{ user, pairs: ["<entry id>", ...] | null, limits: { fiveHourUsd?, weekUsd?, monthUsd? }, addedBy, addedAt,
//! changedAt? }]`. `pairs` null (or missing) = every entry of the key, also the ones added later; a list = only those
//! entries (an entry the owner removes from the key is gone from the share too). `limits` are that person's own caps on
//! this key, on top of the key's own limits for everyone together (openrouter_team.rs), each optional (none = no cap).
//!
//! **Who may use a key** ([`may_use`], the one rule every path asks: Work's dropdown and runs, the relay, /v1, the Jcode
//! PGM Server's /__pgm/models, /__pgm/route and /__pgm/charge): its owner, everything; a person in its `users`, their
//! entries within their caps (even on a team key: the owner's word for them is the narrower one); a key put into the
//! team's keys (`shared: true`), every account IN the team (pgm_identity_internal::Account::in_team). An account outside
//! the team never gets a team key, only a key that lists it. Everyone else: nothing, as if the key were not there.
//!
//! **What they get** ([`view_for`]): the key's record narrowed to their share (the entries, `models`, their own `users`
//! entry only, no management key). The routing code works on that narrowed record, so a request can only ever reach one of
//! their entries, with that entry's model and providers forced ([`crate::openrouter::shape`]: a session's pinned provider
//! stays within the entry's own list). The key itself never leaves the hub in any answer; the records here are internal.
//!
//! **Their caps** ([`refusal`]): their spend on the key, summed from the key's ledger lines that carry their name (every
//! line does: `openrouter_team::record`), over the last 5 hours and the last 7 days (rolling) and this calendar month
//! (UTC; the same windows as the key's own limits). At or over one, the next request is refused naming the cap, when it
//! frees up and who to ask (the key's owner). An answer already being written finishes.
//!
//! **Routes**: `GET /api/openrouter/shares` (the keys this person shares out, with each person's entries, caps and spend,
//! and the keys shared with them, read-only), `POST /api/openrouter/share { id, user, pairs?, limits? }` (add or change one
//! person) and `POST /api/openrouter/unshare { id, user }`: the key's owner only (Manage AI for a key with no owner on
//! record, as [`crate::openrouter_team::may_edit`] says). A person a key is shared with can never change or remove it.
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

use crate::hub::{answer, AiHub, Resp};
use crate::openrouter_team::{clean_limits, limits_of, user_windows, when, LIMIT_NAMES};
use pgm_core_internal::json::s;
use pgm_identity_internal::Account;
use pgm_net_internal::http::Req;

/// At most this many people on one key.
pub const MAX_USERS: usize = 50;

/// Why a person may use a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// They added it: everything, no caps of a share.
    Owner,
    /// The key's `users` names them: their entries, their caps.
    Listed,
    /// A team key, and they are in the team: every entry (the team's month budget applies, openrouter.rs).
    Team,
}

/// What a person may do with one key: why, which entries (None = all of them) and their own caps (5 h, 7 d, month in USD;
/// None = no cap).
#[derive(Clone, Debug, PartialEq)]
pub struct Share { pub via: Via, pub pairs: Option<Vec<String>>, pub limits: [Option<f64>; 3] }
impl Share {
    /// May this share use the entry with that id?
    pub fn allows(&self, pair_id: &str) -> bool { self.pairs.as_ref().is_none_or(|l| l.iter().any(|x| x == pair_id)) }
}

/// The key's `users` entry for this person, if it names them.
pub fn entry_of<'a>(p: &'a Value, u: &str) -> Option<&'a Value> {
    if u.is_empty() { return None; }
    p["users"].as_array()?.iter().find(|e| e["user"] == json!(u))
}
/// An entry's `pairs`: None = all of the key's (null or missing), else the ids it lists.
fn entry_pairs(e: &Value) -> Option<Vec<String>> { e["pairs"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()) }

/// May `u` use this OpenRouter key, and how ([`Share`])? `in_team` = whether `u` is an account in the team. The owner gets
/// everything, a person the key lists their entries and caps, a team key every account in the team; None = not at all.
pub fn may_use(p: &Value, u: &str, in_team: bool) -> Option<Share> {
    if u.is_empty() { return None; }
    if p["owner"] == json!(u) { return Some(Share { via: Via::Owner, pairs: None, limits: [None; 3] }); }
    if let Some(e) = entry_of(p, u) { return Some(Share { via: Via::Listed, pairs: entry_pairs(e), limits: limits_of(e) }); }
    if p["shared"] == json!(true) && in_team { return Some(Share { via: Via::Team, pairs: None, limits: [None; 3] }); }
    None
}

/// Is `u` in the team for a team key (the hub's root, its default account)? Every name but an account whose config.json says
/// `"team": false` (`pgm_identity_internal::outside_team`, the same test Work's providers use), so nothing that worked
/// before an account could be outside the team stops working.
pub fn in_team(root: &Path, default_user: &str, u: &str) -> bool { !pgm_identity_internal::outside_team(root, default_user, u) }

/// The key's record as `u` may see and route it ([`may_use`] said `share`): the owner's whole; a teammate on a team key
/// without the `users` list; a listed person with only their entries (and `models` = their ids), their own `users` entry
/// and no management key. Internal (the API key is still in it, for the hub's own requests): never answered as it is.
pub fn view_for(mut p: Value, u: &str, share: &Share) -> Value {
    match share.via {
        Via::Owner => p,
        Via::Team => { if let Some(o) = p.as_object_mut() { o.remove("users"); } p }
        Via::Listed => {
            let mine = entry_of(&p, u).cloned();
            let ps: Vec<Value> = crate::openrouter::pairs_of(&p).into_iter().filter(|x| share.allows(&s(x, "id"))).collect();
            p["models"] = json!(ps.iter().map(|x| x["id"].clone()).collect::<Vec<_>>());
            p["pairs"] = json!(ps);
            p["users"] = json!(mine.into_iter().collect::<Vec<_>>());
            if let Some(o) = p.as_object_mut() { o.remove("managementKey"); }
            p
        }
    }
}

/// The plain refusal when `u` is at or over one of the caps of their share of this key (None = they may go on, or the key
/// does not list them). Names the window, the cap, when it frees up and the owner to ask.
pub fn refusal(hub: &dyn AiHub, u: &str, p: &Value) -> Option<String> {
    let e = entry_of(p, u)?;
    let caps = limits_of(e);
    if caps.iter().all(Option::is_none) { return None; }
    let names = [("fiveHour", "the last 5 hours"), ("week", "the last 7 days"), ("month", "this month")];
    let owner = owner_name(hub, p);
    user_windows(hub, p, u, caps).into_iter().find(|w| w.2.is_some_and(|c| w.1 >= c)).map(|(k, spent, cap, frees)| {
        let what = names.iter().find(|n| n.0 == k).map(|n| n.1).unwrap_or(k);
        let free = frees.map(|t| format!("; it frees up {} {}", if k == "month" { "on" } else { "at" }, when(t))).unwrap_or_default();
        format!("Your share of the OpenRouter key \"{}\" ({owner} shared it with you) has reached its cap for {what}: {spent:.2} of {:.2} USD{free}. Ask {owner}, the key's owner, to raise it.", s(p, "label"), cap.unwrap_or(0.0))
    })
}
/// How the key's owner is named ("the key's owner" when it has none on record).
fn owner_name(hub: &dyn AiHub, p: &Value) -> String { let o = s(p, "owner"); if o.is_empty() { "the key's owner".into() } else { hub.name_of(&o) } }

/// One person's entry as the owner asked for it (`{ user, pairs?, limits? }`), checked against the key `p`: the user is an
/// account (`exists`) other than the owner; `pairs` null / missing = all of the key's entries, else a non-empty list of ids
/// the key has; limits are numbers of US dollars from 0 (each optional). `by` = who shares it; `prev` = their entry so far
/// (it keeps its addedBy / addedAt). Err = the plain reason.
pub fn clean_entry(p: &Value, b: &Value, by: &str, prev: Option<&Value>, exists: impl Fn(&str) -> bool) -> Result<Value, String> {
    let user = s(b, "user").trim().to_lowercase();
    if user.is_empty() || !pgm_identity_internal::valid_username(&user) || !exists(&user) { return Err(format!("There is no account \"{}\" on this hub.", user.chars().take(40).collect::<String>())); }
    if p["owner"] == json!(user) { return Err("That is the key's owner: they use it anyway.".into()); }
    let ids: Vec<String> = crate::openrouter::pairs_of(p).iter().map(|x| s(x, "id")).collect();
    let pairs = match &b["pairs"] {
        Value::Null => Value::Null,
        Value::Array(a) => {
            let mut out: Vec<String> = vec![];
            for x in a {
                let Some(id) = x.as_str().map(str::trim) else { return Err("pairs is a list of the key's entry ids, or null for all of them.".into()) };
                if !ids.iter().any(|k| k == id) { return Err(format!("The key has no entry \"{}\" (it has: {}).", id.chars().take(80).collect::<String>(), if ids.is_empty() { "none yet".to_string() } else { ids.join(", ") })); }
                if !out.iter().any(|k| k == id) { out.push(id.to_string()); }
            }
            if out.is_empty() { return Err("Pick at least one of the key's entries (or none at all for every entry).".into()); }
            json!(out)
        }
        _ => return Err("pairs is a list of the key's entry ids, or null for all of them.".into()),
    };
    let limits = clean_limits(if b["limits"].is_object() { &b["limits"] } else { &Value::Null }, None)?;
    let now = pgm_core_internal::time::iso_now();
    let mut e = json!({ "user": user, "pairs": pairs, "limits": limits, "addedBy": prev.map(|x| x["addedBy"].clone()).filter(|x| !x.is_null()).unwrap_or(json!(by)), "addedAt": prev.map(|x| x["addedAt"].clone()).filter(|x| !x.is_null()).unwrap_or(json!(now)) });
    if prev.is_some() { e["changedAt"] = json!(now); }
    Ok(e)
}

/// The key's `users` with one person's entry put in (replacing theirs) or taken out (`entry` None).
pub fn with_entry(p: &Value, user: &str, entry: Option<Value>) -> Vec<Value> {
    let mut list: Vec<Value> = p["users"].as_array().cloned().unwrap_or_default().into_iter().filter(|e| e["user"] != json!(user)).collect();
    if let Some(e) = entry { list.push(e); }
    list
}

/// A person's spend on a key against caps, as the page shows it: `{ fiveHour: { spentUsd, capUsd, over, freesAt }, ... }`.
fn windows_view(hub: &dyn AiHub, p: &Value, u: &str, caps: [Option<f64>; 3]) -> Value {
    let m: serde_json::Map<String, Value> = user_windows(hub, p, u, caps).into_iter().map(|(k, sp, c, f)| (k.to_string(), json!({ "spentUsd": sp, "capUsd": c, "over": c.is_some_and(|c| sp >= c), "freesAt": f.map(when) }))).collect();
    Value::Object(m)
}
fn caps_view(caps: [Option<f64>; 3]) -> Value { let mut v = json!({}); for (i, (k, _, _)) in LIMIT_NAMES.iter().enumerate() { v[*k] = json!(caps[i]); } v }
/// An entry as a person it is shared with sees it: its id as they pick it (`my/<id>` on a person's own key, as /v1 and the
/// Jcode PGM Server name it), label, model, providers, its chain and auto-cheap route (never a key).
fn entry_view(p: &Value, pr: &Value) -> Value {
    let id = if crate::openrouter::is_personal(p) { format!("my/{}", s(pr, "id")) } else { s(pr, "id") };
    let mut e = json!({ "id": id, "entry": pr["id"], "label": pr["label"], "model": pr["model"], "providers": pr["providers"], "allowFallbacks": pr["allowFallbacks"] == json!(true) });
    if pr["steps"].is_array() { e["steps"] = pr["steps"].clone(); }
    if crate::openrouter_cheap::is_auto(pr) { e["route"] = json!(crate::openrouter_cheap::ROUTE); }
    e
}
/// The people one key is shared with, as its owner sees them: name, whether they are in the team, their entries (null = all),
/// caps and spend so far.
pub fn people_view(hub: &dyn AiHub, p: &Value) -> Vec<Value> {
    p["users"].as_array().cloned().unwrap_or_default().iter().map(|e| {
        let u = s(e, "user"); let caps = limits_of(e);
        let labels: Vec<Value> = match entry_pairs(e) { None => vec![], Some(ids) => ids.iter().map(|id| crate::openrouter::pair(p, id).map(|pr| pr["label"].clone()).unwrap_or(json!(id))).collect() };
        json!({ "user": u, "name": hub.name_of(&u), "inTeam": hub.account(&u).map(|a| a.in_team()), "pairs": e["pairs"], "entries": labels, "caps": caps_view(caps), "windows": windows_view(hub, p, &u, caps), "addedBy": e["addedBy"], "addedAt": e["addedAt"] })
    }).collect()
}
/// `GET /api/openrouter/shares`: `{ out: [{ id, label, shared, pairs: [{ id, label }], users: [people_view] }], in: [{ id,
/// label, owner, ownerName, entries, caps, windows, keyOver }] }`: the keys `u` may change (theirs) with whom they share each,
/// and the keys that list `u`, read-only. No key material in either.
pub fn shares_view(hub: &dyn AiHub, u: &str) -> Value {
    let all = hub.work().openrouter_records();
    let out: Vec<Value> = all.iter().filter(|p| crate::openrouter_team::may_edit(hub, u, p)).map(|p| json!({ "id": p["id"], "label": p["label"], "shared": p["shared"] == json!(true),
        "pairs": crate::openrouter::pairs_of(p).iter().map(|x| json!({ "id": x["id"], "label": x["label"] })).collect::<Vec<_>>(), "users": people_view(hub, p) })).collect();
    let inn: Vec<Value> = all.iter().filter(|p| p["owner"] != json!(u)).filter_map(|p| {
        let sh = may_use(p, u, true).filter(|x| x.via == Via::Listed)?;
        let mine = view_for(p.clone(), u, &sh);
        Some(json!({ "id": p["id"], "label": p["label"], "owner": p["owner"], "ownerName": owner_name(hub, p), "personal": crate::openrouter::is_personal(p),
            "entries": crate::openrouter::pairs_of(&mine).iter().map(|pr| entry_view(p, pr)).collect::<Vec<_>>(), "all": sh.pairs.is_none(),
            "caps": caps_view(sh.limits), "windows": windows_view(hub, p, u, sh.limits), "keyOver": crate::openrouter_team::refusal(hub, p) }))
    }).collect();
    json!({ "out": out, "in": inn })
}

/// The share routes (signed in as `a`): `GET /api/openrouter/shares`, `POST /api/openrouter/share { id, user, pairs?, limits? }`
/// and `POST /api/openrouter/unshare { id, user }` (the key's owner; Manage AI for a key with no owner). None = not one of these.
pub fn route(hub: &Arc<dyn AiHub>, r: &Req, a: &Account) -> Option<Resp> {
    let u = &a.username;
    let post = r.method == hyper::Method::POST;
    Some(match r.path.as_str() {
        "/api/openrouter/shares" if r.method == hyper::Method::GET => answer(200, shares_view(&**hub, u)),
        "/api/openrouter/share" | "/api/openrouter/unshare" if post => {
            let b = r.json(); let id = s(&b, "id");
            let Some(p) = hub.work().openrouter_records().into_iter().find(|p| p["id"] == json!(id)) else { return Some(answer(404, json!({ "error": "No such OpenRouter key." }))) };
            if !crate::openrouter_team::may_edit(&**hub, u, &p) { return Some(answer(403, json!({ "error": "Only the person who added this key may share it." }))); }
            let who = s(&b, "user").trim().to_lowercase();
            let list = if r.path.ends_with("/unshare") {
                if entry_of(&p, &who).is_none() { return Some(answer(404, json!({ "error": format!("The key \"{}\" is not shared with \"{}\".", s(&p, "label"), who.chars().take(40).collect::<String>()) }))); }
                with_entry(&p, &who, None)
            } else {
                let prev = entry_of(&p, &who).cloned();
                if prev.is_none() && p["users"].as_array().map(|x| x.len()).unwrap_or(0) >= MAX_USERS { return Some(answer(400, json!({ "error": format!("A key may be shared with at most {MAX_USERS} people.") }))); }
                match clean_entry(&p, &b, u, prev.as_ref(), |x| hub.account(x).is_some()) { Ok(e) => with_entry(&p, &who, Some(e)), Err(e) => return Some(answer(400, json!({ "error": e }))) }
            };
            let action = if r.path.ends_with("/unshare") { "openrouter.key.unshare" } else { "openrouter.key.share" };
            pgm_core_internal::audit::record(u, action, &id, json!({ "user": who, "pairs": b["pairs"], "limits": b["limits"] }), "");
            if !crate::openai::edit_provider(&**hub, &id, |x| { x["users"] = json!(list); }) { return Some(answer(404, json!({ "error": "No such OpenRouter key." }))); }
            answer(200, shares_view(&**hub, u))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key() -> Value {
        json!({ "id": "p-k", "kind": "openrouter", "label": "Sponge's", "owner": "sponge", "shared": false, "apiKey": "sk-or-v1-secret-0123456789", "managementKey": "sk-or-v1-mgmt-0123456789",
            "pairs": [{ "id": "a/one", "label": "One", "model": "a/one", "providers": ["p1", "p2"], "allowFallbacks": false }, { "id": "b/two", "label": "Two", "model": "b/two", "providers": [], "allowFallbacks": true }],
            "models": ["a/one", "b/two"],
            "users": [{ "user": "buddy", "pairs": ["a/one"], "limits": { "monthUsd": 5 } }, { "user": "mate", "pairs": null, "limits": {} }] })
    }
    #[test]
    fn the_owner_gets_everything_a_listed_person_their_entries_and_caps_and_a_team_key_only_the_team() {
        let k = key();
        assert_eq!(may_use(&k, "sponge", false), Some(Share { via: Via::Owner, pairs: None, limits: [None; 3] }));
        let b = may_use(&k, "buddy", false).unwrap();
        assert_eq!((b.via, b.pairs.clone(), b.limits), (Via::Listed, Some(vec!["a/one".to_string()]), [None, None, Some(5.0)]));
        assert!(b.allows("a/one") && !b.allows("b/two"));
        let m = may_use(&k, "mate", true).unwrap();
        assert!(m.via == Via::Listed && m.pairs.is_none() && m.allows("b/two"), "null pairs = every entry");
        assert_eq!(may_use(&k, "stranger", true), None, "a key kept to its owner is nobody else's");
        assert_eq!(may_use(&k, "", true), None);
        let mut team = k.clone(); team["shared"] = json!(true);
        assert_eq!(may_use(&team, "stranger", true).map(|s| s.via), Some(Via::Team));
        assert_eq!(may_use(&team, "stranger", false), None, "an account outside the team never gets a team key");
        assert_eq!(may_use(&team, "buddy", false).map(|s| s.via), Some(Via::Listed), "but one that lists it, yes, with its share");
        assert_eq!(may_use(&team, "buddy", true).map(|s| s.pairs), Some(Some(vec!["a/one".to_string()])), "a listed teammate keeps the narrower share");
    }
    #[test]
    fn a_listed_person_sees_only_their_entries_their_own_line_and_no_management_key() {
        let k = key();
        let v = view_for(k.clone(), "buddy", &may_use(&k, "buddy", false).unwrap());
        assert_eq!(v["models"], json!(["a/one"]));
        assert_eq!(v["pairs"].as_array().unwrap().len(), 1);
        assert_eq!(v["users"], json!([{ "user": "buddy", "pairs": ["a/one"], "limits": { "monthUsd": 5 } }]), "never who else it is shared with");
        assert!(v.get("managementKey").is_none());
        let mut team = k.clone(); team["shared"] = json!(true);
        assert!(view_for(team.clone(), "x", &may_use(&team, "x", true).unwrap()).get("users").is_none());
        assert_eq!(view_for(k.clone(), "sponge", &may_use(&k, "sponge", true).unwrap()), k, "the owner's is whole");
        // the routing works on the narrowed record: an entry outside the share is never sent, whatever is asked
        let mut body = json!({ "model": "b/two" });
        crate::openrouter::shape(&v, &mut body);
        assert_eq!(body["model"], "a/one");
        assert!(crate::openrouter::pair(&v, "b/two").is_none());
        // and a session's pinned provider stays within the entry's own providers
        let mut pinned = json!({ "model": "a/one", "provider": { "order": ["elsewhere"], "allow_fallbacks": true } });
        crate::openrouter::shape(&v, &mut pinned);
        assert_eq!(pinned["provider"], json!({ "allow_fallbacks": false, "order": ["p1", "p2"] }));
        let mut pinned2 = json!({ "model": "a/one", "provider": { "order": ["p2"] } });
        crate::openrouter::shape(&v, &mut pinned2);
        assert_eq!(pinned2["provider"]["order"], json!(["p2", "p1"]));
    }
    #[test]
    fn an_entry_is_checked_against_the_key_and_the_accounts() {
        let k = key(); let exists = |u: &str| ["buddy", "mate", "sponge", "newbie"].contains(&u);
        let e = clean_entry(&k, &json!({ "user": " Newbie ", "pairs": ["b/two", "b/two"], "limits": { "weekUsd": "2.5", "monthUsd": 10 } }), "sponge", None, exists).unwrap();
        assert_eq!((e["user"].clone(), e["pairs"].clone(), e["limits"].clone(), e["addedBy"].clone()), (json!("newbie"), json!(["b/two"]), json!({ "weekUsd": 2.5, "monthUsd": 10.0 }), json!("sponge")));
        assert!(e["changedAt"].is_null());
        let all = clean_entry(&k, &json!({ "user": "newbie" }), "sponge", None, exists).unwrap();
        assert!(all["pairs"].is_null() && all["limits"] == json!({}));
        let prev = json!({ "user": "buddy", "addedBy": "sponge", "addedAt": "2026-01-01T00:00:00Z" });
        let again = clean_entry(&k, &json!({ "user": "buddy", "pairs": ["a/one"] }), "someone", Some(&prev), exists).unwrap();
        assert_eq!((again["addedBy"].clone(), again["addedAt"].clone()), (json!("sponge"), json!("2026-01-01T00:00:00Z")));
        assert!(again["changedAt"].is_string());
        for (bad, why) in [(json!({ "user": "ghost" }), "no account"), (json!({ "user": "sponge" }), "owner"), (json!({ "user": "newbie", "pairs": ["c/three"] }), "no entry"), (json!({ "user": "newbie", "pairs": [] }), "at least one"),
            (json!({ "user": "newbie", "pairs": "a/one" }), "list"), (json!({ "user": "newbie", "limits": { "monthUsd": -1 } }), "monthly"), (json!({ "user": "newbie", "limits": { "fiveHourUsd": "lots" } }), "5-hour")] {
            let e = clean_entry(&k, &bad, "sponge", None, exists).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
        assert_eq!(with_entry(&k, "buddy", None).len(), 1);
        let l = with_entry(&k, "buddy", Some(json!({ "user": "buddy", "pairs": null })));
        assert_eq!(l.len(), 2); assert!(l.iter().any(|e| e["user"] == json!("buddy") && e["pairs"].is_null()));
    }
    #[test]
    fn a_persons_caps_count_only_their_own_lines_on_that_key() {
        use crate::openrouter_team::{window, Line};
        let now = 10 * 24 * 3600 * 1000u64; let h5 = 5 * 3600 * 1000u64;
        let l = |user: &str, key: &str, at: u64, usd: f64| Line { at, usd, user: user.into(), session: String::new(), key: key.into() };
        let lines = vec![l("buddy", "p-k", now - 10, 3.0), l("buddy", "p-k", now - h5 - 10, 4.0), l("sponge", "p-k", now - 20, 50.0), l("buddy", "p-other", now - 30, 9.0)];
        let mine: Vec<Line> = lines.iter().filter(|x| x.key == "p-k" && x.user == "buddy").cloned().collect();
        assert_eq!(window(&mine, now, Some(h5), now - h5, 2.0), (3.0, Some(now - 10 + h5)), "5 h: only the last 3.00 is inside, over a cap of 2");
        assert_eq!(window(&mine, now, None, now - 7 * 24 * 3600 * 1000, 10.0).0, 7.0, "the week has both of theirs, never the owner's 50 nor another key's 9");
    }
}
