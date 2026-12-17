//! The knowledge lookup (T-398): one index (pgm-rag-internal: keywords, typos, meaning by LSA, the link graph, no
//! language model) over
//! - the Rules store: its knowledge (curated, worth the most) and its rules;
//! - the team notes (VibeRoller/Notes);
//! - the PsyGraphMedia-Vault: config `vaultDir`, by default `<projectsRoot>/PsyGraphMedia-Vault/_repo` (its develop
//!   checkout), without its templates, its tools and its generated copies of what is indexed here already (Rules/,
//!   Knowledge/, Team-Notes/).
//!
//! Rebuilt in the background when any of them changed (checked every 30 s, the build is a fraction of a second for a
//! thousand notes). A personal rule or piece of knowledge is only ever found by its owner. Every Work turn gets the
//! best matches of its message ([`Knowledge::for_turn`]); runs and pages look up more with `knowledge_search` and read
//! a whole document with `knowledge_read` (GET /api/knowledge/search, /api/knowledge/read).
use pgm_rag_internal::{vault, Doc, Hit, Index, Options};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use super::{answer, Routed};
use crate::front::{Hub, Req};

/// The vault's folders that are not its own knowledge here (templates, its generator, its generated copies of the
/// Rules store and of the team notes, which are indexed from where they live).
const VAULT_SKIP: [&str; 5] = ["Templates", "tools", "Rules", "Knowledge", "Team-Notes"];
/// The sources a Work turn is given matches from (the rules are in its prompt whole already).
const TURN_SOURCES: [&str; 3] = ["knowledge", "vault", "notes"];
/// How much a turn is given: at most this many documents, their passages within this many characters.
const TURN_LIMIT: usize = 4;
const TURN_BUDGET: usize = 2400;

struct Built { index: Index, owner: HashMap<String, String>, at: (u64, (usize, u64, u128), (usize, u64, u128)) }

pub struct Knowledge { built: RwLock<Arc<Built>>, building: Mutex<()>, pub vault: PathBuf, notes: PathBuf, /// the hub's own vault clone (T-423), read instead of `vault` once it is there
    pub own: Option<PathBuf> }

impl Knowledge {
    pub fn new(vault: PathBuf, notes: PathBuf) -> Knowledge {
        Knowledge { built: RwLock::new(Arc::new(Built { index: Index::build(vec![]), owner: HashMap::new(), at: (0, (0, 0, 0), (0, 0, 0)) })), building: Mutex::new(()), vault, notes, own: None }
    }
    /// The vault this hub reads: config `vaultDir`, else the PsyGraphMedia-Vault project's checkout.
    pub fn vault_dir(cfg: &super::Config, projects_root: &Path) -> PathBuf {
        cfg.get("vaultDir").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| projects_root.join("PsyGraphMedia-Vault").join("_repo"))
    }
    /// The vault read now: the hub's own clone when it has one (the docs wiki writes there), else the configured checkout.
    pub fn vault_now(&self) -> PathBuf { self.own.as_ref().filter(|o| o.join(".git").exists()).cloned().unwrap_or_else(|| self.vault.clone()) }
    fn now(&self) -> Arc<Built> { self.built.read().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn size(&self) -> usize { self.now().index.len() }

    /// Rebuilds the index when the rules, the notes or the vault changed; true when it did.
    pub fn refresh(&self, rules: &super::rules::Rules) -> bool {
        let _one = self.building.lock().unwrap_or_else(|e| e.into_inner());
        let at = (rules.version(), vault::fingerprint(&self.notes, &[]), vault::fingerprint(&self.vault_now(), &VAULT_SKIP));
        if self.now().at == at { return false; }
        let mut docs: Vec<Doc> = vec![];
        let mut owner = HashMap::new();
        for e in rules.entries() {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
            let (kind, scope, project) = (s("kind"), s("scope"), s("project"));
            let mut tags = vec![format!("type/{kind}"), format!("scope/{scope}")];
            if !project.is_empty() { tags.push(format!("project/{project}")); }
            if scope == "person" { owner.insert(s("id"), s("owner")); }
            docs.push(Doc { id: s("id"), source: if kind == "rule" { "rules".into() } else { "knowledge".into() }, path: format!("Rules/{}", s("id")), title: s("title"), tags, body: s("text"),
                links: pgm_rag_internal::note::wiki_links(&s("text")), project, kind, prior: 1.3, ..Default::default() });
        }
        docs.extend(vault::read_dir(&self.notes, "notes", &[]));
        docs.extend(vault::read_dir(&self.vault_now(), "vault", &VAULT_SKIP));
        let index = Index::build(docs);
        *self.built.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(Built { index, owner, at });
        true
    }

    /// A change of the Rules store counts for the very next lookup (an approved piece of knowledge is found at once); the
    /// notes and the vault are looked at every 30 s by the background loop.
    pub fn fresh(&self, rules: &super::rules::Rules) { if self.now().at.0 != rules.version() { self.refresh(rules); } }
    /// The best documents for `query` that `user` may see: personal entries are their owner's alone.
    pub fn search(&self, user: &str, query: &str, project: &str, limit: usize, sources: &[String], budget: usize) -> Vec<Hit> {
        let b = self.now();
        // ask for a few more, for the personal entries of others that are dropped here
        let mut hits = b.index.search(query, &Options { limit: limit + 4, budget, project: project.to_string(), sources: sources.to_vec() });
        hits.retain(|h| b.owner.get(&h.id).map(|o| o == user).unwrap_or(true));
        hits.truncate(limit);
        hits
    }
    /// One document whole, when `user` may see it: a vault or a team note read fresh from its file, a rule or a piece
    /// of knowledge from the store.
    pub fn read(&self, user: &str, id: &str, rules: &super::rules::Rules) -> Option<Value> {
        let b = self.now();
        if b.owner.get(id).map(|o| o != user).unwrap_or(false) { return None; }
        let d = b.index.get(id)?;
        let text = match d.source.as_str() {
            "vault" => std::fs::read_to_string(self.vault_now().join(&d.path)).ok()?,
            "notes" => std::fs::read_to_string(self.notes.join(&d.path)).ok()?,
            _ => rules.get(user, id).ok()?["text"].as_str()?.to_string(),
        };
        Some(json!({ "id": d.id, "source": d.source, "path": d.path, "title": d.title, "kind": d.kind, "project": d.project, "tags": d.tags, "text": text }))
    }

    /// What a Work turn is given with its message (T-398): the best matches of the knowledge, the vault and the team
    /// notes, each with its id and its best passage; empty when nothing is relevant enough.
    pub fn for_turn(&self, rules: &super::rules::Rules, user: &str, project: &str, message: &str) -> String {
        self.fresh(rules);
        let q: String = message.chars().take(2000).collect();
        let hits = self.search(user, &q, project, TURN_LIMIT, &TURN_SOURCES.map(String::from), TURN_BUDGET);
        if hits.is_empty() { return String::new(); }
        let mut out = String::from("[Knowledge looked up for this message by VibeRoller (the team's knowledge, the PsyGraphMedia-Vault, the team notes): use what applies; knowledge_read gives a whole document, knowledge_search looks for more]");
        for h in &hits { out.push_str(&format!("\n- [{}] {} ({}): {}", h.id, h.title, label(&h.source), h.snippet)); }
        out
    }
}
fn label(source: &str) -> &str { match source { "knowledge" => "team knowledge", "rules" => "rule", "vault" => "vault", "notes" => "team note", other => other } }
pub fn hit_json(h: &Hit) -> Value {
    json!({ "id": h.id, "source": h.source, "path": h.path, "title": h.title, "kind": h.kind, "project": h.project, "tags": h.tags, "score": (h.score * 1000.0).round() / 1000.0, "snippet": h.snippet, "matched": h.matched, "via": h.via })
}

