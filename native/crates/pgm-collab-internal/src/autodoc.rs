//! The auto-documentation (T-424; team note plans/autodoc.md): a project's code at one commit of its integration branch
//! becomes Reference pages in its docs wiki (`Projects/<F>/docs/Reference/`), and what the code does not explain
//! becomes a gap list. The readers are `pgm-context-internal::autodoc` (built on repomap; no build, no `target/`);
//! this module reads the files out of git, makes the pages and the gap list, and answers the changes for
//! [`crate::vault::Vault::commit`].
//!
//! - **Pages:** one per Rust crate (`<F> - <crate> (crate)`), one per JavaScript / TypeScript folder (`<F> - <dir>
//!   (JS)`), and the project-wide `<F> - Routes`, `- MCP tools`, `- Config keys`, `- Programs`, `- Versions`, `- Data
//!   files` (each only when there is something to show). Each is `generated: partial` with one generated block
//!   (`autodoc`); text outside it is never touched. The wiki's `<F> - Reference` page gets the block `autodoc-index`
//!   (every generated page with its counts); `<F> - Gaps` is the generator's whole (`generated: true`).
//! - **Same input, same bytes:** no times, no commit ids in the pages; files, items and rows in a fixed order.
//! - **Incremental:** with the commit last generated (`since`), only the groups (crate, folder) a changed file belongs
//!   to are made again; the project-wide pages only when a file of their kind changed. Without it, everything (the
//!   catch-up), compared byte for byte, so only what differs is written.
//! - **Gaps:** inside a block, `<!-- gap: <kind> <id> sig=<sig> -->` marks what the code does not explain (a public item
//!   with no doc comment, a module with no header, a file the reader cannot follow, a route its file's header does not
//!   name, a tool with no description). A text that fills one is written outside the block, after
//!   `<!-- fills: <id> sig=<sig> status=needs-review -->`; it counts as filled while the sig matches (else the gap is
//!   stale and open again), and as accepted once a person sets `status=reviewed`. Stub pages of the wiki are gaps too.
use crate::docs as wiki;
use crate::vault::Change;
use pgm_context_internal::autodoc as rd;
use pgm_context_internal::repomap::{self, Language};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::OnceLock;

/// The generated block of a Reference page.
pub const BLOCK: &str = "autodoc";
/// The generated block of the wiki's `<F> - Reference` page.
pub const INDEX_BLOCK: &str = "autodoc-index";
/// Blobs larger than this are not read (the readers stop at 512 KiB anyway and say so).
const MAX_BLOB: u64 = 8 * 1024 * 1024;
const MAX_DATA_FILES: usize = 150;
const MAX_DATA_BYTES: u64 = 64 * 1024;
/// The Gaps page lists at most this many open gaps (a big upstream-based project has thousands; the tool gives all).
pub const GAPS_ON_PAGE: usize = 1500;

