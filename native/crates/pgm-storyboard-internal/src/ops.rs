//! The commands (contract § 2): the editor core's (web/editor/core.js) with its exact semantics and error texts where
//! they apply, plus the storyboard's own. A command is plain JSON (`{ "type": "move", "ids": [...], "dx": 10, "dy": 0 }`);
//! a patch is a list of them applied all or nothing ([`apply`]). Nothing here snaps: a command arrives with its final
//! coordinates. With a [`Stamp`] every item and link a patch added or changed gets `by` / `at`; [`propose`] marks them
//! as ghosts (a proposal) instead, which [`accept`] clears and [`reject`] undoes (restores what was, deletes what was
//! added). `accept {ids}` and `reject {ids}` are also commands, so a UI can undo them like any other step.
//!
//! Coordinates are relative to the parent (a frame or thread): `group` turns its members' coordinates frame-relative,
//! `ungroup` and `attach` convert back and forth, so an item keeps its place on the board.
use crate::model::{self, canon, kind, may_contain, num, prefix_of, schema_of, validate_value, Doc, End, Ghost, Item, Link, Problem, DEFAULT_LINK_KIND};
use serde_json::{json, Map, Number, Value};

/// Who makes a change and when (ms since 1970): stamped as `by` / `at` on everything a patch touches.
#[derive(Debug, Clone, PartialEq)]
pub struct Stamp { pub by: String, pub at: u64 }
impl Stamp {
    /// By this person or model, at this time (ms since 1970).
    pub fn new(by: &str, at: u64) -> Stamp { Stamp { by: by.to_string(), at } }
    /// Now, by this person or model.
    pub fn now(by: &str) -> Stamp { Stamp::new(by, pgm_core_internal::now_ms()) }
}

/// Every command type, for prompts and documentation.
pub const COMMANDS: &[&str] = &["add", "move", "place", "resize", "delete", "connect", "disconnect", "group", "ungroup", "setProp", "align", "paste", "setLinkProp", "reorder", "setGhost", "attach", "accept", "reject"];

/// A patch on a copy of the document, all or nothing: the new document, or the first command that does not fit.
pub fn apply(doc: &Doc, cmds: &[Value]) -> Result<Doc, Problem> { apply_by(doc, cmds, None) }

/// [`apply`] with `by` / `at` stamped on every item and link the patch added or changed.
pub fn apply_by(doc: &Doc, cmds: &[Value], stamp: Option<&Stamp>) -> Result<Doc, Problem> {
    if cmds.is_empty() { return Err(Problem::new(0, "an empty patch")); }
    let mut d = doc.clone();
    for (i, c) in cmds.iter().enumerate() { run(&mut d, c).map_err(|mut p| { p.index = i; p })?; }
    if let Some(s) = stamp {
        let (items, links) = touched(doc, &d);
        for id in items { if let Some(it) = d.items.get_mut(&id) { it.by = Some(s.by.clone()); it.at = Some(Number::from(s.at)); } }
        for id in links { if let Some(l) = d.links.get_mut(&id) { l.by = Some(s.by.clone()); l.at = Some(Number::from(s.at)); } }
    }
    Ok(d)
}

/// A proposal: [`apply_by`] plus a `ghost { by, at, was? }` on everything the patch added or changed (`was` = the
/// item or link before the change, so a rejection restores it). The real document is untouched until accepted.
pub fn propose(doc: &Doc, cmds: &[Value], stamp: &Stamp) -> Result<Doc, Problem> {
    let mut d = apply_by(doc, cmds, Some(stamp))?;
    let (items, links) = touched(doc, &d);
    let ghost = |was: Option<Value>| Ghost { by: stamp.by.clone(), at: Number::from(stamp.at), was, extra: Map::new() };
    for id in items { let was = doc.items.get(&id).map(Item::as_value); if let Some(it) = d.items.get_mut(&id) { it.ghost = Some(ghost(was)); } }
    for id in links { let was = doc.links.get(&id).map(Link::as_value); if let Some(l) = d.links.get_mut(&id) { l.ghost = Some(ghost(was)); } }
    Ok(d)
}

/// Accept proposals: the ghost marks of these items and links are cleared (the `accept` command).
pub fn accept(doc: &Doc, ids: &[String]) -> Result<Doc, Problem> { apply(doc, &[json!({ "type": "accept", "ids": ids })]) }

/// Reject proposals: a proposed addition is deleted (an item with everything inside it and its links), a proposed
/// change is restored to what it was (the `reject` command).
pub fn reject(doc: &Doc, ids: &[String]) -> Result<Doc, Problem> { apply(doc, &[json!({ "type": "reject", "ids": ids })]) }

