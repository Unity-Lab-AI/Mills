//! The vault write layer (T-428; team note plans/docs-wiki.md § 5-7): notes of a git-backed vault (the
//! PsyGraphMedia-Vault) written, moved, deleted and restored as one git commit each, by their author.
//!
//! - A change is built off to the side (a temporary index and `commit-tree`), pushed to the remote first, and only
//!   then does the checkout move onto it (`merge --ff-only`): when the push is refused, nothing changes locally and the
//!   caller is told (the remote, Forgejo, is the source of truth). A push refused because someone else pushed first is
//!   tried again on top of theirs (the conflict check repeated).
//! - An optimistic lock: a note's `rev` is the last commit that touched it; a change names the `base` it was made on
//!   and is refused (409, with the current text and rev) when the note changed since. Never overwrites.
//! - Never outside the vault (`clean_path`), never a line that looks like a secret (`secret_line`, the vault's
//!   sync.js patterns), never over uncommitted changes in the checkout.
//! - History of a note (`git log --follow`, deletes included), any earlier version, restore (a new commit).
//! - `pull`: fetch + fast-forward (or a merge, for a checkout that keeps local commits: the dev hub's).
//!
//! Plain `git` on the PATH; Linux and Windows paths (git paths use `/`).
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A refusal: an HTTP-like status, the reason in words, and (for a conflict) the note as it is now.
#[derive(Debug, Clone)]
pub struct Err { pub status: u16, pub msg: String, pub current: Option<Value> }
fn err(status: u16, m: impl Into<String>) -> Err { Err { status, msg: m.into(), current: None } }
impl Err {
    pub fn json(&self) -> Value { let mut v = json!({ "error": self.msg }); if let Some(c) = &self.current { v["current"] = c.clone(); } v }
}

/// Who a commit is by: `Sponge` or `Sponge · Claude`, and an address (`sponge@viberoller`).
#[derive(Debug, Clone)]
pub struct Author { pub name: String, pub email: String }
impl Author {
    pub fn new(name: &str, email: &str) -> Author { Author { name: clean_ident(name, "VibeRoller"), email: clean_ident(email, "hub@viberoller") } }
}
fn clean_ident(s: &str, or: &str) -> String { let t: String = s.chars().filter(|c| !matches!(c, '<' | '>' | '\n' | '\r' | '\0')).collect(); let t = t.trim().to_string(); if t.is_empty() { or.into() } else { t } }

/// One part of a commit.
#[derive(Debug, Clone)]
pub enum Change { Put { path: String, text: String }, Remove { path: String } }
impl Change { pub fn path(&self) -> &str { match self { Change::Put { path, .. } | Change::Remove { path } => path } } }

/// What a change expects of a note: `Any` (no check), `Absent` (a create: refused when the note is there), `Rev`
/// (the note's last commit must be this one).
#[derive(Debug, Clone, PartialEq)]
pub enum Base { Any, Absent, Rev(String) }
impl Base {
    /// From an API's `base`: empty / missing = a create.
    pub fn from_opt(b: Option<&str>) -> Base { match b.map(str::trim) { Some(r) if !r.is_empty() => Base::Rev(r.to_string()), _ => Base::Absent } }
}

pub struct Vault {
    pub dir: PathBuf,
    /// push every change to `remote` (the live hub); off = commit locally only (the dev hub)
    pub push: bool,
    pub remote: String,
    /// the branch written; empty = the checkout's current branch
    pub branch: String,
    /// extra `git -c` settings for the calls that reach the remote (an HTTP auth header); never logged
    pub remote_cfg: Vec<String>,
    lock: Mutex<()>,
}

const MAX_TEXT: usize = 2_000_000;

impl Vault {
    pub fn new(dir: PathBuf, push: bool) -> Vault { Vault { dir, push, remote: "origin".into(), branch: String::new(), remote_cfg: vec![], lock: Mutex::new(()) } }