// ---------- git ----------
fn git(repo: &Path, args: &[&str]) -> Result<String, String> { crate::worktree::git(repo, args) }
/// Every file of `commit`: (path, blob, size).
pub fn ls_tree(repo: &Path, commit: &str) -> Result<Vec<(String, String, u64)>, String> {
    let out = git(repo, &["ls-tree", "-r", "-l", "-z", commit])?;
    let mut v = vec![];
    for rec in out.split('\0') {
        let Some((meta, path)) = rec.split_once('\t') else { continue };
        let m: Vec<&str> = meta.split_whitespace().collect();
        if m.len() < 4 || m[1] != "blob" { continue; }
        v.push((path.to_string(), m[2].to_string(), m[3].parse().unwrap_or(u64::MAX)));
    }
    v.sort();
    Ok(v)
}
/// The blobs' bytes, in one `git cat-file --batch`.
pub fn cat_blobs(repo: &Path, blobs: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
    use std::io::{Read, Write};
    let mut out = HashMap::new();
    if blobs.is_empty() { return Ok(out); }
    let mut c = std::process::Command::new("git");
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    let mut child = c.args(["cat-file", "--batch"]).current_dir(repo).env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("git cat-file: no stdin")?;
    let list: String = blobs.iter().map(|b| format!("{b}\n")).collect();
    let writer = std::thread::spawn(move || { let _ = stdin.write_all(list.as_bytes()); });
    let mut all = vec![];
    child.stdout.take().ok_or("git cat-file: no stdout")?.read_to_end(&mut all).map_err(|e| e.to_string())?;
    let _ = writer.join();
    let _ = child.wait();
    let mut at = 0;
    for b in blobs {
        let Some(nl) = all[at..].iter().position(|x| *x == b'\n') else { break };
        let head = String::from_utf8_lossy(&all[at..at + nl]).to_string();
        at += nl + 1;
        let parts: Vec<&str> = head.split(' ').collect();
        if parts.len() < 3 { continue; } // "<sha> missing"
        let size: usize = parts[2].parse().unwrap_or(0);
        if at + size > all.len() { break; }
        out.insert(b.clone(), all[at..at + size].to_vec());
        at += size + 1;
    }
    Ok(out)
}
/// The files changed between two commits, or `None` when that cannot be said (then everything is made again).
pub fn changed_files(repo: &Path, from: &str, to: &str) -> Option<Vec<String>> {
    if from.is_empty() || git(repo, &["cat-file", "-e", &format!("{from}^{{commit}}")]).is_err() { return None; }
    let out = git(repo, &["diff", "--name-only", "--no-renames", "-z", from, to]).ok()?;
    Some(out.split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
}

// ---------- which files ----------
/// Is a path one the generator reads as code or data: not built, vendored, hidden, a test or an example.
pub fn wanted(path: &str) -> bool {
    if !repomap::wanted(path) { return false; }
    let segs: Vec<&str> = path.split('/').collect();
    if segs[..segs.len() - 1].iter().any(|s| s.starts_with('.') || matches!(*s, "vendor" | "test" | "tests" | "__tests__" | "fixtures" | "examples" | "benches" | "node_modules" | "target" | "dist" | "build" | "out" | "gen")) { return false; }
    let name = segs.last().copied().unwrap_or("").to_lowercase();
    !(name.starts_with('.') || name.ends_with(".d.ts") || name.ends_with(".bundle.js") || name.contains(".test.") || name.contains(".spec."))
}
fn is_js(path: &str) -> bool { matches!(Language::of_path(path), Language::JavaScript | Language::TypeScript) }
fn is_code(path: &str) -> bool { path.ends_with(".rs") || is_js(path) }
fn parent(path: &str) -> &str { path.rsplit_once('/').map(|(d, _)| d).unwrap_or("") }

/// A crate or a JavaScript folder: the source of one Reference page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group { pub key: String, pub title: String, pub dir: String, pub files: Vec<String>, pub what: String }

fn clean_title(s: &str) -> String { s.chars().map(|c| if "<>:\"|?*\\[]#^/".contains(c) { '-' } else { c }).collect() }
/// A Reference page's vault path from its title.
pub fn page_path(folder: &str, title: &str) -> String { format!("{}/Reference/{}.md", wiki::wiki_dir(folder), clean_title(title)) }

/// The crates (a `Cargo.toml` with `[package]`; their `src/**/*.rs`) and the JavaScript folders of a file list.
/// `tomls`: the text of each `Cargo.toml` by its path.
pub fn groups(folder: &str, paths: &[String], tomls: &HashMap<String, String>) -> Vec<Group> {
    let mut crates: BTreeMap<String, (String, String)> = BTreeMap::new(); // dir → (name, version)
    for (p, t) in tomls { if let Some((n, v, _)) = rd::cargo_package(t) { crates.insert(parent(p).to_string(), (n, v)); } }
    let mut by_key: BTreeMap<String, Group> = BTreeMap::new();
    for p in paths {
        if !wanted(p) { continue; }
        if p.ends_with(".rs") {
            // the deepest crate whose src/ has it
            let Some(dir) = crates.keys().filter(|d| { let pre = if d.is_empty() { "src/".to_string() } else { format!("{d}/src/") }; p.starts_with(&pre) }).max_by_key(|d| d.len()) else { continue };
            let (name, version) = &crates[dir];
            let key = format!("crate:{dir}");
            by_key.entry(key.clone()).or_insert_with(|| Group { key, title: format!("{folder} - {name} (crate)"), dir: dir.clone(), files: vec![], what: format!("Rust crate `{name}`{}", if version.is_empty() || version == "workspace" { String::new() } else { format!(" {version}") }) }).files.push(p.clone());
        } else if is_js(p) {
            let dir = parent(p).to_string();
            let key = format!("js:{dir}");
            let shown = if dir.is_empty() { "root".to_string() } else { dir.replace('/', " - ") };
            by_key.entry(key.clone()).or_insert_with(|| Group { key, title: format!("{folder} - {shown} (JS)"), dir: dir.clone(), files: vec![], what: format!("JavaScript, `{}/`", if dir.is_empty() { "." } else { dir.as_str() }) }).files.push(p.clone());
        }
    }
    // two groups with one title (two crates of one name): the later gets its folder in the title
    let mut seen = BTreeSet::new();
    let mut out: Vec<Group> = by_key.into_values().collect();
    for g in out.iter_mut() { if !seen.insert(g.title.to_lowercase()) { g.title = format!("{} - {}", g.title, g.dir.replace('/', " - ")); } g.files.sort(); }
    out
}
/// The group a path belongs to (by key), with the crates known.
fn key_of(path: &str, groups: &[Group]) -> Option<String> { groups.iter().find(|g| g.files.iter().any(|f| f == path)).map(|g| g.key.clone()) }

// ---------- rendering ----------
fn esc(s: &str) -> String { s.replace("<!--", "&lt;!--").replace("-->", "--&gt;") }
fn code(s: &str) -> String { let s = esc(s); if s.contains('`') { format!("`` {s} ``") } else { format!("`{s}`") } }
fn cell(s: &str) -> String { esc(s).replace('|', "\\|").replace('\n', " ") }
fn indent(s: &str) -> String { s.lines().map(|l| if l.trim().is_empty() { String::new() } else { format!("  {}", esc(l)) }).collect::<Vec<_>>().join("\n") }
fn gap(kind: &str, id: &str, sig: &str) -> String { format!("<!-- gap: {kind} {id} sig={sig} -->") }
fn summary_line(items: usize, gaps: usize, what: &str) -> String { format!("<!-- autodoc: items={items} gaps={gaps} what=\"{}\" -->", what.replace('"', "'")) }
fn first_sentence(s: &str) -> String { let p = s.split("\n\n").next().unwrap_or(s).replace('\n', " "); p.trim().to_string() }

/// The block of a crate or folder page from its modules (in path order).
pub fn module_block(g: &Group, modules: &[rd::Module], description: &str) -> String {
    let (mut items, mut gaps) = (0, 0);
    let mut body = String::new();
    let rust = g.key.starts_with("crate:");
    let mut table = String::from("| Module | Public items | Without a doc comment |\n|---|---|---|\n");
    for m in modules {
        let undoc = m.items.iter().filter(|i| i.doc.is_none()).count();
        table.push_str(&format!("| {} | {} | {} |\n", code(&m.path), m.items.len(), undoc));
        body.push_str(&format!("\n## {}\n\n", code(&m.path)));
        if let Some(p) = &m.problem { body.push_str(&format!("> **The reader could not follow this file:** {}. {}\n\n", esc(p), gap("unparsable", &m.id(), &rd::sig_of(p)))); gaps += 1; }
        match &m.header { Some(h) => { body.push_str(&esc(h)); body.push_str("\n\n"); }
            None if m.problem.is_none() || m.items.is_empty() && m.problem.as_deref().is_some_and(|p| !p.contains("UTF-8") && !p.contains("NUL") && !p.contains("too big")) => {
                body.push_str(&format!("_No module header ({})._ {}\n\n", if rust { "`//!`" } else { "a comment at the top" }, gap("no-header", &m.id(), &rd::sig_of(&m.path)))); gaps += 1;
            }
            None => {}
        }
        for it in &m.items {
            items += 1;
            match &it.doc {
                Some(d) => body.push_str(&format!("- {}\n\n{}\n\n", code(&it.signature), indent(d))),
                None => { body.push_str(&format!("- {} · _no doc comment_ {}\n\n", code(&it.signature), gap("undocumented", &it.id, &it.sig))); gaps += 1; }
            }
        }
        if !m.others.is_empty() { body.push_str(&format!("Also defined here (not exported): {}.\n\n", m.others.iter().map(|o| code(o)).collect::<Vec<_>>().join(", "))); }
    }
    let src = if g.dir.is_empty() { ".".to_string() } else { format!("{}/", g.dir) };
    let mut out = format!("{}\n> Generated from {} ({}). Between these markers the page is made again from the code at every merge; write notes outside them.\n\n", summary_line(items, gaps, &g.what), code(&src), g.what);
    if !description.is_empty() { out.push_str(&format!("{}\n\n", esc(description))); }
    out.push_str(&table);
    out.push_str(&body);
    out.trim_end().to_string()
}

fn new_page(folder: &str, project: &str, title: &str, key: &str, source: &str, generated: &str, intro: &str) -> String {
    let slug: String = { let mut o = String::new(); for c in project.chars() { if c.is_ascii_alphanumeric() { o.push(c.to_ascii_lowercase()); } else if !o.ends_with('-') && !o.is_empty() { o.push('-'); } } o.trim_end_matches('-').to_string() };
    format!("---\ntype: doc\nkind: reference\ntitle: \"{title}\"\nproject: \"{project}\"\nstatus: draft\ngenerated: {generated}\nautodoc: \"{key}\"\nsource: \"{source}\"\nlinks:\n  - \"[[{folder} - Reference]]\"\ntags:\n  - type/doc\n  - project/{slug}\n  - kind/reference\n---\n\n# {title}\n\n{intro}\n")
}
const PAGE_INTRO: &str = "Part of the Reference. The generated block below is made again from the code at every merge; notes written outside it stay as they are.";
/// A Reference page with `block` in it: a new page (front-matter, title, block), or the page there with only its
/// block replaced. `None` when the page there is not the generator's to change (a mirror, someone's whole-generated page).
fn with_block(have: Option<&str>, folder: &str, project: &str, title: &str, key: &str, source: &str, block: &str) -> Option<String> {
    let block = crate::vault::scrub(block, wiki::MIRROR_NOTE).0;
    match have {
        None => Some(wiki::set_block(&new_page(folder, project, title, key, source, "partial", PAGE_INTRO), BLOCK, &block)),
        Some(t) => {
            let fm = wiki::front_matter(t);
            if wiki::is_mirror(&fm) || wiki::is_generated(&fm) && !fm.contains_key("autodoc") { return None; }
            if !fm.contains_key("autodoc") && !wiki::blocks(t).iter().any(|(id, _)| id == BLOCK) { return None; }
            Some(wiki::set_block(t, BLOCK, &block))
        }
    }
}
/// Is the page nothing but what the generator made (so it may go when its source goes)?
fn only_generated(t: &str, folder: &str, project: &str) -> bool {
    let fm = wiki::front_matter(t);
    let title = fm.get("title").and_then(Value::as_str).unwrap_or("");
    let key = fm.get("autodoc").and_then(Value::as_str).unwrap_or("");
    let source = fm.get("source").and_then(Value::as_str).unwrap_or("");
    let block = wiki::blocks(t).into_iter().find(|(id, _)| id == BLOCK).map(|(_, b)| b).unwrap_or_default();
    wiki::set_block(&new_page(folder, project, title, key, source, "partial", PAGE_INTRO), BLOCK, block.trim_matches('\n')) == t
}

// ---------- the project-wide readers ----------
fn routes_block(files: &[(String, String)]) -> Option<String> {
    let mut rows = vec![]; let mut gaps = 0;
    for (p, t) in files { if is_code(p) { rows.extend(rd::read_routes(p, t)); } }
    if rows.is_empty() { return None; }
    rows.sort_by(|a, b| (&a.path, &a.method, &a.file).cmp(&(&b.path, &b.method, &b.file)));
    // a file with routes whose header names none of them is one gap (its module does not say what it serves)
    let mut silent: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &rows { let e = silent.entry(r.file.as_str()).or_insert(0); if !r.described && !r.path.ends_with('/') { *e += 1; } else { *e = usize::MAX / 2; } }
    let mut s = String::from("| Method | Path | File | Its file's header names it |\n|---|---|---|---|\n");
    for r in &rows {
        let prefix = r.path.ends_with('/');
        s.push_str(&format!("| {} | {}{} | {} | {} |\n", r.method, code(&r.path), if prefix { " (prefix)" } else { "" }, code(&r.file), if r.described || prefix { "yes" } else { "no" }));
    }
    let mut notes = String::new();
    for (f, n) in &silent { if *n < usize::MAX / 4 { gaps += 1; notes.push_str(&format!("- {} has {n} route path(s) and its header names none of them. {}\n", code(f), gap("route", &format!("routes:{f}"), &rd::sig_of(f)))); } }
    if !notes.is_empty() { s.push_str(&format!("\nFiles whose header says nothing about their routes:\n\n{notes}")); }
    Some(format!("{}\n> Generated: the HTTP route paths written in the code (string literals that look like routes, and `app.get(\"/x\")`; a line that calls a route is left out), with the file that has them; a path ending in `/` is a prefix the code matches. ANY: the line does not say the method. A file with routes whose header names none of them is a gap.\n\n{}", summary_line(rows.len(), gaps, "HTTP routes"), s.trim_end()))
}
fn tools_block(files: &[(String, String)]) -> (Option<String>, Vec<(String, String)>) {
    let mut by_file: BTreeMap<String, Vec<rd::Tool>> = BTreeMap::new(); let mut bad = vec![];
    for (p, t) in files {
        if !(p.ends_with(".json") || is_js(p)) || !t.contains("inputSchema") && !t.contains("input_schema") { continue; }
        match rd::read_tools(p, t) { Ok(v) if !v.is_empty() => { by_file.insert(p.clone(), v); } Ok(_) => {} Err(e) => bad.push((p.clone(), e)) }
    }
    if by_file.is_empty() { return (None, bad); }
    let (mut n, mut gaps) = (0, 0);
    let mut s = String::new();
    for (f, tools) in &by_file {
        s.push_str(&format!("\n## {}\n\n| Tool | What it does |\n|---|---|\n", code(f)));
        for t in tools {
            n += 1;
            let d = if t.description.trim().is_empty() { gaps += 1; format!("_no description_ {}", gap("tool", &format!("tool:{f}::{}", t.name), &rd::sig_of(&t.name))) } else { cell(&t.description) };
            s.push_str(&format!("| {} | {} |\n", code(&t.name), d));
        }
    }
    (Some(format!("{}\n> Generated: the MCP tool lists in the code (objects with a name and an input schema), per file. A tool with no description is a gap.\n{}", summary_line(n, gaps, "MCP tools"), s.trim_end())), bad)
}
fn config_block(files: &[(String, String)]) -> Option<String> {
    let mut keys: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (p, t) in files { if is_code(p) { for k in rd::read_config_keys(p, t) { keys.entry(k).or_default().insert(p.clone()); } } }
    if keys.is_empty() { return None; }
    let mut s = String::from("| Key | Read in |\n|---|---|\n");
    for (k, fs) in &keys { s.push_str(&format!("| {} | {} |\n", code(k), fs.iter().map(|f| code(f)).collect::<Vec<_>>().join(", "))); }
    Some(format!("{}\n> Generated: the top-level config keys the code reads (`cfg.get(\"k\")`, `cfg[\"k\"]`, `CFG.k`), and where. What each one means belongs in the guides; this list says which exist.\n\n{}", summary_line(keys.len(), 0, "config keys"), s.trim_end()))
}
fn cli_block(files: &[(String, String)]) -> Option<String> {
    let mut progs: Vec<rd::Cli> = files.iter().filter(|(p, _)| is_code(p)).filter_map(|(p, t)| rd::read_cli(p, t)).collect();
    if progs.is_empty() { return None; }
    progs.sort_by(|a, b| a.file.cmp(&b.file));
    let mut s = String::new();
    for c in &progs {
        s.push_str(&format!("\n## {} ({})\n\n", code(&c.file), c.kind));
        if !c.usage.is_empty() { s.push_str(&format!("```\n{}\n```\n\n", c.usage.iter().map(|u| esc(u)).collect::<Vec<_>>().join("\n").replace("```", "'''"))); }
        else if let Some(h) = &c.header { s.push_str(&format!("{}\n\n", esc(&first_sentence(h)))); }
    }
    Some(format!("{}\n> Generated: the programs in the code (a Rust `main.rs` or `src/bin/*.rs`, a Node script) with the command lines their header shows.\n{}", summary_line(progs.len(), 0, "programs"), s.trim_end()))
}
fn versions_block(files: &[(String, String)]) -> Option<String> {
    let mut rows = vec![];
    for (p, t) in files { for (w, v) in rd::read_versions(p, t) { rows.push((p.clone(), w, v)); } }
    if rows.is_empty() { return None; }
    rows.sort();
    let mut s = String::from("| What | Version | File |\n|---|---|---|\n");
    for (f, w, v) in &rows { s.push_str(&format!("| {} | {} | {} |\n", cell(w), code(v), code(f))); }
    Some(format!("{}\n> Generated: the versions the repository states (versions.json, Cargo.toml, package.json).\n\n{}", summary_line(rows.len(), 0, "versions"), s.trim_end()))
}
fn data_block(files: &[(String, String)]) -> Option<String> {
    let mut rows = vec![]; let mut gaps = 0;
    for (p, t) in files {
        let name = p.rsplit('/').next().unwrap_or(p);
        if !(p.ends_with(".json") || p.ends_with(".toml")) || matches!(name, "package.json" | "package-lock.json" | "tsconfig.json" | "Cargo.toml" | "versions.json") { continue; }
        rows.push(match rd::read_data(p, t) { Ok(k) => format!("| {} | {} |", code(p), k.iter().map(|x| code(x)).collect::<Vec<_>>().join(", ")), Err(e) => { gaps += 1; format!("| {} | **the reader could not follow it:** {} {} |", code(p), cell(&e), gap("unparsable", &format!("data:{p}"), &rd::sig_of(&e))) } });
        if rows.len() >= MAX_DATA_FILES { break; }
    }
    if rows.is_empty() { return None; }
    Some(format!("{}\n> Generated: the JSON and TOML data files in the repository and their top-level keys (TOML: its tables too).\n\n| File | Top-level keys |\n|---|---|\n{}", summary_line(rows.len(), gaps, "data files"), rows.join("\n")))
}

// ---------- the gap list ----------
fn gap_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new(r"<!-- gap: (\S+) (\S+) sig=([0-9a-f]+) -->").unwrap()) }
fn fill_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new(r"<!-- fills: (\S+) sig=([0-9a-f]+)(?: status=([A-Za-z-]+))? -->").unwrap()) }
/// A page's text without its generated blocks (what people and AIs wrote).
fn outside_blocks(t: &str) -> String { let mut s = t.to_string(); for (id, body) in wiki::blocks(t) { s = s.replacen(&format!("<!-- generated:begin {id} -->{body}<!-- generated:end {id} -->"), "", 1); } s }
/// Stamps the fill markers of a text that have no status with `status=needs-review` (an AI's write).
pub fn stamp_fills(t: &str) -> String { fill_re().replace_all(t, |c: &regex::Captures| if c.get(3).is_some() { c[0].to_string() } else { format!("<!-- fills: {} sig={} status=needs-review -->", &c[1], &c[2]) }).into_owned() }