/// The ids of the items and links that differ between two documents (added or changed in `after`).
pub fn touched(before: &Doc, after: &Doc) -> (Vec<String>, Vec<String>) {
    let items = after.items.iter().filter(|(id, it)| before.items.get(*id).map(|b| canon(&b.as_value()) != canon(&it.as_value())).unwrap_or(true)).map(|(id, _)| id.clone()).collect();
    let links = after.links.iter().filter(|(id, l)| before.links.get(*id).map(|b| canon(&b.as_value()) != canon(&l.as_value())).unwrap_or(true)).map(|(id, _)| id.clone()).collect();
    (items, links)
}

// ---------------------------------------------------------------------------------------------------------------------

type R = Result<(), Problem>;
fn fail<T>(msg: impl Into<String>) -> Result<T, Problem> { Err(Problem::new(0, msg)) }
fn fail_at<T>(msg: impl Into<String>, path: &str) -> Result<T, Problem> { Err(Problem { index: 0, error: msg.into(), path: Some(path.to_string()) }) }
fn s<'a>(c: &'a Value, k: &str) -> Option<&'a str> { c.get(k).and_then(Value::as_str) }
fn number(v: Option<&Value>, what: &str) -> Result<f64, Problem> {
    match v.and_then(Value::as_f64) { Some(f) if f.is_finite() => Ok(f), _ => fail(format!("{what} must be a number")) }
}
fn opt_number(c: &Value, k: &str) -> Result<Option<f64>, Problem> {
    match c.get(k) { None | Some(Value::Null) => Ok(None), v => number(v, k).map(Some) }
}
fn id_list(c: &Value, k: &str) -> Vec<String> { c.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default() }
/// `ids`: a non-empty list of existing items (the editor core's `needItems`).
fn need_items(d: &Doc, c: &Value) -> Result<Vec<String>, Problem> {
    let ids = id_list(c, "ids");
    if ids.is_empty() { return fail("no items given"); }
    for id in &ids { if !d.items.contains_key(id) { return fail(format!("no such item: {id}")); } }
    Ok(ids)
}
fn id_free(d: &Doc, c: &Value) -> Result<Option<String>, Problem> {
    match c.get("id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => { if d.items.contains_key(id) || d.links.contains_key(id) { fail(format!("id already used: {id}")) } else { Ok(Some(id.clone())) } }
        Some(o) => fail(format!("id already used: {o}")),
    }
}
/// `"c1"`, `"c1.out"` or `{ item, port }`; the port defaults to `default` (out at a source, in at a target).
fn parse_end(v: Option<&Value>, what: &str, default: &str) -> Result<End, Problem> {
    match v {
        Some(Value::String(t)) => match t.find('.') { Some(i) => Ok(End::new(&t[..i], &t[i + 1..])), None if !t.is_empty() => Ok(End::new(t, default)), None => fail(format!("{what} must be \"item.port\"")) },
        Some(Value::Object(o)) => match o.get("item").and_then(Value::as_str) {
            Some(item) if !item.is_empty() => Ok(End::new(item, o.get("port").and_then(Value::as_str).unwrap_or(default))),
            _ => fail(format!("{what} needs an item and a port")),
        },
        _ => fail(format!("{what} needs an item and a port")),
    }
}
/// The object of a `setProp` / `setLinkProp`: `props`, or `{ key: value }`.
fn prop_set(c: &Value) -> Result<Map<String, Value>, Problem> {
    if let Some(p) = c.get("props").and_then(Value::as_object) { return Ok(p.clone()); }
    match s(c, "key") { Some(k) if !k.is_empty() => { let mut m = Map::new(); m.insert(k.to_string(), c.get("value").cloned().unwrap_or(Value::Null)); Ok(m) } _ => fail("no property given") }
}
fn parent_of(c: &Value) -> Option<String> { s(c, "parent").filter(|p| !p.is_empty()).map(str::to_string) }
/// May this kind sit under this parent (None: the top level)? The parent must exist and be a container.
fn check_parent(d: &Doc, parent: Option<&str>, child_kind: &str) -> R {
    match parent {
        Some(p) => { let pk = d.items.get(p).map(|i| i.kind.as_str()).filter(|k| kind(k).map(|x| x.container).unwrap_or(false)).ok_or_else(|| Problem::new(0, format!("parent is not a frame or thread: {p}")))?; may_contain(pk, child_kind).or_else(fail) }
        None => { if let Some(k) = kind(child_kind) { if !k.needs_parent.is_empty() { return fail(format!("a {} belongs in a {}", k.id, k.needs_parent.join(" / "))); } } Ok(()) }
    }
}
struct BBox { x: f64, y: f64, w: f64, h: f64 }
fn bbox<'a>(items: impl Iterator<Item = &'a Item>) -> Option<BBox> {
    let (mut x1, mut y1, mut x2, mut y2, mut n) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, 0);
    for i in items { n += 1; x1 = x1.min(i.x); y1 = y1.min(i.y); x2 = x2.max(i.x + i.w); y2 = y2.max(i.y + i.h); }
    if n == 0 { None } else { Some(BBox { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }) }
}
fn drop_links_of(d: &mut Doc, ids: &[String]) { d.links.retain(|_, l| !ids.contains(&l.from.item) && !ids.contains(&l.to.item)); }

