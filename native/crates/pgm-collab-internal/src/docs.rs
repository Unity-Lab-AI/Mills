//! The docs wiki's layout (T-423; team note plans/docs-wiki.md § 1-4, 9): every project's wiki at
//! `Projects/<P>/docs/` of a vault, its pages' front-matter and badges, generated blocks, the scaffold a new project
//! gets, and the mirrored repo files. Writing goes through [`crate::vault::Vault`].
use crate::vault::Change;
use serde_json::{json, Map, Value};
use std::path::Path;

/// The scaffold: (folder under docs/ or "", page suffix, kind, what it is for).
pub const LAYOUT: [(&str, &str, &str, &str); 8] = [
    ("", "Overview", "overview", "What it is, who uses it, the big parts and how they fit."),
    ("", "Getting started", "guide", "Install, run, first steps."),
    ("Guides", "Guides", "guide", "How to do one thing, step by step: one page per how-to, linked here."),
    ("Architecture", "Architecture", "architecture", "Modules, data, protocols, and why it is built this way."),
    ("Reference", "Reference", "reference", "Generated from the code (modules, routes, tools, config keys, CLI)."),
    ("Operations", "Operations", "operations", "Runbooks: deploy, update, back up, recover."),
    ("Decisions", "Decisions", "decision", "The project's standing decisions, one page each."),
    ("", "FAQ", "faq", "Questions people asked, with the answers."),
];
/// What a secret-looking line of a mirrored repo file becomes in the wiki.
pub const MIRROR_NOTE: &str = "[line removed: it looked like a secret]";
const BUILTIN_NAMES: [(&str, &str); 3] = [("pgm-hyperprodman", "Hyper-Prod-Man"), ("pgm-shadowchat", "ShaDow-Chat"), ("pgm-prodsuit", "Prod-Suit")];
/// At most this many repo files are mirrored per project; when a repository has more (an upstream-based one: Jcode-PGM
/// has about 210), the project's own come first ([`mirror_rank`]), so a README never falls off for someone else's docs.
pub const MIRROR_MAX_FILES: usize = 500;
const MIRROR_MAX_BYTES: usize = 2_000_000;

fn norm(s: &str) -> String { s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase() }
/// A vault folder name is fine as a path segment.
pub fn folder_ok(f: &str) -> bool { !f.is_empty() && f.len() <= 80 && !f.starts_with('.') && f.chars().all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c)) }

/// The vault's project folders (`Projects/<X>/`), sorted.
pub fn vault_folders(vault: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(vault.join("Projects")).map(|r| r.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| folder_ok(n)).collect()).unwrap_or_default();
    v.sort_by_key(|a| a.to_lowercase());
    v
}
/// Which vault folder a project has (§ 1.1): `names` (config), the built-in names, an existing folder with the same
/// name ignoring case, dashes and dots, else the project's own name.
pub fn folder_for(project: &str, names: &Map<String, Value>, existing: &[String]) -> String {
    if let Some(f) = names.get(project).and_then(Value::as_str).filter(|f| folder_ok(f)) { return f.to_string(); }
    if let Some((_, f)) = BUILTIN_NAMES.iter().find(|(p, _)| p.eq_ignore_ascii_case(project)) { return f.to_string(); }
    let n = norm(project);
    existing.iter().find(|e| norm(e) == n).cloned().unwrap_or_else(|| project.to_string())
}
/// The wiki's folder of a project folder: `Projects/<F>/docs`.
pub fn wiki_dir(folder: &str) -> String { format!("Projects/{folder}/docs") }
/// The project folder and the rest when `path` is a wiki page (`Projects/<F>/docs/…/*.md`).
pub fn in_wiki(path: &str) -> Option<(String, String)> {
    let mut it = path.splitn(4, '/');
    let (a, f, d, rest) = (it.next()?, it.next()?, it.next()?, it.next()?);
    (a == "Projects" && d == "docs" && folder_ok(f) && !rest.is_empty() && rest.to_lowercase().ends_with(".md")).then(|| (f.to_string(), rest.to_string()))
}