    fn git_env(&self, args: &[&str], env: &[(&str, &str)], stdin: Option<&[u8]>) -> Result<String, String> {
        use std::io::Write;
        let mut c = std::process::Command::new("git");
        #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
        c.args(args).current_dir(&self.dir).env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        for (k, v) in env { c.env(k, v); }
        c.stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() }).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut ch = c.spawn().map_err(|e| format!("git: {e}"))?;
        if let (Some(b), Some(mut i)) = (stdin, ch.stdin.take()) { let _ = i.write_all(b); }
        let o = ch.wait_with_output().map_err(|e| format!("git: {e}"))?;
        if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    }
    fn git(&self, args: &[&str]) -> Result<String, String> { self.git_env(args, &[], None).map(|s| s.trim_end().to_string()) }
    /// A call that reaches the remote, with the extra settings (the key) in front.
    fn git_remote(&self, args: &[&str]) -> Result<String, String> {
        let mut a: Vec<&str> = vec![];
        for c in &self.remote_cfg { a.push("-c"); a.push(c); }
        a.extend_from_slice(args);
        self.git(&a).map_err(|e| self.hide(&e))
    }
    fn hide(&self, s: &str) -> String { let mut out = s.to_string(); for c in &self.remote_cfg { if let Some((_, v)) = c.split_once('=') { if v.len() > 8 { out = out.replace(v, "[hidden]"); } } } out }

    /// Makes the folder a clone of `url` when it is not a checkout yet (a hub's own clone of the vault, made on first
    /// use; the remote is `self.remote`), on `self.branch` when set, else on `develop` when the remote has one. A
    /// folder that has files but no checkout is left alone (an error).
    pub fn ensure_clone(&self, url: &str) -> Result<bool, String> {
        if self.is_repo() { return Ok(false); }
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_repo() { return Ok(false); }
        if url.trim().is_empty() { return Err("no remote to clone the vault from (config docs.remote, or the vault checkout's origin)".into()); }
        if std::fs::read_dir(&self.dir).map(|mut r| r.next().is_some()).unwrap_or(false) { return Err(format!("{} has files but is no git checkout; move them away first", self.dir.display())); }
        let parent = self.dir.parent().ok_or("the vault folder has no parent")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut args: Vec<String> = vec![];
        for c in &self.remote_cfg { args.push("-c".into()); args.push(c.clone()); }
        args.extend(["clone".into(), "--quiet".into(), "--origin".into(), self.remote.clone(), url.to_string(), self.dir.display().to_string()]);
        let mut c = std::process::Command::new("git");
        #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
        let o = c.args(&args).current_dir(parent).env("GIT_TERMINAL_PROMPT", "0").stdin(std::process::Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
        if !o.status.success() { let _ = std::fs::remove_dir_all(&self.dir); return Err(self.hide(&format!("could not clone the vault: {}", String::from_utf8_lossy(&o.stderr).trim()))); }
        let want = if self.branch.is_empty() { "develop".to_string() } else { self.branch.clone() };
        let cur = self.git(&["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
        if cur != want && self.git(&["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{}/{want}", self.remote)]).is_ok() {
            self.git(&["checkout", "--quiet", "-B", &want, &format!("{}/{want}", self.remote)]).map_err(|e| format!("could not check out {want}: {e}"))?;
        }
        Ok(true)
    }
    /// Is the folder a git checkout (with at least the repository)?
    pub fn is_repo(&self) -> bool { self.dir.join(".git").exists() && self.git(&["rev-parse", "--git-dir"]).is_ok() }
    pub fn has_remote(&self) -> bool { self.git(&["remote", "get-url", &self.remote]).is_ok() }
    fn need_repo(&self) -> Result<(), Err> { if self.is_repo() { Ok(()) } else { Err(err(503, format!("The vault at {} is not a git checkout (the docs need one).", self.dir.display()))) } }
    /// The branch changes go to.
    pub fn branch(&self) -> Result<String, Err> {
        if !self.branch.is_empty() { return Ok(self.branch.clone()); }
        self.git(&["symbolic-ref", "--short", "HEAD"]).map_err(|_| err(503, "The vault checkout is not on a branch."))
    }
    fn head(&self) -> Option<String> { self.git(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).ok().filter(|s| !s.is_empty()) }
    /// The last commit at or before `at` that touched `path` ("" = none).
    fn rev_at(&self, at: &Option<String>, path: &str) -> String {
        let Some(at) = at else { return String::new() };
        self.git(&["log", "-1", "--format=%H", at, "--", path]).unwrap_or_default()
    }
    fn exists_at(&self, at: &Option<String>, path: &str) -> bool { at.as_ref().is_some_and(|a| self.git(&["cat-file", "-e", &format!("{a}:{path}")]).is_ok()) }
    fn text_at(&self, rev: &str, path: &str) -> Option<String> { self.git_env(&["show", &format!("{rev}:{path}")], &[], None).ok() }
    /// A note's last commit now ("" = never committed).
    pub fn rev_of(&self, path: &str) -> String { self.rev_at(&self.head(), path) }

    /// A note as it is: `{ path, text, rev, exists, dirty }` (the checkout's file; `rev` its last commit).
    pub fn read(&self, path: &str) -> Result<Value, Err> {
        let path = clean_path(path)?;
        let f = self.abs(&path);
        let text = std::fs::read_to_string(&f).map_err(|_| err(404, "No such page."))?.replace("\r\n", "\n");
        let dirty = self.is_repo() && self.git(&["status", "--porcelain", "--untracked-files=all", "--", &path]).map(|s| !s.trim().is_empty()).unwrap_or(false);
        Ok(json!({ "path": path, "text": text, "rev": if self.is_repo() { self.rev_of(&path) } else { String::new() }, "exists": true, "dirty": dirty }))
    }
    pub fn abs(&self, path: &str) -> PathBuf { path.split('/').fold(self.dir.clone(), |p, s| p.join(s)) }
    fn current(&self, at: &Option<String>, path: &str) -> Value {
        let rev = self.rev_at(at, path);
        let text = if self.exists_at(at, path) { at.as_ref().and_then(|a| self.text_at(a, path)).unwrap_or_default() } else { String::new() };
        json!({ "path": path, "rev": rev, "text": text, "exists": self.exists_at(at, path) })
    }

    /// Writes (creates or replaces) one note. `base`: `Absent` for a create, the `rev` it was read at for a change.
    pub fn write(&self, path: &str, text: &str, base: Base, who: &Author, message: &str) -> Result<Value, Err> {
        let path = clean_path(path)?;
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.len() > MAX_TEXT { return Err(err(400, "That page is too large (2 MB).")); }
        if let Some(n) = secret_line(&text) { return Err(err(400, format!("Line {n} looks like it holds a secret (a key, a token, a password); the vault never takes one. Write [redacted] instead."))); }
        let msg = if message.is_empty() { format!("docs: write {path}") } else { message.to_string() };
        self.commit(&[Change::Put { path: path.clone(), text }], &[(path, base)], who, &msg)
    }
    /// Deletes one note (it stays in the history; `restore` brings it back).
    pub fn remove(&self, path: &str, base: Base, who: &Author) -> Result<Value, Err> {
        let path = clean_path(path)?;
        let head = self.head();
        if !self.exists_at(&head, &path) { return Err(err(404, "No such page.")); }
        let base = if base == Base::Absent { Base::Any } else { base };
        self.commit(&[Change::Remove { path: path.clone() }], &[(path.clone(), base)], who, &format!("docs: delete {path}"))
    }
    /// Renames one note (`to` must be free).
    pub fn mv(&self, from: &str, to: &str, base: Base, who: &Author) -> Result<Value, Err> {
        let (from, to) = (clean_path(from)?, clean_path(to)?);
        if from == to { return Err(err(400, "That is the same name.")); }
        let head = self.head();
        let Some(text) = (if self.exists_at(&head, &from) { head.as_ref().and_then(|h| self.text_at(h, &from)) } else { None }) else { return Err(err(404, "No such page.")) };
        let base = if base == Base::Absent { Base::Any } else { base };
        self.commit(&[Change::Remove { path: from.clone() }, Change::Put { path: to.clone(), text }], &[(from.clone(), base), (to.clone(), Base::Absent)], who, &format!("docs: move {from} to {to}"))
    }
    /// Brings an earlier version back as a new commit: `rev` names a commit (its version of the note; when the note
    /// is not in it, the version just before it, i.e. what a delete removed); none = the last version before the note
    /// was deleted.
    pub fn restore(&self, path: &str, rev: Option<&str>, who: &Author) -> Result<Value, Err> {
        let path = clean_path(path)?;
        self.need_repo()?;
        let head = self.head();
        let rev = match rev.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => { if !r.bytes().all(|b| b.is_ascii_hexdigit()) || r.len() < 4 { return Err(err(400, "rev is a commit id.")); } r.to_string() }
            None => {
                if self.exists_at(&head, &path) { return Err(err(400, "The page is there: name the version (rev) to bring back.")); }
                let del = self.git(&["log", "-1", "--format=%H", "--diff-filter=D", "--", &path]).unwrap_or_default();
                if del.is_empty() { return Err(err(404, "That page was never deleted here.")); }
                del
            }
        };
        let text = self.text_at(&rev, &path).or_else(|| self.text_at(&format!("{rev}^"), &path)).ok_or_else(|| err(404, "No such version of that page."))?;
        let short: String = rev.chars().take(7).collect();
        self.commit(&[Change::Put { path: path.clone(), text }], &[(path.clone(), Base::Any)], who, &format!("docs: restore {path} from {short}"))
    }
    /// The text of one earlier version (`rev` a commit that has it).
    pub fn version(&self, path: &str, rev: &str) -> Result<String, Err> {
        let path = clean_path(path)?;
        if rev.len() < 4 || !rev.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(err(400, "rev is a commit id.")); }
        self.text_at(rev, &path).ok_or_else(|| err(404, "No such version of that page."))
    }
    /// A note's history, newest first: `{ rev, author, email, at (ms), message, action (added / changed / deleted / renamed), path }`.
    pub fn history(&self, path: &str, limit: usize) -> Result<Vec<Value>, Err> {
        let path = clean_path(path)?;
        self.need_repo()?;
        let n = limit.clamp(1, 500).to_string();
        let out = self.git(&["log", "--follow", "-n", &n, "--name-status", "--format=%x1e%H%x1f%an%x1f%ae%x1f%at%x1f%s", "--", &path]).unwrap_or_default();
        let mut v = vec![];
        for rec in out.split('\x1e').filter(|r| !r.trim().is_empty()) {
            let mut lines = rec.lines();
            let head: Vec<&str> = lines.next().unwrap_or("").split('\x1f').collect();
            if head.len() < 5 { continue; }
            let st = lines.find(|l| !l.trim().is_empty()).unwrap_or("");
            let mut cols = st.split('\t');
            let code = cols.next().unwrap_or("");
            let action = match code.chars().next() { Some('A') => "added", Some('D') => "deleted", Some('R') => "renamed", _ => "changed" };
            let p = cols.last().unwrap_or(&path).to_string();
            v.push(json!({ "rev": head[0], "author": head[1], "email": head[2], "at": head[3].parse::<i64>().unwrap_or(0) * 1000, "message": head[4], "action": action, "path": p }));
        }
        Ok(v)
    }

    /// One commit with all `changes`, the `checks` (path, base) made against the newest state first; pushed before the
    /// checkout moves. `{ rev, pushed, unchanged }`.
    pub fn commit(&self, changes: &[Change], checks: &[(String, Base)], who: &Author, message: &str) -> Result<Value, Err> {
        self.need_repo()?;
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let branch = self.branch()?;
        let pushing = self.push && self.has_remote();
        let paths: Vec<&str> = changes.iter().map(Change::path).collect();
        for p in &paths { clean_path(p)?; }
        // never over a hand edit in the checkout (an untracked file there too: the fast-forward would refuse it)
        let mut st_args = vec!["status", "--porcelain", "--untracked-files=all", "--"]; st_args.extend(paths.iter().copied());
        if let Ok(s) = self.git(&st_args) { if let Some(l) = s.lines().find(|l| !l.trim().is_empty()) { return Err(err(409, format!("The vault checkout has uncommitted changes to {}; they are kept, so this change waits until they are committed.", l.get(3..).unwrap_or(l).trim()))); } }
        for attempt in 0..3 {
            if pushing {
                if let Err(e) = self.git_remote(&["fetch", "--quiet", &self.remote, &branch]) { return Err(err(502, format!("Could not reach the vault's remote ({}); nothing was changed: {e}", self.remote))); }
                let fetched = self.git(&["rev-parse", "FETCH_HEAD"]).unwrap_or_default();
                match self.head() {
                    None => { let _ = self.git(&["merge", "--ff-only", "--quiet", &fetched]); }
                    Some(h) if h != fetched => {
                        if self.git(&["merge-base", "--is-ancestor", &h, &fetched]).is_ok() {
                            if let Err(e) = self.git(&["merge", "--ff-only", "--quiet", &fetched]) { return Err(err(409, format!("The vault checkout could not catch up with its remote: {e}"))); }
                        } else if self.git(&["merge-base", "--is-ancestor", &fetched, &h]).is_err() {
                            return Err(err(409, "The vault checkout has commits its remote does not have (it diverged); pull it first."));
                        }
                    }
                    _ => {}
                }
            }
            let parent = self.head();
            // the optimistic lock, against the newest state
            for (p, base) in checks {
                let now_rev = self.rev_at(&parent, p);
                let there = self.exists_at(&parent, p);
                let stale = match base { Base::Any => false, Base::Absent => there || self.twin(&parent, p).is_some(), Base::Rev(r) => !(there && (now_rev == *r || (r.len() >= 7 && now_rev.starts_with(r.as_str())))) };
                if stale {
                    let mut e = err(409, match base {
                        Base::Absent => match self.twin(&parent, p) { Some(t) if !there => format!("\"{t}\" exists already (the same name ignoring case)."), _ => format!("{p} exists already: read it, then write with its rev as base.") },
                        _ if !there => format!("{p} was deleted since you read it."),
                        _ => format!("{p} changed since you read it (someone else saved it): here it is now; merge your change into it and write again with its rev."),
                    });
                    e.current = Some(self.current(&parent, p));
                    return Err(e);
                }
            }
            let tree = self.build_tree(&parent, changes)?;
            let parent_tree = parent.as_ref().and_then(|p| self.git(&["rev-parse", &format!("{p}^{{tree}}")]).ok());
            if parent_tree.as_deref() == Some(tree.as_str()) { return Ok(json!({ "rev": parent.unwrap_or_default(), "pushed": false, "unchanged": true })); }
            let mut args = vec!["commit-tree", tree.as_str(), "-F", "-"];
            if let Some(p) = &parent { args.push("-p"); args.push(p); }
            let env = [("GIT_AUTHOR_NAME", who.name.as_str()), ("GIT_AUTHOR_EMAIL", who.email.as_str()), ("GIT_COMMITTER_NAME", "VibeRoller hub"), ("GIT_COMMITTER_EMAIL", "hub@viberoller")];
            let sha = self.git_env(&args, &env, Some(message.as_bytes())).map_err(|e| err(500, format!("git commit-tree: {e}")))?.trim().to_string();
            if pushing {
                if let Err(e) = self.git_remote(&["push", "--quiet", &self.remote, &format!("{sha}:refs/heads/{branch}")]) {
                    let raced = e.contains("non-fast-forward") || e.contains("fetch first") || e.contains("rejected") && e.contains("stale");
                    if raced && attempt < 2 { continue; }
                    return Err(err(502, format!("The vault's remote refused the change; nothing was changed here: {e}")));
                }
            }
            if let Err(e) = self.git(&["merge", "--ff-only", "--quiet", &sha]) {
                // pushed (or committed) but the files here could not move: the next pull brings them
                let _ = self.git(&["update-ref", &format!("refs/heads/{branch}"), &sha]);
                return Ok(json!({ "rev": sha, "pushed": pushing, "unchanged": false, "warning": format!("The checkout's files will follow with the next pull: {e}") }));
            }
            return Ok(json!({ "rev": sha, "pushed": pushing, "unchanged": false }));
        }
        Err(err(503, "The vault's remote kept moving; try again."))
    }
    /// A note at `path` whose name differs only in case (Windows and macOS would see one file).
    fn twin(&self, at: &Option<String>, path: &str) -> Option<String> {
        let at = at.as_ref()?;
        let (dir, _) = path.rsplit_once('/').unwrap_or(("", path));
        let spec = if dir.is_empty() { at.clone() } else { format!("{at}:{dir}") };
        let names = self.git(&["ls-tree", "--name-only", &spec]).ok()?;
        let low = path.to_lowercase();
        names.lines().map(|n| if dir.is_empty() { n.to_string() } else { format!("{dir}/{n}") }).find(|full| full.to_lowercase() == low && full != path)
    }
    fn build_tree(&self, parent: &Option<String>, changes: &[Change]) -> Result<String, Err> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let git_dir = self.git(&["rev-parse", "--absolute-git-dir"]).map_err(|e| err(500, e))?;
        let idx = Path::new(&git_dir).join(format!("vr-docs-index-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        let idx_s = idx.display().to_string();
        let env = [("GIT_INDEX_FILE", idx_s.as_str())];
        let run = || -> Result<String, String> {
            match parent { Some(p) => { self.git_env(&["read-tree", p], &env, None)?; } None => { self.git_env(&["read-tree", "--empty"], &env, None)?; } }
            for c in changes {
                match c {
                    Change::Put { path, text } => {
                        let blob = self.git_env(&["hash-object", "-w", "--stdin"], &[], Some(text.as_bytes()))?.trim().to_string();
                        self.git_env(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{path}")], &env, None)?;
                    }
                    Change::Remove { path } => { self.git_env(&["update-index", "--force-remove", "--", path], &env, None)?; }
                }
            }
            Ok(self.git_env(&["write-tree"], &env, None)?.trim().to_string())
        };
        let r = run();
        let _ = std::fs::remove_file(&idx);
        r.map_err(|e| err(500, format!("git: {e}")))
    }

    /// Brings the checkout up to its remote: a fast-forward; a checkout with commits of its own (the dev hub's, which
    /// never pushes) merges the remote in instead. `{ ok, moved, from, to }`; a conflict is aborted and said.
    pub fn pull(&self) -> Result<Value, String> {
        if !self.is_repo() || !self.has_remote() { return Ok(json!({ "ok": true, "moved": false, "skipped": "no git checkout with a remote" })); }
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let branch = self.branch().map_err(|e| e.msg)?;
        self.git_remote(&["fetch", "--quiet", &self.remote, &branch])?;
        let fetched = self.git(&["rev-parse", "FETCH_HEAD"])?;
        let from = self.head().unwrap_or_default();
        if from == fetched || (!from.is_empty() && self.git(&["merge-base", "--is-ancestor", &fetched, &from]).is_ok()) { return Ok(json!({ "ok": true, "moved": false, "from": from, "to": from })); }
        if self.git(&["merge", "--ff-only", "--quiet", &fetched]).is_err() {
            let env = [("GIT_AUTHOR_NAME", "VibeRoller hub"), ("GIT_AUTHOR_EMAIL", "hub@viberoller"), ("GIT_COMMITTER_NAME", "VibeRoller hub"), ("GIT_COMMITTER_EMAIL", "hub@viberoller")];
            if let Err(e) = self.git_env(&["merge", "--no-edit", "--quiet", &fetched], &env, None) {
                let _ = self.git(&["merge", "--abort"]);
                return Err(format!("the vault's remote could not be merged in: {e}"));
            }
        }
        let to = self.head().unwrap_or_default();
        Ok(json!({ "ok": true, "moved": to != from, "from": from, "to": to }))
    }
}

/// A note's path inside the vault, cleaned (`/`, no leading slash), or 400: no `..`, `.`, hidden or empty segment, no
/// `< > : " | ? *` or control characters, at most 400 characters, ends in `.md`.
pub fn clean_path(p: &str) -> Result<String, Err> {
    let s = p.trim().replace('\\', "/");
    if s.starts_with('/') || s.contains(":/") || (s.len() > 1 && s.as_bytes()[1] == b':') { return Err(err(400, "A page's path is inside the vault (no absolute path).")); }
    let parts: Vec<&str> = s.split('/').collect();
    if parts.iter().any(|seg| seg.is_empty() || *seg == "." || *seg == ".." || seg.starts_with('.') || seg.starts_with(' ') || seg.ends_with(' ') || seg.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))) {
        return Err(err(400, "Bad path: no \"..\", no hidden or empty folder, and none of < > : \" | ? * in a name."));
    }
    if s.chars().count() > 400 { return Err(err(400, "That path is too long.")); }
    if !s.to_lowercase().ends_with(".md") { return Err(err(400, "A page ends in .md")); }
    Ok(s)
}

