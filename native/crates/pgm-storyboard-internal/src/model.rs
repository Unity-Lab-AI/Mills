//! The document: the T-205 editor core's format (`{ schema, seq, items, links, meta }`) extended with `by` / `at` /
//! `ghost` on items and links and typed links (contract § 1). Typed structs with an `extra` map, so every unknown field
//! survives a read and a write. The kinds table (sizes, container rules, prop defaults and schemas), the link kinds,
//! canonical JSON ([`canon`]: sorted keys, numbers written as JavaScript writes them, so both implementations agree)
//! and the etag ([`etag`]: sha256 of the canonical document).
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Number, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// A command the library refuses: which command (`index`, when a patch was applied), why (a plain sentence), and the
/// property it was about when it was a property value (`path`), as the editor core reports it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    pub index: usize,
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}
impl Problem {
    /// A refusal of command `index` with its sentence (no property path).
    pub fn new(index: usize, error: impl Into<String>) -> Problem { Problem { index, error: error.into(), path: None } }
}
impl std::fmt::Display for Problem { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.error) } }
impl std::error::Error for Problem {}

// ---------------------------------------------------------------------------------------------------------------------
// numbers the JavaScript way: a whole number has no ".0" (JSON.stringify(240) is "240"), so canon strings match

fn ser_f64<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if v.fract() == 0.0 && v.abs() < 9.007_199_254_740_992e15 { s.serialize_i64(*v as i64) } else { s.serialize_f64(*v) }
}
fn de_f64<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let v = Value::deserialize(d)?;
    v.as_f64().ok_or_else(|| serde::de::Error::custom("must be a number"))
}
/// A coordinate or size as a JSON value, whole numbers without a fraction.
pub fn num(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9.007_199_254_740_992e15 { Value::from(v as i64) } else { Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null) }
}
fn js_number(n: &Number) -> String {
    match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 9.007_199_254_740_992e15 => format!("{}", f as i64),
        _ => n.to_string(),
    }
}

/// Canonical JSON: object keys sorted, no spaces, numbers as JavaScript prints them. Two documents are the same when
/// their canon strings are; the fixtures compare results this way.
pub fn canon(v: &Value) -> String {
    let mut out = String::new();
    canon_into(v, &mut out);
    out
}
fn canon_into(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&js_number(n)),
        Value::String(s) => out.push_str(&Value::String(s.clone()).to_string()),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() { if i > 0 { out.push(','); } canon_into(x, out); }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 { out.push(','); }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                canon_into(&m[*k], out);
            }
            out.push('}');
        }
    }
}

/// The etag of a document: sha256 (hex) of its canonical JSON. Every write of the service checks it.
pub fn etag(doc: &Doc) -> String { pgm_core_internal::crypto::sha256_hex(canon(&doc.to_value()).as_bytes()) }

// ---------------------------------------------------------------------------------------------------------------------
// the document

type Extra = Map<String, Value>;
fn is_empty_map(m: &Extra) -> bool { m.is_empty() }

/// A proposal mark: who proposed it and when; `was` is the item or link as it was before a proposed change (absent on
/// a proposed addition), so rejecting restores it instead of deleting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ghost {
    pub by: String,
    pub at: Number,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Value>,
    #[serde(flatten, skip_serializing_if = "is_empty_map")]
    pub extra: Extra,
}

/// One thing on the board. `x`, `y` are in the coordinates of its parent (a frame or thread), `w`, `h` its size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: String,
    #[serde(default, serialize_with = "ser_f64", deserialize_with = "de_f64")]
    pub x: f64,
    #[serde(default, serialize_with = "ser_f64", deserialize_with = "de_f64")]
    pub y: f64,
    #[serde(default, serialize_with = "ser_f64", deserialize_with = "de_f64")]
    pub w: f64,
    #[serde(default, serialize_with = "ser_f64", deserialize_with = "de_f64")]
    pub h: f64,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub props: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost: Option<Ghost>,
    #[serde(flatten, skip_serializing_if = "is_empty_map")]
    pub extra: Extra,
}

