//! Export: the board's `flow` links as a Hyper Workflow document (`pgm-workflow-internal`), a frame, a card or an
//! outline as markdown.
//!
//! Workflow: every card becomes a `prompt` node (label = title; config `user` = its text, else "Read <file>" / "See
//! <url>", else its title), a sticky, image or outline a `note` node (config `text`); a `flow` link between two prompts
//! is a wire `a.text → b.in`. Prompts with no incoming flow are fed by `start.inputs`, prompts with no outgoing flow
//! feed `end.result`, so the draft validates and can be run after a person fills the prompts in. Links that touch a
//! note are not wires (a note has no ports); frames and threads are left out. With `ids` only those items are taken,
//! else every item that takes part in a flow link (every card when there is no flow link at all).
use crate::model::{Doc, Item};
use pgm_workflow_internal::{Document, Edge, Node};
use serde_json::{json, Number, Value};
use std::collections::BTreeSet;

/// The flow among `ids` (or the whole board) as a workflow document named `<name>-flow`.
pub fn to_workflow(doc: &Doc, ids: Option<&[String]>, name: &str) -> Document {
    let chosen: BTreeSet<String> = match ids.filter(|l| !l.is_empty()) {
        Some(ids) => doc.expand(&ids.to_vec()).into_iter().collect(),
        None => {
            let in_flow: BTreeSet<String> = doc.links.values().filter(|l| l.kind() == "flow").flat_map(|l| [l.from.item.clone(), l.to.item.clone()]).collect();
            if in_flow.is_empty() { doc.items.values().filter(|i| i.kind == "card").map(|i| i.id.clone()).collect() } else { in_flow }
        }
    };
    let title = { let t = doc.meta_str("title"); if t.is_empty() { name.to_string() } else { t } };
    let mut w = Document::new(&format!("{name}-flow"), &format!("{name}-flow"));
    w.title = Some(format!("{title} (flow)"));
    w.description = Some(format!("Exported from the storyboard {name}."));
    let mut items: Vec<&Item> = chosen.iter().filter_map(|id| doc.items.get(id)).filter(|i| !matches!(i.kind.as_str(), "frame" | "thread" | "reply")).collect();
    items.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal).then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)));
    let pos = |x: f64, y: f64| Some(vec![Number::from(x.round() as i64), Number::from(y.round() as i64)]);
    let (mut min_x, mut max_x, mut mid_y) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
    let mut prompts: BTreeSet<String> = BTreeSet::new();
    for it in &items {
        let (x, y) = doc.abs_pos(&it.id);
        min_x = min_x.min(x); max_x = max_x.max(x + it.w); mid_y += y;
        let mut n = if it.kind == "card" {
            prompts.insert(it.id.clone());
            let user = { let t = it.prop_str("text").trim(); if !t.is_empty() { t.to_string() } else if !it.prop_str("file").is_empty() { format!("Read {}", it.prop_str("file")) } else if !it.prop_str("url").is_empty() { format!("See {}", it.prop_str("url")) } else { it.title() } };
            Node::new(&it.id, "prompt").with_config(json!({ "user": user }))
        } else {
            let text = match it.kind.as_str() { "image" => format!("image: {}{}", it.prop_str("file"), if it.prop_str("caption").is_empty() { String::new() } else { format!(" ({})", it.prop_str("caption")) }), "outline" => { let mut s = String::new(); crate::outline::outline_items(it.props.get("items"), 0, &mut s); format!("{}\n{s}", it.title()) } _ => it.prop_str("text").to_string() };
            Node::new(&it.id, "note").with_config(json!({ "text": text }))
        };
        let label = it.title();
        if !label.is_empty() { n.label = Some(label); }
        n.pos = pos(x, y);
        w.nodes.push(n);
    }
    if !items.is_empty() { mid_y /= items.len() as f64; } else { min_x = 0.0; max_x = 0.0; }
    let mut has_in: BTreeSet<String> = BTreeSet::new();
    let mut has_out: BTreeSet<String> = BTreeSet::new();
    let mut n = 0;
    for l in doc.links.values().filter(|l| l.kind() == "flow" && prompts.contains(&l.from.item) && prompts.contains(&l.to.item)) {
        n += 1;
        let mut e = Edge::new(&format!("e{n}"), &format!("{}.text", l.from.item), &format!("{}.in", l.to.item));
        if !l.prop_str("label").is_empty() { e.extra.insert("label".into(), Value::String(l.prop_str("label").to_string())); }
        w.edges.push(e);
        has_out.insert(l.from.item.clone()); has_in.insert(l.to.item.clone());
    }
    let mut start = Node::new("start", "start");
    start.pos = pos(min_x - 200.0, mid_y);
    let mut end = Node::new("end", "end");
    end.pos = pos(max_x + 200.0, mid_y);
    w.nodes.insert(0, start);
    w.nodes.push(end);
    for p in &prompts {
        if !has_in.contains(p) { n += 1; w.edges.push(Edge::new(&format!("e{n}"), "start.inputs", &format!("{p}.in"))); }
        if !has_out.contains(p) { n += 1; w.edges.push(Edge::new(&format!("e{n}"), &format!("{p}.json"), "end.result")); }
    }
    w
}

