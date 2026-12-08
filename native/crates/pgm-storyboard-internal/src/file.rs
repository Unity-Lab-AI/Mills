//! The board file and the folder around it (contract § 3). `<folder>/.storyboard/<name>.board.json` is written by this
//! library only, in one stable layout (2-space JSON; `items` and `links` one entry per line, sorted by id; sorted keys
//! everywhere), so git diffs stay small and two writes of the same document are the same bytes. The folder is the
//! board's root for every `file` path: [`safe_path`] refuses `..`, absolute paths, drive letters and symlinks that
//! point out of it. Also here: listing the folder's files (by kind), reading / writing them, and [`watch`], a cheap
//! mtime poll that wakes a long poll when anyone writes the board.
use crate::model::{canon, etag, normalize, num, Doc};
use pgm_core_internal::{Error, Result};
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Files bigger than this are skipped in listings and refused by `GET file` (20 MB).
pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
/// The folder the boards live in.
pub const BOARD_DIR: &str = ".storyboard";
/// Folders a listing never enters.
pub const SKIPPED_DIRS: &[&str] = &[".git", "node_modules", "target", BOARD_DIR];
const POLL: Duration = Duration::from_millis(500);
/// The longest a watch waits (25 s: inside every proxy's idle limit).
pub const WATCH_MAX_MS: u64 = 25_000;

/// A board name is `[a-z0-9-]{1,40}`.
pub fn valid_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 40 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(Error::status(400, format!("\"{name}\" is not a board name: 1 to 40 of a-z, 0-9 and -")));
    }
    Ok(())
}

/// `<root>/.storyboard/<name>.board.json` (the name is not checked here: see [`valid_name`]).
pub fn board_path(root: &Path, name: &str) -> PathBuf { root.join(BOARD_DIR).join(format!("{name}.board.json")) }

/// A board from disk. 404 when there is none; 500 with the reason when the file is not a storyboard document.
pub fn read_board(root: &Path, name: &str) -> Result<Doc> {
    valid_name(name)?;
    let p = board_path(root, name);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::status(404, format!("no such board: {name}"))),
        Err(e) => return Err(Error::status(500, format!("the board {name} cannot be read: {e}"))),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| Error::status(500, format!("the board file {name}.board.json is not valid JSON: {e}")))?;
    normalize(&v).map_err(|e| Error::status(500, format!("the board file {name}.board.json is broken: {e}")))
}

/// Writes a board atomically (a temporary file, then a rename) in the stable layout; the `.storyboard` folder is made.
pub fn write_board(root: &Path, name: &str, doc: &Doc) -> Result<()> {
    valid_name(name)?;
    let p = board_path(root, name);
    if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| Error::status(500, format!("the {BOARD_DIR} folder cannot be made: {e}")))?; }
    let tmp = root.join(BOARD_DIR).join(format!("{name}.board.json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, render(doc)).map_err(|e| Error::status(500, format!("the board {name} cannot be written: {e}")))?;
    std::fs::rename(&tmp, &p).map_err(|e| { let _ = std::fs::remove_file(&tmp); Error::status(500, format!("the board {name} cannot be written: {e}")) })
}

/// Deletes a board file (404 when there is none).
pub fn delete_board(root: &Path, name: &str) -> Result<()> {
    valid_name(name)?;
    match std::fs::remove_file(board_path(root, name)) {
        Ok(()) => { let _ = std::fs::remove_file(chat_path(root, name)); Ok(()) } // its chat goes with it
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::status(404, format!("no such board: {name}"))),
        Err(e) => Err(Error::status(500, format!("the board {name} cannot be deleted: {e}"))),
    }
}