impl Item {
    /// A string property (empty when absent or not text).
    pub fn prop_str(&self, key: &str) -> &str { self.props.get(key).and_then(Value::as_str).unwrap_or("") }
    /// The item's title as people read it: `title`, else `caption`, else the first line of `text`, else `file`, else `url`.
    pub fn title(&self) -> String {
        for k in ["title", "caption"] { let s = self.prop_str(k).trim(); if !s.is_empty() { return s.to_string(); } }
        let text = self.prop_str("text").trim();
        if let Some(line) = text.lines().next() { let l = line.trim().trim_start_matches('#').trim(); if !l.is_empty() { return l.to_string(); } }
        for k in ["file", "url"] { let s = self.prop_str(k).trim(); if !s.is_empty() { return s.to_string(); } }
        String::new()
    }
    /// The item as JSON (what the file and the API carry).
    pub fn as_value(&self) -> Value { serde_json::to_value(self).unwrap_or(Value::Null) }
}

/// One end of a link: an item and its port (`out` at the source, `in` at the target).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct End {
    pub item: String,
    pub port: String,
    #[serde(flatten, skip_serializing_if = "is_empty_map")]
    pub extra: Extra,
}
impl End { pub fn new(item: &str, port: &str) -> End { End { item: item.to_string(), port: port.to_string(), extra: Map::new() } } }

/// A typed link between two items (`props.kind`: flow, depends, relates, cites, splits, answers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub from: End,
    pub to: End,
    #[serde(default)]
    pub props: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghost: Option<Ghost>,
    #[serde(flatten, skip_serializing_if = "is_empty_map")]
    pub extra: Extra,
}
impl Link {
    /// `props.kind` (`flow` when the link has none).
    pub fn kind(&self) -> &str { self.props.get("kind").and_then(Value::as_str).unwrap_or(DEFAULT_LINK_KIND) }
    /// A string property (empty when absent or not text).
    pub fn prop_str(&self, key: &str) -> &str { self.props.get(key).and_then(Value::as_str).unwrap_or("") }
    /// The link as JSON.
    pub fn as_value(&self) -> Value { serde_json::to_value(self).unwrap_or(Value::Null) }
}

/// The board document. Items and links are kept sorted by id (a BTreeMap), which is also the file's order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub items: BTreeMap<String, Item>,
    #[serde(default)]
    pub links: BTreeMap<String, Link>,
    #[serde(default)]
    pub meta: Map<String, Value>,
    #[serde(flatten, skip_serializing_if = "is_empty_map")]
    pub extra: Extra,
}
fn default_schema() -> u32 { crate::SCHEMA }

impl Default for Doc {
    fn default() -> Doc { Doc { schema: crate::SCHEMA, seq: 0, items: BTreeMap::new(), links: BTreeMap::new(), meta: Map::new(), extra: Map::new() } }
}

