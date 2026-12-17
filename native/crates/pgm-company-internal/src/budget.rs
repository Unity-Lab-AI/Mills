//! Budgets (spec decision 6): a month in UTC per scope (the company, each agent). A scope with no limit is `open`;
//! with one it is `healthy` below the warning share (0.8 of the limit by default), `warning` from there, `hard_stop`
//! at or over the limit. The month's totals come from `costs.jsonl`; an event with `usd: null` is unpriced (a local
//! model, or no prices known): it counts as tokens and is flagged, never as $0 that silently hides spend and never as
//! a block (unless the company says `blockUnpriced`). The 80 % warning is given once per scope and month
//! (`warned.json`).
use crate::store::Store;
use serde_json::{json, Map, Value};

/// The share of a limit at which a scope is warned when the company does not say otherwise.
pub const DEFAULT_WARN_AT: f64 = 0.8;

/// A scope's state from its limit and its spend: `open` (no limit), `healthy`, `warning` (at or over `warn_at` of the
/// limit) or `hard_stop` (at or over the limit).
pub fn state(limit: Option<f64>, spent: f64, warn_at: f64) -> &'static str {
    match limit {
        None => "open",
        Some(l) if l <= 0.0 => "open",
        Some(l) if spent >= l => "hard_stop",
        Some(l) if spent >= l * warn_at => "warning",
        Some(_) => "healthy",
    }
}

/// The month's totals from the cost events of that month.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    /// The priced spend in USD.
    pub total_usd: f64,
    /// How many events had no price.
    pub unpriced_runs: usize,
    /// Spend by agent name.
    pub by_agent: Map<String, Value>,
    /// Spend by `provider/model` (or `model` alone).
    pub by_model: Map<String, Value>,
}

fn add(m: &mut Map<String, Value>, key: &str, usd: Option<f64>, usage: &Value) {
    let e = m.entry(key.to_string()).or_insert_with(|| json!({ "usd": 0.0, "runs": 0, "unpriced": 0, "tokens": 0 }));
    e["runs"] = json!(e["runs"].as_u64().unwrap_or(0) + 1);
    match usd { Some(u) => e["usd"] = json!(e["usd"].as_f64().unwrap_or(0.0) + u), None => e["unpriced"] = json!(e["unpriced"].as_u64().unwrap_or(0) + 1) }
    let tokens: u64 = ["input", "output", "cacheRead", "cacheWrite"].iter().map(|k| usage[k].as_u64().unwrap_or(0)).sum();
    e["tokens"] = json!(e["tokens"].as_u64().unwrap_or(0) + tokens);
}

/// The totals of some cost events.
pub fn totals(events: &[Value]) -> Totals {
    let mut t = Totals::default();
    for e in events {
        let usd = e["usd"].as_f64();
        match usd { Some(u) => t.total_usd += u, None => t.unpriced_runs += 1 }
        add(&mut t.by_agent, e["agent"].as_str().unwrap_or("?"), usd, &e["usage"]);
        let (p, m) = (e["provider"].as_str().unwrap_or(""), e["model"].as_str().unwrap_or(""));
        let key = if p.is_empty() { if m.is_empty() { "?".to_string() } else { m.to_string() } } else { format!("{p}/{m}") };
        add(&mut t.by_model, &key, usd, &e["usage"]);
    }
    t
}

/// The month's totals of the store (`month` as `YYYY-MM`).
pub fn month_totals(store: &Store, month: &str) -> Totals { totals(&store.costs(Some(month))) }

/// What an agent spent this month (0 when nothing).
pub fn spent_by(t: &Totals, agent: &str) -> f64 { t.by_agent.get(agent).and_then(|e| e["usd"].as_f64()).unwrap_or(0.0) }

/// A limit from a `budget` object (`monthlyUsd`; None when absent, null or not positive).
pub fn limit_of(budget: &Value) -> Option<f64> { budget["monthlyUsd"].as_f64().filter(|l| *l > 0.0) }

/// One scope's budget line as `GET costs` lists them: `{ scope, limitUsd, spentUsd, ratio, state }`.
pub fn line(scope: &str, limit: Option<f64>, spent: f64, warn_at: f64) -> Value {
    let ratio = limit.filter(|l| *l > 0.0).map(|l| spent / l);
    json!({ "scope": scope, "limitUsd": limit, "spentUsd": spent, "ratio": ratio, "state": state(limit, spent, warn_at) })
}

/// Marks the 80 % warning of a scope for a month as given: true the first time, false when it was already given.
pub fn warn_once(store: &Store, scope: &str, month: &str) -> bool {
    let key = format!("{scope}:{month}");
    let mut w = store.warned();
    if w.get(&key).and_then(Value::as_bool).unwrap_or(false) { return false; }
    w.insert(key, Value::Bool(true));
    store.write_warned(&w).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_follows_the_limit() {
        assert_eq!(state(None, 50.0, 0.8), "open");
        assert_eq!(state(Some(100.0), 10.0, 0.8), "healthy");
        assert_eq!(state(Some(100.0), 80.0, 0.8), "warning");
        assert_eq!(state(Some(100.0), 100.0, 0.8), "hard_stop");
        assert_eq!(state(Some(0.0), 100.0, 0.8), "open", "a zero limit is no limit");
        let t = totals(&[json!({ "agent": "ceo", "usd": 1.5, "model": "m", "provider": "p", "usage": { "input": 10, "output": 5 } }), json!({ "agent": "ceo", "usd": null, "unpriced": true, "model": "local" }), json!({ "agent": "dev", "usd": 2.0 })]);
        assert_eq!((t.total_usd, t.unpriced_runs, spent_by(&t, "ceo"), spent_by(&t, "qa")), (3.5, 1, 1.5, 0.0));
        assert_eq!(t.by_agent["ceo"]["unpriced"], 1);
        assert_eq!(t.by_model["p/m"]["tokens"], 15);
        assert_eq!(line("company", Some(10.0), 9.0, 0.8)["state"], "warning");
        assert_eq!(line("ceo", None, 9.0, 0.8)["ratio"], Value::Null);
    }
}