/// The AI's tools: `knowledge_search` { q, limit, sources } / `knowledge_read` { id }.
pub fn tool(hub: &Hub, name: &str, args: &Value, user: &str, project: &str) -> Value {
    let k = &hub.mods.knowledge;
    match name {
        "knowledge_search" => {
            let q = args["q"].as_str().or(args["query"].as_str()).unwrap_or("");
            if q.trim().is_empty() { return json!({ "ok": false, "error": "Say what to look for (q)." }); }
            let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 20) as usize;
            let sources: Vec<String> = args["sources"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
            k.fresh(&hub.mods.rules);
            let hits = k.search(user, q, project, limit, &sources, 0);
            json!({ "ok": true, "result": { "hits": hits.iter().map(hit_json).collect::<Vec<_>>(), "indexed": k.size() } })
        }
        "knowledge_read" => match { k.fresh(&hub.mods.rules); k.read(user, args["id"].as_str().unwrap_or(""), &hub.mods.rules) } {
            Some(d) => json!({ "ok": true, "result": d }),
            None => json!({ "ok": false, "error": "No such document (or not one you may read)." }),
        },
        _ => json!({ "ok": false, "error": format!("Unknown knowledge tool: {name}") }),
    }
}

/// GET /api/knowledge/search?q=&project=&limit=&sources=a,b · GET /api/knowledge/read?id=
pub fn http(hub: &Arc<Hub>, r: &Req, u: &str) -> Routed {
    let project = r.param("project").unwrap_or_default();
    let v = match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/knowledge/search") => {
            let sources: Vec<Value> = r.param("sources").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(|s| json!(s)).collect();
            tool(hub, "knowledge_search", &json!({ "q": r.param("q").unwrap_or_default(), "limit": r.param("limit").and_then(|l| l.parse::<u64>().ok()).unwrap_or(8), "sources": sources }), u, &project)
        }
        ("GET", "/api/knowledge/read") => tool(hub, "knowledge_read", &json!({ "id": r.param("id").unwrap_or_default() }), u, &project),
        _ => return answer(404, json!({ "error": "Unknown endpoint" })),
    };
    if v["ok"] == json!(true) { answer(200, v["result"].clone()) } else { answer(if r.path.ends_with("/read") { 404 } else { 400 }, json!({ "error": v["error"] })) }
}