impl Doc {
    /// An empty board with its `meta.storyboard` filled in (contract § 1: name, title, by, created, aiProposes, folder).
    pub fn new(name: &str, title: &str, by: &str, now_ms: u64) -> Doc {
        let mut d = Doc::default();
        d.meta.insert("storyboard".into(), json!({ "name": name, "title": if title.is_empty() { name } else { title }, "by": by, "created": now_ms, "aiProposes": true, "folder": "." }));
        d
    }
    /// The whole document as JSON (items and links as objects by id).
    pub fn to_value(&self) -> Value { serde_json::to_value(self).unwrap_or(Value::Null) }
    /// The document as it will read back from disk ([`normalize`] of itself: `seq` at least the largest id number,
    /// sizes filled). The commands keep the editor core's exact semantics (an explicit id does not move `seq`), so a
    /// writer calls this before it computes the etag it hands out.
    pub fn renormalized(&self) -> Doc { normalize(&self.to_value()).unwrap_or_else(|_| self.clone()) }
    /// An item by id.
    pub fn item(&self, id: &str) -> Option<&Item> { self.items.get(id) }
    /// A link by id.
    pub fn link(&self, id: &str) -> Option<&Link> { self.links.get(id) }
    /// `meta.storyboard` (an empty object when the board has none).
    pub fn storyboard_meta(&self) -> Map<String, Value> { self.meta.get("storyboard").and_then(Value::as_object).cloned().unwrap_or_default() }
    /// A text field of `meta.storyboard` (`name`, `title`, `by`, `folder`), empty when absent.
    pub fn meta_str(&self, key: &str) -> String { self.storyboard_meta().get(key).and_then(Value::as_str).unwrap_or("").to_string() }
    /// `meta.storyboard.aiProposes`, or the given default when the board does not say.
    pub fn ai_proposes(&self, default: bool) -> bool { self.storyboard_meta().get("aiProposes").and_then(Value::as_bool).unwrap_or(default) }
    /// The items whose parent is `parent` (`None`: the top level), in id order.
    pub fn children(&self, parent: Option<&str>) -> Vec<&Item> { self.items.values().filter(|i| i.parent.as_deref() == parent).collect() }
    /// Every item inside `id`, at any depth (ids, depth first).
    pub fn descendants(&self, id: &str) -> Vec<String> {
        let mut out = vec![];
        let mut stack = vec![id.to_string()];
        while let Some(p) = stack.pop() {
            for c in self.children(Some(&p)) { out.push(c.id.clone()); stack.push(c.id.clone()); }
        }
        out
    }
    /// The given ids plus everything inside them (an unknown id is skipped).
    pub fn expand(&self, ids: &[String]) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for id in ids { if self.items.contains_key(id) { if !out.contains(id) { out.push(id.clone()); } for d in self.descendants(id) { if !out.contains(&d) { out.push(d); } } } }
        out
    }
    /// The ids whose ancestor is not also listed (what moves; the rest travels with its parent).
    pub fn top_only(&self, ids: &[String]) -> Vec<String> {
        ids.iter().filter(|id| {
            let mut p = self.items.get(*id).and_then(|i| i.parent.clone());
            while let Some(pid) = p { if ids.contains(&pid) { return false; } p = self.items.get(&pid).and_then(|i| i.parent.clone()); }
            true
        }).cloned().collect()
    }
    /// An item's position in board coordinates (its own plus every ancestor's).
    pub fn abs_pos(&self, id: &str) -> (f64, f64) {
        let (mut x, mut y, mut cur, mut hops) = (0.0, 0.0, Some(id.to_string()), 0);
        while let Some(c) = cur { if hops > 1000 { break; } hops += 1; match self.items.get(&c) { Some(it) => { x += it.x; y += it.y; cur = it.parent.clone(); } None => break } }
        (x, y)
    }
    /// Is `ancestor` the parent, grandparent ... of `id`?
    pub fn is_inside(&self, id: &str, ancestor: &str) -> bool {
        let mut p = self.items.get(id).and_then(|i| i.parent.clone());
        let mut hops = 0;
        while let Some(pid) = p { if pid == ancestor { return true; } hops += 1; if hops > 1000 { return false; } p = self.items.get(&pid).and_then(|i| i.parent.clone()); }
        false
    }
    /// The next free id with this prefix, as the editor core makes them: the counter goes up until the id is unused.
    pub fn next_id(&mut self, prefix: &str) -> String {
        loop {
            self.seq += 1;
            let id = format!("{prefix}{}", self.seq);
            if !self.items.contains_key(&id) && !self.links.contains_key(&id) { return id; }
        }
    }
    /// The kind of an item by id (None: no such item, or a kind the table does not know).
    pub fn kind_of(&self, id: &str) -> Option<&'static Kind> { self.items.get(id).and_then(|i| kind(&i.kind)) }
}

