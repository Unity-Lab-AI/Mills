//! The docs wiki (T-423; team note plans/docs-wiki.md): every project's wiki in the PsyGraphMedia-Vault
//! (`Projects/<P>/docs/`), read and changed by people (the Docs screen) and agents (the `docs_*` tools), each change a
//! vault commit by its author (pgm-collab-internal's `vault` and `docs`; this module adds routes, tools and jobs).
//! - GET  /api/docs/projects · /tree?project= · /read?path= (or ?link=<name>&project=) · /history?path=&limit=
//!   · /version?path=&rev= · /search?q=&project=&limit= · /changes?since=
//! - POST /api/docs/write { path, text, base?, project? } · /move { from, to, base? } · /delete { path, base? }
//!   · /restore { path, rev? } · /pickup (scaffold and mirror now)
//!
//! Every signed-in person and their agents may write; a planner session may not (work.rs `planner_refusal`); only
//! wiki pages are written; generated and mirrored pages are refused. Each hub works in a vault clone of its own
//! (`<hub root>/vault`, cloned on first use from config `docs.remote`, else the shared checkout's origin; config
//! `vaultDir` names a checkout instead). The live hub pushes each change to the vault's remote; the dev hub commits
//! locally only (Instance job `docs`). Scaffolding and mirroring repo docs run on the live hub only, for the projects
//! in config `docs.projects` (default VibeRoller), every `docs.pickupSeconds` (60); the clone is pulled every
//! `docs.pullSeconds`.
use pgm_collab_internal::docs as wiki;
use pgm_collab_internal::vault::{Author, Base, Vault};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{answer, Routed};
use crate::front::{Hub, Req};

const CHANGES_KEPT: usize = 300;

pub struct Docs {
    pub vault: Vault,
    /// moves on every change (the chat's long poll carries it as `docsVer`)
    pub ver: tokio::sync::watch::Sender<u64>,
    changes: Mutex<VecDeque<Value>>,
    /// the version the knowledge index was last rebuilt for (a search after a change rebuilds it first)
    indexed: Mutex<u64>,
    /// per project: the integration branch's tip last mirrored
    mirrored: Mutex<HashMap<String, String>>,
    names: Map<String, Value>,
    extra: Map<String, Value>,
    scaffolded: PathBuf,
    pub pickup_every: u64,
    pub pull_every: u64,
    /// the hub's own clone (no config vaultDir): made on first use from `remote_url`, else from the shared checkout's origin
    own: bool,
    remote_url: String,
    /// the shared vault checkout (`<projectsRoot>/PsyGraphMedia-Vault/_repo`): only read here, for its remote's address
    shared: PathBuf,
    /// the projects the pickup scaffolds and mirrors (config docs.projects, default VibeRoller alone)
    projects: Vec<String>,
}
fn err(status: u16, m: impl Into<String>) -> (u16, Value) { (status, json!({ "error": m.into() })) }