/// The line (1-based) that looks like it holds a real secret, if any: the vault's tools/sync.js patterns (API keys like
/// `sk-…`, `ghp_…`, private key blocks, JWTs, `Bearer …`, `password = <long value>`, `user:pass@` in a URL). Plain
/// words such as "token" or "password" are fine.
pub fn secret_line(text: &str) -> Option<usize> { text.lines().position(looks_secret).map(|i| i + 1) }
/// `text` with every secret-looking line replaced (for generated copies: mirrored repo files), and how many.
pub fn scrub(text: &str, note: &str) -> (String, usize) {
    let mut n = 0;
    let out: Vec<String> = text.split('\n').map(|l| if looks_secret(l) { n += 1; note.to_string() } else { l.to_string() }).collect();
    (out.join("\n"), n)
}
fn looks_secret(line: &str) -> bool {
    use std::sync::OnceLock;
    static RES: OnceLock<Vec<regex::Regex>> = OnceLock::new();
    static KV: OnceLock<regex::Regex> = OnceLock::new();
    static BEARER: OnceLock<regex::Regex> = OnceLock::new();
    let res = RES.get_or_init(|| [
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
        r"\b(?:sk|rk)-(?:ant-|proj-|live-|test-|or-)?[A-Za-z0-9_-]{24,}",
        r"\bgh[pousr]_[A-Za-z0-9]{30,}",
        r"\bgithub_pat_[A-Za-z0-9_]{30,}",
        r"\bglpat-[A-Za-z0-9_-]{20,}",
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bAIza[0-9A-Za-z_-]{35}\b",
        r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
        r"(?i)[a-z][a-z0-9+.-]*://[^\s/:@]+:[^\s/@]{6,}@",
    ].iter().map(|r| regex::Regex::new(r).expect("secret pattern")).collect());
    if res.iter().any(|r| r.is_match(line)) { return true; }
    // the two with a look-ahead in JavaScript: the value must mix letters and digits (Bearer: hold a digit)
    let mixed = |v: &str| v.bytes().any(|b| b.is_ascii_digit()) && v.bytes().any(|b| b.is_ascii_alphabetic());
    let kv = KV.get_or_init(|| regex::Regex::new(r#"(?i)(?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|client[_-]?secret)["']?\s*[:=]\s*["']?([A-Za-z0-9+/_.=-]{20,})"#).expect("kv"));
    if kv.captures_iter(line).any(|c| mixed(&c[1])) { return true; }
    let br = BEARER.get_or_init(|| regex::Regex::new(r"\bBearer\s+([A-Za-z0-9._~+/=-]{24,})").expect("bearer"));
    br.captures_iter(line).any(|c| c[1].bytes().any(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sh(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git").args(args).current_dir(dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }
    /// A bare remote with one commit on develop, and a clone of it.
    fn setup(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("pgm-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (remote, seed, clone) = (root.join("remote.git"), root.join("seed"), root.join("clone"));
        std::fs::create_dir_all(&remote).unwrap(); std::fs::create_dir_all(&seed).unwrap();
        sh(&remote, &["init", "--bare", "-q", "-b", "develop"]);
        sh(&seed, &["init", "-q", "-b", "develop"]);
        std::fs::create_dir_all(seed.join("Projects/P/docs")).unwrap();
        std::fs::write(seed.join("Projects/P/docs/P - docs.md"), "# P\n").unwrap();
        sh(&seed, &["add", "-A"]); sh(&seed, &["commit", "-q", "-m", "seed"]);
        sh(&seed, &["remote", "add", "origin", remote.to_str().unwrap()]); sh(&seed, &["push", "-q", "origin", "develop"]);
        sh(&root, &["clone", "-q", "-b", "develop", remote.to_str().unwrap(), clone.to_str().unwrap()]);
        (root, remote, clone)
    }
    fn me() -> Author { Author::new("Ann · Claude", "ann@viberoller") }

    #[test]
    fn a_write_is_one_commit_on_the_remote_by_its_author_and_a_stale_write_is_refused_with_the_newer_text() {
        let (root, remote, clone) = setup("write");
        let v = Vault::new(clone.clone(), true);
        let p = "Projects/P/docs/P - FAQ.md";
        let a = v.write(p, "# FAQ\n\nfirst\n", Base::Absent, &me(), "").unwrap();
        assert_eq!(a["pushed"], json!(true));
        let rev = a["rev"].as_str().unwrap().to_string();
        assert_eq!(sh(&remote, &["rev-parse", "develop"]), rev, "the remote has it");
        assert_eq!(sh(&remote, &["log", "-1", "--format=%an <%ae>", "develop"]), "Ann · Claude <ann@viberoller>");
        assert_eq!(std::fs::read_to_string(clone.join(p)).unwrap(), "# FAQ\n\nfirst\n", "the checkout moved onto it");
        // a create of something that is there, and a write on an old base, are refused with the current text
        let again = v.write(p, "x", Base::Absent, &me(), "").unwrap_err();
        assert_eq!(again.status, 409);
        let b = v.write(p, "# FAQ\n\nsecond\n", Base::Rev(rev.clone()), &me(), "").unwrap();
        let stale = v.write(p, "# FAQ\n\nmine\n", Base::Rev(rev.clone()), &me(), "").unwrap_err();
        assert_eq!(stale.status, 409);
        let cur = stale.current.unwrap();
        assert_eq!(cur["rev"], b["rev"]); assert_eq!(cur["text"], json!("# FAQ\n\nsecond\n"));
        // the same text again is no commit
        let same = v.write(p, "# FAQ\n\nsecond\n", Base::Rev(b["rev"].as_str().unwrap().into()), &me(), "").unwrap();
        assert_eq!(same["unchanged"], json!(true));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_refused_push_changes_nothing_here_and_a_push_that_lost_a_race_goes_on_top() {
        let (root, remote, clone) = setup("refused");
        let v = Vault::new(clone.clone(), true);
        let head0 = sh(&clone, &["rev-parse", "HEAD"]);
        // the remote refuses everything (a pre-receive hook)
        let hook = remote.join("hooks").join("pre-receive");
        std::fs::write(&hook, "#!/bin/sh\necho 'refused by the test' >&2\nexit 1\n").unwrap();
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let e = v.write("Projects/P/docs/P - x.md", "x\n", Base::Absent, &me(), "").unwrap_err();
        assert_eq!(e.status, 502, "{}", e.msg);
        assert_eq!(sh(&clone, &["rev-parse", "HEAD"]), head0, "no local commit");
        assert!(!clone.join("Projects/P/docs/P - x.md").exists(), "no file");
        std::fs::remove_file(&hook).unwrap();
        // someone else pushed another page meanwhile: ours goes on top, theirs kept
        let other = root.join("other");
        sh(&root, &["clone", "-q", "-b", "develop", remote.to_str().unwrap(), other.to_str().unwrap()]);
        std::fs::write(other.join("Projects/P/docs/P - theirs.md"), "theirs\n").unwrap();
        sh(&other, &["add", "-A"]); sh(&other, &["commit", "-q", "-m", "theirs"]); sh(&other, &["push", "-q", "origin", "develop"]);
        let ok = v.write("Projects/P/docs/P - x.md", "x\n", Base::Absent, &me(), "").unwrap();
        assert_eq!(sh(&remote, &["rev-parse", "develop"]), ok["rev"].as_str().unwrap());
        assert!(clone.join("Projects/P/docs/P - theirs.md").exists() && clone.join("Projects/P/docs/P - x.md").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_deleted_page_is_restored_with_its_history_and_a_move_keeps_it() {
        let (root, _remote, clone) = setup("restore");
        let v = Vault::new(clone.clone(), false); // the dev hub: commits locally only
        let p = "Projects/P/docs/P - Guide.md";
        let a = v.write(p, "guide v1\n", Base::Absent, &me(), "").unwrap();
        assert_eq!(a["pushed"], json!(false));
        let d = v.remove(p, Base::Rev(a["rev"].as_str().unwrap().into()), &Author::new("Bob", "bob@viberoller")).unwrap();
        assert!(!clone.join(p).exists());
        let h = v.history(p, 10).unwrap();
        assert_eq!(h.iter().map(|c| c["action"].as_str().unwrap()).collect::<Vec<_>>(), ["deleted", "added"]);
        assert_eq!(h[0]["author"], json!("Bob"));
        let r = v.restore(p, None, &me()).unwrap();
        assert_ne!(r["rev"], d["rev"]);
        assert_eq!(std::fs::read_to_string(clone.join(p)).unwrap(), "guide v1\n");
        assert_eq!(v.version(p, a["rev"].as_str().unwrap()).unwrap(), "guide v1\n");
        let m = v.mv(p, "Projects/P/docs/Guides/P - Guide.md", Base::Any, &me()).unwrap();
        assert!(m["rev"].is_string() && !clone.join(p).exists() && clone.join("Projects/P/docs/Guides/P - Guide.md").exists());
        // a hand edit in the checkout is never overwritten
        std::fs::write(clone.join("Projects/P/docs/Guides/P - Guide.md"), "hand edit\n").unwrap();
        let busy = v.write("Projects/P/docs/Guides/P - Guide.md", "x\n", Base::Any, &me(), "").unwrap_err();
        assert_eq!(busy.status, 409);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn paths_outside_the_vault_and_secrets_are_refused_before_git_is_touched() {
        for bad in ["../x.md", "/etc/x.md", "C:/x.md", "a/./b.md", ".git/config.md", "a/.hidden/b.md", "a/b.txt", "a/b?.md", "a//b.md"] { assert!(clean_path(bad).is_err(), "{bad}"); }
        assert_eq!(clean_path("Projects\\P\\docs\\A b.md").unwrap(), "Projects/P/docs/A b.md");
        let key = format!("sk-ant-{}", "a1".repeat(20));
        assert_eq!(secret_line(&format!("# x\n\nkey: {key}\n")), Some(3));
        assert_eq!(secret_line("password = hunter2hunter2hunter2hunter2x9"), Some(1));
        assert_eq!(secret_line("https://bob:s3cretpw@git.example.com/x"), Some(1));
        assert_eq!(secret_line("The token and the password are kept in a file; see Bearer auth."), None);
        let (out, n) = scrub(&format!("a\n{key}\nb"), "[removed]");
        assert_eq!((out.as_str(), n), ("a\n[removed]\nb", 1));
    }

    #[test]
    fn a_hub_makes_its_own_clone_on_first_use_on_develop_and_writes_there() {
        let (root, remote, _clone) = setup("ownclone");
        let own = root.join("hub").join("vault");
        let v = Vault::new(own.clone(), false);
        assert!(v.ensure_clone(remote.to_str().unwrap()).unwrap(), "cloned");
        assert!(!v.ensure_clone(remote.to_str().unwrap()).unwrap(), "only once");
        assert_eq!(v.branch().unwrap(), "develop");
        let w = v.write("Projects/P/docs/P - own.md", "own\n", Base::Absent, &me(), "").unwrap();
        assert_eq!(w["pushed"], json!(false));
        assert_ne!(sh(&remote, &["rev-parse", "develop"]), w["rev"].as_str().unwrap(), "a hub that does not push leaves the remote alone");
        let busy = Vault::new(root.join("seed"), false); // a folder with files that is a checkout already: fine; one without .git: refused
        assert!(!busy.ensure_clone("x").unwrap());
        let junk = root.join("junk"); std::fs::create_dir_all(&junk).unwrap(); std::fs::write(junk.join("a"), "a").unwrap();
        assert!(Vault::new(junk, false).ensure_clone(remote.to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn the_background_pull_fast_forwards_and_merges_on_a_checkout_with_its_own_commits() {
        let (root, remote, clone) = setup("pull");
        let other = root.join("other");
        sh(&root, &["clone", "-q", "-b", "develop", remote.to_str().unwrap(), other.to_str().unwrap()]);
        std::fs::write(other.join("live.md"), "live\n").unwrap();
        sh(&other, &["add", "-A"]); sh(&other, &["commit", "-q", "-m", "live"]); sh(&other, &["push", "-q", "origin", "develop"]);
        let v = Vault::new(clone.clone(), false);
        v.write("Projects/P/docs/P - dev.md", "dev\n", Base::Absent, &me(), "").unwrap();
        let r = v.pull().unwrap();
        assert_eq!(r["moved"], json!(true));
        assert!(clone.join("live.md").exists() && clone.join("Projects/P/docs/P - dev.md").exists(), "both kept");
        assert_eq!(v.pull().unwrap()["moved"], json!(false));
        let _ = std::fs::remove_dir_all(root);
    }
}
