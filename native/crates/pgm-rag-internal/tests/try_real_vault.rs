//! Manual: the lookup over a real vault (`PGM_RAG_TRY_DIR=<vault> cargo test -p pgm-rag-internal --test try_real_vault -- --ignored --nocapture`),
//! with the queries in `PGM_RAG_TRY_Q` (separated by `;`). Prints the build time and the hits.
use pgm_rag_internal::{Doc, Index, Options};
use std::path::Path;

fn walk(dir: &Path, root: &Path, out: &mut Vec<Doc>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') { continue; }
        if p.is_dir() { walk(&p, root, out); continue; }
        if !name.ends_with(".md") { continue; }
        let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if let Ok(t) = std::fs::read_to_string(&p) { out.push(Doc::from_markdown(&format!("vault:{rel}"), "vault", &rel, &t)); }
    }
}

#[test]
#[ignore = "manual: a real vault"]
fn try_real_vault() {
    let Ok(dir) = std::env::var("PGM_RAG_TRY_DIR") else { return };
    let mut docs = vec![];
    walk(Path::new(&dir), Path::new(&dir), &mut docs);
    let t0 = std::time::Instant::now();
    let ix = Index::build(docs);
    println!("indexed {} notes in {:?}", ix.len(), t0.elapsed());
    for q in std::env::var("PGM_RAG_TRY_Q").unwrap_or_default().split(';').filter(|q| !q.trim().is_empty()) {
        let t1 = std::time::Instant::now();
        let hits = ix.search(q, &Options { limit: 5, project: "VibeRoller".into(), ..Default::default() });
        println!("\nQ: {q}  ({:?})", t1.elapsed());
        for h in hits { println!("  {:.4} {}{}  [{}]", h.score, h.path, h.via.as_ref().map(|v| format!("  (via {v})")).unwrap_or_default(), h.matched.join(",")); }
    }
}