/// A page's front-matter as flat JSON: `key: value`, `key: [a, b]` and `key:` followed by `- item` lines. Quotes
/// around a value are taken off. Enough for the vault's notes.
pub fn front_matter(text: &str) -> Map<String, Value> {
    let mut m = Map::new();
    let t = text.trim_start_matches('\u{feff}');
    let Some(rest) = t.strip_prefix("---\n").or_else(|| t.strip_prefix("---\r\n")) else { return m };
    let mut key = String::new();
    for line in rest.lines() {
        if line.trim_end() == "---" { break; }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if !key.is_empty() && line.starts_with([' ', '-']) {
                let e = m.entry(key.clone()).or_insert(json!([]));
                if !e.is_array() { *e = json!([]); }
                if let Some(a) = e.as_array_mut() { a.push(json!(unquote(item))); }
            }
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        if line.starts_with(' ') { continue; }
        key = k.trim().to_string();
        let v = v.split(" #").next().unwrap_or("").trim();
        if v.is_empty() { continue; }
        if let Some(inner) = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            m.insert(key.clone(), json!(inner.split(',').map(|s| unquote(s.trim())).filter(|s| !s.is_empty()).collect::<Vec<_>>()));
        } else {
            m.insert(key.clone(), json!(unquote(v)));
        }
    }
    m
}
fn unquote(s: &str) -> String { let s = s.trim(); if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) { s[1..s.len() - 1].to_string() } else { s.to_string() } }
fn fm_str(fm: &Map<String, Value>, k: &str) -> String { match &fm.get(k) { Some(Value::String(s)) => s.clone(), Some(Value::Bool(b)) => b.to_string(), _ => String::new() } }
/// Is the page the generator's whole (`generated: true`)?
pub fn is_generated(fm: &Map<String, Value>) -> bool { fm_str(fm, "generated").eq_ignore_ascii_case("true") }
/// Is the page a mirrored repo file?
pub fn is_mirror(fm: &Map<String, Value>) -> bool { fm_str(fm, "mirror").eq_ignore_ascii_case("true") || fm_str(fm, "kind") == "mirror" }
/// The badges the Docs screen shows (§ 2): mirrored / generated / partly generated, stub, needs review, else
/// hand-written.
pub fn badges(fm: &Map<String, Value>) -> Vec<&'static str> {
    let mut b = vec![];
    let g = fm_str(fm, "generated").to_lowercase();
    if is_mirror(fm) { b.push("mirrored"); } else if g == "true" { b.push("generated"); } else if g == "partial" { b.push("partly generated"); }
    match fm_str(fm, "status").as_str() { "stub" => b.push("stub"), "needs-review" => b.push("needs review"), _ => {} }
    if b.is_empty() || (b == ["stub"] || b == ["needs review"]) && !is_mirror(fm) && g.is_empty() { b.insert(0, "hand-written"); }
    b
}
/// What the wiki says about one page: `{ path, name, folder (under docs/), title, kind, status, badges, mirror,
/// generated, source }`.
pub fn page_info(path: &str, text: &str) -> Value {
    let fm = front_matter(text);
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".md").unwrap_or(name).to_string();
    let sub = in_wiki(path).map(|(_, r)| r.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()).unwrap_or_default();
    let title = { let t = fm_str(&fm, "title"); if t.is_empty() { name.clone() } else { t } };
    let kind = { let k = fm_str(&fm, "kind"); if k.is_empty() { if fm_str(&fm, "type") == "project-section" { "index".to_string() } else { "page".to_string() } } else { k } };
    json!({ "path": path, "name": name, "folder": sub, "title": title, "kind": kind, "status": fm_str(&fm, "status"), "badges": badges(&fm),
        "mirror": is_mirror(&fm), "generated": fm_str(&fm, "generated"), "source": fm.get("source").cloned().unwrap_or(Value::Null), "owner": fm_str(&fm, "owner") })
}
/// Every page of one wiki (from the files), sorted by folder then name.
pub fn pages(vault: &Path, folder: &str) -> Vec<Value> {
    let base = vault.join("Projects").join(folder).join("docs");
    let mut out = vec![];
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') { continue; }
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if e.path().is_dir() { walk(&e.path(), &r, out); } else if n.to_lowercase().ends_with(".md") { out.push((r, e.path())); }
        }
    }
    let mut files = vec![]; walk(&base, "", &mut files);
    for (rel, abs) in files { let text = std::fs::read_to_string(&abs).unwrap_or_default(); out.push(page_info(&format!("{}/{rel}", wiki_dir(folder)), &text)); }
    out.sort_by(|a, b| (a["folder"].as_str().unwrap_or(""), a["name"].as_str().unwrap_or("").to_lowercase()).cmp(&(b["folder"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or("").to_lowercase())));
    out
}
/// The pages of every wiki that link to `name` (`[[name]]`, `[[name|…]]`, `[[…/name]]`), as `{ path, title }`.
pub fn backlinks(vault: &Path, name: &str) -> Vec<Value> {
    let low = name.to_lowercase();
    let mut out = vec![];
    for f in vault_folders(vault) {
        for p in pages(vault, &f) {
            let path = p["path"].as_str().unwrap_or("");
            if p["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)) { continue; }
            let text = std::fs::read_to_string(vault.join(path)).unwrap_or_default().to_lowercase();
            let hit = text.match_indices("[[").any(|(i, _)| { let t = &text[i + 2..]; let end = t.find("]]").unwrap_or(t.len()); let target = t[..end].split(['|', '#']).next().unwrap_or("").trim(); target == low || target.rsplit('/').next() == Some(low.as_str()) });
            if hit { out.push(json!({ "path": path, "title": p["title"] })); }
        }
    }
    out
}

// ---------- generated blocks (§ 3) ----------
fn begin(id: &str) -> String { format!("<!-- generated:begin {id} -->") }
fn end(id: &str) -> String { format!("<!-- generated:end {id} -->") }
/// The generated blocks of a page: (id, text between the markers).
pub fn blocks(text: &str) -> Vec<(String, String)> {
    let mut out = vec![]; let mut at = 0;
    while let Some(i) = text[at..].find("<!-- generated:begin ") {
        let s = at + i; let rest = &text[s + 21..];
        let Some(close) = rest.find(" -->") else { break };
        let id = rest[..close].trim().to_string();
        let body_start = s + 21 + close + 4;
        let Some(e) = text[body_start..].find(&end(&id)) else { break };
        out.push((id, text[body_start..body_start + e].to_string()));
        at = body_start + e;
    }
    out
}
/// `text` with block `id` holding `content` (the markers added at the end when the page has none); nothing else of
/// the page is touched.
pub fn set_block(text: &str, id: &str, content: &str) -> String {
    let (b, e) = (begin(id), end(id));
    let body = format!("\n{}\n", content.trim_matches('\n'));
    if let (Some(i), Some(j)) = (text.find(&b), text.find(&e)) {
        if j > i { return format!("{}{b}{body}{}", &text[..i], &text[j..]); }
    }
    let sep = if text.is_empty() || text.ends_with("\n\n") { "" } else if text.ends_with('\n') { "\n" } else { "\n\n" };
    format!("{text}{sep}{b}{body}{e}\n")
}
/// Why a hand write of `new` over `old` is refused: a generated block of `old` changed or gone ("" = fine).
pub fn block_refusal(old: &str, new: &str) -> String {
    let nb = blocks(new);
    for (id, body) in blocks(old) {
        match nb.iter().find(|(i, _)| *i == id) {
            Some((_, b)) if b.trim() == body.trim() => {}
            _ => return format!("The generated block \"{id}\" is the generator's: write outside its markers (<!-- generated:begin {id} --> … <!-- generated:end {id} -->), keep it as it is."),
        }
    }
    String::new()
}

/// An AI's write (T-424): the page's front-matter says `status: needs-review` (a front-matter is added when the page has
/// none), and its gap-filling markers without a status are stamped `status=needs-review`, until a person accepts them.
pub fn mark_needs_review(text: &str) -> String {
    let t = crate::autodoc::stamp_fills(text);
    let nl = if t.contains("\r\n") { "\r\n" } else { "\n" };
    if let Some(rest) = t.strip_prefix(&format!("---{nl}")) {
        let end = if rest.starts_with("---") { Some(0) } else { rest.find(&format!("{nl}---")).map(|i| i + nl.len()) };
        if let Some(end) = end {
            let (fm, after) = rest.split_at(end);
            let mut lines: Vec<String> = fm.lines().map(String::from).collect();
            match lines.iter().position(|l| l.starts_with("status:")) { Some(i) => lines[i] = "status: needs-review".into(), None => lines.push("status: needs-review".into()) }
            return format!("---{nl}{}{nl}{after}", lines.join(nl));
        }
    }
    format!("---{nl}status: needs-review{nl}---{nl}{nl}{t}")
}

// ---------- the scaffold (§ 9) ----------
fn slug(s: &str) -> String { let mut o = String::new(); for c in s.chars() { if c.is_ascii_alphanumeric() { o.push(c.to_ascii_lowercase()); } else if !o.ends_with('-') && !o.is_empty() { o.push('-'); } } o.trim_end_matches('-').to_string() }
fn stub(folder: &str, title: &str, kind: &str, about: &str, project: &str) -> String {
    format!("---\ntype: doc\nkind: {kind}\ntitle: \"{title}\"\nproject: \"{project}\"\nstatus: stub\nlinks:\n  - \"[[{folder} - docs]]\"\ntags:\n  - type/doc\n  - project/{}\n  - kind/{kind}\n---\n\n# {title}\n\n{about}\n\n_A stub: nothing written yet. Part of [[{folder} - docs]]._\n", slug(project))
}
/// What a project's wiki lacks of the scaffold, as changes (never one that would overwrite a file): the overview note
/// `Projects/<F>/<F>.md`, the wiki home `<F> - docs.md` and the pages of [`LAYOUT`] as stubs.
pub fn scaffold(vault: &Path, folder: &str, project: &str) -> Vec<Change> {
    let mut out = vec![];
    let have = |rel: &str| vault.join(rel).exists();
    let wd = wiki_dir(folder);
    let p_slug = slug(project);
    let overview = format!("Projects/{folder}/{folder}.md");
    if !have(&overview) {
        out.push(Change::Put { path: overview, text: format!("---\ntype: project\ntitle: \"{folder}\"\nstatus: active\nlinks:\n  - \"[[{folder} - docs]]\"\ntags:\n  - type/project\n  - project/{p_slug}\n---\n\n# {folder}\n\nThe project {project}. Its documentation: [[{folder} - docs]].\n") });
    }
    let home = format!("{wd}/{folder} - docs.md");
    if !have(&home) {
        let mut t = format!("---\ntype: project-section\nkind: index\nproject: \"{project}\"\nsection: docs\ntitle: \"{folder} - docs\"\nlinks:\n  - \"[[{folder}]]\"\ntags:\n  - type/project-section\n  - project/{p_slug}\n  - section/docs\n---\n\n# {folder}: docs\n\nThe wiki of [[{folder}]].\n\n");
        for (_, suf, _, about) in LAYOUT { t.push_str(&format!("- [[{folder} - {suf}]]: {about}\n")); }
        out.push(Change::Put { path: home, text: t });
    }
    for (sub, suf, kind, about) in LAYOUT {
        let title = format!("{folder} - {suf}");
        let rel = if sub.is_empty() { format!("{wd}/{title}.md") } else { format!("{wd}/{sub}/{title}.md") };
        if !have(&rel) { out.push(Change::Put { path: rel, text: stub(folder, &title, kind, about, project) }); }
    }
    out
}

// ---------- mirrored repo files (§ 4) ----------
/// A blob's text exactly as it is (no trimming: a file's first and last lines stay as written).
fn blob_text(repo: &Path, blob: &str) -> Result<String, String> {
    let mut c = std::process::Command::new("git");
    #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    let o = c.args(["cat-file", "blob", blob]).current_dir(repo).env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}
/// Is this repo path one the wiki mirrors (`extra`: config's own additions)?
pub fn mirrors(path: &str, extra: &[String]) -> bool {
    if extra.iter().any(|e| e == path) { return true; }
    let low = path.to_lowercase();
    if !low.ends_with(".md") { return false; }
    let segs: Vec<&str> = path.split('/').collect();
    if segs.iter().any(|s| s.starts_with('.') || matches!(*s, "node_modules" | "target" | "vendor")) { return false; }
    let name = segs.last().copied().unwrap_or("");
    if segs.len() == 1 && ["README.md", "CHANGELOG.md", "LAWS.md"].iter().any(|n| n.eq_ignore_ascii_case(name)) { return true; }
    if segs[0] == "docs" { return true; }
    if segs[0] == "deploy" && segs.len() == 2 { return true; }
    if name.eq_ignore_ascii_case("README.md") && segs.len() <= 5 { return true; }
    path == "bridge/test/PROVING.md"
}
/// Which mirrored files go first when a repository has more than [`MIRROR_MAX_FILES`]: config's own additions and the
/// top-level files, then every README, then `docs/` one folder deep (a project's own docs), then the rest (deeper
/// `docs/` folders, often an upstream's).
pub fn mirror_rank(path: &str, extra: &[String]) -> u8 {
    let segs: Vec<&str> = path.split('/').collect();
    if extra.iter().any(|e| e == path) || segs.len() == 1 { 0 }
    else if segs.last().is_some_and(|n| n.eq_ignore_ascii_case("README.md")) { 1 }
    else if segs[0] == "docs" && segs.len() <= 3 || segs[0] == "deploy" { 2 }
    else { 3 }
}
/// A mirrored file's page path: `Projects/<F>/docs/Repo/<F> - <path, "/" as " - ", without .md>.md`.
pub fn mirror_path(folder: &str, repo_path: &str) -> String {
    let stem = repo_path.strip_suffix(".md").or_else(|| repo_path.strip_suffix(".MD")).unwrap_or(repo_path);
    let name: String = stem.replace('/', " - ").chars().map(|c| if "<>:\"|?*\\[]#^".contains(c) { '-' } else { c }).collect();
    format!("{}/Repo/{folder} - {name}.md", wiki_dir(folder))
}
/// A mirrored page's whole text.
pub fn mirror_page(folder: &str, project: &str, repo_path: &str, branch: &str, commit: &str, blob: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    // a file that brings its own front-matter (docs/*.md): the page has one block, the mirror's, titled by the file
    let (own_title, text) = match text.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")) {
        Some((fm, rest)) => (fm.lines().find_map(|l| l.strip_prefix("title:")).map(|t| t.trim().trim_matches('"').replace('"', "'")), rest.to_string()),
        None => (None, text),
    };
    let (body, _) = crate::vault::scrub(&text, MIRROR_NOTE);
    let short: String = commit.chars().take(10).collect();
    let title = own_title.filter(|t| !t.is_empty()).unwrap_or_else(|| format!("{folder} - {}", repo_path.trim_end_matches(".md")));
    format!("---\ntype: doc\nkind: mirror\ntitle: \"{title}\"\nproject: \"{project}\"\nstatus: reviewed\ngenerated: true\nmirror: true\nsource: \"{repo_path}\"\nsource_branch: \"{branch}\"\nsource_blob: \"{blob}\"\ncommit: \"{short}\"\ntags:\n  - type/doc\n  - project/{}\n  - kind/mirror\n---\n\n> Mirrored from `{repo_path}` on {branch} ({short}). Edit it in the repository; this page follows it.\n\n{body}", slug(project))
}
/// The changes that bring a project's mirrored pages up to its repo's `branch`: new and changed files written (an
/// unchanged blob is never rewritten), pages of files that are gone removed. Only pages marked as mirrors are touched.
pub fn mirror_changes(vault: &Path, folder: &str, project: &str, repo: &Path, branch: &str, extra: &[String]) -> Result<Vec<Change>, String> {
    let git = |args: &[&str]| crate::worktree::git(repo, args);
    let commit = git(&["rev-parse", "--verify", &format!("{branch}^{{commit}}")])?;
    let listing = git(&["ls-tree", "-r", "-l", &commit])?;
    let mut want: Vec<(String, String)> = vec![]; // (repo path, blob)
    for line in listing.lines() {
        let Some((meta, path)) = line.split_once('\t') else { continue };
        let m: Vec<&str> = meta.split_whitespace().collect();
        if m.len() < 4 || m[1] != "blob" { continue; }
        if m[3].parse::<usize>().unwrap_or(usize::MAX) > MIRROR_MAX_BYTES || !mirrors(path, extra) { continue; }
        want.push((path.to_string(), m[2].to_string()));
    }
    if want.len() > MIRROR_MAX_FILES {
        want.sort_by_key(|(p, _)| (mirror_rank(p, extra), p.clone()));
        want.truncate(MIRROR_MAX_FILES);
        want.sort();
    }
    let mut out = vec![];
    let mut keep = std::collections::HashSet::new();
    for (path, blob) in &want {
        let page = mirror_path(folder, path);
        keep.insert(page.clone());
        let have = std::fs::read_to_string(vault.join(&page)).ok();
        if let Some(h) = &have {
            let fm = front_matter(h);
            if !is_mirror(&fm) { continue; } // a hand page of that name: never overwritten
            if fm_str(&fm, "source_blob") == *blob { continue; }
        }
        let text = blob_text(repo, blob)?;
        out.push(Change::Put { path: page, text: mirror_page(folder, project, path, branch, &commit, blob, &text) });
    }
    // pages of files that are no longer there
    let dir = vault.join(wiki_dir(folder)).join("Repo");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let page = format!("{}/Repo/{n}", wiki_dir(folder));
            if !n.to_lowercase().ends_with(".md") || keep.contains(&page) { continue; }
            if is_mirror(&front_matter(&std::fs::read_to_string(e.path()).unwrap_or_default())) { out.push(Change::Remove { path: page }); }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_project_gets_its_vault_folder_by_config_builtin_name_or_likeness() {
        let mut names = Map::new(); names.insert("Odd".into(), json!("Odd-Folder"));
        let existing = vec!["Jcode-PGM".to_string(), "pgm-libs".to_string()];
        assert_eq!(folder_for("Odd", &names, &existing), "Odd-Folder");
        assert_eq!(folder_for("pgm-hyperprodman", &names, &existing), "Hyper-Prod-Man");
        assert_eq!(folder_for("jcodepgm", &names, &existing), "Jcode-PGM");
        assert_eq!(folder_for("NewThing", &names, &existing), "NewThing");
        assert_eq!(in_wiki("Projects/P/docs/Guides/P - a.md"), Some(("P".into(), "Guides/P - a.md".into())));
        assert_eq!(in_wiki("Projects/P/P.md"), None);
        assert_eq!(in_wiki("Concepts/x.md"), None);
    }
    #[test]
    fn front_matter_gives_the_badges() {
        let t = "---\ntype: doc\nkind: guide\ntitle: \"A - b\"\nstatus: stub\nsource: [a.rs, b.rs]\ntags:\n  - type/doc\n---\n\n# x\n";
        let fm = front_matter(t);
        assert_eq!(fm["kind"], json!("guide")); assert_eq!(fm["title"], json!("A - b")); assert_eq!(fm["source"], json!(["a.rs", "b.rs"])); assert_eq!(fm["tags"], json!(["type/doc"]));
        assert_eq!(badges(&fm), ["hand-written", "stub"]);
        assert_eq!(badges(&front_matter("---\ngenerated: true\n---\n")), ["generated"]);
        assert_eq!(badges(&front_matter("---\ngenerated: partial\nstatus: needs-review\n---\n")), ["partly generated", "needs review"]);
        assert_eq!(badges(&front_matter("---\nmirror: true\ngenerated: true\n---\n")), ["mirrored"]);
        assert_eq!(badges(&front_matter("# no front-matter")), ["hand-written"]);
    }
    #[test]
    fn a_generated_block_is_replaced_alone_and_a_hand_write_may_not_change_it() {
        let t = "# Page\n\nmine above\n";
        let a = set_block(t, "routes", "GET /a");
        assert_eq!(a, "# Page\n\nmine above\n\n<!-- generated:begin routes -->\nGET /a\n<!-- generated:end routes -->\n");
        let edited = a.replace("mine above", "mine, edited") + "\nmine below\n";
        let b = set_block(&edited, "routes", "GET /a\nGET /b");
        assert!(b.contains("mine, edited") && b.contains("mine below") && b.contains("GET /a\nGET /b\n<!-- generated:end routes -->"));
        assert_eq!(blocks(&b), vec![("routes".to_string(), "\nGET /a\nGET /b\n".to_string())]);
        assert!(block_refusal(&b, &b.replace("GET /b", "GET /c")).contains("routes"));
        assert!(block_refusal(&b, "# all gone\n").contains("routes"));
        assert!(block_refusal(&b, &b.replace("mine below", "something else")).is_empty());
    }
    #[test]
    fn an_ai_write_is_marked_needs_review_and_its_fills_are_stamped() {
        assert_eq!(mark_needs_review("---\ntitle: \"A\"\nstatus: reviewed\n---\n\n# A\n"), "---\ntitle: \"A\"\nstatus: needs-review\n---\n\n# A\n");
        assert_eq!(mark_needs_review("---\ntitle: A\n---\nx\n"), "---\ntitle: A\nstatus: needs-review\n---\nx\n");
        assert_eq!(mark_needs_review("# plain\n"), "---\nstatus: needs-review\n---\n\n# plain\n");
        let t = mark_needs_review("---\nstatus: draft\n---\n<!-- fills: rs:a.rs::b sig=0a1b2c3d -->\ntext\n<!-- fills: rs:a.rs::c sig=0a1b2c3e status=reviewed -->\n");
        assert!(t.contains("<!-- fills: rs:a.rs::b sig=0a1b2c3d status=needs-review -->") && t.contains("sig=0a1b2c3e status=reviewed -->"), "{t}");
        assert_eq!(badges(&front_matter(&t)), ["hand-written", "needs review"]);
    }
    #[test]
    fn the_scaffold_fills_what_is_missing_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("pgm-docs-scaffold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Projects/P/docs")).unwrap();
        std::fs::write(dir.join("Projects/P/docs/P - FAQ.md"), "mine").unwrap();
        let ch = scaffold(&dir, "P", "P");
        let paths: Vec<&str> = ch.iter().map(Change::path).collect();
        assert!(paths.contains(&"Projects/P/P.md") && paths.contains(&"Projects/P/docs/P - docs.md") && paths.contains(&"Projects/P/docs/Guides/P - Guides.md"));
        assert!(!paths.contains(&"Projects/P/docs/P - FAQ.md"), "never over a page that is there");
        assert_eq!(ch.len(), 2 + LAYOUT.len() - 1);
        if let Change::Put { text, .. } = &ch[2] { assert_eq!(badges(&front_matter(text)), ["hand-written", "stub"]); }
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_repo_file_is_mirrored_once_per_change_and_its_page_goes_when_the_file_goes() {
        let root = std::env::temp_dir().join(format!("pgm-docs-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (repo, vault) = (root.join("repo"), root.join("vault"));
        std::fs::create_dir_all(repo.join("docs")).unwrap(); std::fs::create_dir_all(&vault).unwrap();
        let g = |args: &[&str]| { let o = std::process::Command::new("git").args(args).current_dir(&repo).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap(); assert!(o.status.success(), "{:?}", String::from_utf8_lossy(&o.stderr)); };
        g(&["init", "-q"]); g(&["symbolic-ref", "HEAD", "refs/heads/develop"]);
        std::fs::write(repo.join("README.md"), "  indented first line\n\nhello\n").unwrap();
        std::fs::write(repo.join("docs/a.md"), "# a\n").unwrap();
        std::fs::write(repo.join("src.md"), "not mirrored\n").unwrap();
        g(&["add", "-A"]); g(&["commit", "-q", "-m", "one"]);
        let apply = |ch: &[Change]| for c in ch { match c { Change::Put { path, text } => { let f = vault.join(path); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, text).unwrap(); } Change::Remove { path } => { std::fs::remove_file(vault.join(path)).unwrap(); } } };
        let ch = mirror_changes(&vault, "P", "P", &repo, "develop", &[]).unwrap();
        assert_eq!(ch.iter().map(Change::path).collect::<Vec<_>>(), ["Projects/P/docs/Repo/P - README.md", "Projects/P/docs/Repo/P - docs - a.md"]);
        if let Change::Put { text, .. } = &ch[0] { assert!(text.ends_with("\n\n  indented first line\n\nhello\n"), "the file exactly: {text:?}"); }
        apply(&ch);
        assert!(mirror_changes(&vault, "P", "P", &repo, "develop", &[]).unwrap().is_empty(), "an unchanged file is never rewritten");
        std::fs::remove_file(repo.join("docs/a.md")).unwrap(); g(&["add", "-A"]); g(&["commit", "-q", "-m", "two"]);
        let ch = mirror_changes(&vault, "P", "P", &repo, "develop", &[]).unwrap();
        assert!(matches!(ch.as_slice(), [Change::Remove { path }] if path == "Projects/P/docs/Repo/P - docs - a.md"));
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn a_repository_with_more_files_than_the_cap_keeps_every_readme_and_its_own_docs() {
        let root = std::env::temp_dir().join(format!("pgm-docs-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (repo, vault) = (root.join("repo"), root.join("vault"));
        std::fs::create_dir_all(repo.join("docs/upstream/deep")).unwrap(); std::fs::create_dir_all(repo.join("docs/pgm")).unwrap(); std::fs::create_dir_all(&vault).unwrap();
        for i in 0..MIRROR_MAX_FILES { std::fs::write(repo.join(format!("docs/upstream/deep/u{i:03}.md")), "u\n").unwrap(); }
        std::fs::write(repo.join("docs/pgm/ours.md"), "ours\n").unwrap();
        for d in ["crates/a", "crates/b", "zz"] { std::fs::create_dir_all(repo.join(d)).unwrap(); std::fs::write(repo.join(d).join("README.md"), "r\n").unwrap(); }
        std::fs::write(repo.join("README.md"), "top\n").unwrap();
        let g = |args: &[&str]| { let o = std::process::Command::new("git").args(args).current_dir(&repo).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap(); assert!(o.status.success()); };
        g(&["init", "-q"]); g(&["symbolic-ref", "HEAD", "refs/heads/develop"]); g(&["add", "-A"]); g(&["commit", "-q", "-m", "one"]);
        let ch = mirror_changes(&vault, "P", "P", &repo, "develop", &[]).unwrap();
        let paths: Vec<&str> = ch.iter().map(Change::path).collect();
        assert_eq!(ch.len(), MIRROR_MAX_FILES, "the cap holds");
        for p in ["Projects/P/docs/Repo/P - README.md", "Projects/P/docs/Repo/P - crates - a - README.md", "Projects/P/docs/Repo/P - zz - README.md", "Projects/P/docs/Repo/P - docs - pgm - ours.md"] { assert!(paths.contains(&p), "{p} is mirrored"); }
        assert!(paths.windows(2).all(|w| w[0] < w[1]), "in path order");
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn the_repo_files_that_are_mirrored() {
        for p in ["README.md", "CHANGELOG.md", "LAWS.md", "docs/a/b.md", "deploy/x.md", "native/README.md", "native/crates/pgm-x/README.md", "bridge/test/PROVING.md"] { assert!(mirrors(p, &[]), "{p}"); }
        for p in ["src/a.md", "node_modules/x/README.md", ".claude/README.md", "deploy/a/b.md", "README.txt", "web/vendor/README.md"] { assert!(!mirrors(p, &[]), "{p}"); }
        assert!(mirrors("src/a.md", &["src/a.md".into()]));
        assert_eq!(mirror_path("VibeRoller", "native/crates/x/README.md"), "Projects/VibeRoller/docs/Repo/VibeRoller - native - crates - x - README.md");
        let page = mirror_page("P", "P", "README.md", "develop", "abcdef1234567", "b10b", &format!("# Hi\nkey sk-ant-{}\n", "x1".repeat(20)));
        let fm = front_matter(&page);
        assert!(is_mirror(&fm) && is_generated(&fm));
        assert!(page.contains(MIRROR_NOTE) && !page.contains("sk-ant-"), "secret-looking lines never reach the vault");
    }

    #[test]
    fn a_repo_file_with_its_own_front_matter_is_one_page_with_one_front_matter_titled_by_the_file() {
        let page = mirror_page("VibeRoller", "VibeRoller", "docs/architecture.md", "develop", "abcdef1234567", "b10b", "---\ntype: doc\ntitle: \"VibeRoller - Architecture\"\nstatus: draft\n---\n# VibeRoller - Architecture\n\nThe hub.\n");
        assert_eq!(page.matches("\n---\n").count(), 1, "the file's own block is not left in the body: {page}");
        assert!(page.starts_with("---\n") && page.contains("title: \"VibeRoller - Architecture\"") && page.contains("kind: mirror"), "{page}");
        assert!(page.ends_with("# VibeRoller - Architecture\n\nThe hub.\n"), "the body after the block stays exactly: {page}");
        let plain = mirror_page("P", "P", "README.md", "develop", "abcdef1234567", "b10b", "---\n\nA rule, not front-matter.\n");
        assert!(plain.ends_with("---\n\nA rule, not front-matter.\n"), "a leading rule with no closing block is the file's own text: {plain}");
    }
}