impl Docs {
    /// `shared`: the vault checkout the knowledge lookup reads by default. With no config `vaultDir` the hub works in a
    /// clone of its own (`<hub root>/vault`, live and dev alike, each in its own data: plans/docs-wiki.md § 7).
    pub fn new(cfg: &super::Config, root: &Path, shared: PathBuf, data: &Path, push: bool) -> Docs {
        let configured = cfg.get("vaultDir").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
        let dc = cfg.get("docs").cloned().unwrap_or(Value::Null);
        let dir = if configured { shared.clone() } else { root.join("vault") };
        let mut vault = Vault::new(dir, push && dc["push"].as_bool() != Some(false));
        if let Some(b) = dc["branch"].as_str().filter(|b| !b.trim().is_empty()) { vault.branch = b.trim().to_string(); }
        // the hub's key for the vault's remote (plans/docs-wiki.md § 6): config docs.token, else the Forgejo mirror's hub token
        let token = dc["token"].as_str().map(String::from).filter(|t| !t.is_empty()).or_else(|| std::fs::read_to_string(root.join("forgejo.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["token"].as_str().map(String::from))).unwrap_or_default();
        if !token.is_empty() { vault.remote_cfg.push(format!("http.extraHeader=Authorization: Basic {}", pgm_core_internal::b64(format!("viberoller:{token}").as_bytes()))); }
        let (ver, _) = tokio::sync::watch::channel(1u64);
        Docs { vault, ver, changes: Mutex::new(VecDeque::new()), indexed: Mutex::new(0), mirrored: Mutex::new(HashMap::new()),
            names: dc["names"].as_object().cloned().unwrap_or_default(), extra: dc["mirror"].as_object().cloned().unwrap_or_default(),
            scaffolded: data.join("Docs").join("scaffolded.json"), pickup_every: dc["pickupSeconds"].as_u64().unwrap_or(60).max(1), pull_every: dc["pullSeconds"].as_u64().unwrap_or(60).max(1),
            own: !configured, remote_url: dc["remote"].as_str().unwrap_or("").trim().to_string(), shared,
            projects: dc["projects"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_else(|| vec![pgm_collab_internal::worktree::HUB_PROJECT.to_string()]) }
    }
    /// The hub's own clone, made when it is not there yet (from config docs.remote, else the shared checkout's origin).
    pub fn ready(&self) -> Result<(), String> {
        if self.own && !self.vault.is_repo() {
            let url = if self.remote_url.is_empty() { pgm_collab_internal::worktree::git(&self.shared, &["remote", "get-url", "origin"]).unwrap_or_default() } else { self.remote_url.clone() };
            if url.is_empty() { return Err("The vault has no remote to clone from (config docs.remote, or an origin for the vault checkout).".into()); }
            if self.vault.ensure_clone(&url)? { println!("[vr-hub] docs: the hub's own vault clone made at {}", self.vault.dir.display()); }
        }
        Ok(())
    }
    /// Where the hub's own clone is (or will be), when it works in one (the knowledge lookup reads it once it is there).
    pub fn own_clone_dir(&self) -> Option<PathBuf> { self.own.then(|| self.vault.dir.clone()) }
    /// Does the pickup look after this project (config docs.projects, any case)?
    pub fn picks(&self, project: &str) -> bool { self.projects.iter().any(|p| p.eq_ignore_ascii_case(project)) }
    pub fn version(&self) -> u64 { *self.ver.borrow() }
    fn changed(&self, path: &str, action: &str, by: &str, rev: &str) {
        let mut v = 0;
        self.ver.send_modify(|x| { *x += 1; v = *x; });
        let mut c = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        c.push_back(json!({ "ver": v, "path": path, "action": action, "by": by, "rev": rev, "at": pgm_core_internal::now_ms() }));
        while c.len() > CHANGES_KEPT { c.pop_front(); }
    }
    /// The changes after version `since` (for runs: `docs_list { since }`; for pages after a reconnect).
    pub fn since(&self, since: u64) -> Value { json!({ "ver": self.version(), "changes": self.changes.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|c| c["ver"].as_u64().unwrap_or(0) > since).cloned().collect::<Vec<_>>() }) }
    fn dir(&self) -> &Path { &self.vault.dir }
}

/// The hub's projects: (name, repo, integration branch), without the vault itself.
fn hub_projects(hub: &Hub) -> Vec<(String, PathBuf, String)> {
    let (vault, shared) = (std::fs::canonicalize(hub.mods.docs.dir()).unwrap_or_default(), std::fs::canonicalize(&hub.mods.docs.shared).unwrap_or_default());
    hub.mods.work.wt.list().into_iter().filter_map(|p| {
        let name = p["name"].as_str()?.to_string(); let dir = PathBuf::from(p["dir"].as_str()?);
        if name.eq_ignore_ascii_case("PsyGraphMedia-Vault") || std::fs::canonicalize(&dir).ok().is_some_and(|d| d == vault || d == shared) { return None; }
        Some((name, dir, p["branch"].as_str().unwrap_or("develop").to_string()))
    }).collect()
}
fn folder_of(hub: &Hub, project: &str) -> String { let d = &hub.mods.docs; wiki::folder_for(project, &d.names, &wiki::vault_folders(d.dir())) }
/// Every wiki: the hub's projects (VibeRoller first) and every other `Projects/<X>` of the vault.
pub fn projects(hub: &Hub) -> Vec<Value> {
    let d = &hub.mods.docs;
    let mut out = vec![]; let mut seen = std::collections::HashSet::new();
    for (name, _, branch) in hub_projects(hub) {
        let f = folder_of(hub, &name);
        if !seen.insert(f.to_lowercase()) { continue; }
        out.push(json!({ "project": name, "folder": f, "pages": wiki::pages(d.dir(), &f).len(), "repo": true, "branch": branch }));
    }
    for f in wiki::vault_folders(d.dir()) {
        if !seen.insert(f.to_lowercase()) { continue; }
        out.push(json!({ "project": f, "folder": f, "pages": wiki::pages(d.dir(), &f).len(), "repo": false }));
    }
    out
}
/// A page's vault path from `path` (a vault path, or one inside `project`'s wiki).
fn resolve(hub: &Hub, path: &str, project: &str) -> String {
    let p = path.trim().replace('\\', "/");
    let p = p.trim_start_matches('/');
    if p.starts_with("Projects/") || project.trim().is_empty() { p.to_string() } else { format!("{}/{p}", wiki::wiki_dir(&folder_of(hub, project))) }
}
fn in_wiki_or_400(path: &str) -> Result<String, (u16, Value)> {
    let p = pgm_collab_internal::vault::clean_path(path).map_err(|e| (e.status, e.json()))?;
    if wiki::in_wiki(&p).is_none() { return Err(err(400, format!("Only the wiki's pages are changed here (Projects/<project>/docs/…); {p} is not one."))); }
    Ok(p)
}
fn author(hub: &Hub, u: &str, agent: bool) -> Author { let n = hub.mods.name_of(u); Author::new(&if agent { format!("{n} · Claude") } else { n }, &format!("{u}@viberoller")) }
fn current_fm(hub: &Hub, path: &str) -> Option<(String, Map<String, Value>)> { let t = std::fs::read_to_string(hub.mods.docs.vault.abs(path)).ok()?; let fm = wiki::front_matter(&t); Some((t, fm)) }
fn mirror_refusal(fm: &Map<String, Value>) -> Option<(u16, Value)> {
    wiki::is_mirror(fm).then(|| err(403, format!("This page is mirrored from {} in the repository: edit it there (the wiki follows it).", fm.get("source").and_then(Value::as_str).unwrap_or("a repo file"))))
}
fn after_change(hub: &Hub, path: &str, action: &str, by: &str, out: &Value) {
    hub.mods.docs.changed(path, action, by, out["rev"].as_str().unwrap_or(""));
    if let Some(h) = hub.me_hub() { tokio::task::spawn_blocking(move || { reindex(&h); }); }
}
fn reindex(hub: &Hub) {
    let d = &hub.mods.docs; let v = d.version();
    let mut at = d.indexed.lock().unwrap_or_else(|e| e.into_inner());
    if *at < v { hub.mods.knowledge.refresh(&hub.mods.rules); *at = v; }
}
fn vault_out(r: Result<Value, pgm_collab_internal::vault::Err>) -> Result<Value, (u16, Value)> { r.map_err(|e| (e.status, e.json())) }

/// One operation, as `u` (a person, or their agent when `agent`). The answer's status and JSON.
pub fn op(hub: &Hub, u: &str, agent: bool, what: &str, b: &Value) -> (u16, Value) {
    let d = &hub.mods.docs;
    let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
    let project = s("project");
    // the hub's own clone is made on first use (a read too: the wiki is read from it)
    if let Err(e) = d.ready() { if what != "projects" { return (503, json!({ "error": e })); } }
    let r: Result<Value, (u16, Value)> = (|| match what {
        "projects" => Ok(json!({ "projects": projects(hub), "ver": d.version(), "git": d.vault.is_repo(), "push": d.vault.push && d.vault.has_remote() })),
        "tree" => {
            if project.is_empty() { return Err(err(400, "Name the project.")); }
            let f = folder_of(hub, &project);
            Ok(json!({ "project": project, "folder": f, "root": wiki::wiki_dir(&f), "pages": wiki::pages(d.dir(), &f), "ver": d.version() }))
        }
        "read" => {
            let path = if !s("link").is_empty() { link_path(hub, &s("link"), &project).ok_or_else(|| err(404, format!("No page named \"{}\".", s("link"))))? } else { resolve(hub, &s("path"), &project) };
            let mut v = vault_out(d.vault.read(&path))?;
            let text = v["text"].as_str().unwrap_or("").to_string();
            let info = wiki::page_info(&path, &text);
            for k in ["title", "kind", "status", "badges", "mirror", "generated", "source", "owner", "name", "folder"] { v[k] = info[k].clone(); }
            v["wiki"] = json!(wiki::in_wiki(&path).map(|(f, _)| f));
            v["backlinks"] = json!(wiki::backlinks(d.dir(), info["name"].as_str().unwrap_or("")));
            Ok(v)
        }
        "history" => { let path = resolve(hub, &s("path"), &project); Ok(json!({ "path": path, "commits": vault_out(d.vault.history(&path, b["limit"].as_u64().unwrap_or(50) as usize).map(Value::from))? })) }
        "version" => { let path = resolve(hub, &s("path"), &project); Ok(json!({ "path": path, "rev": s("rev"), "text": vault_out(d.vault.version(&path, &s("rev")).map(Value::from))? })) }
        "changes" => Ok(d.since(b["since"].as_u64().unwrap_or(0))),
        "search" => {
            let q = s("q"); if q.trim().is_empty() { return Err(err(400, "Say what to look for (q).")); }
            let limit = b["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            reindex(hub);
            let f = (!project.is_empty()).then(|| folder_of(hub, &project));
            let hits: Vec<Value> = hub.mods.knowledge.search(u, &q, "", (limit * 6).min(120), &["vault".to_string()], 0).iter()
                .filter(|h| wiki::in_wiki(&h.path).is_some_and(|(hf, _)| f.as_ref().is_none_or(|f| f.eq_ignore_ascii_case(&hf))))
                .take(limit).map(|h| { let mut v = super::knowledge::hit_json(h); v["path"] = json!(h.path); v }).collect();
            Ok(json!({ "hits": hits }))
        }
        "write" => {
            let path = in_wiki_or_400(&resolve(hub, &s("path"), &project))?;
            let text = b["text"].as_str().ok_or_else(|| err(400, "Give the whole text (text)."))?;
            if let Some((old, fm)) = current_fm(hub, &path) {
                if let Some(x) = mirror_refusal(&fm) { return Err(x); }
                if wiki::is_generated(&fm) { return Err(err(403, format!("This page is generated{}: change its source; the generator rewrites it.", fm.get("source").and_then(Value::as_str).map(|x| format!(" from {x}")).unwrap_or_default()))); }
                let why = wiki::block_refusal(&old, text); if !why.is_empty() { return Err(err(409, why)); }
            }
            let who = author(hub, u, agent);
            let out = vault_out(d.vault.write(&path, text, Base::from_opt(b["base"].as_str()), &who, &format!("docs: write {path}")))?;
            if out["unchanged"] != json!(true) { after_change(hub, &path, "write", &who.name, &out); }
            Ok(json!({ "path": path, "rev": out["rev"], "pushed": out["pushed"], "unchanged": out["unchanged"], "warning": out.get("warning").cloned().unwrap_or(Value::Null) }))
        }
        "delete" => {
            let path = in_wiki_or_400(&resolve(hub, &s("path"), &project))?;
            if let Some((_, fm)) = current_fm(hub, &path) { if let Some(x) = mirror_refusal(&fm) { return Err(x); } }
            let who = author(hub, u, agent);
            let base = match b["base"].as_str().filter(|x| !x.trim().is_empty()) { Some(r) => Base::Rev(r.to_string()), None => Base::Any };
            let out = vault_out(d.vault.remove(&path, base, &who))?;
            after_change(hub, &path, "delete", &who.name, &out);
            Ok(json!({ "path": path, "rev": out["rev"], "pushed": out["pushed"], "restore": "docs_restore / POST /api/docs/restore { path } brings it back" }))
        }
        "move" => {
            let from = in_wiki_or_400(&resolve(hub, &s("from"), &project))?; let to = in_wiki_or_400(&resolve(hub, &s("to"), &project))?;
            if let Some((_, fm)) = current_fm(hub, &from) { if let Some(x) = mirror_refusal(&fm) { return Err(x); } }
            let who = author(hub, u, agent);
            let base = match b["base"].as_str().filter(|x| !x.trim().is_empty()) { Some(r) => Base::Rev(r.to_string()), None => Base::Any };
            let out = vault_out(d.vault.mv(&from, &to, base, &who))?;
            after_change(hub, &from, "delete", &who.name, &out); after_change(hub, &to, "write", &who.name, &out);
            Ok(json!({ "from": from, "to": to, "rev": out["rev"], "pushed": out["pushed"] }))
        }
        "restore" => {
            let path = in_wiki_or_400(&resolve(hub, &s("path"), &project))?;
            let who = author(hub, u, agent);
            let rev = s("rev");
            let out = vault_out(d.vault.restore(&path, (!rev.is_empty()).then_some(rev.as_str()), &who))?;
            if out["unchanged"] != json!(true) { after_change(hub, &path, "restore", &who.name, &out); }
            Ok(json!({ "path": path, "rev": out["rev"], "pushed": out["pushed"], "unchanged": out["unchanged"] }))
        }
        "pickup" => Ok(pickup(hub, true)),
        _ => Err(err(404, "Unknown endpoint")),
    })();
    match r { Ok(v) => (200, v), Err((st, v)) => (st, v) }
}

/// The page a `[[link]]` names (its file name without .md, any case; a `Folder/Name` link by its end), the asking
/// project's wiki first, then any wiki, then anywhere in the vault but its templates and tools.
fn link_path(hub: &Hub, link: &str, project: &str) -> Option<String> {
    let target = link.split(['|', '#']).next().unwrap_or("").trim().trim_end_matches(".md");
    let name = target.rsplit('/').next().unwrap_or(target).to_lowercase();
    if name.is_empty() { return None; }
    let dir = hub.mods.docs.dir();
    let mut found: Vec<String> = vec![];
    fn walk(root: &Path, dir: &Path, name: &str, out: &mut Vec<String>, depth: usize) {
        if depth > 8 { return; }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') || (depth == 0 && (n == "Templates" || n == "tools")) { continue; }
            let p = e.path();
            if p.is_dir() { walk(root, &p, name, out, depth + 1); }
            else if n.to_lowercase() == format!("{name}.md") { if let Ok(r) = p.strip_prefix(root) { out.push(r.to_string_lossy().replace('\\', "/")); } }
        }
    }
    walk(dir, dir, &name, &mut found, 0);
    let mine = (!project.is_empty()).then(|| wiki::wiki_dir(&folder_of(hub, project)));
    found.sort_by_key(|p| (!mine.as_ref().is_some_and(|m| p.starts_with(m.as_str())), wiki::in_wiki(p).is_none(), p.len()));
    found.into_iter().next()
}

/// Scaffolds the wikis of projects that have none yet (once per project, recorded in Docs/scaffolded.json) and brings
/// mirrored repo files up to each project's integration branch. Live only (or devAllow "docs"); `force` = from the
/// route (it still keeps the live-only rule). `{ scaffolded, mirrored, errors }`.
pub fn pickup(hub: &Hub, _force: bool) -> Value {
    let d = &hub.mods.docs;
    if !hub.mods.instance.allows("docs") { return json!({ "skipped": "the dev hub does not scaffold or mirror (Instance job docs)", "scaffolded": [], "mirrored": [] }); }
    if let Err(e) = d.ready() { return json!({ "skipped": e, "scaffolded": [], "mirrored": [] }); }
    if !d.vault.is_repo() { return json!({ "skipped": "the vault is not a git checkout", "scaffolded": [], "mirrored": [] }); }
    let mut done: Vec<String> = std::fs::read_to_string(&d.scaffolded).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let (mut scaffolded, mut mirrored, mut errors) = (vec![], vec![], vec![]);
    let hub_author = Author::new("VibeRoller hub", "hub@viberoller");
    for (name, repo, branch) in hub_projects(hub).into_iter().filter(|(n, _, _)| d.picks(n)) { // config docs.projects only: the others are left as they are
        let f = folder_of(hub, &name);
        if !wiki::folder_ok(&f) { continue; }
        if !done.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
            let ch = wiki::scaffold(d.dir(), &f, &name);
            let ok = if ch.is_empty() { true } else {
                match d.vault.commit(&ch, &ch.iter().map(|c| (c.path().to_string(), Base::Absent)).collect::<Vec<_>>(), &hub_author, &format!("docs: scaffold the wiki of {name}")) {
                    Ok(out) => { for c in &ch { d.changed(c.path(), "write", &hub_author.name, out["rev"].as_str().unwrap_or("")); } scaffolded.push(json!(name)); true }
                    Err(e) => { errors.push(json!(format!("{name}: scaffold: {}", e.msg))); false }
                }
            };
            if ok { done.push(f.clone()); }
        }
        let tip = pgm_collab_internal::worktree::git(&repo, &["rev-parse", "--verify", &format!("{branch}^{{commit}}")]).unwrap_or_default();
        if tip.is_empty() || d.mirrored.lock().unwrap_or_else(|e| e.into_inner()).get(&name) == Some(&tip) { continue; }
        let extra: Vec<String> = d.extra.get(&name).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        match wiki::mirror_changes(d.dir(), &f, &name, &repo, &branch, &extra) {
            Ok(ch) if ch.is_empty() => { d.mirrored.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone(), tip); }
            Ok(ch) => {
                let short: String = tip.chars().take(10).collect();
                match d.vault.commit(&ch, &[], &hub_author, &format!("docs: mirror {} repo file(s) of {name} ({branch} {short})", ch.len())) {
                    Ok(out) => { for c in &ch { d.changed(c.path(), if matches!(c, pgm_collab_internal::vault::Change::Remove { .. }) { "delete" } else { "mirror" }, &hub_author.name, out["rev"].as_str().unwrap_or("")); } d.mirrored.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone(), tip); mirrored.push(json!({ "project": name, "files": ch.len() })); }
                    Err(e) => errors.push(json!(format!("{name}: mirror: {}", e.msg))),
                }
            }
            Err(e) => errors.push(json!(format!("{name}: mirror: {e}"))),
        }
    }
    if let Some(p) = d.scaffolded.parent() { let _ = std::fs::create_dir_all(p); }
    let _ = pgm_core_internal::json::write_json(&d.scaffolded, &json!(done));
    if !scaffolded.is_empty() || !mirrored.is_empty() { reindex(hub); }
    json!({ "scaffolded": scaffolded, "mirrored": mirrored, "errors": errors })
}

