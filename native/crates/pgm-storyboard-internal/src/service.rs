//! The service (contract § 4): every route behind one HTTP-agnostic call, `handle(method, path, query, body, who)`,
//! so the VibeRoller hub mounts it at `/api/storyboard/` and `jcodepgm storyboard serve` at `/api/` with the same
//! code. Paths are relative to the mount (`boards`, `board/apply`, `file` ...). `who` is the account or OS user: the
//! default `by` of a change. Every write checks the etag it was given (409 with the current document when stale).
//! `board/watch` blocks for up to 25 s ([`crate::file::watch`]): an async host calls `handle` for it on a blocking
//! thread (tokio's `spawn_blocking`), or calls [`Service::watch`] itself. `chat` (GET / POST, 5.93.0) is the board's
//! persistent AI conversation and which AI it uses ([`crate::file::Chat`]); the model call itself is the host's.
use crate::file;
use crate::model::{etag, Doc, Problem};
use crate::ops::{self, Stamp};
use pgm_core_internal::{now_ms, Error, Result};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a route answers: JSON with a status, or bytes with a content type and extra headers (a file).
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Json(u16, Value),
    Bytes { status: u16, mime: String, headers: Vec<(String, String)>, bytes: Vec<u8> },
}

impl Reply {
    /// The HTTP status.
    pub fn status(&self) -> u16 { match self { Reply::Json(s, _) => *s, Reply::Bytes { status, .. } => *status } }
    /// JSON with status 200.
    pub fn ok(v: Value) -> Reply { Reply::Json(200, v) }
    /// `{ "error": "<a plain sentence>" }` with the status.
    pub fn error(status: u16, msg: impl Into<String>) -> Reply { Reply::Json(status, json!({ "error": msg.into() })) }
    /// The JSON body (null for bytes).
    pub fn json(&self) -> &Value { match self { Reply::Json(_, v) => v, Reply::Bytes { .. } => &Value::Null } }
}

fn err_reply(e: Error) -> Reply { let code = e.code(); Reply::error(if code == 502 { 500 } else { code }, e.to_string()) }
fn problem_reply(p: Problem) -> Reply { Reply::Json(400, json!({ "error": p.error, "index": p.index, "path": p.path, "problems": [p] })) }

/// Is this `by` a model (`<harness>:<model>@<provider>`) rather than a person?
pub fn is_ai(by: &str) -> bool { by.contains(':') }

/// The query string as a map (percent-decoded; `+` is a space; a repeated key keeps the last value).
pub fn query_map(q: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for part in q.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        m.insert(url_decode(k), url_decode(v));
    }
    m
}

/// `decodeURIComponent`, forgiving: a bad escape stays as it is.
pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => { out.push(b' '); i += 1; }
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) { Ok(x) => { out.push(x); i += 3; } Err(_) => { out.push(b'%'); i += 1; } }
            }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One folder's storyboard service.
#[derive(Debug, Clone)]
pub struct Service { pub root: PathBuf }

type R = std::result::Result<Reply, Reply>;
fn body_json(body: &[u8]) -> std::result::Result<Value, Reply> {
    if body.iter().all(|b| b.is_ascii_whitespace()) { return Ok(json!({})); }
    serde_json::from_slice(body).map_err(|e| Reply::error(400, format!("the body is not JSON: {e}")))
}
fn need(v: &Value, key: &str) -> std::result::Result<String, Reply> {
    match v.get(key).and_then(Value::as_str).map(str::trim) { Some(s) if !s.is_empty() => Ok(s.to_string()), _ => Err(Reply::error(400, format!("`{key}` is required"))) }
}
fn opt_str(v: &Value, key: &str) -> String { v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string() }
fn ids_of(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Some(Value::String(s)) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        _ => vec![],
    }
}
fn commands_of(v: &Value) -> std::result::Result<Vec<Value>, Reply> {
    match v.get("commands") { Some(Value::Array(a)) => Ok(a.clone()), _ => Err(Reply::error(400, "`commands` must be a list of commands")) }
}

impl Service {
    /// The service over this folder (the boards live in `<root>/.storyboard/`, file paths are relative to it).
    pub fn new(root: impl Into<PathBuf>) -> Service { Service { root: root.into() } }

    /// A board and its etag (404 when there is none).
    pub fn read(&self, name: &str) -> Result<(Doc, String)> { let d = file::read_board(&self.root, name)?; let e = etag(&d); Ok((d, e)) }