fn item_of(id: &str) -> (String, String) {
    let rest = id.split_once(':').map(|(_, r)| r).unwrap_or(id);
    match rest.split_once("::") { Some((f, i)) => (f.to_string(), i.to_string()), None => (rest.to_string(), String::new()) }
}

/// The gaps of one wiki: `{ open: [...], filled: [...], reviewed, counts }` from its Reference pages (and its stub
/// pages); `overlay` holds page texts not written yet (path → text, `None` = going away).
pub fn gaps(vault: &Path, folder: &str, overlay: &BTreeMap<String, Option<String>>) -> Value {
    let mut paths: BTreeSet<String> = wiki::pages(vault, folder).iter().filter_map(|p| p["path"].as_str().map(String::from)).collect();
    paths.extend(overlay.keys().cloned());
    let (mut open, mut filled) = (vec![], vec![]);
    let mut reviewed = 0;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in paths {
        let text = match overlay.get(&path) { Some(Some(t)) => t.clone(), Some(None) => continue, None => std::fs::read_to_string(vault.join(&path)).unwrap_or_default() };
        let fm = wiki::front_matter(&text);
        let key = fm.get("autodoc").and_then(Value::as_str).unwrap_or("").to_string();
        let title = fm.get("title").and_then(Value::as_str).map(String::from).unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").trim_end_matches(".md").to_string());
        let status = fm.get("status").and_then(Value::as_str).unwrap_or("").to_string();
        let blocks = wiki::blocks(&text);
        if blocks.is_empty() && status == "stub" && key.is_empty() {
            open.push(json!({ "id": format!("page:{path}"), "kind": "stub", "item": title, "file": "", "page": path, "title": title, "sig": "" }));
            *counts.entry("stub".into()).or_default() += 1;
            continue;
        }
        if key.is_empty() || key == "gaps" { continue; }
        let fills: HashMap<String, (String, String)> = fill_re().captures_iter(&outside_blocks(&text)).map(|c| (c[1].to_string(), (c[2].to_string(), c.get(3).map(|m| m.as_str().to_string()).unwrap_or_else(|| if status == "reviewed" { "reviewed".into() } else { "needs-review".into() })))).collect();
        for (_, body) in blocks.iter().filter(|(id, _)| id == BLOCK) {
            for c in gap_re().captures_iter(body) {
                let (kind, id, sig) = (c[1].to_string(), c[2].to_string(), c[3].to_string());
                let (file, item) = item_of(&id);
                let mut g = json!({ "id": id, "kind": kind, "item": item, "file": file, "page": path, "title": title, "sig": sig });
                match fills.get(&id) {
                    Some((s, st)) if *s == sig => { if st == "reviewed" { reviewed += 1; } else { g["status"] = json!(st); filled.push(g); } }
                    Some(_) => { g["was"] = json!(kind); g["kind"] = json!("stale"); *counts.entry("stale".into()).or_default() += 1; open.push(g); }
                    None => { *counts.entry(kind).or_default() += 1; open.push(g); }
                }
            }
        }
    }
    json!({ "open": open, "filled": filled, "reviewed": reviewed, "counts": counts })
}