/// Renames a board (the file and `meta.storyboard.name`); refused when the new name is taken.
pub fn rename_board(root: &Path, name: &str, to: &str) -> Result<Doc> {
    valid_name(to)?;
    let mut doc = read_board(root, name)?;
    if board_path(root, to).exists() { return Err(Error::status(409, format!("there is already a board named {to}"))); }
    if let Some(m) = doc.meta.get_mut("storyboard").and_then(Value::as_object_mut) { m.insert("name".into(), Value::String(to.to_string())); }
    write_board(root, to, &doc)?;
    let chat = read_chat(root, name);
    delete_board(root, name)?;
    if !chat.messages.is_empty() || !chat.ai.is_empty() { write_chat(root, to, &chat)?; } // the chat follows the board
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------------------------------
// the chat next to a board (5.93.0): the AI panel's conversation, persistent, so the AI on a board is one continuing
// talk rather than a question at a time; and which AI the board uses (`ai`: a provider and a model, empty = the
// person's default). `.storyboard/<name>.chat.json`, one message per line, kept to the last `CHAT_KEEP` messages.

/// How many messages a chat file keeps (the oldest go first).
pub const CHAT_KEEP: usize = 400;

/// A board's chat: which AI it uses and the messages so far (`{ who: "me" | "ai", text, by, at, added?, refused? }`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chat { pub ai: Map<String, Value>, pub messages: Vec<Value> }

impl Chat {
    /// The chat as JSON: `{ schema, ai, messages }`.
    pub fn to_value(&self) -> Value { serde_json::json!({ "schema": 1, "ai": self.ai, "messages": self.messages }) }
    /// The last `n` turns as `(who, text)` pairs for a prompt (a message with no text is skipped).
    pub fn turns(&self, n: usize) -> Vec<(String, String)> {
        let start = self.messages.len().saturating_sub(n);
        self.messages[start..].iter().filter_map(|m| { let t = m["text"].as_str().unwrap_or("").trim(); if t.is_empty() { None } else { Some((m["who"].as_str().unwrap_or("me").to_string(), t.to_string())) } }).collect()
    }
}

/// `<root>/.storyboard/<name>.chat.json`.
pub fn chat_path(root: &Path, name: &str) -> PathBuf { root.join(BOARD_DIR).join(format!("{name}.chat.json")) }

/// A board's chat from disk (empty when there is none or the file is broken: a chat is never worth refusing a board for).
pub fn read_chat(root: &Path, name: &str) -> Chat {
    if valid_name(name).is_err() { return Chat::default(); }
    let Ok(text) = std::fs::read_to_string(chat_path(root, name)) else { return Chat::default() };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return Chat::default() };
    Chat { ai: v["ai"].as_object().cloned().unwrap_or_default(), messages: v["messages"].as_array().cloned().unwrap_or_default().into_iter().filter(Value::is_object).collect() }
}