/// A frame (its items in reading order, nested frames as deeper headings, threads as quotes), a card, an outline (a
/// task list) or, with no id, the whole board as markdown. Err: no such item.
pub fn to_markdown(doc: &Doc, id: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    match id.filter(|s| !s.is_empty()) {
        Some(id) => { let it = doc.items.get(id).ok_or_else(|| format!("no such item: {id}"))?; item_md(doc, it, 1, &mut out); }
        None => {
            let title = doc.meta_str("title");
            out.push_str(&format!("# {}\n\n", if title.is_empty() { doc.meta_str("name") } else { title }));
            let mut tops = doc.children(None);
            tops.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal).then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)));
            for it in tops { if it.kind == "thread" && doc.items.contains_key(it.prop_str("about")) { continue; } item_md(doc, it, 2, &mut out); }
        }
    }
    Ok(out.trim_end().to_string() + "\n")
}

fn item_md(doc: &Doc, it: &Item, level: usize, out: &mut String) {
    let h = "#".repeat(level.min(6));
    let title = it.title();
    match it.kind.as_str() {
        "frame" => {
            out.push_str(&format!("{h} {}\n\n", if title.is_empty() { it.id.clone() } else { title }));
            let mut kids = doc.children(Some(&it.id));
            kids.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal).then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)));
            for c in kids { if c.kind == "thread" && doc.items.contains_key(c.prop_str("about")) { continue; } item_md(doc, c, level + 1, out); }
        }
        "card" => {
            out.push_str(&format!("{h} {}\n\n", if title.is_empty() { it.id.clone() } else { title.clone() }));
            let mut meta: Vec<String> = vec![];
            for (k, label) in [("status", "status"), ("owner", "owner"), ("file", "file"), ("url", "link")] { if !it.prop_str(k).is_empty() { meta.push(format!("{label}: {}", it.prop_str(k))); } }
            if let Some(t) = it.props.get("tags").and_then(Value::as_array).filter(|a| !a.is_empty()) { meta.push(format!("tags: {}", t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))); }
            if !meta.is_empty() { out.push_str(&format!("*{}*\n\n", meta.join(" · "))); }
            let text = it.prop_str("text").trim();
            let first = text.lines().next().map(|l| l.trim().trim_start_matches('#').trim()).unwrap_or("");
            let body = if !first.is_empty() && first == title && text.lines().next().map(|l| l.trim_start().starts_with('#')).unwrap_or(false) { text.lines().skip(1).collect::<Vec<_>>().join("\n") } else { text.to_string() };
            if !body.trim().is_empty() { out.push_str(body.trim()); out.push_str("\n\n"); }
            threads_md(doc, it, out);
        }
        "sticky" => { out.push_str(&format!("> {}\n\n", it.prop_str("text").trim().replace('\n', "\n> "))); }
        "image" => { out.push_str(&format!("![{}]({})\n\n", it.prop_str("caption"), if it.prop_str("file").is_empty() { it.prop_str("url") } else { it.prop_str("file") })); }
        "outline" => {
            if !title.is_empty() { out.push_str(&format!("{h} {title}\n\n")); }
            let mut s = String::new();
            crate::outline::outline_items(it.props.get("items"), 0, &mut s);
            out.push_str(&s); out.push('\n');
        }
        "thread" => { thread_md(doc, it, out); }
        "reply" => { out.push_str(&format!("> **{}**: {}\n\n", it.by.as_deref().unwrap_or("reply"), it.prop_str("text").trim().replace('\n', "\n> "))); }
        _ => {}
    }
}

fn threads_md(doc: &Doc, about: &Item, out: &mut String) {
    let mut threads: Vec<&Item> = doc.items.values().filter(|t| t.kind == "thread" && t.prop_str("about") == about.id).collect();
    threads.sort_by(|a, b| a.id.cmp(&b.id));
    for t in threads { thread_md(doc, t, out); }
}