const GAP_WORDS: [(&str, &str); 7] = [("undocumented", "a public item with no doc comment"), ("no-header", "a module with no header"), ("unparsable", "a file the reader could not follow"), ("route", "a file with routes whose header names none of them"), ("tool", "a tool with no description"), ("stale", "a filled gap whose code changed since"), ("stub", "a wiki page that is still a stub")];

/// The `<F> - Gaps` page from [`gaps`].
pub fn gaps_page(folder: &str, project: &str, g: &Value) -> String {
    let title = format!("{folder} - Gaps");
    let mut s = new_page(folder, project, &title, "gaps", "", "true", "What the auto-documentation could not explain, made again with every generation. Fill a gap best in the code (a doc comment, a module header, a description); else write the text on its page, outside the generated block, starting with the line `<!-- fills: <id> sig=<sig> -->` (an AI's text is marked needs-review until a person accepts it by setting `status=reviewed` in that line). `docs_gaps` gives the same list to a run.");
    let open = g["open"].as_array().cloned().unwrap_or_default();
    let filled = g["filled"].as_array().cloned().unwrap_or_default();
    let counts: Vec<String> = GAP_WORDS.iter().filter_map(|(k, _)| g["counts"][k].as_u64().filter(|n| *n > 0).map(|n| format!("{k} {n}"))).collect();
    s.push_str(&format!("\n**Open: {}**{} · filled (needs review): {} · accepted: {}\n\nKinds: {}.\n", open.len(), if counts.is_empty() { String::new() } else { format!(" ({})", counts.join(" · ")) }, filled.len(), g["reviewed"].as_u64().unwrap_or(0), GAP_WORDS.iter().map(|(k, w)| format!("**{k}**: {w}")).collect::<Vec<_>>().join("; ")));
    let list = |items: &[Value]| -> String {
        let mut by_page: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for x in items {
            let s = |k: &str| x[k].as_str().unwrap_or("").to_string();
            let what = match (s("item").is_empty(), s("file").is_empty()) { (false, _) => format!("{} in {}", code(&s("item")), code(&s("file"))), (true, false) => code(&s("file")), _ => s("title") };
            let line = if s("kind") == "stub" { format!("- stub · [[{}]]", s("title")) } else { format!("- {}{} · {} · id {} · sig {}", s("kind"), if s("was").is_empty() { String::new() } else { format!(" (was {})", s("was")) }, what, code(&s("id")), code(&s("sig"))) };
            by_page.entry(s("title")).or_default().push(line);
        }
        by_page.into_iter().map(|(t, ls)| format!("\n### [[{t}]]\n\n{}\n", ls.join("\n"))).collect()
    };
    s.push_str("\n## Open\n");
    if open.is_empty() { s.push_str("\nNone.\n"); } else if open.len() > GAPS_ON_PAGE {
        s.push_str(&format!("\nThe first {GAPS_ON_PAGE} of {} (by page); docs_gaps and GET /api/docs/gaps give them all.\n", open.len()));
        s.push_str(&list(&open[..GAPS_ON_PAGE]));
    } else { s.push_str(&list(&open)); }
    s.push_str("\n## Filled, awaiting review\n");
    if filled.is_empty() { s.push_str("\nNone.\n"); } else { s.push_str(&list(&filled)); }
    s
}