/// One command on the document (the index of the problem is filled in by the caller).
fn run(d: &mut Doc, c: &Value) -> R {
    match s(c, "type") {
        Some("add") => add(d, c),
        Some("move") => mv(d, c),
        Some("place") => place(d, c),
        Some("resize") => resize(d, c),
        Some("delete") => delete(d, c),
        Some("connect") => connect(d, c),
        Some("disconnect") => disconnect(d, c),
        Some("group") => group(d, c),
        Some("ungroup") => ungroup(d, c),
        Some("setProp") => set_prop(d, c),
        Some("align") => align(d, c),
        Some("paste") => paste(d, c),
        Some("setLinkProp") => set_link_prop(d, c),
        Some("reorder") => reorder(d, c),
        Some("setGhost") => set_ghost(d, c),
        Some("attach") => attach(d, c),
        Some("accept") => accept_cmd(d, c),
        Some("reject") => reject_cmd(d, c),
        other => fail(format!("unknown command: {}", other.unwrap_or("undefined"))),
    }
}

fn add(d: &mut Doc, c: &Value) -> R {
    let kind_id = s(c, "kind").unwrap_or("undefined");
    let k = kind(kind_id).ok_or_else(|| Problem::new(0, format!("unknown item kind: {kind_id}")))?;
    let given = id_free(d, c)?;
    let parent = parent_of(c);
    check_parent(d, parent.as_deref(), k.id)?;
    let mut props = (k.defaults)();
    match c.get("props") { None | Some(Value::Null) => {} Some(Value::Object(p)) => { for (key, v) in p { props.insert(key.clone(), v.clone()); } } Some(_) => return fail("props must be an object") }
    let errs = model::validate_props(schema_of(k), &props);
    if let Some((key, e)) = errs.iter().find(|(key, _)| !model::is_empty(props.get(*key))) { return fail_at(e.clone(), key); }
    let x = number(Some(c.get("x").unwrap_or(&json!(0))), "x")?;
    let y = number(Some(c.get("y").unwrap_or(&json!(0))), "y")?;
    let w = opt_number(c, "w")?.filter(|v| *v != 0.0).unwrap_or(k.size.0);
    let h = opt_number(c, "h")?.filter(|v| *v != 0.0).unwrap_or(k.size.1);
    let id = given.unwrap_or_else(|| d.next_id(k.prefix));
    d.items.insert(id.clone(), Item { id, kind: k.id.to_string(), x, y, w, h, parent, props, by: None, at: None, ghost: None, extra: Map::new() });
    Ok(())
}

fn mv(d: &mut Doc, c: &Value) -> R {
    let ids = need_items(d, c)?;
    let (dx, dy) = (number(c.get("dx"), "dx")?, number(c.get("dy"), "dy")?);
    for id in d.top_only(&ids) { if let Some(it) = d.items.get_mut(&id) { it.x += dx; it.y += dy; } }
    Ok(())
}

fn place(d: &mut Doc, c: &Value) -> R {
    let p = c.get("positions").and_then(Value::as_object).cloned().unwrap_or_default();
    let ids: Vec<String> = p.keys().cloned().collect();
    need_items(d, &json!({ "ids": ids }))?;
    for (id, xy) in &p {
        let (x, y) = (number(xy.get(0), "x")?, number(xy.get(1), "y")?);
        if let Some(it) = d.items.get_mut(id) { it.x = x; it.y = y; }
    }
    Ok(())
}

