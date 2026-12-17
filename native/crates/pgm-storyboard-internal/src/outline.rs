//! The board as readable text with ids, for a model and for the TUI: frames, then what is in them (cards with title,
//! status, file and the first lines of text; stickies; outlines as lists), the threads about each item with their
//! replies in order, loose items, then the links as `A → B (kind, "label")`. Proposals say `(proposed by …)`. And
//! [`search`]: titles, text, file names, replies, with a snippet per hit.
use crate::model::{Doc, Item, Link};
use serde_json::Value;
use std::collections::BTreeSet;

/// How many lines of a card's text the outline shows.
const TEXT_LINES: usize = 3;
const LINE_CHARS: usize = 160;

/// The board as text. `ids` restricts it to those items (with everything inside them) and the links touching them.
pub fn outline(doc: &Doc, ids: Option<&[String]>) -> String {
    let set: Option<BTreeSet<String>> = ids.filter(|l| !l.is_empty()).map(|l| doc.expand(&l.iter().cloned().collect::<Vec<_>>()).into_iter().collect());
    let shown = |id: &str| set.as_ref().map(|s| s.contains(id)).unwrap_or(true);
    let mut out = String::new();
    let (name, title) = (doc.meta_str("name"), doc.meta_str("title"));
    let head = match (title.is_empty(), name.is_empty()) { (false, false) => format!("Board \"{title}\" ({name})"), (false, true) => format!("Board \"{title}\""), (true, false) => format!("Board {name}"), _ => "Board".to_string() };
    out.push_str(&format!("{head}: {} items, {} links\n", doc.items.len(), doc.links.len()));
    let mut done: BTreeSet<String> = BTreeSet::new();
    let roots: Vec<&Item> = match &set {
        Some(s) => { let mut v: Vec<&Item> = s.iter().filter_map(|id| doc.items.get(id)).filter(|it| it.parent.as_deref().map(|p| !s.contains(p)).unwrap_or(true)).collect(); sort_spatial(&mut v); v }
        None => { let mut v = doc.children(None); sort_spatial(&mut v); v }
    };
    for it in roots { if it.kind == "thread" && thread_about(doc, it).map(|a| shown(&a.id)).unwrap_or(false) { continue; } item_lines(doc, it, 0, &mut out, &mut done, &shown); }
    let mut links: Vec<&Link> = doc.links.values().filter(|l| shown(&l.from.item) || shown(&l.to.item)).collect();
    links.sort_by(|a, b| a.id.cmp(&b.id));
    if !links.is_empty() {
        out.push_str("Links:\n");
        for l in links {
            let label = l.prop_str("label");
            let mut line = format!("  {} {} → {} ({}", l.id, l.from.item, l.to.item, l.kind());
            if !label.is_empty() { line.push_str(&format!(", \"{label}\"")); }
            line.push(')');
            if let Some(g) = &l.ghost { line.push_str(&format!(" (proposed by {})", g.by)); }
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn sort_spatial(v: &mut [&Item]) { v.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal).then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)).then(a.id.cmp(&b.id))); }
fn thread_about<'a>(doc: &'a Doc, t: &Item) -> Option<&'a Item> { doc.items.get(t.prop_str("about")) }
fn clip(s: &str, n: usize) -> String { let t: String = s.chars().take(n).collect(); if s.chars().count() > n { format!("{t}…") } else { t } }