/// The `autodoc-index` block of `<F> - Reference`: every generated page with its counts.
fn index_block(folder: &str, vault: &Path, overlay: &BTreeMap<String, Option<String>>) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| Regex::new(r#"<!-- autodoc: items=(\d+) gaps=(\d+) what="([^"]*)" -->"#).unwrap());
    let mut paths: BTreeSet<String> = wiki::pages(vault, folder).iter().filter_map(|p| p["path"].as_str().map(String::from)).collect();
    paths.extend(overlay.keys().cloned());
    let mut rows = vec![];
    for path in paths {
        let text = match overlay.get(&path) { Some(Some(t)) => t.clone(), Some(None) => continue, None => std::fs::read_to_string(vault.join(&path)).unwrap_or_default() };
        let fm = wiki::front_matter(&text);
        if fm.get("autodoc").and_then(Value::as_str).is_none_or(|k| k == "gaps") { continue; }
        let Some((_, b)) = wiki::blocks(&text).into_iter().find(|(id, _)| id == BLOCK) else { continue };
        let Some(c) = r.captures(&b) else { continue };
        let title = fm.get("title").and_then(Value::as_str).unwrap_or("").to_string();
        rows.push((title, c[3].to_string(), c[1].to_string(), c[2].to_string()));
    }
    rows.sort();
    let mut s = format!("> Generated: the pages made from the code of this project's integration branch. What they could not explain is on [[{folder} - Gaps]].\n\n| Page | What | Items | Gaps |\n|---|---|---|---|\n");
    for (t, w, i, g) in &rows { s.push_str(&format!("| [[{t}]] | {} | {i} | {g} |\n", cell(w))); }
    if rows.is_empty() { s.push_str("| (none yet) | | | |\n"); }
    s.trim_end().to_string()
}

/// The changes that bring the gap list and the Reference home up to the pages (with `overlay` applied): only what
/// differs from what is there.
pub fn summary_changes(vault: &Path, folder: &str, project: &str, overlay: &BTreeMap<String, Option<String>>) -> Vec<Change> {
    let mut out = vec![];
    let cur = |p: &str| -> Option<String> { match overlay.get(p) { Some(x) => x.clone(), None => std::fs::read_to_string(vault.join(p)).ok() } };
    let gp = page_path(folder, &format!("{folder} - Gaps"));
    let g = gaps(vault, folder, overlay);
    let gtext = crate::vault::scrub(&gaps_page(folder, project, &g), wiki::MIRROR_NOTE).0;
    if cur(&gp).as_deref() != Some(gtext.as_str()) { out.push(Change::Put { path: gp, text: gtext }); }
    let ip = page_path(folder, &format!("{folder} - Reference"));
    let iblock = index_block(folder, vault, overlay);
    let itext = match cur(&ip) {
        Some(t) => wiki::set_block(&t, INDEX_BLOCK, &iblock),
        None => wiki::set_block(&new_page(folder, project, &format!("{folder} - Reference"), "index", "", "partial", "The project's reference, generated from its code."), INDEX_BLOCK, &iblock),
    };
    if cur(&ip).as_deref() != Some(itext.as_str()) { out.push(Change::Put { path: ip, text: itext }); }
    out
}

// ---------- one generation ----------
/// What one generation is about.
pub struct Input<'a> { pub vault: &'a Path, pub folder: &'a str, pub project: &'a str, pub repo: &'a Path, pub commit: &'a str, pub since: Option<&'a str> }
/// Its answer: the changes for one vault commit (only what differs), and what it did.
#[derive(Debug)]
pub struct Output { pub changes: Vec<Change>, pub full: bool, pub groups: usize, pub files_read: usize, pub open: usize }

fn text_of(bytes: &[u8]) -> Option<String> { String::from_utf8(bytes.to_vec()).ok() }

