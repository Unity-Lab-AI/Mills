//! The cache baseline from a hub's Work journals (T-400), read only: `cargo run --example cache_baseline -- <bridge dir>
//! [default account name] [days]`. The same rows the hub's ledger fills in from (`usage::journal_rows`) and the same
//! numbers as `/api/cache-stats` (`cachestats`), as text tables: in total, by engine, model, person, day and the ten
//! biggest sessions; then how often a person's exact message came again (what replay could ever serve, T-409).
use pgm_context_internal::cachestats::{group, table, Opts, Row};
use std::path::PathBuf;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(a.get(1).map(String::as_str).unwrap_or("."));
    let default = a.get(2).cloned().unwrap_or_else(|| "mills".into());
    let days: u64 = a.get(3).and_then(|d| d.parse().ok()).unwrap_or(40);
    let mut accounts = vec![(default, root.clone())];
    if let Ok(rd) = std::fs::read_dir(root.join("profiles")) { for e in rd.flatten() { accounts.push((e.file_name().to_string_lossy().to_string(), e.path())); } }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let rows: Vec<Row> = pgm_ai_internal::usage::journal_rows(&accounts, now.saturating_sub(days * 86_400_000));
    let o = Opts::default();
    let first = rows.first().map(|r| r.at_ms).unwrap_or(now);
    println!("{} requests over {:.1} days\n", rows.len(), (now - first) as f64 / 86_400_000.0);
    for (title, by) in [("All", "all"), ("By engine", "engine"), ("By model", "model"), ("By person", "person"), ("By day", "day")] {
        let key = |r: &Row| match by {
            "engine" => r.engine.clone(), "model" => r.model.clone(), "person" => r.person.clone(),
            "day" => chrono::DateTime::from_timestamp_millis(r.at_ms as i64).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
            _ => "all".into(),
        };
        let mut g = group(&rows, key, &o);
        if by == "day" { g.sort_by(|x, y| x.0.cmp(&y.0)); }
        println!("{title}:\n{}", table(&g));
    }
    let mut sessions = group(&rows, |r| format!("{}/{}", r.person, r.session), &o);
    sessions.truncate(10);
    println!("The ten biggest sessions:\n{}", table(&sessions));
    if let Some((_, s)) = group(&rows, |_| "all".into(), &o).first() {
        println!("Totals: cost {:.0} (without a cache {:.0}: the cache leaves {:.1} % to pay); expiries {} costing {:.0}; keep-warm always net {:+.0} ({} pings), rule net {:+.0} ({} pings)\n",
            s.cost, s.uncached, 100.0 * s.cost / s.uncached.max(1.0), s.expiries, s.expiry_cost, s.keep_warm_always.net, s.keep_warm_always.pings, s.keep_warm_rule.net, s.keep_warm_rule.pings);
    }
    // exact repeats: the same person sending the same message again (trimmed), over all their sessions
    let mut msgs: std::collections::HashMap<(String, String), u32> = Default::default();
    let mut total = 0u32;
    for (user, dir) in &accounts {
        let mut files = vec![dir.join("work-journal.jsonl"), dir.join("work-journal.old.jsonl")];
        if let Ok(rd) = std::fs::read_dir(dir.join("work-sessions")) { files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "jsonl").unwrap_or(false))); }
        for f in files {
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            for l in t.lines().filter(|l| l.contains("\"user\":")) {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else { continue };
                let (Some(m), Some(at)) = (v["user"].as_str(), v["at"].as_u64()) else { continue };
                if at < now.saturating_sub(days * 86_400_000) || m.trim().is_empty() { continue; }
                total += 1; *msgs.entry((user.clone(), m.trim().to_string())).or_default() += 1;
            }
        }
    }
    let repeats: u32 = msgs.values().map(|n| n - 1).sum();
    let mut top: Vec<(&(String, String), &u32)> = msgs.iter().filter(|(_, n)| **n > 1).collect();
    top.sort_by(|a, b| b.1.cmp(a.1));
    println!("Messages: {total}; sent again word for word: {repeats} ({:.1} %)", 100.0 * repeats as f64 / total.max(1) as f64);
    for ((u, m), n) in top.iter().take(8) { println!("  {n}× {u}: {}", m.chars().take(70).collect::<String>().replace('\n', " ")); }
}
