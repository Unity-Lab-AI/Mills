//! Autodoc readers (T-424; team note plans/autodoc.md): what the auto-documentation reads out of source files, built on
//! [`crate::repomap`] (its scrubber and its symbol scanner; no compiler, no rustdoc JSON, no `target/`). Each reader
//! takes a file's path and text and returns plain data; the docs wiki's pages are made from it by
//! `pgm-collab-internal::autodoc`. The same text always gives the same answer, and no reader panics on any input.
//!
//! - [`read_module`]: a Rust or JavaScript / TypeScript file as a module: its header comment (`//!`, or the comment
//!   at the top of a script), its public items (Rust `pub`, `pub` methods of inherent impls, the methods of a `pub
//!   trait`; JavaScript what the file exports, ESM or CommonJS) with signature and doc comment (`///`, `/** */`, `//`
//!   lines right above), and why the reader could not follow it (not text, braces that do not balance)
//! - [`read_routes`]: HTTP route paths written in the code (`"/api/…"`, `app.get("/x")`), and whether the file's
//!   header describes them
//! - [`read_tools`]: MCP tool lists (`{ name, description, inputSchema }` in JSON or JavaScript)
//! - [`read_config_keys`]: config keys the code reads (`cfg.get("k")`, `cfg["k"]`, `CFG.k`)
//! - [`read_cli`]: command-line programs (a Rust `main.rs` / `src/bin/*.rs`, a Node script) and their usage lines
//! - [`read_versions`], [`cargo_package`], [`read_data`]: versions.json / Cargo.toml / package.json, and the top-level
//!   keys of JSON and TOML data files
use crate::repomap::{self, Language, SymbolKind};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

/// A doc comment longer than this is cut (with " …").
pub const MAX_DOC_CHARS: usize = 1500;
/// Files over this are not read (repomap's own limit).
pub const MAX_FILE_BYTES: usize = 512 * 1024;

/// One public item of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Unique in a project: `rs:<repo path>::<name>` / `js:<repo path>::<name>` (`#2` … for a name met again).
    pub id: String,
    /// `alpha`, `Type::method`, `Class.method`.
    pub name: String,
    pub kind: SymbolKind,
    /// One line, as repomap gives it.
    pub signature: String,
    pub doc: Option<String>,
    /// A short hash of the signature: a text filling this item's gap names it, so it goes stale when the code changes.
    pub sig: String,
}

/// A source file read as a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    pub language: Language,
    pub header: Option<String>,
    pub items: Vec<Item>,
    /// Top-level functions and classes a script defines without exporting them (names only, no gaps).
    pub others: Vec<String>,
    /// Why the reader could not follow the file; `None` = read.
    pub problem: Option<String>,
}

impl Module {
    /// The id of the module's own gaps (no header, unparsable): `rs:<path>` / `js:<path>`.
    pub fn id(&self) -> String { format!("{}:{}", prefix(self.language), self.path) }
}

fn prefix(l: Language) -> &'static str { if l == Language::Rust { "rs" } else { "js" } }

/// A short, stable hash of a text (the gap markers' `sig`).
pub fn sig_of(text: &str) -> String { crate::short_hash(&text.split_whitespace().collect::<Vec<_>>().join(" "))[..8].to_string() }

fn cut_doc(s: String) -> String {
    let s = s.trim().to_string();
    if s.chars().count() <= MAX_DOC_CHARS { return s; }
    let mut t: String = s.chars().take(MAX_DOC_CHARS).collect();
    t.push_str(" …");
    t
}
fn strip_one(s: &str, p: &str) -> String { let r = s.trim_start().strip_prefix(p).unwrap_or(s.trim_start()); r.strip_prefix(' ').unwrap_or(r).trim_end().to_string() }

/// The block comment that ends on line `i` (`*/`), read upwards to its `/*`; its lines without the stars.
fn block_above(lines: &[String], i: usize) -> Option<Vec<String>> {
    let mut j = i as isize;
    let mut out = vec![];
    while j >= 0 && i as isize - j < 200 {
        let t = lines[j as usize].trim();
        out.push(t.to_string());
        if t.starts_with("/*") { break; }
        j -= 1;
    }
    if j < 0 || !lines[j as usize].trim().starts_with("/*") { return None; }
    out.reverse();
    let n = out.len();
    let mut body = vec![];
    for (k, l) in out.into_iter().enumerate() {
        let mut l = l;
        if k == 0 { l = l.trim_start_matches("/**").trim_start_matches("/*!").trim_start_matches("/*").to_string(); }
        if k == n - 1 { l = l.trim_end_matches("*/").to_string(); }
        let l = l.trim();
        let l = l.strip_prefix('*').map(|x| x.strip_prefix(' ').unwrap_or(x)).unwrap_or(l);
        body.push(l.trim_end().to_string());
    }
    while body.first().is_some_and(|l| l.is_empty()) { body.remove(0); }
    while body.last().is_some_and(|l| l.is_empty()) { body.pop(); }
    Some(body)
}