fn resize(d: &mut Doc, c: &Value) -> R {
    let id = s(c, "id").unwrap_or("undefined");
    let it = d.items.get(id).ok_or_else(|| Problem::new(0, format!("no such item: {id}")))?;
    let min = kind(&it.kind).map(|k| k.min_size).unwrap_or((20.0, 20.0));
    let (x, y) = (opt_number(c, "x")?.unwrap_or(it.x), opt_number(c, "y")?.unwrap_or(it.y));
    let (w, h) = (opt_number(c, "w")?.unwrap_or(it.w), opt_number(c, "h")?.unwrap_or(it.h));
    if w < min.0 || h < min.1 { return fail(format!("too small: at least {} x {}", num(min.0), num(min.1))); }
    if let Some(i) = d.items.get_mut(id) { i.x = x; i.y = y; i.w = w; i.h = h; }
    Ok(())
}

fn delete(d: &mut Doc, c: &Value) -> R {
    let ids = need_items(d, c)?;
    let all = d.expand(&ids);
    drop_links_of(d, &all);
    for id in &all { d.items.remove(id); }
    Ok(())
}

fn link_props(c: &Value) -> Result<Map<String, Value>, Problem> {
    let mut props = match c.get("props") { None | Some(Value::Null) => Map::new(), Some(Value::Object(p)) => p.clone(), Some(_) => return fail("props must be an object") };
    if model::is_empty(props.get("kind")) { props.insert("kind".into(), Value::String(DEFAULT_LINK_KIND.into())); }
    let schema = model::link_schema();
    let errs = model::validate_props(schema, &props);
    if let Some((key, e)) = errs.iter().find(|(key, _)| !model::is_empty(props.get(*key))) { return fail_at(e.clone(), key); }
    Ok(props)
}

fn connect(d: &mut Doc, c: &Value) -> R {
    let (from, to) = (parse_end(c.get("from"), "from", "out")?, parse_end(c.get("to"), "to", "in")?);
    let (a, b) = (d.items.get(&from.item), d.items.get(&to.item));
    let (a, b) = match (a, b) { (Some(a), Some(b)) => (a, b), (Some(_), None) => return fail(format!("no such item: {}", to.item)), _ => return fail(format!("no such item: {}", from.item)) };
    if a.id == b.id { return fail("an item cannot connect to itself"); }
    if kind(&a.kind).is_none() || kind(&b.kind).is_none() { return fail("unknown item kind"); }
    if from.port != "out" { return fail(format!("{} has no output \"{}\"", a.id, from.port)); }
    if to.port != "in" { return fail(format!("{} has no input \"{}\"", b.id, to.port)); }
    let props = link_props(c)?;
    let kind_id = props.get("kind").and_then(Value::as_str).unwrap_or(DEFAULT_LINK_KIND);
    if d.links.values().any(|l| l.from.item == from.item && l.to.item == to.item && l.kind() == kind_id) { return fail("already connected"); }
    let id = id_free(d, c)?.unwrap_or_else(|| d.next_id("l"));
    d.links.insert(id.clone(), Link { id, from, to, props, by: None, at: None, ghost: None, extra: Map::new() });
    Ok(())
}

fn disconnect(d: &mut Doc, c: &Value) -> R {
    let before = d.links.len();
    if let Some(id) = s(c, "id") {
        d.links.remove(id);
    } else if let Some(item) = s(c, "item") {
        let port = s(c, "port");
        d.links.retain(|_, l| !((l.from.item == item || l.to.item == item) && port.map(|p| l.from.port == p || l.to.port == p).unwrap_or(true)));
    } else if c.get("from").is_some() && c.get("to").is_some() {
        let (f, t) = (parse_end(c.get("from"), "from", "out")?, parse_end(c.get("to"), "to", "in")?);
        d.links.retain(|_, l| !(l.from.item == f.item && l.from.port == f.port && l.to.item == t.item && l.to.port == t.port));
    }
    if d.links.len() == before { return fail("no such link"); }
    Ok(())
}

fn group(d: &mut Doc, c: &Value) -> R {
    let ids = d.top_only(&need_items(d, c)?);
    let parents: Vec<Option<String>> = ids.iter().filter_map(|id| d.items.get(id)).map(|i| i.parent.clone()).collect();
    if parents.windows(2).any(|w| w[0] != w[1]) { return fail("the items are in different frames"); }
    let parent = parents.first().cloned().flatten();
    check_parent(d, parent.as_deref(), "frame")?;
    for id in &ids { if let Some(k) = d.items.get(id).map(|i| i.kind.clone()) { may_contain("frame", &k).or_else(fail)?; } }
    let b = bbox(ids.iter().filter_map(|id| d.items.get(id))).ok_or_else(|| Problem::new(0, "no items given"))?;
    let pad = opt_number(c, "pad")?.unwrap_or(16.0);
    let given = id_free(d, c)?;
    let k = kind("frame").ok_or_else(|| Problem::new(0, "unknown item kind: frame"))?;
    let mut props = (k.defaults)();
    if let Some(p) = c.get("props").and_then(Value::as_object) { for (key, v) in p { props.insert(key.clone(), v.clone()); } }
    let id = given.unwrap_or_else(|| d.next_id(k.prefix));
    let (fx, fy) = (b.x - pad, b.y - pad);
    d.items.insert(id.clone(), Item { id: id.clone(), kind: "frame".into(), x: fx, y: fy, w: b.w + 2.0 * pad, h: b.h + 2.0 * pad, parent, props, by: None, at: None, ghost: None, extra: Map::new() });
    for m in &ids { if let Some(it) = d.items.get_mut(m) { it.parent = Some(id.clone()); it.x -= fx; it.y -= fy; } }
    Ok(())
}