    /// The files the board's items point at (`props.file`): kind, size, mtime; `missing: true` when not on disk.
    pub fn files_of(&self, doc: &Doc) -> Map<String, Value> {
        let mut out = Map::new();
        for it in doc.items.values() {
            let f = it.prop_str("file").trim();
            if f.is_empty() || out.contains_key(f) { continue; }
            out.insert(f.to_string(), match file::stat(&self.root, f) {
                Some(i) => json!({ "kind": i.kind, "size": i.size, "mtime": i.mtime }),
                None => json!({ "kind": file::file_kind(f), "size": 0, "mtime": 0, "missing": true }),
            });
        }
        out
    }

    /// Read, check the etag (409 with the current document when it does not match; no check without one), change,
    /// write: the new document and its etag.
    pub fn change(&self, name: &str, given_etag: Option<&str>, f: impl FnOnce(&Doc) -> std::result::Result<Doc, Problem>) -> std::result::Result<(Doc, String), Reply> {
        let (doc, cur) = self.read(name).map_err(err_reply)?;
        if let Some(e) = given_etag.filter(|e| !e.is_empty()) {
            if e != cur { return Err(Reply::Json(409, json!({ "error": "the board changed since you read it", "etag": cur, "doc": doc.to_value() }))); }
        }
        let new = f(&doc).map_err(problem_reply)?.renormalized();
        file::write_board(&self.root, name, &new).map_err(err_reply)?;
        let e = etag(&new);
        Ok((new, e))
    }

    /// Wait for the board to change from `etag` (at most `max_ms`, capped at 25 s): `{ etag, changed }`.
    pub fn watch(&self, name: &str, etag: &str, max_ms: u64) -> Value {
        let (e, changed) = file::watch(&self.root, name, etag, max_ms);
        json!({ "etag": e, "changed": changed })
    }

    /// The same, and the others on the board (5.94.0): with `pv` (the presence version the page knows) the wait also
    /// ends when someone's selection moved; the answer adds `presence` (everyone but `who` + `client`, see
    /// [`crate::presence::others`]) and `pv` now. Without `pv` the presence is answered but never woken for.
    pub fn watch_with(&self, name: &str, etag: &str, pv: Option<u64>, who: &str, client: &str, max_ms: u64) -> Value {
        let wake = || pv.is_some_and(|v| crate::presence::version(&self.root, name) != v);
        let (e, changed) = file::watch_until(&self.root, name, etag, max_ms, wake);
        let (others, v) = crate::presence::others(&self.root, name, who, client, now_ms());
        json!({ "etag": e, "changed": changed, "presence": others, "pv": v })
    }