/// The doc comment of the item on 1-based `line`: Rust `///` lines or a `/** */` block above it (attributes skipped);
/// JavaScript a `/** */` (or `/* */`) block or `//` lines right above it (decorators skipped).
pub fn doc_above(lines: &[String], line: usize, rust: bool) -> Option<String> {
    if line < 2 { return None; }
    let mut i = line as isize - 2;
    // attributes / decorators
    while i >= 0 {
        let t = lines[i as usize].trim();
        if rust && (t.starts_with("#[") || t.starts_with("#![")) { i -= 1; continue; }
        if !rust && t.starts_with('@') { i -= 1; continue; }
        if rust && t.ends_with(']') && !t.starts_with("//") {
            // the end of an attribute over several lines
            let mut j = i - 1;
            while j >= 0 && i - j < 30 && !lines[j as usize].trim().starts_with("#[") { j -= 1; }
            if j >= 0 && lines[j as usize].trim().starts_with("#[") { i = j - 1; continue; }
        }
        break;
    }
    if i < 0 { return None; }
    let t = lines[i as usize].trim();
    let body: Vec<String> = if t.ends_with("*/") {
        let b = block_above(lines, i as usize)?;
        if rust && !lines[(i as usize + 1).saturating_sub(b.len().max(1))].trim().starts_with("/**") && !b.is_empty() {
            // a plain /* */ above a Rust item is not a doc comment; only /** */ is
            let start = (0..=i as usize).rev().find(|k| lines[*k].trim().starts_with("/*"))?;
            if !lines[start].trim().starts_with("/**") { return None; }
        }
        b
    } else {
        let mark = if rust { "///" } else { "//" };
        let mut v = vec![];
        while i >= 0 {
            let l = lines[i as usize].trim();
            if !l.starts_with(mark) || (rust && l.starts_with("////")) { break; }
            v.push(strip_one(l, mark));
            i -= 1;
        }
        v.reverse();
        v
    };
    let s = body.join("\n");
    if s.trim().is_empty() { None } else { Some(cut_doc(s)) }
}

/// The module's header: Rust `//!` lines (or `/*! */`) at the top; a script's first comment (after a shebang and
/// `'use strict'`).
pub fn header(lines: &[String], rust: bool) -> Option<String> {
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.is_empty() || t.starts_with("#!") && (!rust || t.starts_with("#![")) || (!rust && (t == "'use strict';" || t == "\"use strict\";" || t == "'use strict'" || t == "\"use strict\"")) { i += 1; continue; }
        break;
    }
    if i >= lines.len() { return None; }
    let t = lines[i].trim();
    let mut out = vec![];
    let after; // the first line after the comment
    if t.starts_with("/*") && (!rust || t.starts_with("/*!")) {
        let end = (i..lines.len()).find(|k| lines[*k].contains("*/"))?;
        out = block_above(lines, end)?;
        after = end + 1;
    } else {
        let mark = if rust { "//!" } else { "//" };
        let mut j = i;
        while j < lines.len() && lines[j].trim().starts_with(mark) { out.push(strip_one(lines[j].trim(), mark)); j += 1; }
        after = j;
    }
    // a script's first comment right on top of a declaration is that declaration's doc, not the file's header
    if !rust && lines.get(after).is_some_and(|l| { let t = l.trim(); !t.is_empty() && !t.contains("use strict") }) { return None; }
    let s = out.join("\n");
    if s.trim().is_empty() { None } else { Some(cut_doc(s)) }
}

/// Why a Rust file does not parse (syn's parser, the whole file; nothing is compiled), or `None`. A fragment meant for
/// `include!` (an expression, statements, or an impl's items) parses too.
fn rust_problem(text: &str) -> Option<String> {
    let e = syn::parse_file(text).err()?;
    let fragment = syn::parse_str::<syn::Expr>(text).is_ok() || syn::parse_str::<syn::Block>(&format!("{{\n{text}\n}}")).is_ok() || syn::parse_str::<syn::ItemImpl>(&format!("impl X {{\n{text}\n}}")).is_ok();
    (!fragment).then(|| format!("it does not parse as Rust ({e})"))
}

