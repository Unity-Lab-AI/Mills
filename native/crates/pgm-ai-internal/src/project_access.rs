//! Who may see a project of the shared projects area (T-460): its owner and the accounts it is shared with.
//!
//! Stored in the hub's data as `<root>/project-access.json` = `{ "projects": { "<project>": { "owner": "<user>",
//! "members": ["<user>", …], "changedAt": <ms> } } }` (a Rust-only file, changed add-only: an entry is never removed, a
//! member who is unshared leaves the list). The rules:
//! - an account in the team (every account without `"team": false`) sees every project, as before; the access file
//!   changes nothing for it;
//! - an account outside the team sees only the projects it owns or that are shared with it, and never the hub's own
//!   project (VibeRoller);
//! - whoever starts or pulls in a project becomes its owner (when it has none yet);
//! - the owner or an admin shares it with an account, or takes that back.
//!
//! Projects are named as the area spells them; a lookup here ignores case, as the area does.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pgm_core_internal::json::{read_json, s, write_json};

/// The access file's name in the hub's data folder.
pub const FILE: &str = "project-access.json";
static LOCK: Mutex<()> = Mutex::new(());

/// The access file of a hub (`root` = its data folder, bridge/).
pub fn file(root: &Path) -> PathBuf { root.join(FILE) }
/// The whole file (an empty one when it is missing or unreadable).
pub fn load(root: &Path) -> Value { read_json(&file(root)).filter(|v| v["projects"].is_object()).unwrap_or_else(|| json!({ "projects": {} })) }