/// A document from JSON as the editor core's `normalizeDoc`: missing parts filled (`items`, `links`, `meta`), every
/// item's `id` = its key, `parent` null when missing, `props` an object, every link's `props.kind` defaulted to
/// `flow`, and `seq` at least the largest trailing number of any id. Err: a plain sentence when it is not a document.
pub fn normalize(v: &Value) -> Result<Doc, String> {
    let mut v = v.clone();
    let obj = v.as_object_mut().ok_or_else(|| "a storyboard document must be a JSON object".to_string())?;
    for (k, key) in [("items", "item"), ("links", "link")] {
        let e = obj.entry(k).or_insert_with(|| json!({}));
        if e.is_null() { *e = json!({}); }
        let m = e.as_object_mut().ok_or_else(|| format!("`{k}` must be an object of {key}s by id"))?;
        for (id, it) in m.iter_mut() {
            let o = it.as_object_mut().ok_or_else(|| format!("{key} {id} must be an object"))?;
            o.insert("id".into(), Value::String(id.clone()));
            if k == "items" {
                if !o.contains_key("parent") || o["parent"].is_null() { o.insert("parent".into(), Value::Null); }
                if !o.get("props").map(Value::is_object).unwrap_or(false) { o.insert("props".into(), json!({})); }
            } else {
                let p = o.entry("props").or_insert_with(|| json!({}));
                if !p.is_object() { *p = json!({}); }
                if let Some(pm) = p.as_object_mut() { if !pm.get("kind").map(Value::is_string).unwrap_or(false) { pm.insert("kind".into(), Value::String(DEFAULT_LINK_KIND.into())); } }
            }
        }
    }
    if !obj.get("meta").map(Value::is_object).unwrap_or(false) { obj.insert("meta".into(), json!({})); }
    let mut doc: Doc = serde_json::from_value(v).map_err(|e| format!("not a storyboard document: {e}"))?;
    let mut max = doc.seq;
    for id in doc.items.keys().chain(doc.links.keys()) {
        let digits: String = id.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
        if let Ok(n) = digits.parse::<u64>() { max = max.max(n); }
    }
    doc.seq = max;
    for it in doc.items.values_mut() {
        if let Some(k) = kind(&it.kind) { if it.w <= 0.0 { it.w = k.size.0; } if it.h <= 0.0 { it.h = k.size.1; } }
    }
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------------------------------
// kinds

/// One kind of item: its id prefix, default and minimum size, whether it holds other items (and which), the kinds of
/// parent it needs, its prop defaults and the JSON-schema subset its props are checked against.
#[derive(Debug, Clone)]
pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    /// the id prefix: `c1`, `f2` ...
    pub prefix: &'static str,
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    /// a container: other items may have it as `parent`
    pub container: bool,
    /// the kinds a container accepts (empty: any kind that is not reply)
    pub accepts: &'static [&'static str],
    /// the kind of parent this kind must sit in (a reply needs a thread); empty: anywhere
    pub needs_parent: &'static [&'static str],
    pub defaults: fn() -> Map<String, Value>,
    pub schema: fn() -> Value,
}

fn no_defaults() -> Map<String, Value> { Map::new() }
fn card_defaults() -> Map<String, Value> { json!({ "status": "idea", "tags": [] }).as_object().cloned().unwrap_or_default() }
fn frame_defaults() -> Map<String, Value> { json!({ "title": "Frame" }).as_object().cloned().unwrap_or_default() }
fn outline_defaults() -> Map<String, Value> { json!({ "items": [] }).as_object().cloned().unwrap_or_default() }

fn colour() -> Value { json!({ "type": "string", "title": "Colour", "pattern": "^#[0-9a-fA-F]{3,8}$|^[a-z]{3,20}$", "message": "A colour like #4a7 or amber" }) }
fn text(title: &str, max: u64) -> Value { json!({ "type": "string", "title": title, "maxLength": max }) }
fn card_schema() -> Value {
    json!({ "type": "object", "properties": {
        "title": text("Title", 200), "text": text("Text", 100000), "file": text("File", 1000), "url": text("Link", 2000),
        "tags": { "type": "array", "title": "Tags", "maxItems": 50 },
        "status": { "type": "string", "title": "Status", "enum": ["idea", "doing", "decided", "dropped"] },
        "owner": text("Owner", 120), "color": colour(), "pinned": { "type": "boolean", "title": "Pinned" },
        "task": text("Board task", 40) } })
}
fn image_schema() -> Value { json!({ "type": "object", "properties": { "file": text("File", 1000), "url": text("Link", 2000), "caption": text("Caption", 500) } }) }
fn frame_schema() -> Value { json!({ "type": "object", "properties": { "title": text("Title", 200), "color": colour(), "collapsed": { "type": "boolean", "title": "Collapsed" } } }) }
fn thread_schema() -> Value { json!({ "type": "object", "properties": { "about": text("About", 80), "title": text("Title", 200) } }) }
fn reply_schema() -> Value { json!({ "type": "object", "properties": { "text": text("Text", 100000), "order": { "type": "number", "title": "Order" } } }) }
fn sticky_schema() -> Value { json!({ "type": "object", "properties": { "text": text("Text", 5000), "color": colour() } }) }
fn outline_schema() -> Value { json!({ "type": "object", "properties": { "title": text("Title", 200), "items": { "type": "array", "title": "Items" } } }) }