    /// `POST board/presence { name, client, ids?, gone? }`: this page (`who` + `client`) is on the board with `ids`
    /// selected, or has left it (`gone: true`); answers the others and the version, as the watch does.
    fn presence(&self, body: &[u8], who: &str) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        file::valid_name(&name).map_err(err_reply)?;
        let client = opt_str(&b, "client");
        let ids = ids_of(&b, "ids");
        if ids.len() > 200 { return Err(Reply::error(400, "`ids`: at most 200 selected items")); }
        let who = who.trim();
        if b["gone"] == json!(true) { crate::presence::leave(&self.root, &name, who, &client); }
        else { crate::presence::set(&self.root, &name, who, &client, ids, now_ms()); }
        let (others, v) = crate::presence::others(&self.root, &name, who, &client, now_ms());
        Ok(Reply::ok(json!({ "presence": others, "pv": v })))
    }

    /// The commands of a breakdown: a child card per part (title, text), laid out under the parent, each linked from
    /// the parent by `splits`. Err: no such parent or no parts.
    pub fn breakdown_commands(&self, doc: &Doc, id: &str, parts: &[Value]) -> std::result::Result<Vec<Value>, Problem> {
        let parent = doc.items.get(id).ok_or_else(|| Problem::new(0, format!("no such item: {id}")))?;
        let parts: Vec<(String, String)> = parts.iter().map(|p| match p { Value::String(s) => (s.trim().to_string(), String::new()), o => (opt_str(o, "title"), opt_str(o, "text")) }).filter(|(t, x)| !t.is_empty() || !x.is_empty()).collect();
        if parts.is_empty() { return Err(Problem::new(0, "parts: give at least one part with a title")); }
        let size = crate::model::kind("card").map(|k| k.size).unwrap_or((240.0, 160.0));
        let pos = crate::layout::breakdown(doc, id, parts.len(), size);
        let mut probe = doc.clone();
        let mut cmds = vec![];
        for (i, (title, text)) in parts.iter().enumerate() {
            let cid = probe.next_id("c");
            let mut props = json!({ "title": if title.is_empty() { text.lines().next().unwrap_or("").to_string() } else { title.clone() } });
            if !text.is_empty() { props["text"] = Value::String(text.clone()); }
            let (x, y) = pos.get(i).copied().unwrap_or((parent.x, parent.y + parent.h + crate::layout::GAP));
            cmds.push(json!({ "type": "add", "kind": "card", "id": cid, "x": x, "y": y, "parent": parent.parent, "props": props }));
            let lid = probe.next_id("l");
            cmds.push(json!({ "type": "connect", "id": lid, "from": id, "to": cid, "props": { "kind": "splits" } }));
        }
        Ok(cmds)
    }

    /// One request. `method` GET / POST, `path` relative to the mount (a leading `/` is fine), `query` the raw query
    /// string, `body` the raw body (JSON), `who` the caller (the default `by`).
    pub fn handle(&self, method: &str, path: &str, query: &str, body: &[u8], who: &str) -> Reply {
        let path = path.trim_matches('/');
        let q = query_map(query);
        let r = match (method.to_ascii_uppercase().as_str(), path) {
            ("GET", "boards") => self.boards(),
            ("POST", "boards/new") => self.boards_new(body, who),
            ("POST", "boards/delete") => self.boards_delete(body),
            ("POST", "boards/rename") => self.boards_rename(body),
            ("GET", "board") => self.board(&q),
            ("POST", "board/apply") => self.apply(body, who, false),
            ("POST", "board/propose") => self.apply(body, who, true),
            ("POST", "board/accept") => self.settle(body, "accept"),
            ("POST", "board/reject") => self.settle(body, "reject"),
            ("GET", "board/watch") => {
                let name = q.get("name").cloned().unwrap_or_default();
                if name.is_empty() { Err(Reply::error(400, "`name` is required")) } else if let Err(e) = file::valid_name(&name) { Err(err_reply(e)) } else {
                    let max = q.get("max").and_then(|m| m.parse().ok()).unwrap_or(file::WATCH_MAX_MS);
                    let pv = q.get("pv").and_then(|m| m.parse().ok());
                    Ok(Reply::ok(self.watch_with(&name, q.get("etag").map(String::as_str).unwrap_or(""), pv, who, q.get("client").map(String::as_str).unwrap_or(""), max)))
                }
            }
            ("POST", "board/presence") => self.presence(body, who),
            ("GET", "file") => self.file_get(&q),
            ("POST", "file") => self.file_post(body),
            ("GET", "files") => Ok(Reply::ok(json!({ "files": file::list_files(&self.root, q.get("q").map(String::as_str).unwrap_or(""), q.get("limit").and_then(|l| l.parse().ok())) }))),
            ("POST", "breakdown") => self.breakdown(body, who),
            ("GET", "search") => self.search(&q),
            ("GET", "outline") => self.outline(&q),
            ("POST", "export/workflow") => self.export_workflow(body),
            ("POST", "export/markdown") => self.export_markdown(body),
            ("GET", "chat") => self.chat_get(&q),
            ("POST", "chat") => self.chat_post(body, who),
            _ => Err(Reply::error(404, format!("no such route: {} {}", method.to_ascii_uppercase(), path))),
        };
        match r { Ok(r) | Err(r) => r }
    }

    fn boards(&self) -> R { Ok(Reply::ok(json!({ "folder": self.root.display().to_string(), "boards": file::list_boards(&self.root) }))) }

    fn boards_new(&self, body: &[u8], who: &str) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        file::valid_name(&name).map_err(err_reply)?;
        if file::board_path(&self.root, &name).exists() { return Err(Reply::error(409, format!("there is already a board named {name}"))); }
        let doc = Doc::new(&name, &opt_str(&b, "title"), who, now_ms()).renormalized();
        file::write_board(&self.root, &name, &doc).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "name": name, "etag": etag(&doc), "doc": doc.to_value() })))
    }

    fn boards_delete(&self, body: &[u8]) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        file::delete_board(&self.root, &name).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "ok": true, "name": name })))
    }

    fn boards_rename(&self, body: &[u8]) -> R {
        let b = body_json(body)?;
        let (name, to) = (need(&b, "name")?, need(&b, "to")?);
        let doc = file::rename_board(&self.root, &name, &to).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "name": to, "etag": etag(&doc), "doc": doc.to_value() })))
    }

    fn board(&self, q: &BTreeMap<String, String>) -> R {
        let name = q.get("name").filter(|n| !n.is_empty()).ok_or_else(|| Reply::error(400, "`name` is required"))?;
        let (doc, e) = self.read(name).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "doc": doc.to_value(), "etag": e, "files": self.files_of(&doc) })))
    }

    fn apply(&self, body: &[u8], who: &str, proposal: bool) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        let cmds = commands_of(&b)?;
        let by = { let s = opt_str(&b, "by"); if s.is_empty() { who.trim().to_string() } else { s } };
        if proposal && by.is_empty() { return Err(Reply::error(400, "`by` is required: who proposes")); }
        let stamp = if by.is_empty() { None } else { Some(Stamp::now(&by)) };
        let (_, e) = self.change(&name, b.get("etag").and_then(Value::as_str), |d| if proposal { ops::propose(d, &cmds, stamp.as_ref().unwrap_or(&Stamp::now(&by))) } else { ops::apply_by(d, &cmds, stamp.as_ref()) })?;
        Ok(Reply::ok(json!({ "etag": e, "problems": [] })))
    }

    fn settle(&self, body: &[u8], what: &str) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        let ids = ids_of(&b, "ids");
        if ids.is_empty() { return Err(Reply::error(400, "`ids` is required: the proposals to settle")); }
        let (_, e) = self.change(&name, b.get("etag").and_then(Value::as_str), |d| if what == "accept" { ops::accept(d, &ids) } else { ops::reject(d, &ids) })?;
        Ok(Reply::ok(json!({ "etag": e, "problems": [] })))
    }

    fn file_get(&self, q: &BTreeMap<String, String>) -> R {
        let path = q.get("path").filter(|p| !p.trim().is_empty()).ok_or_else(|| Reply::error(400, "`path` is required"))?;
        let bytes = file::read_bytes(&self.root, path).map_err(err_reply)?;
        Ok(Reply::Bytes { status: 200, mime: file::mime_of(path), headers: vec![("x-sb-kind".into(), file::file_kind(path).into()), ("cache-control".into(), "private, no-store".into())], bytes })
    }

    fn file_post(&self, body: &[u8]) -> R {
        let b = body_json(body)?;
        let path = need(&b, "path")?;
        let info = match (b.get("text").and_then(Value::as_str), b.get("base64").and_then(Value::as_str)) {
            (Some(t), _) => file::write_text(&self.root, &path, t),
            (None, Some(b64)) => { let bytes = pgm_core_internal::unb64(b64).map_err(|e| Reply::error(400, format!("`base64` is not base64: {e}")))?; file::write_bytes(&self.root, &path, &bytes) }
            _ => return Err(Reply::error(400, "give `text` (a text file) or `base64` (an image or other binary file)")),
        }.map_err(err_reply)?;
        Ok(Reply::ok(serde_json::to_value(&info).unwrap_or(Value::Null)))
    }

    fn breakdown(&self, body: &[u8], who: &str) -> R {
        let b = body_json(body)?;
        let (name, id) = (need(&b, "name")?, need(&b, "id")?);
        let parts = b.get("parts").and_then(Value::as_array).cloned().unwrap_or_default();
        let by = { let s = opt_str(&b, "by"); if s.is_empty() { who.trim().to_string() } else { s } };
        let (doc, _) = self.read(&name).map_err(err_reply)?;
        let proposal = b.get("propose").and_then(Value::as_bool).unwrap_or_else(|| is_ai(&by) && doc.ai_proposes(true));
        if proposal && by.is_empty() { return Err(Reply::error(400, "`by` is required: who proposes")); }
        let stamp = if by.is_empty() { None } else { Some(Stamp::now(&by)) };
        let mut made: Vec<String> = vec![];
        let (_, e) = self.change(&name, b.get("etag").and_then(Value::as_str), |d| {
            let cmds = self.breakdown_commands(d, &id, &parts)?;
            made = cmds.iter().filter(|c| c["type"] == "add").filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
            if proposal { ops::propose(d, &cmds, stamp.as_ref().unwrap_or(&Stamp::now(&by))) } else { ops::apply_by(d, &cmds, stamp.as_ref()) }
        })?;
        Ok(Reply::ok(json!({ "etag": e, "ids": made, "proposed": proposal, "problems": [] })))
    }

    fn search(&self, q: &BTreeMap<String, String>) -> R {
        let name = q.get("name").filter(|n| !n.is_empty()).ok_or_else(|| Reply::error(400, "`name` is required"))?;
        let (doc, _) = self.read(name).map_err(err_reply)?;
        Ok(Reply::ok(json!({ "hits": crate::outline::search(&doc, q.get("q").map(String::as_str).unwrap_or("")) })))
    }

    fn outline(&self, q: &BTreeMap<String, String>) -> R {
        let name = q.get("name").filter(|n| !n.is_empty()).ok_or_else(|| Reply::error(400, "`name` is required"))?;
        let (doc, _) = self.read(name).map_err(err_reply)?;
        let ids: Vec<String> = q.get("ids").map(|s| s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default();
        Ok(Reply::ok(json!({ "text": crate::outline::outline(&doc, if ids.is_empty() { None } else { Some(&ids) }) })))
    }

    fn export_workflow(&self, body: &[u8]) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        let (doc, _) = self.read(&name).map_err(err_reply)?;
        let ids = ids_of(&b, "ids");
        let w = crate::export::to_workflow(&doc, if ids.is_empty() { None } else { Some(&ids) }, &name);
        Ok(Reply::ok(json!({ "doc": pgm_workflow_internal::doc::to_value(&w) })))
    }

    /// `GET chat?name=`: the board's AI chat (5.93.0): `{ ai: { provider, model }, messages: [...] }` (empty for a board
    /// with no chat yet; 404 for no such board).
    fn chat_get(&self, q: &BTreeMap<String, String>) -> R {
        let name = q.get("name").filter(|n| !n.is_empty()).ok_or_else(|| Reply::error(400, "`name` is required"))?;
        self.read(name).map_err(err_reply)?;
        let c = file::read_chat(&self.root, name);
        Ok(Reply::ok(json!({ "ai": c.ai, "messages": c.messages })))
    }

    /// `POST chat { name, add?: message | [messages], ai?: { provider, model }, clear?: true }`: appends messages (each
    /// `{ who: "me" | "ai", text, ... }`; `by` and `at` are stamped when missing), sets which AI the board uses (an empty
    /// object or `null` = the person's default), or clears the chat; answers the chat as it is now.
    fn chat_post(&self, body: &[u8], who: &str) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        self.read(&name).map_err(err_reply)?;
        let mut c = file::read_chat(&self.root, &name);
        if b["clear"] == json!(true) { c.messages.clear(); }
        match b.get("ai") {
            Some(Value::Object(o)) => { c.ai = o.iter().filter(|(k, v)| ["provider", "model"].contains(&k.as_str()) && v.is_string()).map(|(k, v)| (k.clone(), v.clone())).collect(); }
            Some(Value::Null) => c.ai.clear(),
            Some(_) => return Err(Reply::error(400, "`ai` is an object { provider, model } or null")),
            None => {}
        }
        let add: Vec<Value> = match b.get("add") { Some(Value::Array(a)) => a.clone(), Some(Value::Object(_)) => vec![b["add"].clone()], Some(Value::Null) | None => vec![], Some(_) => return Err(Reply::error(400, "`add` is a message or a list of messages")) };
        let now = now_ms();
        for mut m in add {
            let Some(o) = m.as_object_mut() else { return Err(Reply::error(400, "a message is an object { who, text }")) };
            let whom = o.get("who").and_then(Value::as_str).unwrap_or("me");
            if !["me", "ai"].contains(&whom) { return Err(Reply::error(400, "a message's `who` is \"me\" or \"ai\"")); }
            o.insert("who".into(), json!(whom));
            if !o.get("by").map(Value::is_string).unwrap_or(false) { o.insert("by".into(), json!(who.trim())); }
            if !o.get("at").map(Value::is_number).unwrap_or(false) { o.insert("at".into(), json!(now)); }
            c.messages.push(m);
        }
        file::write_chat(&self.root, &name, &c).map_err(err_reply)?;
        let c = file::read_chat(&self.root, &name);
        Ok(Reply::ok(json!({ "ai": c.ai, "messages": c.messages })))
    }

    fn export_markdown(&self, body: &[u8]) -> R {
        let b = body_json(body)?;
        let name = need(&b, "name")?;
        let (doc, _) = self.read(&name).map_err(err_reply)?;
        let id = opt_str(&b, "id");
        let text = crate::export::to_markdown(&doc, if id.is_empty() { None } else { Some(&id) }).map_err(|e| Reply::error(404, e))?;
        Ok(Reply::ok(json!({ "text": text })))
    }
}

