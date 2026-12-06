//! The tool set (contract § 5) as data and one dispatcher, so the hub's Work tools, Jcode PGM's plugin and
//! `jcodepgm mcp serve` wrap the same code: [`tool_specs`] gives every tool's name, description and input schema (MCP
//! shape), [`call_tool`] runs one against a [`Service`] and answers `{ ok: true, ... }` or `{ ok: false, error }`.
//! A model's change (`by` like `jcode:deepseek@team-openrouter`) lands as a proposal when the board's
//! `meta.storyboard.aiProposes` says so (the given default when the board does not say); a person's change lands
//! directly. The tools read the board for its etag and write with it, so they never overwrite a concurrent change.
use crate::model::{kind, prefix_of, Doc};
use crate::service::{is_ai, Reply, Service};
use serde::Serialize;
use serde_json::{json, Map, Value};

/// One tool as MCP lists it.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

fn spec(name: &str, description: &str, props: Value, required: &[&str]) -> ToolSpec {
    ToolSpec { name: name.into(), description: description.into(), input_schema: json!({ "type": "object", "properties": props, "required": required }) }
}
fn s(d: &str) -> Value { json!({ "type": "string", "description": d }) }
fn n(d: &str) -> Value { json!({ "type": "number", "description": d }) }
fn ids(d: &str) -> Value { json!({ "type": "array", "items": { "type": "string" }, "description": d }) }

/// The tools, in the contract's order.
pub fn tool_specs() -> Vec<ToolSpec> {
    let name = s("The board's name (as storyboard_list shows it)");
    vec![
        spec("storyboard_list", "The storyboards of this folder: name, title, how many items and links, when last changed.", json!({}), &[]),
        spec("storyboard_read", "A board as readable text with ids: frames, their cards (title, status, file, first lines), threads and replies, stickies, outlines, then the links. Narrow it to some ids, to one frame, or to the items a search finds.",
            json!({ "name": name, "ids": ids("Only these items (and what is inside them)"), "frame": s("Only this frame's contents"), "q": s("Only the items whose title, text, file or replies hold these words") }), &["name"]),
        spec("storyboard_add", "Add an item: a card (title, text or a file / url), an image (file or url), a frame, a sticky, an outline or a thread. Give x, y, or `near` (an item id: it goes right of or below it); else it goes under everything. A model's addition is a proposal the person accepts.",
            json!({ "name": name, "kind": { "type": "string", "enum": crate::model::KINDS.iter().map(|k| k.id).collect::<Vec<_>>(), "description": "card, image, frame, thread, sticky or outline (a reply: use storyboard_reply)" },
                "title": s("The title (a sticky: its text; an image: its caption)"), "text": s("Markdown text"), "file": s("A file in the folder the card shows, relative path"), "url": s("A web address the card links to"),
                "x": n("Left, in the parent's coordinates"), "y": n("Top"), "parent": s("A frame (or thread) to put it in"), "near": s("An item id to place it next to") }), &["name", "kind"]),
        spec("storyboard_link", "Link two items: flow (then), depends (blocked by), relates, cites (a source), splits (parent to part) or answers; with an optional label.",
            json!({ "name": name, "from": s("The source item id"), "to": s("The target item id"), "kind": { "type": "string", "enum": crate::model::LINK_KINDS.iter().map(|(k, _)| *k).collect::<Vec<_>>(), "description": "The link kind (default flow)" }, "label": s("A short label on the link") }), &["name", "from", "to"]),
        spec("storyboard_reply", "Reply in the thread about an item (the thread is made when there is none): a message with your name on it, in order.",
            json!({ "name": name, "about": s("The item the thread is about"), "text": s("The reply (markdown)") }), &["name", "about", "text"]),
        spec("storyboard_breakdown", "Break an item down into parts: a child card per part, linked from it by `splits`, laid out under it. A model's breakdown is a proposal.",
            json!({ "name": name, "id": s("The item to break down"), "parts": { "type": "array", "items": { "type": "object", "properties": { "title": s("The part's title"), "text": s("Its text") }, "required": ["title"] }, "description": "The parts" } }), &["name", "id", "parts"]),
        spec("storyboard_edit", "Raw commands on the board, applied all or nothing: add, move, place, resize, delete, connect, disconnect, group, ungroup, setProp, align, paste, setLinkProp, reorder, setGhost, attach, accept, reject (the JSON the board UI uses). A model's edit is a proposal.",
            json!({ "name": name, "commands": { "type": "array", "items": { "type": "object" }, "description": "The commands, each { type, ... }" } }), &["name", "commands"]),
        spec("storyboard_accept", "Accept proposals (ghost items and links) by id: they become part of the board. A person's call.", json!({ "name": name, "ids": ids("The proposed items and links") }), &["name", "ids"]),
        spec("storyboard_search", "Find items by words in their title, text, file name, tags or replies: id, kind, title and a snippet each.", json!({ "name": name, "q": s("The words to look for") }), &["name", "q"]),
        spec("storyboard_export", "Export: `workflow` turns the flow links into a Hyper Workflow document (cards as prompt nodes); `markdown` writes a frame, a card or an outline (or the whole board) as markdown.",
            json!({ "name": name, "what": { "type": "string", "enum": ["workflow", "markdown"] }, "ids": ids("The items to take (workflow: a region; markdown: the one frame / card / outline)") }), &["name", "what"]),
        spec("storyboard_files", "The folder's files a card can show (markdown, text, code, image, pdf, other), skipping .git, node_modules, target and .storyboard; `q` filters by path words.", json!({ "q": s("Words of the path"), "limit": n("At most this many (default 200)") }), &[]),
        spec("storyboard_file", "Read a file of the folder (text as text; an image or pdf as base64 with its mime).", json!({ "path": s("The path relative to the folder") }), &["path"]),
    ]
}