/// Why a script cannot be followed, or `None`: a small tokenizer (strings, template literals with `${}`, comments,
/// regular expression literals) checks that every bracket closes the one it should and nothing is left open.
pub fn js_problem(text: &str) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let (mut i, mut line) = (0usize, 1usize);
    // the open brackets; a template literal's `${` is pushed as '$' so its `}` resumes the template
    let mut stack: Vec<(char, usize)> = vec![];
    let mut prev = ' '; // the last significant character (decides whether "/" starts a regular expression)
    let mut prev_word = String::new();
    let mut template_depth: Vec<usize> = vec![];
    let close_of = |o: char| match o { '(' => ')', '[' => ']', _ => '}' };
    // inside a template literal (from its opening backtick or a `}` closing its `${`): read to the end or the next `${`
    let read_template = |i: &mut usize, line: &mut usize| -> Result<bool, String> {
        while *i < n {
            match c[*i] {
                '\\' => { *i += 2; continue; }
                '\n' => *line += 1,
                '`' => { *i += 1; return Ok(false); }
                '$' if c.get(*i + 1) == Some(&'{') => { *i += 2; return Ok(true); }
                _ => {}
            }
            *i += 1;
        }
        Err("a template literal is never closed".into())
    };
    if text.starts_with("#!") { while i < n && c[i] != '\n' { i += 1; } }
    while i < n {
        let ch = c[i];
        match ch {
            '\n' => { line += 1; i += 1; continue; }
            ' ' | '\t' | '\r' => { i += 1; continue; }
            '/' if c.get(i + 1) == Some(&'/') => { while i < n && c[i] != '\n' { i += 1; } continue; }
            '/' if c.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < n && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) { if c[i] == '\n' { line += 1; } i += 1; }
                if i >= n { return Some(format!("a comment opened before line {line} is never closed")); }
                i += 2; continue;
            }
            '/' => {
                let regex = !(prev.is_alphanumeric() || "_$)]}".contains(prev)) || ["return", "typeof", "case", "in", "of", "new", "delete", "void", "throw", "else", "do", "yield", "await"].contains(&prev_word.as_str());
                if regex {
                    i += 1; let mut class = false;
                    while i < n && c[i] != '\n' { match c[i] { '\\' => i += 1, '[' => class = true, ']' => class = false, '/' if !class => break, _ => {} } i += 1; }
                    if i >= n || c[i] == '\n' { return Some(format!("a regular expression on line {line} is never closed")); }
                    i += 1; while i < n && c[i].is_ascii_alphabetic() { i += 1; }
                    prev = 'x'; prev_word.clear(); continue;
                }
            }
            '\'' | '"' => {
                let q = ch; i += 1;
                while i < n && c[i] != q { if c[i] == '\\' { i += 1; } else if c[i] == '\n' { return Some(format!("a string on line {line} is never closed")); } i += 1; }
                if i >= n { return Some(format!("a string on line {line} is never closed")); }
                i += 1; prev = 'x'; prev_word.clear(); continue;
            }
            '`' => {
                i += 1;
                match read_template(&mut i, &mut line) { Ok(true) => { stack.push(('$', line)); template_depth.push(stack.len()); } Ok(false) => {} Err(e) => return Some(format!("{e} (from line {line})")) }
                prev = 'x'; prev_word.clear(); continue;
            }
            '(' | '[' | '{' => stack.push((ch, line)),
            ')' | ']' | '}' => {
                match stack.pop() {
                    Some(('$', _)) if ch == '}' => {
                        template_depth.pop();
                        i += 1;
                        match read_template(&mut i, &mut line) { Ok(true) => { stack.push(('$', line)); template_depth.push(stack.len()); } Ok(false) => {} Err(e) => return Some(e) }
                        prev = 'x'; prev_word.clear(); continue;
                    }
                    Some((o, _)) if o != '$' && close_of(o) == ch => {}
                    Some((o, l)) => return Some(format!("line {line}: \"{ch}\" closes the \"{}\" opened on line {l}", if o == '$' { "${".to_string() } else { o.to_string() })),
                    None => return Some(format!("line {line}: \"{ch}\" closes nothing")),
                }
            }
            _ => {}
        }
        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
            let s = i; while i < n && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') { i += 1; }
            prev_word = c[s..i].iter().collect(); prev = c[i - 1]; continue;
        }
        prev = ch; prev_word.clear(); i += 1;
    }
    stack.last().map(|(o, l)| format!("the \"{}\" opened on line {l} is never closed", if *o == '$' { "${".to_string() } else { o.to_string() }))
}

fn cjs_exports(text: &str) -> Vec<(String, String)> {
    static OBJ: OnceLock<Regex> = OnceLock::new();
    static ONE: OnceLock<Regex> = OnceLock::new();
    static NAME: OnceLock<Regex> = OnceLock::new();
    let obj = OBJ.get_or_init(|| Regex::new(r"(?s)module\.exports\s*=\s*\{(.*?)\}\s*;?\s*(?:\n|$)").unwrap());
    let one = ONE.get_or_init(|| Regex::new(r"(?m)^\s*(?:module\.)?exports\.([A-Za-z_$][\w$]*)\s*=\s*(?:([A-Za-z_$][\w$]*)\s*;?\s*$)?").unwrap());
    let name = NAME.get_or_init(|| Regex::new(r"(?m)^\s*module\.exports\s*=\s*([A-Za-z_$][\w$]*)\s*;?\s*$").unwrap());
    let mut out: Vec<(String, String)> = vec![];
    for c in obj.captures_iter(text) {
        // entries at the object's own level: split on commas outside brackets
        let body = &c[1];
        let mut depth = 0i32; let mut cur = String::new(); let mut parts = vec![];
        for ch in body.chars() {
            match ch { '{' | '(' | '[' => depth += 1, '}' | ')' | ']' => depth -= 1, _ => {} }
            if ch == ',' && depth == 0 { parts.push(std::mem::take(&mut cur)); } else { cur.push(ch); }
        }
        parts.push(cur);
        for p in parts {
            let p = p.trim();
            let p = p.split("//").next().unwrap_or("").trim();
            if p.is_empty() || p.starts_with("...") { continue; }
            let (k, v) = match p.split_once(':') { Some((k, v)) => (k.trim(), v.trim()), None => (p.split('(').next().unwrap_or("").trim(), p.split('(').next().unwrap_or("").trim()) };
            let k = k.trim_matches(['\'', '"']).trim_start_matches("async ").trim();
            let ident = |s: &str| s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') && !s.is_empty();
            if !ident(k) { continue; }
            let local = if ident(v) { v.to_string() } else { k.to_string() };
            out.push((k.to_string(), local));
        }
    }
    for c in one.captures_iter(text) { let k = c[1].to_string(); let l = c.get(2).map(|m| m.as_str().to_string()).unwrap_or_else(|| k.clone()); out.push((k, l)); }
    for c in name.captures_iter(text) { out.push((c[1].to_string(), c[1].to_string())); }
    let mut seen = BTreeSet::new();
    out.retain(|(k, _)| seen.insert(k.clone()));
    out
}