/// The kinds table (contract § 1): card, image, frame, thread, reply, sticky, outline.
pub static KINDS: &[Kind] = &[
    Kind { id: "card", title: "Card", prefix: "c", size: (240.0, 160.0), min_size: (80.0, 40.0), container: false, accepts: &[], needs_parent: &[], defaults: card_defaults, schema: card_schema },
    Kind { id: "image", title: "Image", prefix: "i", size: (240.0, 180.0), min_size: (40.0, 40.0), container: false, accepts: &[], needs_parent: &[], defaults: no_defaults, schema: image_schema },
    Kind { id: "frame", title: "Frame", prefix: "f", size: (480.0, 320.0), min_size: (120.0, 80.0), container: true, accepts: &[], needs_parent: &[], defaults: frame_defaults, schema: frame_schema },
    Kind { id: "thread", title: "Thread", prefix: "t", size: (260.0, 120.0), min_size: (160.0, 60.0), container: true, accepts: &["reply"], needs_parent: &[], defaults: no_defaults, schema: thread_schema },
    Kind { id: "reply", title: "Reply", prefix: "r", size: (236.0, 60.0), min_size: (60.0, 24.0), container: false, accepts: &[], needs_parent: &["thread"], defaults: no_defaults, schema: reply_schema },
    Kind { id: "sticky", title: "Sticky", prefix: "s", size: (160.0, 120.0), min_size: (60.0, 40.0), container: false, accepts: &[], needs_parent: &[], defaults: no_defaults, schema: sticky_schema },
    Kind { id: "outline", title: "Outline", prefix: "o", size: (280.0, 240.0), min_size: (120.0, 80.0), container: false, accepts: &[], needs_parent: &[], defaults: outline_defaults, schema: outline_schema },
];

/// A kind by id.
pub fn kind(id: &str) -> Option<&'static Kind> { KINDS.iter().find(|k| k.id == id) }

/// The prop schema of a kind, built once.
pub fn schema_of(k: &Kind) -> &'static Value {
    static SCHEMAS: OnceLock<Vec<Value>> = OnceLock::new();
    let all = SCHEMAS.get_or_init(|| KINDS.iter().map(|k| (k.schema)()).collect());
    let i = KINDS.iter().position(|x| x.id == k.id).unwrap_or(0);
    &all[i]
}

/// May a child of `child_kind` sit inside a container of `parent_kind`? Err: the sentence why not.
pub fn may_contain(parent_kind: &str, child_kind: &str) -> Result<(), String> {
    let p = kind(parent_kind).filter(|k| k.container).ok_or_else(|| format!("{parent_kind} is not a frame or thread"))?;
    if !p.accepts.is_empty() && !p.accepts.contains(&child_kind) { return Err(format!("a {} holds only {}", p.id, p.accepts.join(" / "))); }
    if p.accepts.is_empty() && child_kind == "reply" { return Err("a reply belongs in a thread".into()); }
    Ok(())
}

/// The id prefix of a kind (`i` for a kind the table does not know, as the editor core's default).
pub fn prefix_of(kind_id: &str) -> &'static str { kind(kind_id).map(|k| k.prefix).unwrap_or("i") }