fn ungroup(d: &mut Doc, c: &Value) -> R {
    let ids = need_items(d, c)?;
    for gid in &ids {
        let g = d.items.get(gid).cloned().ok_or_else(|| Problem::new(0, format!("no such item: {gid}")))?;
        if !kind(&g.kind).map(|k| k.container).unwrap_or(false) { return fail(format!("{gid} is not a frame or thread")); }
        let members: Vec<String> = d.children(Some(gid)).iter().map(|i| i.id.clone()).collect();
        for m in &members { let mk = d.items.get(m).map(|i| i.kind.clone()).unwrap_or_default(); check_parent(d, g.parent.as_deref(), &mk)?; }
        for m in &members { if let Some(it) = d.items.get_mut(m) { it.parent = g.parent.clone(); it.x += g.x; it.y += g.y; } }
        drop_links_of(d, std::slice::from_ref(gid));
        d.items.remove(gid);
    }
    Ok(())
}

fn set_prop(d: &mut Doc, c: &Value) -> R {
    let ids = need_items(d, c)?;
    let set = prop_set(c)?;
    for id in &ids {
        let Some(it) = d.items.get(id) else { continue };
        let schema = kind(&it.kind).map(schema_of);
        for (key, v) in &set {
            let ps = schema.and_then(|sc| sc.get("properties")).and_then(|p| p.get(key));
            if model::is_empty(Some(v)) {
                let required = schema.and_then(|sc| sc.get("required")).and_then(Value::as_array).map(|a| a.iter().any(|x| x.as_str() == Some(key))).unwrap_or(false) || ps.and_then(|p| p.get("required")) == Some(&Value::Bool(true));
                if required { return fail_at(format!("{} is required", ps.and_then(|p| p.get("title")).and_then(Value::as_str).unwrap_or(key)), key); }
                continue;
            }
            validate_value(ps, v).or_else(|e| fail_at(e, key))?;
        }
    }
    for id in &ids {
        if let Some(it) = d.items.get_mut(id) { for (key, v) in &set { if model::is_empty(Some(v)) { it.props.remove(key); } else { it.props.insert(key.clone(), v.clone()); } } }
    }
    Ok(())
}

fn align(d: &mut Doc, c: &Value) -> R {
    let ids = d.top_only(&need_items(d, c)?);
    let its: Vec<Item> = ids.iter().filter_map(|id| d.items.get(id)).cloned().collect();
    if its.len() < 2 { return fail("align needs two or more items"); }
    let b = bbox(its.iter()).ok_or_else(|| Problem::new(0, "no items given"))?;
    let mode = s(c, "mode").unwrap_or("undefined");
    if mode == "distribute-h" || mode == "distribute-v" {
        if its.len() < 3 { return fail("distribute needs three or more items"); }
        let horizontal = mode == "distribute-h";
        let mut sorted = its.clone();
        sorted.sort_by(|p, q| (if horizontal { p.x } else { p.y }).partial_cmp(&if horizontal { q.x } else { q.y }).unwrap_or(std::cmp::Ordering::Equal));
        let total: f64 = sorted.iter().map(|i| if horizontal { i.w } else { i.h }).sum();
        let gap = ((if horizontal { b.w } else { b.h }) - total) / (sorted.len() as f64 - 1.0);
        let mut at = if horizontal { b.x } else { b.y };
        for i in &sorted { if let Some(it) = d.items.get_mut(&i.id) { if horizontal { it.x = at; } else { it.y = at; } } at += (if horizontal { i.w } else { i.h }) + gap; }
        return Ok(());
    }
    for i in &its {
        let Some(it) = d.items.get_mut(&i.id) else { continue };
        match mode {
            "left" => it.x = b.x,
            "right" => it.x = b.x + b.w - i.w,
            "center" => it.x = b.x + (b.w - i.w) / 2.0,
            "top" => it.y = b.y,
            "bottom" => it.y = b.y + b.h - i.h,
            "middle" => it.y = b.y + (b.h - i.h) / 2.0,
            m => return fail(format!("unknown align mode: {m}")),
        }
    }
    Ok(())
}