/// The background jobs: the pull (both hubs) and the pickup (live only).
pub fn start(hub: &Arc<Hub>) {
    let h = hub.clone();
    super::forever("docs pull", move || { let h = h.clone(); async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(h.mods.docs.pull_every)).await;
            let h2 = h.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let d = &h2.mods.docs;
                if d.ready().is_err() { return; } // no clone and none to make: nothing to pull (each hub pulls only its own clone)
                match d.vault.pull() { Ok(v) if v["moved"] == json!(true) => { d.changed("", "pull", "VibeRoller hub", v["to"].as_str().unwrap_or("")); reindex(&h2); } Ok(_) => {} Err(e) => eprintln!("[vr-hub] docs: the vault pull failed: {e}") }
            }).await;
        }
    } });
    if !hub.mods.instance.allows("docs") { return; }
    let h = hub.clone();
    super::forever("docs pickup", move || { let h = h.clone(); async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(h.mods.docs.pickup_every)).await;
            let h2 = h.clone();
            let _ = tokio::task::spawn_blocking(move || { let v = pickup(&h2, false); if v["scaffolded"].as_array().is_some_and(|a| !a.is_empty()) || v["mirrored"].as_array().is_some_and(|a| !a.is_empty()) || v["errors"].as_array().is_some_and(|a| !a.is_empty()) { println!("[vr-hub] docs: {v}"); } }).await;
        }
    } });
}