/// Writes a board's chat atomically, one message per line, the last [`CHAT_KEEP`] kept; refused for a board that does
/// not exist (404), so a chat never outlives its board.
pub fn write_chat(root: &Path, name: &str, chat: &Chat) -> Result<()> {
    valid_name(name)?;
    if !board_path(root, name).exists() { return Err(Error::status(404, format!("no such board: {name}"))); }
    let keep = &chat.messages[chat.messages.len().saturating_sub(CHAT_KEEP)..];
    let mut out = String::from("{\n  \"schema\": 1,\n  \"ai\": ");
    pretty(&Value::Object(chat.ai.clone()), 1, &mut out);
    out.push_str(",\n  \"messages\": [");
    for (i, m) in keep.iter().enumerate() { out.push_str(if i == 0 { "\n" } else { ",\n" }); out.push_str("    "); out.push_str(&canon(m)); }
    out.push_str(if keep.is_empty() { "]\n}\n" } else { "\n  ]\n}\n" });
    let p = chat_path(root, name);
    let tmp = root.join(BOARD_DIR).join(format!("{name}.chat.json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, out).map_err(|e| Error::status(500, format!("the chat of {name} cannot be written: {e}")))?;
    std::fs::rename(&tmp, &p).map_err(|e| { let _ = std::fs::remove_file(&tmp); Error::status(500, format!("the chat of {name} cannot be written: {e}")) })
}

/// What `GET boards` lists about one board.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardInfo { pub name: String, pub title: String, pub items: usize, pub links: usize, pub updated_at: u64 }

/// Every board in the folder, by name. A broken board file is listed with its name and no counts rather than hidden.
pub fn list_boards(root: &Path) -> Vec<BoardInfo> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(root.join(BOARD_DIR)) else { return out };
    for e in rd.flatten() {
        let fname = e.file_name().to_string_lossy().to_string();
        let Some(name) = fname.strip_suffix(".board.json") else { continue };
        if valid_name(name).is_err() { continue; }
        let updated_at = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
        match read_board(root, name) {
            Ok(d) => out.push(BoardInfo { name: name.to_string(), title: { let t = d.meta_str("title"); if t.is_empty() { name.to_string() } else { t } }, items: d.items.len(), links: d.links.len(), updated_at }),
            Err(_) => out.push(BoardInfo { name: name.to_string(), title: format!("{name} (broken file)"), items: 0, links: 0, updated_at }),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// the layout

const ENTRY_ORDER: &[&str] = &["id", "kind", "x", "y", "w", "h", "parent", "from", "to", "props", "by", "at", "ghost"];

/// The board as the file holds it: the stable layout described in the module header.
pub fn render(doc: &Doc) -> String {
    let v = doc.to_value();
    let o = v.as_object().cloned().unwrap_or_default();
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"schema\": {},\n  \"seq\": {},\n", num(doc.schema as f64), num(doc.seq as f64)));
    for key in ["items", "links"] {
        out.push_str(&format!("  \"{key}\": {{"));
        let m = o.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
        let mut ids: Vec<&String> = m.keys().collect();
        ids.sort();
        for (i, id) in ids.iter().enumerate() {
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            out.push_str(&format!("    {}: {}", Value::String((*id).clone()), entry_line(&m[*id])));
        }
        out.push_str(if ids.is_empty() { "},\n" } else { "\n  },\n" });
    }
    out.push_str("  \"meta\": ");
    pretty(o.get("meta").unwrap_or(&Value::Object(Map::new())), 1, &mut out);
    let mut rest: Vec<&String> = o.keys().filter(|k| !["schema", "seq", "items", "links", "meta"].contains(&k.as_str())).collect();
    rest.sort();
    for k in rest {
        out.push_str(&format!(",\n  {}: ", Value::String(k.clone())));
        pretty(&o[k], 1, &mut out);
    }
    out.push_str("\n}\n");
    out
}

/// One item or link on one line: the known keys first in a fixed order, the rest sorted, nested values canonical.
fn entry_line(v: &Value) -> String {
    let Some(m) = v.as_object() else { return canon(v) };
    let mut keys: Vec<&String> = m.keys().collect();
    keys.sort_by_key(|k| (ENTRY_ORDER.iter().position(|x| x == k).unwrap_or(ENTRY_ORDER.len()), (*k).clone()));
    let parts: Vec<String> = keys.iter().map(|k| format!("{}: {}", Value::String((*k).clone()), canon(&m[*k]))).collect();
    format!("{{ {} }}", parts.join(", "))
}

/// Pretty JSON with 2-space indentation and sorted keys (for `meta` and any unknown top-level field).
fn pretty(v: &Value, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    match v {
        Value::Object(m) if !m.is_empty() => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push_str("{\n");
            for (i, k) in keys.iter().enumerate() {
                if i > 0 { out.push_str(",\n"); }
                out.push_str(&format!("{pad}  {}: ", Value::String((*k).clone())));
                pretty(&m[*k], depth + 1, out);
            }
            out.push_str(&format!("\n{pad}}}"));
        }
        Value::Array(a) if !a.is_empty() && a.iter().any(|x| x.is_object() || x.is_array()) => {
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() { if i > 0 { out.push_str(",\n"); } out.push_str(&format!("{pad}  ")); pretty(x, depth + 1, out); }
            out.push_str(&format!("\n{pad}]"));
        }
        other => out.push_str(&canon(other)),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the folder's files

/// A path inside the root, from a relative path a client gave. Refused (400): empty, absolute, a drive letter, `..`,
/// a NUL byte, or a symlink along the way that leads out of the root. Both `/` and `\` separate. The result is the
/// plain joined path (it need not exist yet: a write makes it).
pub fn safe_path(root: &Path, rel: &str) -> Result<PathBuf> {
    let rel = rel.trim();
    let bad = |why: &str| Err(Error::status(400, format!("the path \"{rel}\" is not allowed: {why}")));
    if rel.is_empty() { return bad("it is empty"); }
    if rel.contains('\0') { return bad("it holds a NUL byte"); }
    let unified = rel.replace('\\', "/");
    if unified.starts_with('/') || unified.as_bytes().get(1) == Some(&b':') { return bad("it must be relative to the folder"); }
    let mut parts: Vec<&str> = vec![];
    for c in unified.split('/') {
        match c { "" | "." => {} ".." => return bad("it may not leave the folder (..)"), p => parts.push(p) }
    }
    if parts.is_empty() { return bad("it names the folder itself"); }
    let canon_root = root.canonicalize().map_err(|e| Error::status(500, format!("the folder cannot be opened: {e}")))?;
    // every component that exists is checked for a symlink leading out; the first missing one ends the check (what
    // follows does not exist yet, a write makes it)
    let mut cur = root.to_path_buf();
    for p in &parts {
        cur = cur.join(p);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                let target = cur.canonicalize().map_err(|_| Error::status(400, format!("the path \"{rel}\" is not allowed: a link in it points nowhere")))?;
                if !target.starts_with(&canon_root) { return bad("a link in it points out of the folder"); }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    Ok(parts.iter().fold(root.to_path_buf(), |acc, p| acc.join(p)))
}

/// Is this path inside the board folder (`.storyboard`)? Writes there go through the board routes only.
pub fn in_board_dir(rel: &str) -> bool {
    let unified = rel.trim().replace('\\', "/");
    unified.split('/').filter(|c| !c.is_empty() && *c != ".").next() == Some(BOARD_DIR)
}

/// A file's kind by extension: markdown, text, code, image, pdf, other.
pub fn file_kind(path: &str) -> &'static str {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" | "mdx" => "markdown",
        "txt" | "text" | "log" | "csv" | "tsv" | "rst" | "adoc" | "org" | "ini" | "cfg" | "conf" | "env" | "lock" => "text",
        "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "py" | "rb" | "go" | "java" | "kt" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "swift" | "php" | "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "sql" | "html" | "htm" | "css" | "scss" | "less" | "json" | "yaml" | "yml" | "toml" | "xml" | "lua" | "zig" | "dart" | "vue" | "svelte" | "gd" | "glsl" | "wgsl" | "hlsl" | "r" | "jl" | "ex" | "exs" | "erl" | "hs" | "ml" | "scala" | "pl" | "mk" | "cmake" | "dockerfile" | "nix" | "tf" => "code",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" | "tif" | "tiff" => "image",
        "pdf" => "pdf",
        _ => {
            let name = Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
            if ["makefile", "dockerfile", "justfile", "rakefile", "gemfile", "procfile"].contains(&name.as_str()) { "code" } else if ["readme", "license", "changelog", "authors", "notice"].contains(&name.as_str()) { "text" } else { "other" }
        }
    }
}

/// The content type a file is served as: text kinds as `text/plain; charset=utf-8`, images and pdf as their own.
pub fn mime_of(path: &str) -> String {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    match file_kind(path) {
        "markdown" | "text" | "code" => "text/plain; charset=utf-8".into(),
        "pdf" => "application/pdf".into(),
        "image" => match ext.as_str() { "jpg" | "jpeg" => "image/jpeg".into(), "svg" => "image/svg+xml".into(), "ico" => "image/x-icon".into(), "tif" | "tiff" => "image/tiff".into(), e => format!("image/{e}") },
        _ => "application/octet-stream".into(),
    }
}

/// One file of the folder as `GET files` and `GET board`'s `files` describe it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FileInfo { pub path: String, pub kind: &'static str, pub size: u64, pub mtime: u64 }

fn mtime_ms(m: &std::fs::Metadata) -> u64 { m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0) }

/// A file's info (None when it is not a regular file inside the root).
pub fn stat(root: &Path, rel: &str) -> Option<FileInfo> {
    let p = safe_path(root, rel).ok()?;
    let m = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
    Some(FileInfo { path: rel.trim().replace('\\', "/"), kind: file_kind(rel), size: m.len(), mtime: mtime_ms(&m) })
}

/// The folder's files, sorted by path, skipping [`SKIPPED_DIRS`], symlinks and files over [`MAX_FILE_BYTES`]. `q`:
/// every word must occur in the path (case-insensitive). `limit` caps the answer (default 200, at most 2000).
pub fn list_files(root: &Path, q: &str, limit: Option<usize>) -> Vec<FileInfo> {
    let words: Vec<String> = q.split_whitespace().map(|w| w.to_lowercase()).collect();
    let limit = limit.unwrap_or(200).clamp(1, 2000);
    let mut out = vec![];
    let mut seen = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            seen += 1;
            if seen > 200_000 { break; }
            let Ok(m) = e.metadata() else { continue };
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() { continue; }
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() { if !SKIPPED_DIRS.contains(&name.as_str()) { stack.push(e.path()); } continue; }
            if name == ".git" { continue; } // a git worktree's `.git` is a file (`gitdir: ...`), not a folder: as little a card's file as the folder is
            if !ft.is_file() || m.len() > MAX_FILE_BYTES { continue; }
            let rel = e.path().strip_prefix(root).map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/")).unwrap_or(name);
            let lower = rel.to_lowercase();
            if !words.iter().all(|w| lower.contains(w)) { continue; }
            out.push(FileInfo { path: rel.clone(), kind: file_kind(&rel), size: m.len(), mtime: mtime_ms(&m) });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.truncate(limit);
    out
}

/// A file's bytes (404 when missing, 413 when over [`MAX_FILE_BYTES`]).
pub fn read_bytes(root: &Path, rel: &str) -> Result<Vec<u8>> {
    let p = safe_path(root, rel)?;
    let m = std::fs::metadata(&p).map_err(|_| Error::status(404, format!("no such file: {}", rel.trim())))?;
    if !m.is_file() { return Err(Error::status(400, format!("{} is not a file", rel.trim()))); }
    if m.len() > MAX_FILE_BYTES { return Err(Error::status(413, format!("{} is {} MB; a file may be at most {} MB", rel.trim(), m.len() / (1024 * 1024), MAX_FILE_BYTES / (1024 * 1024)))); }
    std::fs::read(&p).map_err(|e| Error::status(500, format!("{} cannot be read: {e}", rel.trim())))
}

/// A file as text (invalid UTF-8 is replaced, never refused).
pub fn read_text(root: &Path, rel: &str) -> Result<String> { Ok(String::from_utf8_lossy(&read_bytes(root, rel)?).into_owned()) }

/// Writes a file (folders made as needed). Refused inside `.storyboard`: boards are written through the board routes.
pub fn write_bytes(root: &Path, rel: &str, bytes: &[u8]) -> Result<FileInfo> {
    if in_board_dir(rel) { return Err(Error::status(400, format!("the {BOARD_DIR} folder is the board's own: use the board routes"))); }
    let p = safe_path(root, rel)?;
    if bytes.len() as u64 > MAX_FILE_BYTES { return Err(Error::status(413, format!("a file may be at most {} MB", MAX_FILE_BYTES / (1024 * 1024)))); }
    if let Some(dir) = p.parent() { std::fs::create_dir_all(dir).map_err(|e| Error::status(500, format!("the folder of {} cannot be made: {e}", rel.trim())))?; }
    if std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) { return Err(Error::status(400, format!("{} is a folder", rel.trim()))); }
    let tmp = p.with_extension(format!("{}.sb-tmp", p.extension().and_then(|e| e.to_str()).unwrap_or("")));
    std::fs::write(&tmp, bytes).map_err(|e| Error::status(500, format!("{} cannot be written: {e}", rel.trim())))?;
    std::fs::rename(&tmp, &p).map_err(|e| { let _ = std::fs::remove_file(&tmp); Error::status(500, format!("{} cannot be written: {e}", rel.trim())) })?;
    stat(root, rel).ok_or_else(|| Error::status(500, format!("{} was written but cannot be read back", rel.trim())))
}

