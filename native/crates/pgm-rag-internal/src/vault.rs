//! A folder of markdown notes (an Obsidian-style vault, team notes) as documents, and a fingerprint that moves when any
//! note is added, changed or removed (so an index is rebuilt only then).
use crate::note::Doc;
use std::path::Path;

/// Every `.md` note under `dir` as a document `<source>:<path>`, skipping hidden entries and the top-level folders in
/// `skip` (a vault's templates, its tools, its generated copies of data indexed from elsewhere). Paths use `/`.
pub fn read_dir(dir: &Path, source: &str, skip: &[&str]) -> Vec<Doc> {
    let mut out = vec![];
    walk(dir, dir, &mut |rel, abs| {
        if let Ok(text) = std::fs::read_to_string(abs) { out.push(Doc::from_markdown(&format!("{source}:{rel}"), source, rel, &text)); }
    }, skip);
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// What the notes under `dir` are now: their count, total size and newest change (the same skips as [`read_dir`]).
pub fn fingerprint(dir: &Path, skip: &[&str]) -> (usize, u64, u128) {
    let (mut n, mut size, mut newest) = (0usize, 0u64, 0u128);
    walk(dir, dir, &mut |_, abs| {
        if let Ok(m) = std::fs::metadata(abs) {
            n += 1; size += m.len();
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            newest = newest.max(t);
        }
    }, skip);
    (n, size, newest)
}

fn walk(root: &Path, dir: &Path, f: &mut dyn FnMut(&str, &Path), skip: &[&str]) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') { continue; }
        let p = e.path();
        let Ok(rel) = p.strip_prefix(root) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if dir == root && skip.iter().any(|s| s.eq_ignore_ascii_case(&name)) { continue; }
            walk(root, &p, f, skip);
        } else if name.to_lowercase().ends_with(".md") {
            f(&rel, &p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_vault_folder_becomes_its_notes_without_the_skipped_folders_and_its_fingerprint_moves_with_a_change() {
        let dir = std::env::temp_dir().join(format!("pgm-rag-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (p, t) in [("Concepts/A.md", "# A\n\nabout a"), ("Templates/T.md", "# T"), (".obsidian/x.md", "# hidden"), ("B.md", "---\ntitle: Bee\n---\nbody"), ("notes.txt", "not a note")] {
            let f = dir.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap();
        }
        let docs = read_dir(&dir, "vault", &["Templates"]);
        assert_eq!(docs.iter().map(|d| (d.id.as_str(), d.title.as_str())).collect::<Vec<_>>(), [("vault:B.md", "Bee"), ("vault:Concepts/A.md", "A")]);
        let before = fingerprint(&dir, &["Templates"]);
        assert_eq!(before.0, 2);
        std::fs::write(dir.join("Templates/T.md"), "# changed, but skipped").unwrap();
        assert_eq!(fingerprint(&dir, &["Templates"]), before, "a skipped folder does not count");
        std::fs::write(dir.join("Concepts/A.md"), "# A\n\nabout a, longer now").unwrap();
        assert_ne!(fingerprint(&dir, &["Templates"]), before);
        let _ = std::fs::remove_dir_all(dir);
    }
}