/// A reply as a tool answer: `{ ok: true, ... }` (bytes: `text` or `base64` with `mime` and `size`) or `{ ok: false, error, status, ... }`.
pub fn reply_value(r: Reply) -> Value {
    match r {
        Reply::Json(status, mut v) => {
            let o = v.as_object_mut().map(std::mem::take).unwrap_or_else(|| { let mut m = Map::new(); m.insert("result".into(), v.clone()); m });
            let mut out = Map::new();
            out.insert("ok".into(), Value::Bool((200..300).contains(&status)));
            if !(200..300).contains(&status) { out.insert("status".into(), json!(status)); if !o.contains_key("error") { out.insert("error".into(), Value::String(format!("the request failed with status {status}"))); } }
            for (k, v) in o { out.insert(k, v); }
            Value::Object(out)
        }
        Reply::Bytes { status, mime, bytes, .. } => {
            let mut out = json!({ "ok": (200..300).contains(&status), "mime": mime, "size": bytes.len() });
            if mime.starts_with("text/") { out["text"] = Value::String(String::from_utf8_lossy(&bytes).into_owned()); } else { out["base64"] = Value::String(pgm_core_internal::b64(&bytes)); }
            out
        }
    }
}

fn fail(msg: impl Into<String>) -> Value { json!({ "ok": false, "error": msg.into() }) }
fn str_arg(args: &Value, key: &str) -> String { args.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string() }
fn need(args: &Value, key: &str) -> Result<String, Value> { let v = str_arg(args, key); if v.is_empty() { Err(fail(format!("`{key}` is required"))) } else { Ok(v) } }
fn ids_arg(args: &Value, key: &str) -> Vec<String> {
    match args.get(key) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        Some(Value::String(s)) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        _ => vec![],
    }
}
fn query(pairs: &[(&str, &str)]) -> String { pairs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", pgm_core_internal::text::urlencode(v))).collect::<Vec<_>>().join("&") }
fn get(svc: &Service, path: &str, q: &str, by: &str) -> Value { reply_value(svc.handle("GET", path, q, b"", by)) }
fn post(svc: &Service, path: &str, body: Value, by: &str) -> Value { reply_value(svc.handle("POST", path, "", body.to_string().as_bytes(), by)) }

/// The board, its etag and whether this caller's changes are proposals.
fn open(svc: &Service, name: &str, by: &str, ai_proposes_default: bool) -> Result<(Doc, String, bool), Value> {
    let (doc, etag) = svc.read(name).map_err(|e| json!({ "ok": false, "error": e.to_string(), "status": if e.code() == 502 { 500 } else { e.code() } }))?;
    let proposal = is_ai(by) && doc.ai_proposes(ai_proposes_default);
    Ok((doc, etag, proposal))
}

/// Writes commands as this caller (a proposal or a direct change) and answers `{ ok, etag, proposed, ... }`.
fn edit(svc: &Service, name: &str, etag: &str, cmds: Vec<Value>, by: &str, proposal: bool, extra: Map<String, Value>) -> Value {
    let route = if proposal { "board/propose" } else { "board/apply" };
    let mut r = post(svc, route, json!({ "name": name, "etag": etag, "commands": cmds, "by": by }), by);
    if r["ok"] == true { if let Some(o) = r.as_object_mut() { o.insert("proposed".into(), Value::Bool(proposal)); for (k, v) in extra { o.insert(k, v); } } }
    r
}

/// Runs one tool. `by` is the caller (`sponge`, or `jcode:deepseek@team-openrouter` for a model); `ai_proposes_default`
/// is what counts when the board's meta does not say whether a model's change is a proposal (the contract: true).
pub fn call_tool(svc: &Service, name: &str, args: &Value, by: &str, ai_proposes_default: bool) -> Value {
    let by = by.trim();
    match name {
        "storyboard_list" => get(svc, "boards", "", by),
        "storyboard_read" => (|| {
            let board = need(args, "name")?;
            let mut ids = ids_arg(args, "ids");
            let frame = str_arg(args, "frame");
            if !frame.is_empty() { ids.push(frame); }
            let q = str_arg(args, "q");
            let mut hits = Value::Null;
            if !q.is_empty() {
                let r = get(svc, "search", &query(&[("name", &board), ("q", &q)]), by);
                if r["ok"] != true { return Ok(r); }
                let found: Vec<String> = r["hits"].as_array().map(|a| a.iter().filter_map(|h| h["id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
                if found.is_empty() { return Ok(json!({ "ok": true, "text": format!("Nothing on the board {board} matches \"{q}\"."), "hits": [] })); }
                ids.extend(found);
                hits = r["hits"].clone();
            }
            let mut r = get(svc, "outline", &query(&[("name", &board), ("ids", &ids.join(","))]), by);
            if !hits.is_null() { r["hits"] = hits; }
            Ok(r)
        })().unwrap_or_else(|e| e),
        "storyboard_add" => (|| {
            let board = need(args, "name")?;
            let kind_id = need(args, "kind")?;
            let k = kind(&kind_id).ok_or_else(|| fail(format!("unknown item kind: {kind_id} (card, image, frame, thread, sticky, outline)")))?;
            if k.id == "reply" { return Err(fail("a reply is added with storyboard_reply")); }
            let (doc, etag, proposal) = open(svc, &board, by, ai_proposes_default)?;
            let mut props = Map::new();
            let (title, text, file, url) = (str_arg(args, "title"), str_arg(args, "text"), str_arg(args, "file"), str_arg(args, "url"));
            match k.id {
                "sticky" => { let t = if text.is_empty() { title.clone() } else { text.clone() }; if !t.is_empty() { props.insert("text".into(), Value::String(t)); } }
                "image" => { if !title.is_empty() { props.insert("caption".into(), Value::String(title.clone())); } }
                _ => { if !title.is_empty() { props.insert("title".into(), Value::String(title.clone())); } if !text.is_empty() { props.insert("text".into(), Value::String(text.clone())); } }
            }
            if !file.is_empty() { props.insert("file".into(), Value::String(file)); }
            if !url.is_empty() { props.insert("url".into(), Value::String(url)); }
            let parent = str_arg(args, "parent");
            let near = str_arg(args, "near");
            let (x, y) = match (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64)) {
                (Some(x), Some(y)) => (x, y),
                _ if !near.is_empty() => crate::layout::near(&doc, &near, k.size).ok_or_else(|| fail(format!("no such item: {near}")))?,
                _ => crate::layout::free_spot(&doc, if parent.is_empty() { None } else { Some(&parent) }, k.size),
            };
            let parent = if !parent.is_empty() { Some(parent) } else if !near.is_empty() { doc.items.get(&near).and_then(|i| i.parent.clone()) } else { None };
            let id = doc.clone().next_id(prefix_of(k.id));
            let cmd = json!({ "type": "add", "kind": k.id, "id": id, "x": x, "y": y, "parent": parent, "props": props });
            let mut extra = Map::new();
            extra.insert("id".into(), Value::String(id));
            Ok(edit(svc, &board, &etag, vec![cmd], by, proposal, extra))
        })().unwrap_or_else(|e| e),
        "storyboard_link" => (|| {
            let board = need(args, "name")?;
            let (from, to) = (need(args, "from")?, need(args, "to")?);
            let (doc, etag, proposal) = open(svc, &board, by, ai_proposes_default)?;
            let link_kind = { let k = str_arg(args, "kind"); if k.is_empty() { "flow".to_string() } else { k } };
            let mut props = json!({ "kind": link_kind });
            let label = str_arg(args, "label");
            if !label.is_empty() { props["label"] = Value::String(label); }
            let id = doc.clone().next_id("l");
            let mut extra = Map::new();
            extra.insert("id".into(), Value::String(id.clone()));
            Ok(edit(svc, &board, &etag, vec![json!({ "type": "connect", "id": id, "from": from, "to": to, "props": props })], by, proposal, extra))
        })().unwrap_or_else(|e| e),
        "storyboard_reply" => (|| {
            let board = need(args, "name")?;
            let (about, text) = (need(args, "about")?, need(args, "text")?);
            let (doc, etag, proposal) = open(svc, &board, by, ai_proposes_default)?;
            let item = doc.items.get(&about).ok_or_else(|| fail(format!("no such item: {about}")))?;
            let mut probe = doc.clone();
            let mut cmds = vec![];
            let (thread_id, n) = match doc.items.values().find(|t| t.kind == "thread" && t.prop_str("about") == about) {
                Some(t) => (t.id.clone(), doc.children(Some(&t.id)).len()),
                None => {
                    let tk = kind("thread").ok_or_else(|| fail("unknown item kind: thread"))?;
                    let (x, y) = crate::layout::near(&doc, &about, tk.size).unwrap_or((item.x + item.w + crate::layout::GAP, item.y));
                    let tid = probe.next_id(tk.prefix);
                    cmds.push(json!({ "type": "add", "kind": "thread", "id": tid, "x": x, "y": y, "parent": item.parent, "props": { "about": about } }));
                    (tid, 0)
                }
            };
            let rk = kind("reply").ok_or_else(|| fail("unknown item kind: reply"))?;
            let rid = probe.next_id(rk.prefix);
            let order = doc.children(Some(&thread_id)).iter().filter_map(|r| r.props.get("order").and_then(Value::as_f64)).fold(0.0, f64::max) + 1.0;
            let row = 12.0 + n as f64 * (rk.size.1 + 8.0);
            cmds.push(json!({ "type": "add", "kind": "reply", "id": rid, "x": 12, "y": row, "parent": thread_id, "props": { "text": text, "order": order } }));
            let want_h = row + rk.size.1 + 12.0;
            if let Some(t) = doc.items.get(&thread_id) { if t.h < want_h { cmds.push(json!({ "type": "resize", "id": thread_id, "h": want_h })); } } else { cmds.push(json!({ "type": "resize", "id": thread_id, "h": want_h.max(kind("thread").map(|k| k.min_size.1).unwrap_or(60.0)) })); }
            let mut extra = Map::new();
            extra.insert("id".into(), Value::String(rid));
            extra.insert("thread".into(), Value::String(thread_id));
            Ok(edit(svc, &board, &etag, cmds, by, proposal, extra))
        })().unwrap_or_else(|e| e),
        "storyboard_breakdown" => (|| {
            let board = need(args, "name")?;
            let id = need(args, "id")?;
            let (_, etag, proposal) = open(svc, &board, by, ai_proposes_default)?;
            let parts = args.get("parts").cloned().unwrap_or(json!([]));
            let mut r = post(svc, "breakdown", json!({ "name": board, "etag": etag, "id": id, "parts": parts, "by": by, "propose": proposal }), by);
            if r["ok"] == true { r["proposed"] = Value::Bool(proposal); }
            Ok(r)
        })().unwrap_or_else(|e| e),
        "storyboard_edit" => (|| {
            let board = need(args, "name")?;
            let cmds = args.get("commands").and_then(Value::as_array).cloned().ok_or_else(|| fail("`commands` must be a list of commands"))?;
            let (_, etag, proposal) = open(svc, &board, by, ai_proposes_default)?;
            Ok(edit(svc, &board, &etag, cmds, by, proposal, Map::new()))
        })().unwrap_or_else(|e| e),
        "storyboard_accept" => (|| {
            let board = need(args, "name")?;
            let ids = ids_arg(args, "ids");
            if ids.is_empty() { return Err(fail("`ids` is required: the proposals to accept")); }
            let (_, etag, _) = open(svc, &board, by, ai_proposes_default)?;
            Ok(post(svc, "board/accept", json!({ "name": board, "etag": etag, "ids": ids }), by))
        })().unwrap_or_else(|e| e),
        "storyboard_search" => (|| { let board = need(args, "name")?; let q = need(args, "q")?; Ok(get(svc, "search", &query(&[("name", &board), ("q", &q)]), by)) })().unwrap_or_else(|e| e),
        "storyboard_export" => (|| {
            let board = need(args, "name")?;
            let ids = ids_arg(args, "ids");
            match str_arg(args, "what").as_str() {
                "workflow" => Ok(post(svc, "export/workflow", json!({ "name": board, "ids": ids }), by)),
                "markdown" => Ok(post(svc, "export/markdown", json!({ "name": board, "id": ids.first().cloned().unwrap_or_default() }), by)),
                other => Err(fail(format!("`what` must be workflow or markdown, not \"{other}\""))),
            }
        })().unwrap_or_else(|e| e),
        "storyboard_files" => { let limit = args.get("limit").and_then(Value::as_f64).map(|l| (l as i64).to_string()).unwrap_or_default(); get(svc, "files", &query(&[("q", &str_arg(args, "q")), ("limit", &limit)]), by) }
        "storyboard_file" => (|| { let path = need(args, "path")?; Ok(get(svc, "file", &query(&[("path", &path)]), by)) })().unwrap_or_else(|e| e),
        other => fail(format!("no such tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> Service {
        let d = std::env::temp_dir().join(format!("pgm-storyboard-tools-{}-{}", std::process::id(), pgm_core_internal::now_ms()));
        std::fs::create_dir_all(&d).unwrap();
        let s = Service::new(d);
        s.handle("POST", "boards/new", "", br#"{ "name": "b", "title": "B" }"#, "sponge");
        s
    }

    #[test]
    fn the_specs_cover_the_contract() {
        let names: Vec<String> = tool_specs().iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, ["storyboard_list", "storyboard_read", "storyboard_add", "storyboard_link", "storyboard_reply", "storyboard_breakdown", "storyboard_edit", "storyboard_accept", "storyboard_search", "storyboard_export", "storyboard_files", "storyboard_file"]);
        for t in tool_specs() { assert!(t.input_schema["type"] == "object" && !t.description.is_empty(), "{}", t.name); }
        assert_eq!(serde_json::to_value(&tool_specs()[0]).unwrap()["inputSchema"]["type"], "object");
    }

    #[test]
    fn a_person_edits_and_a_model_proposes() {
        let s = svc();
        let r = call_tool(&s, "storyboard_add", &json!({ "name": "b", "kind": "card", "title": "Idea", "text": "Try it" }), "sponge", true);
        assert_eq!((r["ok"].as_bool(), r["id"].as_str(), r["proposed"].as_bool()), (Some(true), Some("c1"), Some(false)), "{r}");
        let r = call_tool(&s, "storyboard_add", &json!({ "name": "b", "kind": "card", "title": "Part", "near": "c1" }), "jcode:deepseek@team", true);
        assert_eq!((r["id"].as_str(), r["proposed"].as_bool()), (Some("c2"), Some(true)), "{r}");
        let doc = s.read("b").unwrap().0;
        assert_eq!((doc.items["c2"].x, doc.items["c2"].y), (264.0, 0.0), "placed right of c1");
        assert_eq!(doc.items["c2"].ghost.as_ref().map(|g| g.by.as_str()), Some("jcode:deepseek@team"));
        let r = call_tool(&s, "storyboard_link", &json!({ "name": "b", "from": "c1", "to": "c2", "kind": "splits", "label": "part" }), "jcode:deepseek@team", false);
        assert_eq!((r["id"].as_str(), r["proposed"].as_bool()), (Some("l3"), Some(true)), "the board's default (true) wins over the host's: {r}");
        let r = call_tool(&s, "storyboard_reply", &json!({ "name": "b", "about": "c1", "text": "Looks good" }), "mills", true);
        assert_eq!((r["thread"].as_str(), r["id"].as_str()), (Some("t4"), Some("r5")), "{r}");
        let r = call_tool(&s, "storyboard_reply", &json!({ "name": "b", "about": "c1", "text": "Agreed" }), "sponge", true);
        assert_eq!(r["id"], "r6");
        let doc = s.read("b").unwrap().0;
        assert_eq!(doc.items["r6"].props["order"], 2);
        assert_eq!(doc.items["r6"].by.as_deref(), Some("sponge"));
        let r = call_tool(&s, "storyboard_accept", &json!({ "name": "b", "ids": ["c2", "l3"] }), "sponge", true);
        assert_eq!(r["ok"], true, "{r}");
        let text = call_tool(&s, "storyboard_read", &json!({ "name": "b", "q": "agreed" }), "sponge", true);
        assert!(text["text"].as_str().unwrap().contains("r6 (by sponge): Agreed"), "{text}");
        assert!(!text["text"].as_str().unwrap().contains("Part"), "a search narrows the outline: {text}");
        let r = call_tool(&s, "storyboard_breakdown", &json!({ "name": "b", "id": "c2", "parts": ["One", "Two"] }), "jcode:x@y", true);
        assert_eq!((r["ok"].as_bool(), r["proposed"].as_bool(), r["ids"].as_array().map(Vec::len)), (Some(true), Some(true), Some(2)), "{r}");
        let r = call_tool(&s, "storyboard_export", &json!({ "name": "b", "what": "markdown", "ids": ["c1"] }), "sponge", true);
        assert!(r["text"].as_str().unwrap().starts_with("# Idea"));
        let r = call_tool(&s, "storyboard_edit", &json!({ "name": "b", "commands": [{ "type": "delete", "ids": ["zz"] }] }), "sponge", true);
        assert_eq!((r["ok"].as_bool(), r["error"].as_str(), r["status"].as_u64()), (Some(false), Some("no such item: zz"), Some(400)));
        assert_eq!(call_tool(&s, "storyboard_nope", &json!({}), "sponge", true)["error"], "no such tool: storyboard_nope");
        assert_eq!(call_tool(&s, "storyboard_read", &json!({}), "sponge", true)["error"], "`name` is required");
        assert_eq!(call_tool(&s, "storyboard_list", &json!({}), "sponge", true)["boards"][0]["name"], "b");
        s.handle("POST", "file", "", br#"{ "path": "a.md", "text": "hi" }"#, "sponge");
        assert_eq!(call_tool(&s, "storyboard_file", &json!({ "path": "a.md" }), "sponge", true)["text"], "hi");
        assert_eq!(call_tool(&s, "storyboard_files", &json!({}), "sponge", true)["files"][0]["path"], "a.md");
        let _ = std::fs::remove_dir_all(&s.root);
    }
}