/// A Rust or JavaScript / TypeScript file read as a module (see the module doc). `text` is `None` when the file is
/// not UTF-8 text.
pub fn read_module(path: &str, text: Option<&str>) -> Module {
    let path = path.replace('\\', "/");
    let language = Language::of_path(&path);
    let rust = language == Language::Rust;
    let mut m = Module { path: path.clone(), language, header: None, items: vec![], others: vec![], problem: None };
    let Some(text) = text else { m.problem = Some("it is not UTF-8 text".into()); return m };
    if text.len() > MAX_FILE_BYTES { m.problem = Some(format!("it is too big to read ({} KiB; the reader stops at {} KiB)", text.len() / 1024, MAX_FILE_BYTES / 1024)); return m; }
    if text.contains('\0') { m.problem = Some("it has NUL bytes (not source text)".into()); return m; }
    let lines = repomap::orig_lines(text);
    m.header = header(&lines, rust);
    m.problem = if rust { rust_problem(text) } else { js_problem(text) };
    let map = repomap::extract(&path, text);
    let syms = map.symbols;
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut push = |m: &mut Module, name: String, s: &repomap::Symbol| {
        let n = names.entry(name.clone()).or_insert(0); *n += 1;
        let id = if *n == 1 { format!("{}:{}::{}", prefix(language), path, name) } else { format!("{}:{}::{}#{}", prefix(language), path, name, n) };
        m.items.push(Item { id, name, kind: s.kind, signature: s.signature.clone(), doc: doc_above(&lines, s.line, rust), sig: sig_of(&s.signature) });
    };
    if rust {
        // the impl / trait each method sits in, by line range
        let owners: Vec<(usize, usize, bool, bool, String)> = syms.iter().filter(|s| matches!(s.kind, SymbolKind::Impl | SymbolKind::Trait)).map(|s| {
            let trait_impl = s.kind == SymbolKind::Impl && s.signature.contains(" for ");
            let public_trait = s.kind == SymbolKind::Trait && s.signature.starts_with("pub ");
            (s.line, s.end_line.unwrap_or(usize::MAX), trait_impl, public_trait, s.name.clone())
        }).collect();
        for s in &syms {
            match s.kind {
                SymbolKind::Impl | SymbolKind::Module | SymbolKind::Heading | SymbolKind::Key => {}
                SymbolKind::Method => {
                    let Some(o) = owners.iter().filter(|o| o.0 < s.line && s.line <= o.1).min_by_key(|o| o.1.saturating_sub(o.0)) else { continue };
                    let in_trait = owners.iter().any(|t| t.0 == o.0 && !t.2 && t.3) || (o.3);
                    if o.2 { continue; } // a trait's impl: the trait documents it
                    if !(s.signature.starts_with("pub ") || in_trait) { continue; }
                    push(&mut m, format!("{}::{}", o.4, s.name), s);
                }
                _ => { if s.signature.starts_with("pub ") { push(&mut m, s.name.clone(), s); } }
            }
        }
    } else {
        let cjs = cjs_exports(text);
        let by_name: HashMap<&str, &repomap::Symbol> = syms.iter().filter(|s| s.kind != SymbolKind::Method).map(|s| (s.name.as_str(), s)).collect();
        let exported_class = |c: &str| syms.iter().any(|s| s.kind == SymbolKind::Class && s.name == c && (s.visibility == repomap::Visibility::Public && s.signature.starts_with("export") || cjs.iter().any(|(_, l)| l == c)));
        let mut done: BTreeSet<String> = BTreeSet::new();
        for s in &syms {
            match s.kind {
                SymbolKind::Method => {
                    let class = s.signature.split('.').next().unwrap_or("");
                    if s.visibility == repomap::Visibility::Public && exported_class(class) && !s.name.starts_with('_') { push(&mut m, format!("{class}.{}", s.name), s); }
                }
                SymbolKind::Heading | SymbolKind::Key | SymbolKind::Impl | SymbolKind::Module => {}
                _ => {
                    let esm = s.visibility == repomap::Visibility::Public && s.signature.starts_with("export");
                    let cj = cjs.iter().find(|(_, l)| *l == s.name);
                    if esm { done.insert(s.name.clone()); push(&mut m, s.name.clone(), s); }
                    else if let Some((k, _)) = cj { if done.insert(k.clone()) { push(&mut m, k.clone(), s); } }
                    else if matches!(s.kind, SymbolKind::Function | SymbolKind::Class) { m.others.push(s.name.clone()); }
                }
            }
        }
        for (k, l) in &cjs { if !done.contains(k) && !by_name.contains_key(l.as_str()) { m.others.push(format!("{k} (exported)")); } }
    }
    m
}