/// [`write_bytes`] for text.
pub fn write_text(root: &Path, rel: &str, text: &str) -> Result<FileInfo> { write_bytes(root, rel, text.as_bytes()) }

/// Is `p` under `root` once both are made absolute (without touching the disk)? For callers that hold a path already.
pub fn is_under(root: &Path, p: &Path) -> bool {
    let norm = |x: &Path| x.components().filter(|c| !matches!(c, Component::CurDir)).collect::<PathBuf>();
    norm(p).starts_with(norm(root))
}

// ---------------------------------------------------------------------------------------------------------------------
// change detection

/// The board's etag as it is on disk now (empty when there is no board or the file is broken).
pub fn current_etag(root: &Path, name: &str) -> String { read_board(root, name).map(|d| etag(&d)).unwrap_or_default() }

fn disk_stamp(p: &Path) -> Option<(u64, u64)> { std::fs::metadata(p).ok().map(|m| (mtime_ms(&m), m.len())) }

/// Waits (at most `max_ms`, capped at [`WATCH_MAX_MS`]) until the board's etag differs from `etag`: a cheap stat every
/// 500 ms, the file is only read when its mtime or size moved. Returns the etag now and whether it changed. Blocking:
/// an async host runs it on a blocking thread (tokio's `spawn_blocking`).
pub fn watch(root: &Path, name: &str, etag: &str, max_ms: u64) -> (String, bool) { watch_until(root, name, etag, max_ms, || false) }