fn item_lines(doc: &Doc, it: &Item, depth: usize, out: &mut String, done: &mut BTreeSet<String>, shown: &dyn Fn(&str) -> bool) {
    if !done.insert(it.id.clone()) { return; }
    let pad = "  ".repeat(depth);
    let title = it.title();
    let mut line = match it.kind.as_str() {
        "frame" => format!("{pad}# {} frame \"{title}\"", it.id),
        "thread" => format!("{pad}> {} thread{}{}", it.id, if it.prop_str("about").is_empty() { String::new() } else { format!(" about {}", it.prop_str("about")) }, if it.prop_str("title").is_empty() { String::new() } else { format!(" \"{}\"", it.prop_str("title")) }),
        "reply" => format!("{pad}· {}{}: {}", it.id, it.by.as_deref().map(|b| format!(" (by {b})")).unwrap_or_default(), clip(&one_line(it.prop_str("text")), LINE_CHARS)),
        "sticky" => format!("{pad}- {} sticky: {}", it.id, clip(&one_line(it.prop_str("text")), LINE_CHARS)),
        "outline" => format!("{pad}- {} outline \"{title}\"", it.id),
        "image" => format!("{pad}- {} image{}{}", it.id, opt(" file: ", it.prop_str("file")), opt(" ", it.prop_str("caption"))),
        _ => {
            let tags: Vec<&str> = it.props.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let status = if it.prop_str("status").is_empty() { String::new() } else { format!(" [{}]", it.prop_str("status")) };
            format!("{pad}- {} {} \"{title}\"{status}{}{}{}{}", it.id, it.kind,
                opt(" file: ", it.prop_str("file")), opt(" url: ", it.prop_str("url")), opt(" owner: ", it.prop_str("owner")), if tags.is_empty() { String::new() } else { format!(" tags: {}", tags.join(", ")) })
        }
    };
    if let Some(g) = &it.ghost { line.push_str(&format!(" (proposed by {})", g.by)); }
    out.push_str(&line);
    out.push('\n');
    if it.kind == "card" {
        let text = it.prop_str("text");
        let first = text.lines().next().map(|l| l.trim().trim_start_matches('#').trim().to_string()).unwrap_or_default();
        for l in text.lines().map(str::trim).filter(|l| !l.is_empty()).filter(|l| !(title == first && l.trim_start_matches('#').trim() == first)).take(TEXT_LINES) {
            out.push_str(&format!("{pad}    {}\n", clip(l, LINE_CHARS)));
        }
    }
    if it.kind == "outline" { outline_items(it.props.get("items"), depth + 2, out); }
    // what is inside (replies by order), then the threads about this item
    let mut kids = doc.children(Some(&it.id)).into_iter().filter(|c| shown(&c.id)).collect::<Vec<_>>();
    if it.kind == "thread" { kids.sort_by(|a, b| order_of(a).partial_cmp(&order_of(b)).unwrap_or(std::cmp::Ordering::Equal).then(a.id.cmp(&b.id))); } else { sort_spatial(&mut kids); }
    for c in kids { if c.kind == "thread" && thread_about(doc, c).map(|a| shown(&a.id)).unwrap_or(false) { continue; } item_lines(doc, c, depth + 1, out, done, shown); }
    let mut threads: Vec<&Item> = doc.items.values().filter(|t| t.kind == "thread" && t.prop_str("about") == it.id && shown(&t.id)).collect();
    threads.sort_by(|a, b| a.id.cmp(&b.id));
    for t in threads { item_lines(doc, t, depth + 1, out, done, shown); }
}