/// Makes the Reference pages of `project` from `commit` of `repo` (see the module doc).
pub fn generate(i: &Input) -> Result<Output, String> {
    let listing = ls_tree(i.repo, i.commit)?;
    let blob_of: HashMap<&str, (&str, u64)> = listing.iter().map(|(p, b, s)| (p.as_str(), (b.as_str(), *s))).collect();
    let paths: Vec<String> = listing.iter().map(|(p, _, _)| p.clone()).collect();
    let toml_paths: Vec<&String> = paths.iter().filter(|p| p.rsplit('/').next() == Some("Cargo.toml") && wanted(p)).collect();
    let tomls_raw = cat_blobs(i.repo, &toml_paths.iter().map(|p| blob_of[p.as_str()].0.to_string()).collect::<Vec<_>>())?;
    let tomls: HashMap<String, String> = toml_paths.iter().filter_map(|p| tomls_raw.get(blob_of[p.as_str()].0).and_then(|b| text_of(b)).map(|t| ((*p).clone(), t))).collect();
    let groups = groups(i.folder, &paths, &tomls);
    let changed = i.since.and_then(|s| changed_files(i.repo, s, i.commit));
    let full = changed.is_none();
    // the generator's pages there now: key → (path, text)
    let mut existing: BTreeMap<String, (String, String)> = BTreeMap::new();
    for p in wiki::pages(i.vault, i.folder) {
        let path = p["path"].as_str().unwrap_or("").to_string();
        if !path.contains("/Reference/") { continue; }
        let t = std::fs::read_to_string(i.vault.join(&path)).unwrap_or_default();
        if let Some(k) = wiki::front_matter(&t).get("autodoc").and_then(Value::as_str) { existing.insert(k.to_string(), (path, t)); }
    }
    let wide_keys = ["routes", "tools", "config", "cli", "versions", "data"];
    let mut affected: BTreeSet<String> = BTreeSet::new();
    let mut wide = full;
    match &changed {
        None => { affected.extend(groups.iter().map(|g| g.key.clone())); affected.extend(existing.keys().filter(|k| k.starts_with("crate:") || k.starts_with("js:")).cloned()); }
        Some(ch) => for p in ch {
            if let Some(k) = key_of(p, &groups) { affected.insert(k); }
            for k in existing.keys().chain(groups.iter().map(|g| &g.key)) {
                if let Some(d) = k.strip_prefix("crate:") { if d.is_empty() || p.starts_with(&format!("{d}/")) { affected.insert(k.clone()); } }
                if let Some(d) = k.strip_prefix("js:") { if parent(p) == d && is_js(p) { affected.insert(k.clone()); } }
            }
            if is_code(p) || p.ends_with(".json") || p.ends_with(".toml") { wide = true; }
        },
    }
    // read what is needed, in one batch
    let mut want: BTreeSet<String> = BTreeSet::new();
    for g in groups.iter().filter(|g| affected.contains(&g.key)) { want.extend(g.files.iter().cloned()); }
    if wide { for p in &paths { if wanted(p) && (is_code(p) || p.ends_with(".json") || p.ends_with(".toml")) { want.insert(p.clone()); } } }
    let want: Vec<String> = want.into_iter().filter(|p| blob_of.get(p.as_str()).is_some_and(|(_, s)| *s <= MAX_BLOB)).collect();
    let raw = cat_blobs(i.repo, &want.iter().map(|p| blob_of[p.as_str()].0.to_string()).collect::<Vec<_>>())?;
    let bytes = |p: &str| -> Option<&Vec<u8>> { blob_of.get(p).and_then(|(b, _)| raw.get(*b)) };
    let mut overlay: BTreeMap<String, Option<String>> = BTreeMap::new();
    let put = |overlay: &mut BTreeMap<String, Option<String>>, key: &str, title: &str, source: &str, block: Option<String>| {
        let path = existing.get(key).map(|(p, _)| p.clone()).unwrap_or_else(|| page_path(i.folder, title));
        let have = existing.get(key).map(|(_, t)| t.clone()).or_else(|| std::fs::read_to_string(i.vault.join(&path)).ok());
        match block {
            Some(b) => { if let Some(t) = with_block(have.as_deref(), i.folder, i.project, title, key, source, &b) { overlay.insert(path, Some(t)); } }
            None => if let Some(t) = have.filter(|_| existing.contains_key(key)) {
                if only_generated(&t, i.folder, i.project) { overlay.insert(path, None); }
                else { let gone = format!("{}\n> The source of this page is no longer in the repository. The notes outside this block stay; delete the page when they are not needed.", summary_line(0, 0, "gone")); if let Some(t) = with_block(Some(&t), i.folder, i.project, title, key, source, &gone) { overlay.insert(path, Some(t)); } }
            },
        }
    };
    let mut files_read = 0;
    for key in &affected {
        match groups.iter().find(|g| &g.key == key) {
            Some(g) => {
                let modules: Vec<rd::Module> = g.files.iter().map(|f| { files_read += 1; match bytes(f) { Some(b) => rd::read_module(f, text_of(b).as_deref()), None => rd::read_module(f, Some(&"x".repeat(rd::MAX_FILE_BYTES + 1))) } }).collect();
                let desc = if let Some(d) = key.strip_prefix("crate:") { let tp = if d.is_empty() { "Cargo.toml".to_string() } else { format!("{d}/Cargo.toml") }; tomls.get(&tp).and_then(|t| rd::cargo_package(t)).map(|(_, _, d)| d).unwrap_or_default() } else { String::new() };
                let source = if g.dir.is_empty() { ".".to_string() } else { g.dir.clone() };
                put(&mut overlay, key, &g.title, &source, Some(module_block(g, &modules, &desc)));
            }
            None => { let (title, source) = existing.get(key).map(|(_, t)| { let fm = wiki::front_matter(t); (fm.get("title").and_then(Value::as_str).unwrap_or("").to_string(), fm.get("source").and_then(Value::as_str).unwrap_or("").to_string()) }).unwrap_or_default(); put(&mut overlay, key, &title, &source, None); }
        }
    }
    if wide {
        let files: Vec<(String, String)> = want.iter().filter_map(|p| bytes(p).and_then(|b| text_of(b)).map(|t| (p.clone(), t))).filter(|(p, t)| !is_code(p) || t.len() <= rd::MAX_FILE_BYTES).filter(|(p, t)| !(p.ends_with(".json") || p.ends_with(".toml")) || t.len() as u64 <= MAX_DATA_BYTES || p.ends_with("mcp-tools.json") || p.rsplit('/').next() == Some("versions.json")).collect();
        files_read += files.len();
        let (tools, bad) = tools_block(&files);
        let _ = bad; // an unparsable JSON tool list shows on the data files page
        let wide_pages: [(&str, String, Option<String>); 6] = [
            ("routes", format!("{} - Routes", i.folder), routes_block(&files)),
            ("tools", format!("{} - MCP tools", i.folder), tools),
            ("config", format!("{} - Config keys", i.folder), config_block(&files)),
            ("cli", format!("{} - Programs", i.folder), cli_block(&files)),
            ("versions", format!("{} - Versions", i.folder), versions_block(&files)),
            ("data", format!("{} - Data files", i.folder), data_block(&files)),
        ];
        for (k, title, block) in wide_pages { debug_assert!(wide_keys.contains(&k)); put(&mut overlay, k, &title, ".", block); }
    }
    let mut changes: Vec<Change> = vec![];
    for (p, t) in &overlay {
        let now = std::fs::read_to_string(i.vault.join(p)).ok();
        match t { Some(t) if now.as_deref() != Some(t.as_str()) => changes.push(Change::Put { path: p.clone(), text: t.clone() }), None if now.is_some() => changes.push(Change::Remove { path: p.clone() }), _ => {} }
    }
    let summary = summary_changes(i.vault, i.folder, i.project, &overlay);
    let open = gaps(i.vault, i.folder, &overlay)["open"].as_array().map(|a| a.len()).unwrap_or(0);
    changes.extend(summary);
    Ok(Output { changes, full, groups: groups.len(), files_read, open })
}