fn paste(d: &mut Doc, c: &Value) -> R {
    let clip = c.get("clip").filter(|v| v.get("format").and_then(Value::as_str) == Some("vr-editor-clip") && v.get("items").map(Value::is_array).unwrap_or(false)).ok_or_else(|| Problem::new(0, "nothing to paste"))?;
    let items = clip["items"].as_array().cloned().unwrap_or_default();
    let parent = parent_of(c);
    if let Some(p) = &parent { if !d.items.get(p).and_then(|i| kind(&i.kind)).map(|k| k.container).unwrap_or(false) { return fail(format!("parent is not a frame or thread: {p}")); } }
    let (dx, dy) = (opt_number(c, "dx")?.unwrap_or(20.0), opt_number(c, "dy")?.unwrap_or(20.0));
    let in_clip: Vec<String> = items.iter().filter_map(|i| i.get("id").and_then(Value::as_str)).map(str::to_string).collect();
    let mut map: Map<String, Value> = Map::new();
    for it in &items { let (id, k) = (s(it, "id").unwrap_or(""), s(it, "kind").unwrap_or("")); if id.is_empty() || kind(k).is_none() { return fail("the clip holds something that is not a storyboard item"); } let nid = d.next_id(prefix_of(k)); map.insert(id.to_string(), Value::String(nid)); }
    for it in &items {
        let mut n = it.clone();
        let Some(o) = n.as_object_mut() else { return fail("the clip holds something that is not a storyboard item") };
        let old = s(it, "id").unwrap_or("").to_string();
        o.insert("id".into(), map[&old].clone());
        o.remove("ghost");
        let old_parent = s(it, "parent").map(str::to_string);
        match old_parent.filter(|p| in_clip.contains(p)) {
            Some(p) => { o.insert("parent".into(), map[&p].clone()); }
            None => {
                o.insert("parent".into(), parent.clone().map(Value::String).unwrap_or(Value::Null));
                let (x, y) = (it.get("x").and_then(Value::as_f64).unwrap_or(0.0) + dx, it.get("y").and_then(Value::as_f64).unwrap_or(0.0) + dy);
                o.insert("x".into(), num(x)); o.insert("y".into(), num(y));
                check_parent(d, parent.as_deref(), s(it, "kind").unwrap_or(""))?;
            }
        }
        let item: Item = serde_json::from_value(n).map_err(|_| Problem::new(0, "the clip holds something that is not a storyboard item"))?;
        d.items.insert(item.id.clone(), item);
    }
    for l in clip.get("links").and_then(Value::as_array).cloned().unwrap_or_default() {
        let (f, t) = (l.pointer("/from/item").and_then(Value::as_str).unwrap_or(""), l.pointer("/to/item").and_then(Value::as_str).unwrap_or(""));
        if !in_clip.iter().any(|x| x == f) || !in_clip.iter().any(|x| x == t) { continue; }
        let mut n = l.clone();
        let Some(o) = n.as_object_mut() else { continue };
        let id = d.next_id("l");
        o.insert("id".into(), Value::String(id.clone()));
        o.remove("ghost");
        if let Some(fo) = o.get_mut("from").and_then(Value::as_object_mut) { fo.insert("item".into(), map[f].clone()); }
        if let Some(to) = o.get_mut("to").and_then(Value::as_object_mut) { to.insert("item".into(), map[t].clone()); }
        let mut link: Link = serde_json::from_value(n).map_err(|_| Problem::new(0, "the clip holds a link that is not a storyboard link"))?;
        if model::is_empty(link.props.get("kind")) { link.props.insert("kind".into(), Value::String(DEFAULT_LINK_KIND.into())); }
        d.links.insert(id, link);
    }
    Ok(())
}

fn set_link_prop(d: &mut Doc, c: &Value) -> R {
    let ids = id_list(c, "ids");
    if ids.is_empty() { return fail("no links given"); }
    for id in &ids { if !d.links.contains_key(id) { return fail(format!("no such link: {id}")); } }
    let set = prop_set(c)?;
    let schema = model::link_schema();
    for (key, v) in &set {
        if model::is_empty(Some(v)) { if key == "kind" { return fail_at("kind is required", key); } continue; }
        validate_value(schema.get("properties").and_then(|p| p.get(key)), v).or_else(|e| fail_at(e, key))?;
    }
    for id in &ids {
        if let Some(l) = d.links.get_mut(id) { for (key, v) in &set { if model::is_empty(Some(v)) { l.props.remove(key); } else { l.props.insert(key.clone(), v.clone()); } } }
    }
    Ok(())
}