/// One project's entry, any case of its name.
pub fn entry<'a>(v: &'a Value, project: &str) -> Option<&'a Value> {
    v["projects"].as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(project)).map(|(_, e)| e)
}
/// Its owner ("" = none recorded: a project from before T-460, or one nobody claimed).
pub fn owner_of(v: &Value, project: &str) -> String { entry(v, project).map(|e| s(e, "owner")).unwrap_or_default() }
/// The accounts it is shared with.
pub fn members_of(v: &Value, project: &str) -> Vec<String> {
    entry(v, project).and_then(|e| e["members"].as_array()).map(|m| m.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}
/// Is it this account's own or shared with it?
pub fn is_mine(v: &Value, project: &str, user: &str) -> bool { !user.is_empty() && (owner_of(v, project) == user || members_of(v, project).iter().any(|m| m == user)) }

/// May `user` see `project`? `in_team`: the account is in the team (sees everything but nothing changes for it);
/// `hub_project`: it is the hub's own project (never for an account outside the team).
pub fn may_see(v: &Value, project: &str, user: &str, in_team: bool, hub_project: bool) -> bool {
    if in_team { return true; }
    !hub_project && is_mine(v, project, user)
}

/// The access fields a project list carries for `user`: `owner`, `members`, `mine` (owned by or shared with them).
pub fn view(v: &Value, project: &str, user: &str) -> Value {
    json!({ "owner": owner_of(v, project), "members": members_of(v, project), "mine": is_mine(v, project, user) })
}

/// The key the entry is kept under: the existing one in any case, else the name as given.
fn key_of(v: &Value, project: &str) -> String {
    v["projects"].as_object().and_then(|m| m.keys().find(|k| k.eq_ignore_ascii_case(project)).cloned()).unwrap_or_else(|| project.to_string())
}

/// `owner` claims a project that has no owner yet (it just started or pulled it in). Returns whether it changed.
pub fn apply_claim(v: &mut Value, project: &str, owner: &str, now: u64) -> bool {
    if owner.is_empty() || !owner_of(v, project).is_empty() { return false; }
    if !v["projects"].is_object() { v["projects"] = json!({}); }
    let k = key_of(v, project);
    let e = v["projects"].as_object_mut().unwrap().entry(k).or_insert_with(|| json!({}));
    if !e.is_object() { *e = json!({}); }
    e["owner"] = json!(owner);
    if !e["members"].is_array() { e["members"] = json!([]); }
    e["changedAt"] = json!(now);
    true
}

/// Shares a project with `user` (`add`) or takes that back. Returns whether it changed. The owner is never a member.
pub fn apply_share(v: &mut Value, project: &str, user: &str, add: bool, now: u64) -> bool {
    if user.is_empty() || owner_of(v, project) == user { return false; }
    if !v["projects"].is_object() { v["projects"] = json!({}); }
    let k = key_of(v, project);
    let e = v["projects"].as_object_mut().unwrap().entry(k).or_insert_with(|| json!({}));
    if !e.is_object() { *e = json!({}); }
    if !e["members"].is_array() { e["members"] = json!([]); }
    let list = e["members"].as_array_mut().unwrap();
    let had = list.iter().any(|m| m == &json!(user));
    if add == had { return false; }
    if add { list.push(json!(user)); } else { list.retain(|m| m != &json!(user)); }
    e["changedAt"] = json!(now);
    true
}

/// Changes the file under one lock (read, change, write back only when something changed).
fn change(root: &Path, f: impl FnOnce(&mut Value) -> bool) -> Value {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = load(root);
    if f(&mut v) { write_json(&file(root), &v); }
    v
}
/// [`apply_claim`] on the hub's file.
pub fn claim(root: &Path, project: &str, owner: &str) { change(root, |v| apply_claim(v, project, owner, pgm_core_internal::now_ms())); }
/// [`apply_share`] on the hub's file; the file as it is afterwards.
pub fn share(root: &Path, project: &str, user: &str, add: bool) -> Value { change(root, |v| apply_share(v, project, user, add, pgm_core_internal::now_ms())) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_team_sees_everything_and_an_outside_account_only_its_own_and_shared() {
        let mut v = json!({ "projects": {} });
        assert!(apply_claim(&mut v, "Buddy-App", "buddy", 1));
        assert!(!apply_claim(&mut v, "buddy-app", "mallory", 2), "an owner stays the owner");
        assert!(apply_share(&mut v, "Team-Lib", "buddy", true, 3));
        // the team: everything, the hub project too, whatever the file says
        for p in ["Buddy-App", "Team-Lib", "Secret", "VibeRoller"] { assert!(may_see(&v, p, "alice", true, p == "VibeRoller")); }
        // outside: its own (any case) and the shared one; never another project, never the hub's
        assert!(may_see(&v, "BUDDY-APP", "buddy", false, false) && may_see(&v, "team-lib", "buddy", false, false));
        assert!(!may_see(&v, "Secret", "buddy", false, false) && !may_see(&v, "VibeRoller", "buddy", false, true));
        assert!(!may_see(&v, "Buddy-App", "other", false, false));
        let w = view(&v, "buddy-app", "buddy");
        assert_eq!((w["owner"].clone(), w["mine"].clone()), (json!("buddy"), json!(true)));
        assert_eq!(view(&v, "Team-Lib", "buddy")["members"], json!(["buddy"]));
        assert_eq!(view(&v, "Nothing", "buddy"), json!({ "owner": "", "members": [], "mine": false }));
    }
    #[test]
    fn sharing_is_add_only_and_the_owner_is_never_a_member() {
        let mut v = json!({});
        apply_claim(&mut v, "p", "owner1", 1);
        assert!(!apply_share(&mut v, "p", "owner1", true, 2), "the owner is not added as a member");
        assert!(apply_share(&mut v, "P", "b", true, 3) && !apply_share(&mut v, "p", "b", true, 4), "twice = once");
        assert_eq!(members_of(&v, "p"), ["b"]);
        assert!(apply_share(&mut v, "p", "b", false, 5) && !apply_share(&mut v, "p", "b", false, 6));
        assert!(members_of(&v, "p").is_empty());
        // the entry stays (add-only), with its owner and when it changed
        assert_eq!(v["projects"]["p"]["owner"], "owner1"); assert_eq!(v["projects"]["p"]["changedAt"], 5);
        assert_eq!(v["projects"].as_object().unwrap().len(), 1, "one entry whatever the case");
    }
    #[test]
    fn the_file_round_trips() {
        let d = std::env::temp_dir().join(format!("pgm-pa-{}", pgm_core_internal::crypto::random_hex(4)));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(load(&d), json!({ "projects": {} }));
        claim(&d, "x", "buddy");
        let v = share(&d, "x", "alice", true);
        assert_eq!(members_of(&v, "x"), ["alice"]);
        assert_eq!(owner_of(&load(&d), "X"), "buddy");
        let _ = std::fs::remove_dir_all(d);
    }
}
