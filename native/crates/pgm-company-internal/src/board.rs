//! The storyboard as the company's view (spec decision 8): [`sync`] writes `.storyboard/company.board.json` over the
//! same folder through `pgm_storyboard_internal`: a frame per goal (titled with the goal), a card per issue inside its
//! goal's frame (title, the description as text, the status mapped to the card's, the assignee as owner, the issue id
//! as `task`, the labels and the status as tags), `splits` links from a parent issue's card to its children's and
//! `depends` links from a blocked issue's card to its blockers'. Cards and frames are matched across syncs by their
//! `task` prop, so a card someone moved keeps its place; new ones take the storyboard's own free spots. One way: the
//! company is the truth of status; the board is where you look and talk.
use crate::model::board_status;
use crate::prompt::trim;
use crate::service::Service;
use pgm_core_internal::{now_ms, Error, Result};
use pgm_storyboard_internal::model::{kind, Doc, Item};
use pgm_storyboard_internal::ops::{self, Stamp};
use pgm_storyboard_internal::{file, layout};
use serde_json::{json, Value};

/// The storyboard's name.
pub const BOARD: &str = "company";
/// Who the sync stamps on what it writes.
pub const BY: &str = "company";

fn find<'a>(doc: &'a Doc, kind_id: &str, task: &str) -> Option<&'a Item> { doc.items.values().find(|i| i.kind == kind_id && i.prop_str("task") == task) }
fn problem(p: pgm_storyboard_internal::model::Problem) -> Error { Error::status(500, format!("the company board could not be written: {p}")) }
fn apply(root: &std::path::Path, doc: &Doc, cmds: &[Value], stamp: &Stamp) -> Result<Doc> {
    if cmds.is_empty() { return Ok(doc.clone()); }
    let d = ops::apply_by(doc, cmds, Some(stamp)).map_err(problem)?.renormalized();
    file::write_board(root, BOARD, &d)?;
    Ok(d)
}
fn summary(doc: &Doc) -> Value {
    json!({ "name": BOARD, "etag": pgm_storyboard_internal::etag(doc), "cards": doc.items.values().filter(|i| i.kind == "card" && !i.prop_str("task").is_empty()).count(), "frames": doc.items.values().filter(|i| i.kind == "frame").count() })
}

/// The board as it is (`{ name, etag, cards, frames }`), written first when there is none yet.
pub fn current(svc: &Service) -> Result<Value> {
    match file::read_board(&svc.root, BOARD) { Ok(d) => Ok(summary(&d)), Err(e) if e.code() == 404 => sync(svc), Err(e) => Err(e) }
}