fn reorder(d: &mut Doc, c: &Value) -> R {
    let id = s(c, "id").unwrap_or("undefined");
    if !d.items.contains_key(id) { return fail(format!("no such item: {id}")); }
    let order = number(c.get("order"), "order")?;
    if let Some(it) = d.items.get_mut(id) { it.props.insert("order".into(), num(order)); }
    Ok(())
}

/// The ids of a command as items or links; Err when one is neither.
fn items_or_links(d: &Doc, c: &Value) -> Result<Vec<String>, Problem> {
    let ids = id_list(c, "ids");
    if ids.is_empty() { return fail("no items given"); }
    for id in &ids { if !d.items.contains_key(id) && !d.links.contains_key(id) { return fail(format!("no such item or link: {id}")); } }
    Ok(ids)
}

fn set_ghost(d: &mut Doc, c: &Value) -> R {
    let ids = items_or_links(d, c)?;
    let ghost = match c.get("ghost") {
        None | Some(Value::Null) => None,
        Some(g) => {
            let by = g.get("by").and_then(Value::as_str).filter(|b| !b.is_empty()).ok_or_else(|| Problem::new(0, "ghost needs by"))?;
            let at = match g.get("at") { Some(Value::Number(n)) => n.clone(), None | Some(Value::Null) => Number::from(pgm_core_internal::now_ms()), _ => return fail("at must be a number") };
            let mut extra = g.as_object().cloned().unwrap_or_default();
            extra.remove("by"); extra.remove("at");
            let was = extra.remove("was");
            Some(Ghost { by: by.to_string(), at, was, extra })
        }
    };
    for id in &ids {
        if let Some(it) = d.items.get_mut(id) { it.ghost = ghost.clone(); }
        if let Some(l) = d.links.get_mut(id) { l.ghost = ghost.clone(); }
    }
    Ok(())
}

fn attach(d: &mut Doc, c: &Value) -> R {
    let id = s(c, "id").unwrap_or("undefined").to_string();
    let it = d.items.get(&id).cloned().ok_or_else(|| Problem::new(0, format!("no such item: {id}")))?;
    let parent = parent_of(c);
    if let Some(p) = &parent {
        if !d.items.contains_key(p) { return fail(format!("no such item: {p}")); }
        if *p == id || d.is_inside(p, &id) { return fail("an item cannot be put inside itself"); }
    }
    check_parent(d, parent.as_deref(), &it.kind)?;
    let (ax, ay) = d.abs_pos(&id);
    let (px, py) = parent.as_deref().map(|p| d.abs_pos(p)).unwrap_or((0.0, 0.0));
    if let Some(i) = d.items.get_mut(&id) { i.parent = parent; i.x = ax - px; i.y = ay - py; }
    Ok(())
}

fn accept_cmd(d: &mut Doc, c: &Value) -> R {
    let ids = items_or_links(d, c)?;
    for id in &ids {
        let is_ghost = d.items.get(id).map(|i| i.ghost.is_some()).or_else(|| d.links.get(id).map(|l| l.ghost.is_some())).unwrap_or(false);
        if !is_ghost { return fail(format!("{id} is not a proposal")); }
    }
    for id in &ids {
        if let Some(it) = d.items.get_mut(id) { it.ghost = None; }
        if let Some(l) = d.links.get_mut(id) { l.ghost = None; }
    }
    Ok(())
}