fn thread_md(doc: &Doc, t: &Item, out: &mut String) {
    let mut replies = doc.children(Some(&t.id));
    replies.sort_by(|a, b| a.props.get("order").and_then(Value::as_f64).unwrap_or(f64::MAX).partial_cmp(&b.props.get("order").and_then(Value::as_f64).unwrap_or(f64::MAX)).unwrap_or(std::cmp::Ordering::Equal).then(a.id.cmp(&b.id)));
    if replies.is_empty() { return; }
    if !t.prop_str("title").is_empty() { out.push_str(&format!("**{}**\n\n", t.prop_str("title"))); }
    for r in replies { out.push_str(&format!("> **{}**: {}\n>\n", r.by.as_deref().unwrap_or("reply"), r.prop_str("text").trim().replace('\n', "\n> "))); }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::normalize;
    use pgm_workflow_internal::{validate, DefaultRegistry, Options};
    use serde_json::json;

    fn board() -> Doc {
        normalize(&json!({ "meta": { "storyboard": { "name": "plan", "title": "The plan" } }, "items": {
            "f1": { "kind": "frame", "x": 0, "y": 0, "w": 900, "h": 400, "props": { "title": "Phase 1" } },
            "c2": { "kind": "card", "x": 20, "y": 40, "w": 240, "h": 160, "parent": "f1", "props": { "title": "Gather", "text": "# Gather\nCollect the notes.", "status": "doing" } },
            "c3": { "kind": "card", "x": 300, "y": 40, "w": 240, "h": 160, "parent": "f1", "props": { "title": "Write", "file": "docs/draft.md" } },
            "c4": { "kind": "card", "x": 600, "y": 40, "w": 240, "h": 160, "parent": "f1", "props": { "title": "Review" } },
            "s5": { "kind": "sticky", "x": 20, "y": 250, "w": 160, "h": 120, "parent": "f1", "props": { "text": "keep it short" } },
            "t6": { "kind": "thread", "x": 1000, "y": 0, "w": 260, "h": 120, "props": { "about": "c2" } },
            "r7": { "kind": "reply", "x": 0, "y": 0, "w": 236, "h": 60, "parent": "t6", "props": { "text": "Start Monday", "order": 1 }, "by": "sponge" } },
            "links": { "l8": { "from": { "item": "c2", "port": "out" }, "to": { "item": "c3", "port": "in" }, "props": { "kind": "flow", "label": "then" } },
                       "l9": { "from": { "item": "c3", "port": "out" }, "to": { "item": "c4", "port": "in" }, "props": { "kind": "flow" } },
                       "l10": { "from": { "item": "s5", "port": "out" }, "to": { "item": "c4", "port": "in" }, "props": { "kind": "relates" } } } })).unwrap()
    }

    #[test]
    fn the_flow_becomes_a_valid_workflow() {
        let w = to_workflow(&board(), None, "plan");
        assert_eq!(w.nodes.iter().map(|n| format!("{}:{}", n.id, n.kind)).collect::<Vec<_>>(), ["start:start", "c2:prompt", "c3:prompt", "c4:prompt", "end:end"]);
        assert_eq!(w.edges.iter().map(|e| format!("{}>{}", e.from, e.to)).collect::<Vec<_>>(), ["c2.text>c3.in", "c3.text>c4.in", "start.inputs>c2.in", "c4.json>end.result"]);
        assert_eq!(w.node("c3").unwrap().cfg_str("user"), Some("Read docs/draft.md"));
        assert_eq!(w.edges[0].extra["label"], "then");
        let reg = DefaultRegistry::new();
        let r = validate(&w, &Options::new(&reg));
        assert!(r.is_valid(), "{:?}", r.errors().collect::<Vec<_>>());
        let part = to_workflow(&board(), Some(&["f1".into()]), "plan");
        assert!(part.nodes.iter().any(|n| n.id == "s5" && n.kind == "note"), "a chosen sticky is a note");
        assert!(validate(&part, &Options::new(&reg)).is_valid());
    }

    #[test]
    fn a_frame_becomes_markdown_in_reading_order() {
        let md = to_markdown(&board(), Some("f1")).unwrap();
        let want = "# Phase 1\n\n## Gather\n\n*status: doing*\n\nCollect the notes.\n\n> **sponge**: Start Monday\n>\n\n## Write\n\n*file: docs/draft.md*\n\n## Review\n\n> keep it short\n";
        assert_eq!(md, want);
        assert_eq!(to_markdown(&board(), Some("zz")).unwrap_err(), "no such item: zz");
        assert!(to_markdown(&board(), None).unwrap().starts_with("# The plan\n\n## Phase 1\n"));
    }
}