/// Writes or updates the board from the company's issues: `{ name, etag, cards, frames }`.
pub fn sync(svc: &Service) -> Result<Value> {
    let s = svc.store();
    let c = s.company().ok_or_else(|| Error::status(404, "there is no company here yet"))?;
    let now = now_ms();
    let mut doc = match file::read_board(&svc.root, BOARD) {
        Ok(d) => d,
        Err(e) if e.code() == 404 => { let d = Doc::new(BOARD, &format!("{} · company", c["name"].as_str().unwrap_or("Company")), BY, now).renormalized(); file::write_board(&svc.root, BOARD, &d)?; d }
        Err(e) => return Err(e),
    };
    let stamp = Stamp::new(BY, now);
    let issues = s.issues();
    let frame_size = kind("frame").map(|k| k.size).unwrap_or((480.0, 320.0));
    let card_size = kind("card").map(|k| k.size).unwrap_or((240.0, 160.0));

    // 1. a frame per goal
    let mut cmds = vec![];
    let mut probe = doc.clone();
    for g in issues.iter().filter(|i| i["kind"] == "goal") {
        let (id, title) = (g["id"].as_str().unwrap_or(""), g["title"].as_str().unwrap_or(""));
        match find(&doc, "frame", id) {
            Some(f) => { if f.prop_str("title") != title { cmds.push(json!({ "type": "setProp", "ids": [f.id], "props": { "title": title } })); } }
            None => {
                let (x, y) = layout::free_spot(&probe, None, frame_size);
                let fid = probe.next_id("f");
                let cmd = json!({ "type": "add", "kind": "frame", "id": fid, "x": x, "y": y, "props": { "title": title, "task": id } });
                probe = ops::apply(&probe, std::slice::from_ref(&cmd)).map_err(problem)?;
                cmds.push(cmd);
            }
        }
    }
    doc = apply(&svc.root, &doc, &cmds, &stamp)?;

    // 2. a card per issue, inside its goal's frame
    let mut cmds = vec![];
    let mut probe = doc.clone();
    for i in issues.iter().filter(|i| i["kind"] != "goal") {
        let id = i["id"].as_str().unwrap_or("");
        let goal = s.ancestors(i).into_iter().find(|a| a["kind"] == "goal");
        let frame = goal.and_then(|g| find(&doc, "frame", g["id"].as_str().unwrap_or("")).map(|f| f.id.clone()));
        let status = i["status"].as_str().unwrap_or("");
        let mut tags: Vec<String> = i["labels"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        if !tags.iter().any(|t| t == status) { tags.push(status.to_string()); }
        let props = json!({ "title": trim(i["title"].as_str().unwrap_or(id), 200), "text": trim(i["description"].as_str().unwrap_or(""), 1000), "status": board_status(status), "owner": i["assignee"].as_str().unwrap_or(""), "task": id, "tags": tags });
        match find(&doc, "card", id) {
            Some(card) => {
                let same = props.as_object().map(|p| p.iter().all(|(k, v)| card.props.get(k).map(|c| c == v).unwrap_or(v.as_str() == Some("")))).unwrap_or(false);
                if !same { cmds.push(json!({ "type": "setProp", "ids": [card.id], "props": props })); }
                if card.parent != frame { cmds.push(json!({ "type": "attach", "id": card.id, "parent": frame })); }
            }
            None => {
                let (x, y) = layout::free_spot(&probe, frame.as_deref(), card_size);
                let cid = probe.next_id("c");
                let cmd = json!({ "type": "add", "kind": "card", "id": cid, "x": x, "y": y, "parent": frame, "props": props });
                probe = ops::apply(&probe, std::slice::from_ref(&cmd)).map_err(problem)?;
                cmds.push(cmd);
            }
        }
    }
    doc = apply(&svc.root, &doc, &cmds, &stamp)?;

    // 3. the links, and frames grown to hold their cards
    let mut cmds = vec![];
    let linked = |from: &str, to: &str, k: &str| doc.links.values().any(|l| l.from.item == from && l.to.item == to && l.kind() == k);
    for i in issues.iter().filter(|i| i["kind"] != "goal") {
        let Some(card) = find(&doc, "card", i["id"].as_str().unwrap_or("")) else { continue };
        if let Some(p) = i["parent"].as_str().and_then(|p| find(&doc, "card", p)) { if !linked(&p.id, &card.id, "splits") { cmds.push(json!({ "type": "connect", "from": p.id, "to": card.id, "props": { "kind": "splits" } })); } }
        for b in i["blockedBy"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>()).unwrap_or_default() {
            if let Some(bc) = find(&doc, "card", b) { if bc.id != card.id && !linked(&card.id, &bc.id, "depends") { cmds.push(json!({ "type": "connect", "from": card.id, "to": bc.id, "props": { "kind": "depends", "label": "blocked by" } })); } }
        }
    }
    for f in doc.items.values().filter(|i| i.kind == "frame") {
        if let Some(b) = layout::bounds(doc.children(Some(&f.id)).iter().map(|c| layout::Rect::of(c))) {
            let (w, h) = (f.w.max(b.right() + layout::GAP), f.h.max(b.bottom() + layout::GAP));
            if w > f.w || h > f.h { cmds.push(json!({ "type": "resize", "id": f.id, "w": w, "h": h })); }
        }
    }
    doc = apply(&svc.root, &doc, &cmds, &stamp)?;
    Ok(summary(&doc))
}