/// A root that exists, for tests and hosts: makes the folder.
pub fn ensure_root(root: &Path) -> Result<()> { std::fs::create_dir_all(root).map_err(|e| Error::status(500, format!("the folder {} cannot be made: {e}", root.display()))) }

#[cfg(test)]
mod tests {
    use super::*;

    fn svc(tag: &str) -> Service {
        let d = std::env::temp_dir().join(format!("pgm-storyboard-svc-{tag}-{}-{}", std::process::id(), now_ms()));
        ensure_root(&d).unwrap();
        Service::new(d)
    }
    fn post(s: &Service, path: &str, body: Value, who: &str) -> Reply { s.handle("POST", path, "", body.to_string().as_bytes(), who) }
    fn get(s: &Service, path: &str, query: &str) -> Reply { s.handle("GET", path, query, b"", "sponge") }

    #[test]
    fn boards_are_made_changed_with_an_etag_and_refused_when_stale() {
        let s = svc("etag");
        let r = post(&s, "boards/new", json!({ "name": "plan", "title": "The plan" }), "sponge");
        assert_eq!(r.status(), 200, "{:?}", r);
        let e1 = r.json()["etag"].as_str().unwrap().to_string();
        assert_eq!(r.json()["doc"]["meta"]["storyboard"]["by"], "sponge");
        assert_eq!(post(&s, "boards/new", json!({ "name": "plan" }), "sponge").status(), 409);
        assert_eq!(post(&s, "boards/new", json!({ "name": "Bad Name" }), "sponge").status(), 400);
        let r = post(&s, "board/apply", json!({ "name": "plan", "etag": e1, "commands": [{ "type": "add", "kind": "card", "x": 0, "y": 0, "props": { "title": "A" } }] }), "sponge");
        assert_eq!(r.status(), 200, "{:?}", r);
        let e2 = r.json()["etag"].as_str().unwrap().to_string();
        assert_ne!(e1, e2);
        let stale = post(&s, "board/apply", json!({ "name": "plan", "etag": e1, "commands": [{ "type": "delete", "ids": ["c1"] }] }), "sponge");
        assert_eq!(stale.status(), 409);
        assert_eq!(stale.json()["etag"], e2.as_str());
        assert_eq!(stale.json()["doc"]["items"]["c1"]["by"], "sponge", "the current document comes with the 409");
        let bad = post(&s, "board/apply", json!({ "name": "plan", "etag": e2, "commands": [{ "type": "setProp", "ids": ["c1"], "key": "status", "value": "maybe" }] }), "sponge");
        assert_eq!(bad.status(), 400);
        assert_eq!(bad.json()["error"], "Status must be one of: idea, doing, decided, dropped");
        assert_eq!(bad.json()["path"], "status");
        let b = get(&s, "board", "name=plan");
        assert_eq!(b.json()["etag"], e2.as_str(), "a refused patch changes nothing");
        assert_eq!(get(&s, "boards", "").json()["boards"][0]["items"], 1);
        assert_eq!(get(&s, "board", "name=zz").status(), 404);
        assert_eq!(get(&s, "nothing", "").status(), 404);
        assert_eq!(post(&s, "board/apply", json!({ "name": "plan", "commands": "x" }), "sponge").json()["error"], "`commands` must be a list of commands");
        assert_eq!(s.handle("POST", "board/apply", "", b"{ not json", "sponge").status(), 400);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn proposals_breakdown_outline_search_and_export_through_the_routes() {
        let s = svc("routes");
        post(&s, "boards/new", json!({ "name": "p", "title": "P" }), "sponge");
        let e = post(&s, "board/apply", json!({ "name": "p", "commands": [{ "type": "add", "kind": "card", "id": "c1", "x": 0, "y": 0, "props": { "title": "Big idea", "text": "Make it so." } }] }), "sponge").json()["etag"].as_str().unwrap().to_string();
        let r = post(&s, "breakdown", json!({ "name": "p", "etag": e, "id": "c1", "parts": [{ "title": "Part one" }, { "title": "Part two", "text": "details" }], "by": "jcode:deepseek@team" }), "");
        assert_eq!(r.status(), 200, "{:?}", r);
        assert_eq!(r.json()["proposed"], true, "a model's breakdown is a proposal");
        assert_eq!(r.json()["ids"], json!(["c2", "c4"]));
        let doc = get(&s, "board", "name=p").json()["doc"].clone();
        assert_eq!(doc["items"]["c2"]["ghost"]["by"], "jcode:deepseek@team");
        assert_eq!(doc["links"]["l3"]["props"]["kind"], "splits");
        assert_eq!(doc["items"]["c2"]["y"], 184, "laid out under the parent");
        let text = get(&s, "outline", "name=p").json()["text"].as_str().unwrap().to_string();
        assert!(text.contains("- c2 card \"Part one\" [idea] (proposed by jcode:deepseek@team)"), "{text}");
        assert_eq!(get(&s, "search", "name=p&q=part+two").json()["hits"][0]["id"], "c4");
        let acc = post(&s, "board/accept", json!({ "name": "p", "ids": ["c2", "l3"] }), "sponge");
        assert_eq!(acc.status(), 200);
        let rej = post(&s, "board/reject", json!({ "name": "p", "ids": ["c4"] }), "sponge");
        assert_eq!(rej.status(), 200);
        let doc = get(&s, "board", "name=p").json()["doc"].clone();
        assert!(doc["items"]["c2"]["ghost"].is_null() && doc["items"]["c4"].is_null() && doc["links"]["l5"].is_null());
        let w = post(&s, "export/workflow", json!({ "name": "p" }), "sponge");
        assert_eq!(w.json()["doc"]["nodes"].as_array().unwrap().len(), 4, "start, c1, c2, end");
        let md = post(&s, "export/markdown", json!({ "name": "p", "id": "c1" }), "sponge");
        assert!(md.json()["text"].as_str().unwrap().starts_with("# Big idea\n"));
        assert_eq!(post(&s, "board/propose", json!({ "name": "p", "commands": [{ "type": "delete", "ids": ["c1"] }] }), "").json()["error"], "`by` is required: who proposes");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn files_are_read_written_and_listed_inside_the_root() {
        let s = svc("files");
        let w = post(&s, "file", json!({ "path": "docs/a.md", "text": "# A\nhello" }), "sponge");
        assert_eq!(w.status(), 200, "{:?}", w);
        assert_eq!(w.json()["kind"], "markdown");
        let img = post(&s, "file", json!({ "path": "img/dot.png", "base64": pgm_core_internal::b64(&[0x89, b'P', b'N', b'G']) }), "sponge");
        assert_eq!(img.json()["size"], 4);
        match get(&s, "file", "path=docs%2Fa.md") {
            Reply::Bytes { status, mime, headers, bytes } => { assert_eq!((status, mime.as_str()), (200, "text/plain; charset=utf-8")); assert!(headers.contains(&("x-sb-kind".into(), "markdown".into()))); assert_eq!(bytes, b"# A\nhello"); }
            other => panic!("{other:?}"),
        }
        match get(&s, "file", "path=img/dot.png") { Reply::Bytes { mime, .. } => assert_eq!(mime, "image/png"), other => panic!("{other:?}") }
        assert_eq!(get(&s, "file", "path=../etc/passwd").status(), 400);
        assert_eq!(get(&s, "file", "path=nope.md").status(), 404);
        assert_eq!(post(&s, "file", json!({ "path": "x.md" }), "sponge").status(), 400);
        let l = get(&s, "files", "q=md");
        assert_eq!(l.json()["files"][0]["path"], "docs/a.md");
        assert_eq!(url_decode("a%20b+c%2F%C3%BC%zz"), "a b c/ü%zz");
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn presence_goes_through_the_routes_and_wakes_a_watch() {
        let s = svc("presence");
        post(&s, "boards/new", json!({ "name": "p", "title": "P" }), "sponge");
        let e = get(&s, "board", "name=p").json()["etag"].as_str().unwrap().to_string();
        let r = post(&s, "board/presence", json!({ "name": "p", "client": "t1", "ids": ["c1"] }), "sponge");
        assert_eq!((r.status(), r.json()["presence"].as_array().map(Vec::len)), (200, Some(0)), "{r:?}");
        let pv1 = r.json()["pv"].as_u64().unwrap();
        // another page (another client) of the same person sees the first; a watch that knows the version waits, one behind wakes
        let w = s.handle("GET", "board/watch", &format!("name=p&etag={e}&pv=0&max=5000&client=t2"), b"", "sponge");
        assert_eq!((w.json()["changed"].as_bool(), w.json()["presence"][0]["client"].as_str(), w.json()["pv"].as_u64()), (Some(false), Some("t1"), Some(pv1)));
        let t0 = std::time::Instant::now();
        let w2 = s.handle("GET", "board/watch", &format!("name=p&etag={e}&pv={pv1}&max=700&client=t2"), b"", "sponge");
        assert!(t0.elapsed().as_millis() >= 600 && w2.json()["presence"].as_array().map(Vec::len) == Some(1), "waited out: {w2:?}");
        // a move wakes a waiting watch within a poll
        let s2 = s.clone(); let e2 = e.clone();
        let h = std::thread::spawn(move || { let t = std::time::Instant::now(); let w = s2.handle("GET", "board/watch", &format!("name=p&etag={e2}&pv={pv1}&max=5000&client=t2"), b"", "sponge"); (w, t.elapsed()) });
        std::thread::sleep(std::time::Duration::from_millis(200));
        post(&s, "board/presence", json!({ "name": "p", "client": "t1", "ids": ["c2", "c3"] }), "sponge");
        let (w3, dt) = h.join().unwrap();
        assert!(dt.as_millis() < 2000 && w3.json()["presence"][0]["ids"] == json!(["c2", "c3"]) && w3.json()["pv"].as_u64() == Some(pv1 + 1), "{w3:?} after {dt:?}");
        // the asker never sees itself; gone removes the entry; a bad name is refused
        assert_eq!(post(&s, "board/presence", json!({ "name": "p", "client": "t1", "ids": [] }), "sponge").json()["presence"].as_array().map(Vec::len), Some(0));
        let g = post(&s, "board/presence", json!({ "name": "p", "client": "t1", "gone": true }), "sponge");
        assert_eq!(s.handle("GET", "board/watch", &format!("name=p&etag={e}&pv=0&max=10&client=t2"), b"", "sponge").json()["presence"].as_array().map(Vec::len), Some(0));
        assert_eq!(g.status(), 200);
        assert_eq!(post(&s, "board/presence", json!({ "name": "Bad Name", "client": "t1" }), "sponge").status(), 400);
        let _ = std::fs::remove_dir_all(&s.root);
    }

    #[test]
    fn a_boards_chat_persists_follows_a_rename_and_goes_with_a_delete() {
        let s = svc("chat");
        assert_eq!(get(&s, "chat", "name=none").status(), 404);
        post(&s, "boards/new", json!({ "name": "plan", "title": "Plan" }), "sponge");
        let empty = get(&s, "chat", "name=plan");
        assert_eq!((empty.status(), empty.json()["messages"].as_array().map(Vec::len)), (200, Some(0)));
        let r = post(&s, "chat", json!({ "name": "plan", "add": [{ "who": "me", "text": "hello" }, { "who": "ai", "text": "hi", "by": "claude:x@host", "added": 1 }], "ai": { "provider": "p1", "model": "m1", "junk": 1 } }), "sponge");
        assert_eq!(r.status(), 200, "{r:?}");
        let ms = r.json()["messages"].as_array().unwrap().clone();
        assert_eq!((ms.len(), ms[0]["by"].as_str(), ms[1]["by"].as_str(), ms[1]["added"].as_i64()), (2, Some("sponge"), Some("claude:x@host"), Some(1)));
        assert!(ms[0]["at"].is_number());
        assert_eq!(r.json()["ai"], json!({ "provider": "p1", "model": "m1" }));
        // the file: one message per line
        let text = std::fs::read_to_string(file::chat_path(&s.root, "plan")).unwrap();
        assert_eq!(text.lines().filter(|l| l.starts_with("    {\"")).count(), 2, "{text}");
        assert_eq!(post(&s, "chat", json!({ "name": "plan", "add": [{ "who": "them", "text": "x" }] }), "sponge").status(), 400);
        assert_eq!(post(&s, "chat", json!({ "name": "plan", "ai": "x" }), "sponge").status(), 400);
        let c = file::read_chat(&s.root, "plan");
        assert_eq!(c.turns(1), vec![("ai".to_string(), "hi".to_string())]);
        // the chat follows a rename, and a clear empties it but keeps the AI choice
        post(&s, "boards/rename", json!({ "name": "plan", "to": "plan2" }), "sponge");
        assert_eq!(get(&s, "chat", "name=plan2").json()["messages"].as_array().map(Vec::len), Some(2));
        assert!(!file::chat_path(&s.root, "plan").exists());
        let cleared = post(&s, "chat", json!({ "name": "plan2", "clear": true, "ai": null }), "sponge");
        assert_eq!((cleared.json()["messages"].as_array().map(Vec::len), cleared.json()["ai"].as_object().map(|o| o.len())), (Some(0), Some(0)));
        post(&s, "boards/delete", json!({ "name": "plan2" }), "sponge");
        assert!(!file::chat_path(&s.root, "plan2").exists());
        let _ = std::fs::remove_dir_all(&s.root);
    }
}