fn order_of(it: &Item) -> f64 { it.props.get("order").and_then(Value::as_f64).unwrap_or(f64::MAX) }
fn opt(prefix: &str, v: &str) -> String { if v.is_empty() { String::new() } else { format!("{prefix}{v}") } }
fn one_line(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

/// An outline's `items` as a nested list (`- [x] done`, `- [ ] open`).
pub fn outline_items(items: Option<&Value>, depth: usize, out: &mut String) {
    let Some(list) = items.and_then(Value::as_array) else { return };
    for i in list {
        let text = i.get("text").and_then(Value::as_str).or_else(|| i.as_str()).unwrap_or("");
        let done = i.get("done").and_then(Value::as_bool).unwrap_or(false);
        out.push_str(&format!("{}- [{}] {}\n", "  ".repeat(depth), if done { "x" } else { " " }, clip(&one_line(text), LINE_CHARS)));
        outline_items(i.get("children"), depth + 1, out);
    }
}

/// One search hit.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Hit { pub id: String, pub kind: String, pub title: String, pub snippet: String }

/// The text of an item people would search: title, text, file, url, caption, owner, tags, outline items.
pub fn searchable(it: &Item) -> String {
    let mut parts: Vec<String> = ["title", "caption", "text", "file", "url", "owner"].iter().map(|k| it.prop_str(k).to_string()).filter(|s| !s.is_empty()).collect();
    if let Some(t) = it.props.get("tags").and_then(Value::as_array) { parts.extend(t.iter().filter_map(Value::as_str).map(str::to_string)); }
    if it.kind == "outline" { let mut s = String::new(); outline_items(it.props.get("items"), 0, &mut s); parts.push(s); }
    parts.join("\n")
}

/// Items whose searchable text holds every word of `q` (case-insensitive), title hits first, each with a snippet
/// around the first match.
pub fn search(doc: &Doc, q: &str) -> Vec<Hit> {
    let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() { return vec![]; }
    let mut hits: Vec<(bool, Hit)> = vec![];
    for it in doc.items.values() {
        let text = searchable(it);
        let lower = text.to_lowercase();
        if !words.iter().all(|w| lower.contains(w.as_str())) { continue; }
        let title = it.title();
        let in_title = words.iter().any(|w| title.to_lowercase().contains(w.as_str()));
        hits.push((in_title, Hit { id: it.id.clone(), kind: it.kind.clone(), title, snippet: snippet(&text, &lower, &words[0]) }));
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    hits.into_iter().map(|h| h.1).collect()
}

/// About 120 characters around the first occurrence of `word` (lower-cased text given for finding it).
fn snippet(text: &str, lower: &str, word: &str) -> String {
    let Some(byte) = lower.find(word) else { return clip(&one_line(text), 120) };
    let chars: Vec<char> = text.chars().collect();
    let at = lower[..byte].chars().count().min(chars.len());
    let start = at.saturating_sub(50);
    let end = (at + word.chars().count() + 70).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    s = one_line(&s);
    if start > 0 { s = format!("…{s}"); }
    if end < chars.len() { s.push('…'); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::normalize;
    use serde_json::json;

    fn board() -> Doc {
        normalize(&json!({ "meta": { "storyboard": { "name": "plan", "title": "The plan" } }, "items": {
            "f1": { "kind": "frame", "x": 0, "y": 0, "w": 600, "h": 400, "props": { "title": "Phase 1" } },
            "c2": { "kind": "card", "x": 20, "y": 40, "w": 240, "h": 160, "parent": "f1", "props": { "title": "Library", "status": "doing", "file": "docs/lib.md", "text": "# Library\nThe Rust crate.\nSecond line.\nThird.\nFourth." } },
            "c3": { "kind": "card", "x": 300, "y": 40, "w": 240, "h": 160, "parent": "f1", "props": { "title": "Web UI", "status": "idea", "tags": ["js"] }, "ghost": { "by": "jcode:deepseek@team", "at": 1 } },
            "t4": { "kind": "thread", "x": 700, "y": 0, "w": 260, "h": 120, "props": { "about": "c2" } },
            "r5": { "kind": "reply", "x": 0, "y": 0, "w": 236, "h": 60, "parent": "t4", "props": { "text": "Second reply", "order": 2 }, "by": "mills" },
            "r6": { "kind": "reply", "x": 0, "y": 0, "w": 236, "h": 60, "parent": "t4", "props": { "text": "First reply", "order": 1 }, "by": "sponge" },
            "s7": { "kind": "sticky", "x": 0, "y": 500, "w": 160, "h": 120, "props": { "text": "remember  the\nlaws" } },
            "o8": { "kind": "outline", "x": 300, "y": 500, "w": 280, "h": 240, "props": { "title": "Todo", "items": [{ "text": "a", "done": true, "children": [{ "text": "b" }] }] } } },
            "links": { "l9": { "from": { "item": "c2", "port": "out" }, "to": { "item": "c3", "port": "in" }, "props": { "kind": "flow", "label": "then" } } } })).unwrap()
    }

    #[test]
    fn the_outline_reads_top_down_with_ids() {
        let text = outline(&board(), None);
        let want = "Board \"The plan\" (plan): 8 items, 1 links\n# f1 frame \"Phase 1\"\n  - c2 card \"Library\" [doing] file: docs/lib.md\n      The Rust crate.\n      Second line.\n      Third.\n    > t4 thread about c2\n      · r6 (by sponge): First reply\n      · r5 (by mills): Second reply\n  - c3 card \"Web UI\" [idea] tags: js (proposed by jcode:deepseek@team)\n- s7 sticky: remember the laws\n- o8 outline \"Todo\"\n    - [x] a\n      - [ ] b\nLinks:\n  l9 c2 → c3 (flow, \"then\")\n";
        assert_eq!(text, want);
        let part = outline(&board(), Some(&["c3".to_string()]));
        assert!(part.contains("- c3 card") && !part.contains("c2 card") && part.contains("l9 c2 → c3"), "{part}");
    }

    #[test]
    fn search_finds_titles_text_files_and_replies() {
        let d = board();
        let ids = |q: &str| search(&d, q).iter().map(|h| h.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("library"), ["c2"]);
        assert_eq!(ids("lib.md"), ["c2"]);
        assert_eq!(ids("reply"), ["r5", "r6"]);
        assert_eq!(ids("rust crate"), ["c2"]);
        assert_eq!(ids("js"), ["c3"]);
        assert!(ids("nothing-here").is_empty());
        let hits = search(&d, "second");
        assert_eq!(hits[0].id, "r5", "a title hit comes first");
        let c2 = hits.iter().find(|h| h.id == "c2").unwrap();
        assert!(c2.snippet.contains("Second line.") && c2.snippet.ends_with("docs/lib.md") && !c2.snippet.contains('\n'), "{}", c2.snippet);
    }
}