/// The AI's tools (work.rs, as "<person> · Claude"): docs_list / docs_read / docs_write / docs_delete / docs_history /
/// docs_restore / docs_search. `{ ok, result }` / `{ ok: false, error, current? }`.
pub fn tool(hub: &Hub, name: &str, args: &Value, user: &str, project: &str) -> Value {
    let mut b = args.clone();
    if !b.is_object() { b = json!({}); }
    if b["project"].as_str().unwrap_or("").is_empty() && !project.is_empty() && !b["path"].as_str().unwrap_or("").starts_with("Projects/") && matches!(name, "docs_read" | "docs_write" | "docs_delete" | "docs_history" | "docs_restore") { b["project"] = json!(project); }
    let what = match name {
        "docs_list" => if b["since"].is_u64() { "changes" } else if b["project"].as_str().is_some_and(|p| !p.is_empty()) { "tree" } else { "projects" },
        "docs_read" => "read", "docs_write" => "write", "docs_delete" => "delete", "docs_history" => "history", "docs_restore" => "restore", "docs_search" => "search",
        _ => return json!({ "ok": false, "error": format!("Unknown docs tool: {name}") }),
    };
    let (st, v) = op(hub, user, true, what, &b);
    if st == 200 { json!({ "ok": true, "result": v }) } else { let mut e = json!({ "ok": false, "error": v["error"] }); if v.get("current").is_some() { e["current"] = v["current"].clone(); } e }
}

/// /api/docs/* (signed in).
pub async fn http(hub: &Arc<Hub>, r: &Req, u: &str) -> Routed {
    let rest = r.path.trim_start_matches("/api/docs/").to_string();
    let post = r.method == hyper::Method::POST;
    let what = match (post, rest.as_str()) {
        (false, "projects" | "tree" | "read" | "history" | "version" | "search" | "changes") => rest.clone(),
        (true, "write" | "move" | "delete" | "restore" | "pickup") => rest.clone(),
        _ => return answer(404, json!({ "error": "Unknown endpoint" })),
    };
    let b = if post { r.json() } else {
        let mut m = Map::new();
        for k in ["project", "path", "link", "rev", "q"] { if let Some(v) = r.param(k) { m.insert(k.into(), json!(v)); } }
        for k in ["limit", "since"] { if let Some(v) = r.param(k).and_then(|x| x.parse::<u64>().ok()) { m.insert(k.into(), json!(v)); } }
        Value::Object(m)
    };
    let (h, u2) = (hub.clone(), u.to_string());
    let (st, v) = tokio::task::spawn_blocking(move || op(&h, &u2, false, &what, &b)).await.unwrap_or_else(|e| (500, json!({ "error": e.to_string() })));
    answer(st, v)
}
