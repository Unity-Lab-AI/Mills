//! Who is looking at a board right now, and what they have selected (T-461 phase 4, 5.94.0): a registry in the process
//! that serves the board (the VibeRoller hub, `jcodepgm storyboard serve`), never in the board file. A page says where it
//! is (`POST board/presence { name, client, ids }`) when its selection changes and every so often; `board/watch` answers
//! the others' entries and wakes when they move, so a second page, another person on the same folder, or the AI's own
//! marks show within a poll. An entry is `by` (the account or OS user) plus `client` (the page's own id), so two pages
//! of one person see each other too; one not refreshed for [`STALE_MS`] is dropped.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// An entry not refreshed for this long is gone (a page refreshes within the watch's 25 s).
pub const STALE_MS: u64 = 45_000;

struct Entry { by: String, client: String, ids: Vec<String>, at: u64 }
#[derive(Default)]
struct Board { people: HashMap<String, Entry>, version: u64 }

static REG: OnceLock<Mutex<HashMap<String, Board>>> = OnceLock::new();
fn reg() -> &'static Mutex<HashMap<String, Board>> { REG.get_or_init(Default::default) }
fn key(root: &Path, name: &str) -> String { format!("{}\u{0}{name}", root.display()) }
fn who_key(by: &str, client: &str) -> String { format!("{by}\u{0}{client}") }

/// `by` (with `client`) is on the board with `ids` selected, at `now`. The board's presence version moves when the
/// selection differs from what was known (a mere refresh keeps it), and is returned.
pub fn set(root: &Path, name: &str, by: &str, client: &str, ids: Vec<String>, now: u64) -> u64 {
    let mut r = reg().lock().unwrap_or_else(|e| e.into_inner());
    let b = r.entry(key(root, name)).or_default();
    let k = who_key(by, client);
    let moved = match b.people.get(&k) { Some(e) => e.ids != ids, None => true };
    b.people.insert(k, Entry { by: by.to_string(), client: client.to_string(), ids, at: now });
    if moved { b.version += 1; }
    b.version
}

/// `by` (with `client`) left the board: its entry goes, the version moves.
pub fn leave(root: &Path, name: &str, by: &str, client: &str) -> u64 {
    let mut r = reg().lock().unwrap_or_else(|e| e.into_inner());
    let b = r.entry(key(root, name)).or_default();
    if b.people.remove(&who_key(by, client)).is_some() { b.version += 1; }
    b.version
}

/// Everyone on the board but the asker (`by` + `client`), as `[{ by, client, ids, at }]`, with the version; entries older
/// than [`STALE_MS`] are dropped on the way (and the version moves for them).
pub fn others(root: &Path, name: &str, by: &str, client: &str, now: u64) -> (Vec<Value>, u64) {
    let mut r = reg().lock().unwrap_or_else(|e| e.into_inner());
    let b = r.entry(key(root, name)).or_default();
    let before = b.people.len();
    b.people.retain(|_, e| now.saturating_sub(e.at) < STALE_MS);
    if b.people.len() != before { b.version += 1; }
    let me = who_key(by, client);
    let mut out: Vec<&Entry> = b.people.iter().filter(|(k, _)| **k != me).map(|(_, e)| e).collect();
    out.sort_by(|a, c| (&a.by, &a.client).cmp(&(&c.by, &c.client)));
    (out.into_iter().map(|e| json!({ "by": e.by, "client": e.client, "ids": e.ids, "at": e.at })).collect(), b.version)
}

/// The board's presence version now (0 when nobody was ever on it): what a watch compares against.
pub fn version(root: &Path, name: &str) -> u64 {
    reg().lock().unwrap_or_else(|e| e.into_inner()).get(&key(root, name)).map(|b| b.version).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_see_each_other_but_not_themselves_and_stale_ones_go() {
        let root = std::env::temp_dir().join(format!("pgm-sb-presence-{}", std::process::id()));
        let v1 = set(&root, "b", "sam", "t1", vec!["c1".into()], 1000);
        let v2 = set(&root, "b", "sam", "t1", vec!["c1".into()], 2000); // a refresh: no move
        let v3 = set(&root, "b", "mills", "x", vec![], 2500);
        assert!(v1 >= 1 && v2 == v1 && v3 == v2 + 1);
        let (o, v) = others(&root, "b", "sam", "t1", 3000);
        assert_eq!((o.len(), o[0]["by"].as_str(), v), (1, Some("mills"), v3));
        let (o2, _) = others(&root, "b", "sam", "t2", 3000); // another page of sam's sees sam's first page
        assert_eq!(o2.len(), 2);
        assert_eq!(o2[1]["ids"], json!(["c1"]));
        let v4 = set(&root, "b", "sam", "t1", vec!["c2".into()], 3100);
        assert_eq!(v4, v3 + 1);
        let (o3, v5) = others(&root, "b", "nobody", "", 3100 + STALE_MS + 1); // everyone is stale by then
        assert_eq!((o3.len(), v5), (0, v4 + 1));
        set(&root, "b", "sam", "t1", vec![], 9_000_000);
        let v6 = leave(&root, "b", "sam", "t1");
        assert_eq!(others(&root, "b", "x", "", 9_000_000).0.len(), 0);
        assert_eq!(version(&root, "b"), v6);
        assert_eq!(version(&root, "never"), 0);
    }
}