/// [`watch`] that also returns early (with the etag now and `changed: false`) when `wake()` says so at a poll: the
/// service passes the board's presence version moving (5.94.0), so a watch answers others' selections within a poll.
pub fn watch_until(root: &Path, name: &str, etag: &str, max_ms: u64, wake: impl Fn() -> bool) -> (String, bool) {
    let deadline = Instant::now() + Duration::from_millis(max_ms.min(WATCH_MAX_MS));
    let p = board_path(root, name);
    let cur = current_etag(root, name);
    if cur != etag { return (cur, true); }
    if wake() { return (cur, false); }
    let mut stamp = disk_stamp(&p);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return (cur, false); }
        std::thread::sleep(left.min(POLL));
        if wake() { return (current_etag(root, name), false); }
        let now = disk_stamp(&p);
        if now != stamp {
            stamp = now;
            let e = current_etag(root, name);
            if e != etag { return (e, true); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pgm-storyboard-{tag}-{}-{}", std::process::id(), pgm_core_internal::now_ms()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_layout_is_stable_and_round_trips_unknown_fields() {
        let root = tmp("layout");
        let v = json!({ "schema": 1, "seq": 3, "items": { "c2": { "id": "c2", "kind": "card", "x": 10.5, "y": 0, "w": 240, "h": 160, "parent": "f1", "props": { "title": "B", "tags": ["x"] }, "mood": { "z": 1, "a": 2 } }, "f1": { "id": "f1", "kind": "frame", "x": 0, "y": 0, "w": 480, "h": 320, "parent": null, "props": { "title": "F" } } },
            "links": { "l3": { "id": "l3", "from": { "item": "f1", "port": "out" }, "to": { "item": "c2", "port": "in" }, "props": { "kind": "flow", "label": "then" }, "by": "sponge", "at": 5 } },
            "meta": { "storyboard": { "name": "b", "title": "Board", "view": { "zoom": 1.5, "x": 0, "y": 0 } } }, "plugin": { "k": [1, { "b": 2 }] } });
        let d = normalize(&v).unwrap();
        write_board(&root, "b", &d).unwrap();
        let first = std::fs::read(board_path(&root, "b")).unwrap();
        let again = read_board(&root, "b").unwrap();
        assert_eq!(canon(&again.to_value()), canon(&v), "every field, known or not, comes back");
        write_board(&root, "b", &again).unwrap();
        assert_eq!(first, std::fs::read(board_path(&root, "b")).unwrap(), "writing twice gives the same bytes");
        let text = String::from_utf8(first).unwrap();
        assert!(text.contains("\n    \"c2\": { \"id\": \"c2\", \"kind\": \"card\", \"x\": 10.5, \"y\": 0, \"w\": 240, \"h\": 160, \"parent\": \"f1\", \"props\": {\"tags\":[\"x\"],\"title\":\"B\"}, \"mood\": {\"a\":2,\"z\":1} },\n"), "{text}");
        assert!(text.contains("  \"links\": {\n    \"l3\": { \"id\": \"l3\", \"from\": {\"item\":\"f1\",\"port\":\"out\"}, \"to\": {\"item\":\"c2\",\"port\":\"in\"}, \"props\": {\"kind\":\"flow\",\"label\":\"then\"}, \"by\": \"sponge\", \"at\": 5 }\n  },\n"), "{text}");
        assert!(text.ends_with("  \"meta\": {\n    \"storyboard\": {\n      \"name\": \"b\",\n      \"title\": \"Board\",\n      \"view\": {\n        \"x\": 0,\n        \"y\": 0,\n        \"zoom\": 1.5\n      }\n    }\n  },\n  \"plugin\": {\n    \"k\": [\n      1,\n      {\n        \"b\": 2\n      }\n    ]\n  }\n}\n"), "{text}");
        assert_eq!(list_boards(&root)[0].title, "Board");
        assert_eq!(read_board(&root, "zz").unwrap_err().code(), 404);
        assert_eq!(valid_name("Big Board").unwrap_err().code(), 400);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn safe_path_refuses_every_way_out() {
        let root = tmp("safe");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/a.md"), "# a").unwrap();
        assert!(safe_path(&root, "docs/a.md").unwrap().ends_with("docs/a.md"));
        assert!(safe_path(&root, "docs\\new\\b.md").is_ok(), "a Windows path is fine");
        assert!(safe_path(&root, "./docs/a.md").is_ok());
        for bad in ["../x", "docs/../../x", "/etc/passwd", "C:\\x", "", "a\0b", "."] {
            let e = safe_path(&root, bad).unwrap_err();
            assert_eq!(e.code(), 400, "{bad}: {e}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/", root.join("out")).unwrap();
            std::os::unix::fs::symlink(root.join("docs"), root.join("inside")).unwrap();
            assert_eq!(safe_path(&root, "out/etc/passwd").unwrap_err().to_string(), "the path \"out/etc/passwd\" is not allowed: a link in it points out of the folder");
            assert!(safe_path(&root, "inside/a.md").is_ok(), "a link that stays inside is fine");
        }
        assert!(write_text(&root, ".storyboard/x.board.json", "{}").unwrap_err().to_string().contains("board routes"));
        let info = write_text(&root, "notes/new/c.txt", "hello").unwrap();
        assert_eq!((info.kind, info.size), ("text", 5));
        assert_eq!(read_text(&root, "notes/new/c.txt").unwrap(), "hello");
        std::fs::write(root.join(".git"), "gitdir: ../.git/worktrees/x\n").unwrap(); // a git worktree's pointer file
        let files = list_files(&root, "", None);
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["docs/a.md", "notes/new/c.txt"], "symlinks and a worktree's .git file are skipped");
        assert_eq!(list_files(&root, "NEW txt", None).len(), 1);
        assert_eq!(read_bytes(&root, "nope.md").unwrap_err().code(), 404);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn kinds_and_mimes_by_extension() {
        assert_eq!(file_kind("a/b.MD"), "markdown");
        assert_eq!(file_kind("src/main.rs"), "code");
        assert_eq!(file_kind("Makefile"), "code");
        assert_eq!(file_kind("x.png"), "image");
        assert_eq!(file_kind("x.pdf"), "pdf");
        assert_eq!(file_kind("x.bin"), "other");
        assert_eq!(mime_of("x.jpg"), "image/jpeg");
        assert_eq!(mime_of("x.rs"), "text/plain; charset=utf-8");
    }

    #[test]
    fn watch_wakes_on_an_external_write() {
        let root = tmp("watch");
        let d = Doc::new("w", "W", "t", 1);
        write_board(&root, "w", &d).unwrap();
        let e = etag(&d);
        let (r2, e2) = (root.clone(), e.clone());
        let t = std::thread::spawn(move || watch(&r2, "w", &e2, 5000));
        std::thread::sleep(Duration::from_millis(700));
        let changed = crate::ops::apply(&d, &[json!({ "type": "add", "kind": "sticky", "x": 0, "y": 0 })]).unwrap();
        write_board(&root, "w", &changed).unwrap();
        let started = Instant::now();
        let (new_etag, moved) = t.join().unwrap();
        assert!(moved && new_etag == etag(&changed), "the watch sees the new etag");
        assert!(started.elapsed() < Duration::from_millis(2000), "and wakes within a poll");
        assert_eq!(watch(&root, "w", &new_etag, 600), (new_etag.clone(), false), "nothing changed: it times out quietly");
        assert_eq!(watch(&root, "w", "stale", 600), (new_etag, true), "a stale etag answers at once");
        let _ = std::fs::remove_dir_all(root);
    }
}