fn reject_cmd(d: &mut Doc, c: &Value) -> R {
    let ids = items_or_links(d, c)?;
    for id in &ids {
        let is_ghost = d.items.get(id).map(|i| i.ghost.is_some()).or_else(|| d.links.get(id).map(|l| l.ghost.is_some())).unwrap_or(false);
        if !is_ghost { return fail(format!("{id} is not a proposal")); }
    }
    for id in &ids {
        if let Some(it) = d.items.get(id).cloned() {
            match it.ghost.and_then(|g| g.was).and_then(|w| serde_json::from_value::<Item>(w).ok()) {
                Some(mut was) => { was.id = id.clone(); d.items.insert(id.clone(), was); }
                None => { let all = d.expand(std::slice::from_ref(id)); drop_links_of(d, &all); for x in &all { d.items.remove(x); } }
            }
        } else if let Some(l) = d.links.get(id).cloned() {
            match l.ghost.and_then(|g| g.was).and_then(|w| serde_json::from_value::<Link>(w).ok()) {
                Some(mut was) => { was.id = id.clone(); d.links.insert(id.clone(), was); }
                None => { d.links.remove(id); }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::normalize;

    fn board() -> Doc {
        normalize(&json!({ "items": { "c1": { "kind": "card", "x": 0, "y": 0, "w": 240, "h": 160, "props": { "title": "Idea" } } } })).unwrap()
    }

    #[test]
    fn a_patch_is_all_or_nothing() {
        let d = board();
        let r = apply(&d, &[json!({ "type": "add", "kind": "sticky", "x": 10, "y": 10 }), json!({ "type": "move", "ids": ["nope"], "dx": 1, "dy": 1 })]);
        let p = r.unwrap_err();
        assert_eq!((p.index, p.error.as_str()), (1, "no such item: nope"));
        assert_eq!(apply(&d, &[]).unwrap_err().error, "an empty patch");
        assert_eq!(apply(&d, &[json!({ "type": "fly" })]).unwrap_err().error, "unknown command: fly");
    }

    #[test]
    fn by_and_at_are_stamped_on_what_a_patch_touches() {
        let d = board();
        let n = apply_by(&d, &[json!({ "type": "add", "kind": "sticky", "x": 10, "y": 10, "props": { "text": "hi" } }), json!({ "type": "connect", "from": "c1", "to": "s2" })], Some(&Stamp::new("sponge", 5))).unwrap();
        assert_eq!(n.items["c1"].by, None, "an untouched item is not stamped");
        assert_eq!(n.items["s2"].by.as_deref(), Some("sponge"));
        assert_eq!(n.links["l3"].at, Some(Number::from(5)));
        assert_eq!(n.links["l3"].kind(), "flow");
    }

    #[test]
    fn a_proposal_is_ghosted_then_accepted_or_rejected() {
        let d = board();
        let p = propose(&d, &[json!({ "type": "add", "kind": "card", "x": 300, "y": 0, "props": { "title": "Part" } }), json!({ "type": "setProp", "ids": ["c1"], "key": "status", "value": "doing" }), json!({ "type": "connect", "from": "c1", "to": "c2", "props": { "kind": "splits" } })], &Stamp::new("jcode:deepseek@team", 7)).unwrap();
        assert_eq!(p.items["c2"].ghost.as_ref().map(|g| g.by.as_str()), Some("jcode:deepseek@team"));
        assert!(p.items["c2"].ghost.as_ref().unwrap().was.is_none(), "an added item has no `was`");
        assert_eq!(p.items["c1"].ghost.as_ref().unwrap().was.as_ref().unwrap()["props"]["title"], "Idea", "a changed item keeps what it was");
        let ok = accept(&p, &["c1".into(), "c2".into(), "l3".into()]).unwrap();
        assert!(ok.items.values().all(|i| i.ghost.is_none()) && ok.links.values().all(|l| l.ghost.is_none()));
        assert_eq!(ok.items["c1"].prop_str("status"), "doing");
        let no = reject(&p, &["c1".into(), "c2".into()]).unwrap();
        assert_eq!(no.items["c1"].props.get("status"), None, "a rejected change is what it was (no status before)");
        assert_eq!(no.items["c1"].prop_str("title"), "Idea");
        assert!(no.items["c1"].ghost.is_none() && !no.items.contains_key("c2") && no.links.is_empty(), "a rejected addition goes with its links");
        assert_eq!(reject(&ok, &["c1".into()]).unwrap_err().error, "c1 is not a proposal");
    }

    #[test]
    fn attach_keeps_the_place_on_the_board() {
        let d = apply(&board(), &[json!({ "type": "add", "kind": "frame", "id": "f1", "x": 100, "y": 100 }), json!({ "type": "add", "kind": "card", "id": "c2", "x": 150, "y": 180 })]).unwrap();
        let n = apply(&d, &[json!({ "type": "attach", "id": "c2", "parent": "f1" })]).unwrap();
        assert_eq!((n.items["c2"].x, n.items["c2"].y, n.items["c2"].parent.as_deref()), (50.0, 80.0, Some("f1")));
        let back = apply(&n, &[json!({ "type": "attach", "id": "c2", "parent": null })]).unwrap();
        assert_eq!((back.items["c2"].x, back.items["c2"].y, back.items["c2"].parent.as_deref()), (150.0, 180.0, None));
        assert_eq!(apply(&n, &[json!({ "type": "attach", "id": "f1", "parent": "f1" })]).unwrap_err().error, "an item cannot be put inside itself");
        assert_eq!(apply(&n, &[json!({ "type": "attach", "id": "c2", "parent": "c1" })]).unwrap_err().error, "parent is not a frame or thread: c1");
    }
}
