//! The shared fixtures (contract § 2): `tests/fixtures/*.json`, each `{ doc, commands, expect, by?, at? }` where
//! `expect` is the whole document after the commands or `{ error, index?, path? }`. The JavaScript editor core runs
//! the same files; both compare as canonical JSON. `doc` is normalized first (so a fixture may be terse); `expect` is
//! compared as written. A top-level `by` (with `at`, ms) stamps what the commands touch, as the service does.
use pgm_storyboard_internal::model::{canon, normalize};
use pgm_storyboard_internal::ops::{apply_by, Stamp};
use serde_json::Value;
use std::path::Path;

#[test]
fn every_fixture_gives_the_expected_document_or_refusal() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let mut files: Vec<_> = std::fs::read_dir(&dir).expect("tests/fixtures exists").flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json")).collect();
    files.sort();
    assert!(files.len() >= 12, "at least 12 fixtures, found {}", files.len());
    let mut failures: Vec<String> = vec![];
    for f in &files {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        let fx: Value = match serde_json::from_str(&std::fs::read_to_string(f).unwrap_or_default()) { Ok(v) => v, Err(e) => { failures.push(format!("{name}: not JSON: {e}")); continue; } };
        let doc = match normalize(&fx["doc"]) { Ok(d) => d, Err(e) => { failures.push(format!("{name}: doc: {e}")); continue; } };
        let cmds = fx["commands"].as_array().cloned().unwrap_or_default();
        let stamp = fx.get("by").and_then(Value::as_str).map(|b| Stamp::new(b, fx.get("at").and_then(Value::as_u64).unwrap_or(0)));
        let result = apply_by(&doc, &cmds, stamp.as_ref());
        let want_error = fx["expect"].get("error").and_then(Value::as_str);
        match (want_error, result) {
            (Some(err), Err(p)) => {
                if p.error != err { failures.push(format!("{name}: error \"{}\", wanted \"{err}\"", p.error)); }
                if let Some(i) = fx["expect"].get("index").and_then(Value::as_u64) { if p.index as u64 != i { failures.push(format!("{name}: refused command {}, wanted {i}", p.index)); } }
                if let Some(path) = fx["expect"].get("path").and_then(Value::as_str) { if p.path.as_deref() != Some(path) { failures.push(format!("{name}: path {:?}, wanted {path}", p.path)); } }
            }
            (Some(err), Ok(_)) => failures.push(format!("{name}: applied, but \"{err}\" was expected")),
            (None, Err(p)) => failures.push(format!("{name}: refused command {}: {}", p.index, p.error)),
            (None, Ok(d)) => {
                let (got, want) = (canon(&d.to_value()), canon(&fx["expect"]));
                if got != want { failures.push(format!("{name}:\n  got  {got}\n  want {want}")); }
            }
        }
    }
    assert!(failures.is_empty(), "{} of {} fixtures failed:\n{}", failures.len(), files.len(), failures.join("\n"));
}