// ---------- a run's own files (before any merge) ----------
/// The files a worktree changed against its integration branch `main`: its commits since they parted, its
/// uncommitted changes and its new files.
pub fn changed_in_worktree(dir: &Path, main: &str) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for args in [vec!["diff", "--name-only", "-z", &format!("{main}...HEAD")], vec!["diff", "--name-only", "-z", "HEAD"], vec!["ls-files", "--others", "--exclude-standard", "-z"]] {
        let a: Vec<&str> = args.iter().map(|s| s.as_ref()).collect();
        if let Ok(o) = git(dir, &a) { out.extend(o.split('\0').filter(|s| !s.is_empty()).map(String::from)); }
    }
    out.into_iter().filter(|p| dir.join(p).is_file()).collect()
}
/// The gaps of some files in a worktree, read from disk as they are now (a run's own changes, before a merge): the
/// same kinds and ids as the Reference pages'. Paths outside the worktree are ignored.
pub fn worktree_gaps(dir: &Path, files: &[String]) -> Vec<Value> {
    let mut out = vec![];
    for f in files {
        let f = f.replace('\\', "/");
        if f.is_empty() || f.starts_with('/') || f.split('/').any(|s| s == ".." || s.is_empty()) || f.contains(':') || !is_code(&f) || !wanted(&f) { continue; }
        let Ok(b) = std::fs::read(dir.join(&f)) else { continue };
        let m = rd::read_module(&f, String::from_utf8(b).ok().as_deref());
        let base = |kind: &str, id: String, item: &str, sig: String| json!({ "id": id, "kind": kind, "item": item, "file": f, "page": "", "sig": sig });
        if let Some(p) = &m.problem { out.push(base("unparsable", m.id(), "", rd::sig_of(p))); }
        if m.header.is_none() && m.problem.is_none() { out.push(base("no-header", m.id(), "", rd::sig_of(&m.path))); }
        for it in m.items.iter().filter(|i| i.doc.is_none()) { let mut g = base("undocumented", it.id.clone(), &it.name, it.sig.clone()); g["signature"] = json!(it.signature); out.push(g); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sh(dir: &Path, args: &[&str]) { let o = std::process::Command::new("git").args(args).current_dir(dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap(); assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr)); }
    fn head(dir: &Path) -> String { git(dir, &["rev-parse", "HEAD"]).unwrap() }
    fn apply(vault: &Path, ch: &[Change]) { for c in ch { match c { Change::Put { path, text } => { let f = vault.join(path); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, text).unwrap(); } Change::Remove { path } => { let _ = std::fs::remove_file(vault.join(path)); } } } }
    fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("pgm-autodoc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (repo, vault) = (root.join("repo"), root.join("vault"));
        std::fs::create_dir_all(repo.join("src")).unwrap(); std::fs::create_dir_all(repo.join("web")).unwrap(); std::fs::create_dir_all(vault.join("Projects/P/docs/Reference")).unwrap();
        sh(&repo, &["init", "-q"]); sh(&repo, &["symbolic-ref", "HEAD", "refs/heads/develop"]);
        (root, repo, vault)
    }
    fn commit(repo: &Path, files: &[(&str, &str)], msg: &str) -> String { for (p, t) in files { std::fs::write(repo.join(p), t).unwrap(); } sh(repo, &["add", "-A"]); sh(repo, &["commit", "-q", "-m", msg]); head(repo) }
    fn run(vault: &Path, repo: &Path, commit: &str, since: Option<&str>) -> Output { generate(&Input { vault, folder: "P", project: "P", repo, commit, since }).unwrap() }
    const CRATE: &str = "Projects/P/docs/Reference/P - core (crate).md";

    #[test]
    fn a_new_pub_fn_appears_a_removed_one_goes_and_a_second_run_changes_nothing() {
        let (root, repo, vault) = setup("cycle");
        let c1 = commit(&repo, &[("Cargo.toml", "[package]\nname = \"core\"\nversion = \"0.1.0\"\ndescription = \"The core\"\n"), ("src/lib.rs", "//! Core.\n\n/// Adds one.\npub fn alpha(x: u32) -> u32 { x + 1 }\npub fn beta() {}\nfn hidden() {}\n"), ("web/app.js", "// App.\n'use strict';\nfunction hello() {}\nmodule.exports = { hello };\n"), ("versions.json", "{\"project\": \"1.0.0\"}")], "one");
        let o = run(&vault, &repo, &c1, None);
        assert!(o.full);
        apply(&vault, &o.changes);
        let page = std::fs::read_to_string(vault.join(CRATE)).unwrap();
        assert!(page.contains("`pub fn alpha(x: u32) -> u32`") && page.contains("  Adds one.") && page.contains("gap: undocumented rs:src/lib.rs::beta sig=") && !page.contains("hidden"), "{page}");
        assert!(page.starts_with("---\ntype: doc\nkind: reference\n") && page.contains("generated: partial") && page.contains("autodoc: \"crate:\""));
        let g = gaps(&vault, "P", &BTreeMap::new());
        let ids: Vec<&str> = g["open"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
        assert!(ids.contains(&"rs:src/lib.rs::beta") && ids.contains(&"js:web/app.js::hello") && !ids.iter().any(|i| i.contains("alpha")), "{ids:?}");
        let gp = std::fs::read_to_string(vault.join("Projects/P/docs/Reference/P - Gaps.md")).unwrap();
        assert!(gp.contains("generated: true") && gp.contains("rs:src/lib.rs::beta"));
        let idx = std::fs::read_to_string(vault.join("Projects/P/docs/Reference/P - Reference.md")).unwrap();
        assert!(idx.contains("[[P - core (crate)]]") && idx.contains("[[P - web (JS)]]") && idx.contains("[[P - Versions]]"), "{idx}");
        // the same input: nothing to write, full or incremental
        assert!(run(&vault, &repo, &c1, None).changes.is_empty(), "a full run again changes nothing");
        assert!(run(&vault, &repo, &c1, Some(&c1)).changes.is_empty());
        // alpha goes, gamma comes; only the crate's page (and the summaries) change, read incrementally
        let c2 = commit(&repo, &[("src/lib.rs", "//! Core.\n\npub fn beta() {}\n/// Gamma.\npub fn gamma() {}\n")], "two");
        let o2 = run(&vault, &repo, &c2, Some(&c1));
        assert!(!o2.full && o2.files_read < 10, "{o2:?}");
        let paths: Vec<&str> = o2.changes.iter().map(Change::path).collect();
        assert!(paths.contains(&CRATE) && !paths.iter().any(|p| p.contains("(JS)")), "{paths:?}");
        apply(&vault, &o2.changes);
        let page = std::fs::read_to_string(vault.join(CRATE)).unwrap();
        assert!(!page.contains("alpha") && page.contains("pub fn gamma()"));
        assert!(run(&vault, &repo, &c2, None).changes.is_empty(), "incremental and full give the same bytes");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hand_written_text_beside_the_block_survives_and_fills_count_until_the_signature_changes() {
        let (root, repo, vault) = setup("hand");
        let c1 = commit(&repo, &[("Cargo.toml", "[package]\nname = \"core\"\n"), ("src/lib.rs", "//! Core.\npub fn beta() {}\n")], "one");
        apply(&vault, &run(&vault, &repo, &c1, None).changes);
        let page = std::fs::read_to_string(vault.join(CRATE)).unwrap();
        let g = gaps(&vault, "P", &BTreeMap::new());
        let beta = g["open"].as_array().unwrap().iter().find(|x| x["id"] == "rs:src/lib.rs::beta").unwrap().clone();
        let hand = page.replace("\n<!-- generated:begin autodoc -->", "\nMy note above.\n\n<!-- generated:begin autodoc -->") + &format!("\n<!-- fills: rs:src/lib.rs::beta sig={} -->\nBeta does nothing yet.\n\nMy note below.\n", beta["sig"].as_str().unwrap());
        let hand = stamp_fills(&hand);
        assert!(hand.contains("status=needs-review -->"));
        std::fs::write(vault.join(CRATE), &hand).unwrap();
        let g = gaps(&vault, "P", &BTreeMap::new());
        assert!(!g["open"].as_array().unwrap().iter().any(|x| x["id"] == "rs:src/lib.rs::beta") && g["filled"][0]["status"] == "needs-review", "{g}");
        let c2 = commit(&repo, &[("src/lib.rs", "//! Core.\npub fn beta(n: u8) {}\n/// New.\npub fn gamma() {}\n")], "two");
        apply(&vault, &run(&vault, &repo, &c2, Some(&c1)).changes);
        let after = std::fs::read_to_string(vault.join(CRATE)).unwrap();
        let outside = |t: &str| outside_blocks(t);
        assert_eq!(outside(&after), outside(&hand), "nothing outside the block moved");
        assert!(after.contains("pub fn gamma()") && after.contains("pub fn beta(n: u8)"));
        let g = gaps(&vault, "P", &BTreeMap::new());
        let stale = g["open"].as_array().unwrap().iter().find(|x| x["id"] == "rs:src/lib.rs::beta").unwrap();
        assert_eq!((stale["kind"].as_str(), stale["was"].as_str()), (Some("stale"), Some("undocumented")));
        // a removed crate's page with hand notes stays (its block says so); one without goes
        sh(&repo, &["rm", "-q", "-r", "Cargo.toml", "src"]); sh(&repo, &["commit", "-q", "-m", "gone"]);
        let o = run(&vault, &repo, &head(&repo), Some(&c2));
        apply(&vault, &o.changes);
        let kept = std::fs::read_to_string(vault.join(CRATE)).unwrap();
        assert!(kept.contains("My note above.") && kept.contains("no longer in the repository"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unparsable_file_is_a_gap_and_the_rest_is_still_documented() {
        let (root, repo, vault) = setup("broken");
        std::fs::write(repo.join("web/bin.js"), [0xffu8, 0xfe, 0x00, 0x7b]).unwrap();
        let c1 = commit(&repo, &[("Cargo.toml", "[package]\nname = \"core\"\n"), ("src/lib.rs", "//! Core.\n/// Fine.\npub fn fine() {}\n"), ("src/broken.rs", "pub fn broken() {\n  if true {\n"), ("bad.json", "{ nope")], "one");
        apply(&vault, &run(&vault, &repo, &c1, None).changes);
        let g = gaps(&vault, "P", &BTreeMap::new());
        let un: Vec<&str> = g["open"].as_array().unwrap().iter().filter(|x| x["kind"] == "unparsable").map(|x| x["id"].as_str().unwrap()).collect();
        assert_eq!(un, ["data:bad.json", "rs:src/broken.rs", "js:web/bin.js"]);
        assert!(std::fs::read_to_string(vault.join(CRATE)).unwrap().contains("pub fn fine()"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_gaps_page_of_a_big_project_lists_a_bounded_number() {
        let open: Vec<Value> = (0..GAPS_ON_PAGE + 7).map(|i| json!({ "id": format!("rs:a.rs::f{i:05}"), "kind": "undocumented", "item": format!("f{i:05}"), "file": "a.rs", "title": "P - a (crate)", "sig": "00000000" })).collect();
        let t = gaps_page("P", "P", &json!({ "open": open, "filled": [], "reviewed": 0, "counts": { "undocumented": GAPS_ON_PAGE + 7 } }));
        assert_eq!(t.matches("\n- undocumented").count(), GAPS_ON_PAGE);
        assert!(t.contains(&format!("The first {GAPS_ON_PAGE} of {}", GAPS_ON_PAGE + 7)) && t.contains(&format!("**Open: {}**", GAPS_ON_PAGE + 7)));
    }
    #[test]
    fn a_runs_own_files_give_their_gaps_before_any_merge() {
        let (root, repo, _) = setup("wt");
        commit(&repo, &[("src/lib.rs", "//! Core.\n/// Doc.\npub fn a() {}\n")], "one");
        sh(&repo, &["checkout", "-q", "-b", "work/t"]);
        commit(&repo, &[("src/lib.rs", "//! Core.\n/// Doc.\npub fn a() {}\npub fn b() {}\n")], "two");
        std::fs::write(repo.join("web/new.js"), "export function c() {}\n").unwrap();
        let files = changed_in_worktree(&repo, "develop");
        assert_eq!(files, ["src/lib.rs", "web/new.js"]);
        let g = worktree_gaps(&repo, &[files, vec!["../etc/passwd".into()]].concat());
        let ids: Vec<&str> = g.iter().map(|x| x["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["rs:src/lib.rs::b", "js:web/new.js", "js:web/new.js::c"]);
        let _ = std::fs::remove_dir_all(root);
    }
}