/// A route path written in the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route { pub method: String, pub path: String, pub file: String, pub described: bool }

/// The HTTP route paths of one file: string literals that start like a route (`/api/`, `/internal/`, `/v1/`, `/node/`,
/// `/llm/`, `/hooks/`, `/auth/`) and Express-style `app.get("/x")`, with the method when the line says it; a line that
/// calls a route (`fetch(`, a link, an HTTP client) is skipped. `described`:
/// the file's header names the path (or its last segment as `/segment`). A path ending in `/` is a prefix.
pub fn read_routes(path: &str, text: &str) -> Vec<Route> {
    static LIT: OnceLock<Regex> = OnceLock::new();
    static EXP: OnceLock<Regex> = OnceLock::new();
    let lit = LIT.get_or_init(|| Regex::new(r#"["'`](/(?:api|internal|v[0-9]+|node|llm|hooks?|webhooks?|auth|oauth)/[A-Za-z0-9_\-./:{}*]*)["'`]"#).unwrap());
    let exp = EXP.get_or_init(|| Regex::new(r#"\b(?:app|router|server|r)\.(get|post|put|patch|delete|all)\(\s*["'`](/[A-Za-z0-9_\-./:{}*]*)["'`]"#).unwrap());
    let rust = Language::of_path(path) == Language::Rust;
    let lines = repomap::orig_lines(text);
    let head = header(&lines, rust).unwrap_or_default();
    let mut seen: BTreeMap<(String, String), ()> = BTreeMap::new();
    for l in &lines {
        let t = l.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with('#') { continue; }
        // a client calling a route is not a route of this file
        if ["fetch(", "axios", "XMLHttpRequest", "EventSource(", "WebSocket(", "href", "location.", "navigator.", "sendBeacon", "reqwest", ".post(&", ".get(&", "Request::"].iter().any(|c| l.contains(c)) { continue; }
        let method_of = |l: &str| -> String {
            let u = l.to_ascii_uppercase();
            for m in ["POST", "PUT", "PATCH", "DELETE", "GET"] { if u.contains(&format!("METHOD::{m}")) || u.contains(&format!("\"{m}\"")) || u.contains(&format!("'{m}'")) || u.contains(&format!(".{m}(")) { return m.to_string(); } }
            "ANY".to_string()
        };
        for c in exp.captures_iter(l) { seen.insert((c[1].to_ascii_uppercase().replace("ALL", "ANY"), c[2].to_string()), ()); }
        for c in lit.captures_iter(l) { let p = c[1].to_string(); if p.len() > 1 { seen.insert((method_of(l), p), ()); } }
    }
    // one entry per path: a method named beats ANY
    let mut by_path: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for ((m, p), _) in seen { by_path.entry(p).or_default().insert(m); }
    let mut out = vec![];
    for (p, ms) in by_path {
        let named: Vec<&String> = ms.iter().filter(|m| *m != "ANY").collect();
        let last = p.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        // named: the path, or "/<last>", or its folder with the last segment as a word (`/api/board/{create,task}`)
        let folder = p.trim_end_matches('/').rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let word = |w: &str| head.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).any(|x| x == w);
        let described = head.contains(p.as_str()) || (!last.is_empty() && (head.contains(&format!("/{last}")) || folder.len() > 1 && head.contains(folder) && word(last)));
        if named.is_empty() { out.push(Route { method: "ANY".into(), path: p.clone(), file: path.to_string(), described }); }
        for m in named { out.push(Route { method: m.clone(), path: p.clone(), file: path.to_string(), described }); }
    }
    out
}

/// An MCP tool in a tool list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool { pub name: String, pub description: String, pub file: String }

/// The MCP tools of one file: JSON (any object with a string `name` and an `inputSchema` / `input_schema` /
/// `parameters`) or JavaScript (`{ name: 'x', description: …, inputSchema: … }`). `Err` when a JSON file does not parse.
pub fn read_tools(path: &str, text: &str) -> Result<Vec<Tool>, String> {
    let mut out = vec![];
    if Language::of_path(path) == Language::Json {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("it is not valid JSON ({e})"))?;
        fn walk(v: &serde_json::Value, file: &str, out: &mut Vec<Tool>, depth: usize) {
            if depth > 12 { return; }
            match v {
                serde_json::Value::Object(m) => {
                    if let Some(n) = m.get("name").and_then(|x| x.as_str()) {
                        if ["inputSchema", "input_schema", "parameters"].iter().any(|k| m.contains_key(*k)) {
                            out.push(Tool { name: n.to_string(), description: m.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(), file: file.to_string() });
                            return;
                        }
                    }
                    for x in m.values() { walk(x, file, out, depth + 1); }
                }
                serde_json::Value::Array(a) => { for x in a { walk(x, file, out, depth + 1); } }
                _ => {}
            }
        }
        walk(&v, path, &mut out, 0);
        return Ok(out);
    }
    if !text.contains("inputSchema") { return Ok(out); }
    static NAME: OnceLock<Regex> = OnceLock::new();
    static DESC: OnceLock<Regex> = OnceLock::new();
    let name = NAME.get_or_init(|| Regex::new(r#"\{\s*name:\s*['"]([A-Za-z0-9_\-]+)['"]\s*,"#).unwrap());
    let desc = DESC.get_or_init(|| Regex::new(r#"^\s*description:\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\]|\\.)*)`)"#).unwrap());
    for c in name.captures_iter(text) {
        let end = c.get(0).map(|m| m.end()).unwrap_or(0);
        let rest = &text[end..];
        let window: String = rest.chars().take(4000).collect();
        if !window.contains("inputSchema") { continue; }
        let d = desc.captures(&window).and_then(|d| d.get(1).or(d.get(2)).or(d.get(3)).map(|x| x.as_str().replace("\\'", "'").replace("\\\"", "\""))).unwrap_or_default();
        out.push(Tool { name: c[1].to_string(), description: d, file: path.to_string() });
    }
    Ok(out)
}

/// The config keys one file reads: Rust `cfg.get("k")`, `cfg["k"]`, `config.get("k")`; JavaScript `CFG.k`, `CFG['k']`,
/// `OWN_CFG.k`, `cfg['k']`, `config['k']`. Sorted, each once.
pub fn read_config_keys(path: &str, text: &str) -> Vec<String> {
    static RS: OnceLock<Regex> = OnceLock::new();
    static JS: OnceLock<Regex> = OnceLock::new();
    let rs = RS.get_or_init(|| Regex::new(r#"\b(?:cfg|config)(?:\.get\(\s*|\[)"([A-Za-z_][A-Za-z0-9_]*)""#).unwrap());
    let js = JS.get_or_init(|| Regex::new(r#"\b(?:(?:CFG|OWN_CFG)\.([A-Za-z_][A-Za-z0-9_]*)|(?:CFG|OWN_CFG|cfg|config)\[['"]([A-Za-z_][A-Za-z0-9_]*)['"]\])"#).unwrap());
    let mut out = BTreeSet::new();
    let lang = Language::of_path(path);
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("//") || t.starts_with('*') { continue; }
        if lang == Language::Rust { for c in rs.captures_iter(l) { out.insert(c[1].to_string()); } }
        else if matches!(lang, Language::JavaScript | Language::TypeScript) { for c in js.captures_iter(l) { if let Some(k) = c.get(1).or(c.get(2)) { out.insert(k.as_str().to_string()); } } }
    }
    out.into_iter().collect()
}

/// A command-line program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli { pub file: String, pub kind: &'static str, pub usage: Vec<String>, pub header: Option<String> }

/// Is this file a program, and how is it used: a Rust `src/main.rs` or `src/bin/*.rs`, a script with a shebang or one
/// that reads `process.argv`. `usage`: its header's lines that show a command (`node …`, `cargo run …`, `<name> …`).
pub fn read_cli(path: &str, text: &str) -> Option<Cli> {
    let lang = Language::of_path(path);
    let rust = lang == Language::Rust;
    let kind = if rust && (path.ends_with("src/main.rs") || path.contains("/src/bin/") || path.starts_with("src/bin/")) { "Rust program" }
        else if matches!(lang, Language::JavaScript | Language::TypeScript) && (text.starts_with("#!") || text.contains("process.argv")) { "Node script" }
        else { return None };
    let head = header(&repomap::orig_lines(text), rust);
    let stem = path.rsplit('/').next().unwrap_or(path);
    let usage = head.as_deref().unwrap_or("").lines().filter(|l| { let t = l.trim(); t.starts_with("node ") || t.starts_with("cargo ") || t.starts_with("npx ") || (t.contains(stem) && t.split_whitespace().count() > 1 && !t.ends_with('.')) }).map(|l| l.trim_end().to_string()).take(80).collect();
    Some(Cli { file: path.to_string(), kind, usage, header: head })
}

/// A crate's `[package]`: (name, version, description); a workspace-inherited value reads "workspace".
pub fn cargo_package(text: &str) -> Option<(String, String, String)> {
    let mut in_pkg = false;
    let (mut name, mut version, mut desc) = (String::new(), String::new(), String::new());
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') { in_pkg = t == "[package]"; continue; }
        if !in_pkg { continue; }
        let Some((k, v)) = t.split_once('=') else { continue };
        let v = v.trim();
        let val = if v.starts_with('{') && v.contains("workspace") || v.contains("workspace = true") { "workspace".to_string() } else { v.trim_matches('"').to_string() };
        match k.trim() { "name" => name = val, "version" | "version.workspace" => version = if k.trim().ends_with("workspace") { "workspace".into() } else { val }, "description" => desc = val, _ => {} }
    }
    (!name.is_empty()).then_some((name, version, desc))
}

/// The versions one file states: versions.json (its top-level and one level down), a Cargo.toml (`[package]` and
/// `[workspace.package]`), a package.json (name and version). `(what, version)`.
pub fn read_versions(path: &str, text: &str) -> Vec<(String, String)> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut out = vec![];
    if name == "versions.json" {
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(text) {
            for (k, v) in &m {
                match v {
                    serde_json::Value::String(s) => out.push((k.clone(), s.clone())),
                    serde_json::Value::Number(n) => out.push((k.clone(), n.to_string())),
                    serde_json::Value::Object(o) => for (k2, v2) in o { if let Some(s) = v2.as_str() { out.push((format!("{k}.{k2}"), s.to_string())); } else if v2.is_number() { out.push((format!("{k}.{k2}"), v2.to_string())); } },
                    _ => {}
                }
            }
        }
    } else if name == "Cargo.toml" {
        if let Some((n, v, _)) = cargo_package(text) { out.push((format!("crate {n}"), v)); }
        let mut in_ws = false;
        for l in text.lines() { let t = l.trim(); if t.starts_with('[') { in_ws = t == "[workspace.package]"; continue; } if in_ws { if let Some(v) = t.strip_prefix("version").and_then(|r| r.trim().strip_prefix('=')) { out.push(("workspace".into(), v.trim().trim_matches('"').to_string())); } } }
    } else if name == "package.json" {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) { if let (Some(n), Some(ver)) = (v["name"].as_str(), v["version"].as_str()) { out.push((format!("package {n}"), ver.to_string())); } }
    }
    out
}

/// The top-level keys of a JSON or TOML data file (TOML: its tables too). `Err` when a JSON file does not parse.
pub fn read_data(path: &str, text: &str) -> Result<Vec<String>, String> {
    let lang = Language::of_path(path);
    if lang == Language::Json { serde_json::from_str::<serde_json::Value>(text).map_err(|e| format!("it is not valid JSON ({e})"))?; }
    Ok(repomap::extract(path, text).symbols.into_iter().filter(|s| s.kind == SymbolKind::Key).map(|s| s.signature).take(60).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rust_module_gives_its_header_its_public_items_with_their_docs_and_nothing_private() {
        let src = "//! The module.\n//! Second line.\n\nuse x::y;\n\n/// Adds one.\n#[inline]\npub fn alpha(x: u32) -> u32 { x + 1 }\n\npub fn beta() {}\nfn hidden() {}\npub(crate) fn inner() {}\n\n/// A thing.\n#[derive(Debug,\n   Clone)]\npub struct Thing { pub a: u8 }\n\nimpl Thing {\n    /// Makes one.\n    pub fn new() -> Thing { Thing { a: 0 } }\n    fn private(&self) {}\n}\n\nimpl std::fmt::Display for Thing {\n    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) }\n}\n\npub trait Shape {\n    /// The area.\n    fn area(&self) -> f64;\n}\n\n#[cfg(test)]\nmod tests {\n    pub fn in_tests() {}\n}\n";
        let m = read_module("src/lib.rs", Some(src));
        assert_eq!(m.header.as_deref(), Some("The module.\nSecond line."));
        let names: Vec<&str> = m.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["alpha", "beta", "Thing", "Thing::new", "Shape", "Shape::area"], "{:#?}", m.items);
        let doc = |n: &str| m.items.iter().find(|i| i.name == n).and_then(|i| i.doc.clone());
        assert_eq!(doc("alpha").as_deref(), Some("Adds one."));
        assert_eq!(doc("beta"), None);
        assert_eq!(doc("Thing").as_deref(), Some("A thing."), "an attribute over two lines is skipped");
        assert_eq!(doc("Thing::new").as_deref(), Some("Makes one."));
        assert_eq!(doc("Shape::area").as_deref(), Some("The area."));
        assert_eq!(m.items[0].id, "rs:src/lib.rs::alpha");
        assert!(m.problem.is_none());
        assert_eq!(read_module("src/lib.rs", Some(src)), m, "the same text, the same answer");
    }

    #[test]
    fn a_script_gives_what_it_exports_esm_or_commonjs() {
        let cjs = "#!/usr/bin/env node\n// The tool.\n// Usage: node tool.js run\n'use strict';\n/** Says hello. */\nfunction hello(name) { return 'hi ' + name; }\n// Quiet, by a line comment.\nfunction quiet() {}\nfunction inner() {}\nconst helper = (x) => x;\nmodule.exports = { hello, quiet, alias: helper, VALUE };\n";
        let m = read_module("bridge/tool.js", Some(cjs));
        assert_eq!(m.header.as_deref(), Some("The tool.\nUsage: node tool.js run"));
        let got: Vec<(&str, Option<&str>)> = m.items.iter().map(|i| (i.name.as_str(), i.doc.as_deref())).collect();
        assert_eq!(got, [("hello", Some("Says hello.")), ("quiet", Some("Quiet, by a line comment.")), ("alias", None)]);
        assert!(m.others.contains(&"inner".to_string()) && m.others.contains(&"VALUE (exported)".to_string()), "{:?}", m.others);
        let esm = "/** Adds. */\nexport function add(a, b) { return a + b; }\nfunction local() {}\nexport class Box {\n  /** Opens. */\n  open() {}\n  #secret() {}\n}\n";
        let e = read_module("web/a.mjs", Some(esm));
        let got: Vec<(&str, Option<&str>)> = e.items.iter().map(|i| (i.name.as_str(), i.doc.as_deref())).collect();
        assert_eq!(got, [("add", Some("Adds.")), ("Box", None), ("Box.open", Some("Opens."))]);
        assert_eq!(e.header, None);
    }

    #[test]
    fn a_file_the_reader_cannot_follow_says_why_and_never_panics() {
        assert!(read_module("src/broken.rs", Some("pub fn broken() {\n    if true {\n")).problem.unwrap().contains("does not parse as Rust"));
        assert!(read_module("web/broken.js", Some("function a() {\n  if (x) {\n")).problem.unwrap().contains("never closed"));
        assert_eq!(js_problem("const r = /['\"{]/g; const t = `a ${ {b: 1}.b } ${`in ${x}`}`; if (a / 2 > 1) { x = y / z; }\nreturn /}/.test(s);\n"), None);
        assert!(read_module("web/bin.js", None).problem.unwrap().contains("not UTF-8"));
        assert!(read_module("web/nul.js", Some("a\0b")).problem.is_some());
        for junk in ["}}}{{{", "pub fn (", "/* never closed", "\"unterminated", "impl for {", "export default", "module.exports = {", "#[cfg(\npub fn x() {}"] {
            let _ = read_module("x.rs", Some(junk)); let _ = read_module("x.js", Some(junk));
            let _ = read_routes("x.rs", junk); let _ = read_tools("x.js", junk); let _ = read_config_keys("x.js", junk); let _ = read_cli("src/main.rs", junk);
        }
        assert!(read_tools("t.json", "{ nope").is_err());
    }

    #[test]
    fn routes_tools_config_cli_and_versions_are_read_from_the_code() {
        let rs = "//! The docs routes.\n//! - GET /api/docs/tree · /read\nfn r(p: &str, m: &Method) {\n    if p == \"/api/docs/tree\" && *m == Method::GET {}\n    if p == \"/api/docs/read\" {}\n    if p == \"/api/docs/write\" && *m == Method::POST {}\n    // \"/api/in/a/comment\"\n    let x = cfg.get(\"docs\"); let y = cfg[\"port\"];\n}\n";
        let r = read_routes("src/docs.rs", rs);
        let got: Vec<(String, String, bool)> = r.iter().map(|x| (x.method.clone(), x.path.clone(), x.described)).collect();
        assert_eq!(got, [("ANY".to_string(), "/api/docs/read".to_string(), true), ("GET".into(), "/api/docs/tree".into(), true), ("POST".into(), "/api/docs/write".into(), false)]);
        assert_eq!(read_config_keys("src/docs.rs", rs), ["docs", "port"]);
        let js = "const T = [\n  { name: 'docs_list', description: \"Lists it's pages.\", inputSchema: {} },\n  { name: 'bare', inputSchema: {} },\n];\nconst port = CFG.port || OWN_CFG['hubRepo'];\napp.post('/hook', h);\n";
        let t = read_tools("bridge/team-mcp.js", js).unwrap();
        assert_eq!(t.iter().map(|x| (x.name.as_str(), x.description.as_str())).collect::<Vec<_>>(), [("docs_list", "Lists it's pages."), ("bare", "")]);
        assert_eq!(read_config_keys("bridge/x.js", js), ["hubRepo", "port"]);
        assert_eq!(read_routes("bridge/x.js", js)[0].method, "POST");
        let json = "{\"team\": [{\"name\": \"a\", \"description\": \"A.\", \"inputSchema\": {}}]}";
        assert_eq!(read_tools("x/mcp-tools.json", json).unwrap()[0].description, "A.");
        let cli = read_cli("bridge/worktree.js", "#!/usr/bin/env node\n// Worktrees.\n//   node bridge/worktree.js status     every worktree\n'use strict';\n").unwrap();
        assert_eq!(cli.usage, ["  node bridge/worktree.js status     every worktree"]);
        assert!(read_cli("src/lib.rs", "fn main() {}").is_none() && read_cli("src/main.rs", "fn main() {}").is_some());
        assert_eq!(cargo_package("[package]\nname = \"x\"\nversion.workspace = true\ndescription = \"An x\"\n"), Some(("x".into(), "workspace".into(), "An x".into())));
        assert_eq!(read_versions("versions.json", "{\"project\": \"5.88.0\", \"web\": {\"docs.js\": \"1.0.0\"}}"), [("project".to_string(), "5.88.0".to_string()), ("web.docs.js".into(), "1.0.0".into())]);
        assert_eq!(read_data("a.json", "{\"a\": 1, \"b\": {\"c\": 2}}").unwrap(), ["a: number", "b: object"]);
    }
}