/// The link kinds (contract § 1) with what each means, for prompts and the outline.
pub static LINK_KINDS: &[(&str, &str)] = &[
    ("flow", "then (a solid arrow)"), ("depends", "blocked by (dashed)"), ("relates", "related (dotted, no arrow)"),
    ("cites", "a source (thin, arrow at the source)"), ("splits", "parent to part (solid, light)"), ("answers", "a thread reply chain"),
];
/// The kind a link has when none is given.
pub const DEFAULT_LINK_KIND: &str = "flow";
/// Is this one of the link kinds?
pub fn link_kind_known(k: &str) -> bool { LINK_KINDS.iter().any(|(id, _)| *id == k) }
/// The schema a link's props are checked against.
pub fn link_schema() -> &'static Value {
    static S: OnceLock<Value> = OnceLock::new();
    S.get_or_init(|| json!({ "type": "object", "properties": {
        "kind": { "type": "string", "title": "Kind", "enum": LINK_KINDS.iter().map(|(k, _)| *k).collect::<Vec<_>>() },
        "label": text("Label", 200), "color": colour() } }))
}

// ---------------------------------------------------------------------------------------------------------------------
// schema-driven validation (the editor core's subset: type, enum, min / max, lengths, items, pattern, required)

/// Is a value "empty" the way the editor core means it (absent, null or the empty string)?
pub fn is_empty(v: Option<&Value>) -> bool { matches!(v, None | Some(Value::Null)) || v.and_then(Value::as_str) == Some("") }

/// One value against one property schema. Err: the message (the schema's own `message` when it has one).
pub fn validate_value(schema: Option<&Value>, v: &Value) -> Result<(), String> {
    let s = match schema { Some(s) if !v.is_null() => s, _ => return Ok(()) };
    let label = s.get("title").and_then(Value::as_str).unwrap_or("value");
    let bad = |def: String| Err(s.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or(def));
    let t = s.get("type").and_then(Value::as_str).unwrap_or("");
    if t == "string" && !v.is_string() { return bad(format!("{label} must be text")); }
    if (t == "number" || t == "integer") && v.as_f64().map(|f| !f.is_finite()).unwrap_or(true) { return bad(format!("{label} must be a number")); }
    if t == "integer" && v.as_f64().map(|f| f.fract() != 0.0).unwrap_or(true) { return bad(format!("{label} must be a whole number")); }
    if t == "boolean" && !v.is_boolean() { return bad(format!("{label} must be yes or no")); }
    if t == "array" && !v.is_array() { return bad(format!("{label} must be a list")); }
    if t == "object" && !v.is_object() { return bad(format!("{label} must be an object")); }
    if let Some(e) = s.get("enum").and_then(Value::as_array) {
        if !e.iter().any(|x| canon(x) == canon(v)) {
            let list: Vec<String> = e.iter().map(|x| match x { Value::String(s) => s.clone(), o => o.to_string() }).collect();
            return bad(format!("{label} must be one of: {}", list.join(", ")));
        }
    }
    let min = s.get("minimum").or(s.get("min")).and_then(Value::as_f64);
    let max = s.get("maximum").or(s.get("max")).and_then(Value::as_f64);
    if let Some(f) = v.as_f64() {
        if let Some(m) = min { if f < m { return bad(format!("{label} must be at least {}", num(m))); } }
        if let Some(m) = max { if f > m { return bad(format!("{label} must be at most {}", num(m))); } }
    }
    if let Some(txt) = v.as_str() {
        let len = txt.encode_utf16().count() as u64;
        if let Some(m) = s.get("minLength").and_then(Value::as_u64) { if len < m { return bad(format!("{label} must have at least {m} characters")); } }
        if let Some(m) = s.get("maxLength").and_then(Value::as_u64) { if len > m { return bad(format!("{label} must have at most {m} characters")); } }
        if let Some(p) = s.get("pattern").and_then(Value::as_str) { if !pattern_matches(p, txt) { return bad(format!("{label} is not in the expected form")); } }
    }
    if let Some(a) = v.as_array() {
        if let Some(m) = s.get("minItems").and_then(Value::as_u64) { if (a.len() as u64) < m { return bad(format!("{label} needs at least {m} entries")); } }
        if let Some(m) = s.get("maxItems").and_then(Value::as_u64) { if (a.len() as u64) > m { return bad(format!("{label} allows at most {m} entries")); } }
    }
    Ok(())
}

/// The patterns this library's own schemas use, without a regex crate: the colour forms. Any other pattern passes
/// (a pattern in a schema never blocks an edit, as in the editor core when the pattern cannot be compiled).
fn pattern_matches(pattern: &str, s: &str) -> bool {
    if pattern == "^#[0-9a-fA-F]{3,8}$|^[a-z]{3,20}$" {
        let hex = s.strip_prefix('#').map(|h| (3..=8).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(false);
        let name = (3..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase());
        return hex || name;
    }
    true
}

/// A whole props object against an object schema: every error by key (empty when all is well). Required keys that are
/// empty are reported too.
pub fn validate_props(schema: &Value, props: &Map<String, Value>) -> BTreeMap<String, String> {
    let mut errors = BTreeMap::new();
    let p = schema.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
    let required: Vec<&str> = schema.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    for (k, ps) in &p {
        let v = props.get(k);
        if is_empty(v) {
            if required.contains(&k.as_str()) || ps.get("required") == Some(&Value::Bool(true)) {
                errors.insert(k.clone(), ps.get("requiredMessage").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("{} is required", ps.get("title").and_then(Value::as_str).unwrap_or(k))));
            }
            continue;
        }
        if let Some(v) = v { if let Err(e) = validate_value(Some(ps), v) { errors.insert(k.clone(), e); } }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canon_writes_numbers_and_keys_like_javascript() {
        let v = json!({ "b": 1.0, "a": [2.5, -0.0, 240], "c": { "z": null, "y": "q\"x" } });
        assert_eq!(canon(&v), r#"{"a":[2.5,0,240],"b":1,"c":{"y":"q\"x","z":null}}"#);
    }

    #[test]
    fn normalize_fills_ids_parents_props_and_seq() {
        let d = normalize(&json!({ "items": { "c7": { "kind": "card", "x": 1, "y": 2 } }, "links": { "l9": { "from": { "item": "c7", "port": "out" }, "to": { "item": "c7", "port": "in" } } } })).unwrap();
        assert_eq!(d.seq, 9);
        let c = &d.items["c7"];
        assert_eq!((c.id.as_str(), c.parent.clone(), c.w, c.h), ("c7", None, 240.0, 160.0));
        assert_eq!(d.links["l9"].kind(), "flow");
        assert_eq!(normalize(&json!([1])).unwrap_err(), "a storyboard document must be a JSON object");
    }

    #[test]
    fn unknown_fields_survive() {
        let v = json!({ "schema": 1, "seq": 1, "items": { "c1": { "id": "c1", "kind": "card", "x": 0, "y": 0, "w": 240, "h": 160, "parent": null, "props": {}, "mood": "blue" } }, "links": {}, "meta": {}, "plugin": { "a": 1 } });
        let d = normalize(&v).unwrap();
        assert_eq!(canon(&d.to_value()), canon(&v));
        assert_eq!(etag(&d).len(), 64);
    }

    #[test]
    fn props_are_checked_against_the_kind_schema() {
        let s = schema_of(kind("card").unwrap());
        let errs = validate_props(s, json!({ "status": "maybe", "pinned": "yes", "color": "#12" }).as_object().unwrap());
        assert_eq!(errs["status"], "Status must be one of: idea, doing, decided, dropped");
        assert_eq!(errs["pinned"], "Pinned must be yes or no");
        assert_eq!(errs["color"], "A colour like #4a7 or amber");
        assert!(validate_props(s, json!({ "color": "amber", "status": "doing" }).as_object().unwrap()).is_empty());
        assert_eq!(may_contain("thread", "card").unwrap_err(), "a thread holds only reply");
        assert_eq!(may_contain("frame", "reply").unwrap_err(), "a reply belongs in a thread");
        assert_eq!(may_contain("card", "card").unwrap_err(), "card is not a frame or thread");
    }
}
