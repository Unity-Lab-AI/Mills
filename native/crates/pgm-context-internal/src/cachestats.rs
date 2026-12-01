//! The cache view over time (VibeRoller T-400, phase 0 of plans/pgm-cache-proxy.md): real turns on a timeline (when,
//! whose, which session, which engine, which model, what the usage was), summed per session / person / team / engine,
//! with what the cost model of the plan (§ 2) needs:
//! - hit ratio = read / (paid + read + write), write share, output share, effective cost per turn;
//! - the idle gaps between a session's requests, and how many of them outlived the cache's TTL (an expiry: the next
//!   turn writes the prefix again);
//! - keep-warm, simulated on the same timeline: never, always (one ping per TTL, at most `max_pings`), and the plan's
//!   rule (ping only while the chance that the next request comes within one more TTL is above αr / (αw − αr), the
//!   chance learned from the group's own gaps).
//!
//! Costs are in input-token equivalents (what the tokens would cost at the full input price) unless a row brings its
//! own prices. The prompt-text simulator ([`crate::simulate`]) answers "what would this prompt cache"; this answers
//! "what did our traffic cache, and what would keep-warm have changed".
use crate::ledger::Usage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One answered request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub at_ms: u64,
    /// The person (an account name); empty when unknown.
    pub person: String,
    /// The conversation; idle gaps are measured within it. Empty: one request on its own.
    pub session: String,
    /// What made the request: `work-claude`, `work-jcode`, `hub`, `gateway`, `pgm-server`, `jcode` …
    pub engine: String,
    pub model: String,
    pub usage: Usage,
    /// The cost in USD when the provider said it (OpenRouter's `usage.cost`).
    pub usd: Option<f64>,
    /// The account whose limits it counts against (the hub's Claude `hub`, an AI host's `h:<id>/<provider>`); empty
    /// when not known. [`window_weights`] matches it with that account's usage windows.
    pub source: String,
}

impl Row {
    /// A ledger turn (Jcode PGM's `context/ledger.jsonl`) as a row: the provider is its engine.
    pub fn from_turn(t: &crate::ledger::Turn) -> Row {
        Row { at_ms: t.at_ms, person: t.account.clone(), session: t.session.clone(), engine: t.provider.clone(), model: t.model.clone(), usage: t.usage.clone(), usd: None, source: String::new() }
    }
}

/// One reading of an account's usage window (a subscription's 5-hour or 7-day window): its share used and when it resets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSample {
    pub at_ms: u64, pub source: String, pub utilization: f64, pub resets_at: u64,
    /// Which window: `five_hour` or `seven_day` (T-448). A line without it (written before) is a 5-hour reading; an
    /// empty one counts as `five_hour` too.
    #[serde(default = "five_hour")]
    pub window: String,
}
fn five_hour() -> String { "five_hour".into() }
impl WindowSample {
    /// The window this reading is of (`five_hour` when not named).
    pub fn window(&self) -> &str { if self.window.is_empty() { "five_hour" } else { &self.window } }
}

/// How much each kind of token moves a usage window, against a paid input token (= 1): open question 2 of the plan,
/// "do cached reads count less against the subscription windows?". From consecutive readings of one window (same
/// source and reset time, at most an hour apart, never going down): the rise in utilization against the tokens that
/// source used in between, by least squares. `intervals` = how many pairs of readings it rests on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowWeights { pub intervals: u64, pub per_paid: f64, pub read: f64, pub write: f64, pub output: f64 }

/// The 5-hour window's weights, when at least `min_intervals` intervals carry tokens and the fit has a positive weight
/// for paid input ([`window_weights_of`] for another window).
pub fn window_weights(rows: &[Row], samples: &[WindowSample], min_intervals: u64) -> Option<WindowWeights> {
    window_weights_of(rows, samples, "five_hour", min_intervals)
}

/// The windows [`window_weights_of`] knows, each fitted from its own readings only.
pub const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];

/// How far apart two readings of a window may be and still make an interval: an hour for the 5-hour window; the
/// weekly one moves about 1/34 as much per token, so its reading changes less often (6 hours).
fn max_gap_ms(window: &str) -> u64 { if window == "seven_day" { 6 * 3_600_000 } else { 3_600_000 } }

/// One window's weights (`five_hour` or `seven_day`), from that window's readings only: the weekly window moves far
/// less per token, so mixing the two would fit neither. Claude Code reports only the window that binds (T-448).
pub fn window_weights_of(rows: &[Row], samples: &[WindowSample], window: &str, min_intervals: u64) -> Option<WindowWeights> {
    let gap = max_gap_ms(window);
    let mut by_src: BTreeMap<&str, Vec<&WindowSample>> = BTreeMap::new();
    for s in samples.iter().filter(|s| s.window() == window) { by_src.entry(s.source.as_str()).or_default().push(s); }
    // normal equations for y = a·paid + b·read + c·write + d·output (no intercept: no tokens, no rise)
    let (mut ata, mut aty, mut n) = ([[0.0f64; 4]; 4], [0.0f64; 4], 0u64);
    for (src, mut ss) in by_src {
        ss.sort_by_key(|s| s.at_ms);
        for w in ss.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a.resets_at != b.resets_at || b.at_ms <= a.at_ms || b.at_ms - a.at_ms > gap || b.utilization < a.utilization { continue; }
            let mut x = [0.0f64; 4];
            for r in rows.iter().filter(|r| r.source == src && r.at_ms > a.at_ms && r.at_ms <= b.at_ms) {
                x[0] += r.usage.input as f64; x[1] += r.usage.cache_read as f64; x[2] += r.usage.cache_write as f64; x[3] += r.usage.output as f64;
            }
            if x.iter().all(|v| *v == 0.0) { continue; }
            let y = b.utilization - a.utilization;
            for i in 0..4 { aty[i] += x[i] * y; for j in 0..4 { ata[i][j] += x[i] * x[j]; } }
            n += 1;
        }
    }
    if n < min_intervals { return None; }
    let c = solve4(ata, aty)?;
    (c[0] > 0.0).then(|| WindowWeights { intervals: n, per_paid: c[0], read: c[1] / c[0], write: c[2] / c[0], output: c[3] / c[0] })
}

/// Gaussian elimination with partial pivoting; None when the system is singular (a kind of token never varied).
fn solve4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let p = (col..4).max_by(|i, j| a[*i][col].abs().total_cmp(&a[*j][col].abs()))?;
        if a[p][col].abs() < 1e-30 { return None; }
        a.swap(col, p); b.swap(col, p);
        for r in col + 1..4 { let f = a[r][col] / a[col][col]; for k in col..4 { a[r][k] -= f * a[col][k]; } b[r] -= f * b[col]; }
    }
    let mut x = [0.0; 4];
    for r in (0..4).rev() { x[r] = (b[r] - (r + 1..4).map(|k| a[r][k] * x[k]).sum::<f64>()) / a[r][r]; }
    Some(x)
}

/// The price multipliers of a model's cache, relative to its own input price: write αw, read αr, and output ρ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates { pub write: f64, pub read: f64, pub output: f64 }

impl Rates {
    /// The published multipliers by family when nothing better is known (the hub passes the catalogue's own).
    pub fn for_model(model: &str) -> Rates {
        let m = model.to_ascii_lowercase();
        if m.contains("claude") { Rates { write: 1.25, read: 0.10, output: 5.0 } }
        else if m.contains("deepseek") { Rates { write: 1.0, read: 0.10, output: 2.0 } }
        else if m.contains("gemini") { Rates { write: 1.0, read: 0.25, output: 4.0 } }
        else if m.contains("gpt") || m.contains("openai/o") || m.starts_with('o') && m[1..].starts_with(|c: char| c.is_ascii_digit()) { Rates { write: 1.0, read: 0.50, output: 4.0 } }
        else { Rates { write: 1.0, read: 0.25, output: 4.0 } }
    }
    /// The keep-warm threshold of the plan: a ping pays when the next request comes within one more TTL with a chance
    /// above this. None when keeping warm can never pay (reading costs as much as writing).
    pub fn ping_threshold(&self) -> Option<f64> { (self.write > self.read).then(|| self.read / (self.write - self.read)) }
    /// One turn's cost in input-token equivalents.
    pub fn cost(&self, u: &Usage) -> f64 { u.input as f64 + self.read * u.cache_read as f64 + self.write * u.cache_write as f64 + self.output * u.output as f64 }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opts {
    /// How long an unused prefix stays cached (Anthropic's default: 5 minutes).
    pub ttl_ms: u64,
    /// The hard ceiling on pings per idle gap (the write-up's N < αw / αr: 12 for Anthropic's 5 minutes).
    pub max_pings: u32,
    /// How long after its last request a session is kept warm at most (15 minutes; [`crate::keepwarm::Policy`]).
    pub max_warm_ms: u64,
    /// A model's real multipliers (the hub: OpenRouter's catalogue); None, or a model it does not know: [`Rates::for_model`].
    pub rates: Option<fn(&str) -> Option<Rates>>,
}
impl Default for Opts { fn default() -> Opts { Opts { ttl_ms: 300_000, max_pings: 12, max_warm_ms: 900_000, rates: None } } }

/// The pings one pause may get: each keeps the cache one more TTL after the last request, so a session stays warm for
/// at most `max_warm_ms` (15 minutes on a 5-minute cache: 2 pings), and never more than `max_pings`.
pub fn warm_pings(max_warm_ms: u64, ttl_ms: u64, max_pings: u32) -> u32 {
    if ttl_ms == 0 { return 0; }
    ((max_warm_ms / ttl_ms).saturating_sub(1)).min(max_pings as u64) as u32
}
impl Opts {
    /// The multipliers for a model: the lookup's when it knows them, else the family table.
    pub fn rates_of(&self, model: &str) -> Rates { self.rates.and_then(|f| f(model)).unwrap_or_else(|| Rates::for_model(model)) }
}

/// Idle gaps between a session's requests, by length: < 1 min, 1–5 min, 5–15 min, 15–60 min, > 1 h.
pub const GAP_BUCKETS: [&str; 5] = ["<1m", "1-5m", "5-15m", "15-60m", ">1h"];
fn bucket(gap_ms: u64) -> usize { match gap_ms { g if g < 60_000 => 0, g if g < 300_000 => 1, g if g < 900_000 => 2, g if g < 3_600_000 => 3, _ => 4 } }

/// What one keep-warm policy would have done on the timeline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeepWarm {
    pub pings: u64,
    /// The pings' cost (each reads the prefix once).
    pub ping_cost: f64,
    /// Expiries the pings prevented, and what those rewrites would have cost above a read.
    pub saved_expiries: u64,
    pub saved: f64,
    /// saved − ping_cost: above 0 the policy pays.
    pub net: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub turns: u64,
    pub sessions: u64,
    pub usage: Usage,
    pub hit_ratio: f64,
    /// Written tokens / all input tokens.
    pub write_share: f64,
    /// Output's share of the cost.
    pub output_share: f64,
    /// The cost of all turns (input-token equivalents), and per turn.
    pub cost: f64,
    pub cost_per_turn: f64,
    /// What the same turns would have cost with no cache at all; `cost / uncached` is what the cache leaves to pay.
    pub uncached: f64,
    /// USD where the provider said it.
    pub usd: f64,
    pub gaps: [u64; 5],
    /// Gaps longer than the TTL, and what the rewrites after them cost above a read.
    pub expiries: u64,
    pub expiry_cost: f64,
    pub keep_warm_always: KeepWarm,
    pub keep_warm_rule: KeepWarm,
}

/// The chance, for each ping k = 1 … max, that the next request comes within one more TTL once the session has been
/// idle k TTLs: from the gaps themselves (gaps longer than k·TTL that end before (k+1)·TTL, over gaps longer than k·TTL).
pub fn arrival_odds(gaps_ms: &[u64], ttl_ms: u64, max_pings: u32) -> Vec<f64> {
    (1..=max_pings as u64).map(|k| {
        let past = gaps_ms.iter().filter(|g| **g > k * ttl_ms).count();
        let soon = gaps_ms.iter().filter(|g| **g > k * ttl_ms && **g <= (k + 1) * ttl_ms).count();
        if past == 0 { 0.0 } else { soon as f64 / past as f64 }
    }).collect()
}

/// One idle gap under a policy that pings `n` times (at TTL, 2·TTL, …): the cache survives when the pings reach the next
/// request. `l` is the prefix at stake, `rewrite` what the next turn wrote.
fn play(gap: u64, ttl: u64, n: u32, l: f64, rewrite: f64, r: &Rates, kw: &mut KeepWarm) {
    let needed = ((gap - 1) / ttl) as u32; // pings needed so that some ping lies within one TTL of the next request
    let n = n.min(needed);
    kw.pings += n as u64; kw.ping_cost += n as f64 * r.read * l;
    if n == needed { kw.saved_expiries += 1; kw.saved += (r.write - r.read) * rewrite.min(l); }
}

/// The summary of a set of rows (gaps measured within each session, in time order).
pub fn stats(rows: &[&Row], o: &Opts) -> Stats {
    let mut s = Stats::default();
    let mut by_session: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        let rates = o.rates_of(&r.model);
        s.turns += 1; s.usage.add(&r.usage);
        s.cost += rates.cost(&r.usage);
        s.uncached += r.usage.total_input() as f64 + rates.output * r.usage.output as f64;
        s.usd += r.usd.unwrap_or(0.0);
        s.output_share += rates.output * r.usage.output as f64;
        if !r.session.is_empty() { by_session.entry(r.session.as_str()).or_default().push(r); }
    }
    s.sessions = by_session.len() as u64;
    let all_in = s.usage.total_input() as f64;
    s.hit_ratio = s.usage.hit_ratio();
    s.write_share = if all_in > 0.0 { s.usage.cache_write as f64 / all_in } else { 0.0 };
    s.output_share = if s.cost > 0.0 { s.output_share / s.cost } else { 0.0 };
    s.cost_per_turn = if s.turns > 0 { s.cost / s.turns as f64 } else { 0.0 };
    // the gaps, then the policies on them (the rule's odds are learned from this group's own gaps)
    let mut pairs: Vec<(u64, f64, f64, Rates)> = vec![]; // (gap, prefix at stake, what the next turn wrote, rates)
    for turns in by_session.values_mut() {
        turns.sort_by_key(|r| r.at_ms);
        for w in turns.windows(2) {
            let gap = w[1].at_ms.saturating_sub(w[0].at_ms);
            s.gaps[bucket(gap)] += 1;
            let l = (w[0].usage.cache_read + w[0].usage.cache_write) as f64;
            pairs.push((gap, l, w[1].usage.cache_write as f64, o.rates_of(&w[1].model)));
        }
    }
    let gaps: Vec<u64> = pairs.iter().map(|p| p.0).collect();
    let cap = warm_pings(o.max_warm_ms, o.ttl_ms, o.max_pings);
    let odds = arrival_odds(&gaps, o.ttl_ms, cap);
    for (gap, l, rewrite, r) in pairs {
        if gap <= o.ttl_ms || l == 0.0 { continue; }
        s.expiries += 1; s.expiry_cost += (r.write - r.read) * rewrite.min(l);
        play(gap, o.ttl_ms, cap, l, rewrite, &r, &mut s.keep_warm_always);
        let n = match r.ping_threshold() { Some(t) => odds.iter().take_while(|p| **p > t).count() as u32, None => 0 };
        play(gap, o.ttl_ms, n, l, rewrite, &r, &mut s.keep_warm_rule);
    }
    for kw in [&mut s.keep_warm_always, &mut s.keep_warm_rule] { kw.net = kw.saved - kw.ping_cost; }
    s
}

/// The rows grouped by `key` (a person, a session, an engine, "team" …), each group's summary, biggest cost first.
pub fn group(rows: &[Row], key: impl Fn(&Row) -> String, o: &Opts) -> Vec<(String, Stats)> {
    let mut g: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in rows { g.entry(key(r)).or_default().push(r); }
    let mut out: Vec<(String, Stats)> = g.into_iter().map(|(k, v)| (k, stats(&v, o))).collect();
    out.sort_by(|a, b| b.1.cost.partial_cmp(&a.1.cost).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    out
}

/// A short text table of groups, for `/context cache` and logs.
pub fn table(groups: &[(String, Stats)]) -> String {
    let mut t = String::from("group | turns | hit | write | output | cost/turn | gaps <1m 1-5m 5-15m 15-60m >1h | expiries | keep-warm always / rule (net)\n");
    for (k, s) in groups {
        t.push_str(&format!("{k} | {} | {:.1} % | {:.1} % | {:.1} % | {:.0} | {} | {} | {:+.0} / {:+.0}\n", s.turns, s.hit_ratio * 100.0, s.write_share * 100.0, s.output_share * 100.0, s.cost_per_turn,
            s.gaps.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(" "), s.expiries, s.keep_warm_always.net, s.keep_warm_rule.net));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(at_s: u64, session: &str, read: u64, write: u64) -> Row {
        Row { at_ms: at_s * 1000, person: "ann".into(), session: session.into(), engine: "work-jcode".into(), model: "anthropic/claude-sonnet-4.5".into(),
              usage: Usage { input: 100, output: 50, cache_read: read, cache_write: write }, usd: None, source: String::new() }
    }

    #[test]
    fn hit_ratio_write_share_and_cost_follow_the_plans_definitions() {
        let rows = [row(0, "s", 0, 10_000), row(60, "s", 10_000, 500)];
        let s = stats(&rows.iter().collect::<Vec<_>>(), &Opts::default());
        assert_eq!((s.turns, s.sessions), (2, 1));
        // read / (paid + read + write) = 10000 / (200 + 10000 + 10500)
        assert!((s.hit_ratio - 10_000.0 / 20_700.0).abs() < 1e-9, "{}", s.hit_ratio);
        assert!((s.write_share - 10_500.0 / 20_700.0).abs() < 1e-9);
        // cost: 200 paid + 0.1·10000 read + 1.25·10500 written + 5·100 output
        assert!((s.cost - (200.0 + 1_000.0 + 13_125.0 + 500.0)).abs() < 1e-6, "{}", s.cost);
        assert!((s.output_share - 500.0 / s.cost).abs() < 1e-9);
        assert_eq!(s.gaps, [0, 1, 0, 0, 0], "one gap of a minute");
        assert_eq!(s.expiries, 0);
    }

    #[test]
    fn a_gap_past_the_ttl_is_an_expiry_and_keep_warm_is_played_on_it() {
        // a 12-minute pause: two pings (at 5 and 10 minutes) keep the 50 000-token prefix to the next request
        let rows = [row(0, "s", 50_000, 0), row(720, "s", 0, 50_000)];
        let s = stats(&rows.iter().collect::<Vec<_>>(), &Opts::default());
        assert_eq!(s.expiries, 1);
        assert!((s.expiry_cost - 1.15 * 50_000.0).abs() < 1e-6, "the rewrite costs αw − αr above a read: {}", s.expiry_cost);
        let a = &s.keep_warm_always;
        assert_eq!((a.pings, a.saved_expiries), (2, 1));
        assert!((a.ping_cost - 2.0 * 0.1 * 50_000.0).abs() < 1e-6 && (a.net - (57_500.0 - 10_000.0)).abs() < 1e-6, "{a:?}");
    }

    #[test]
    fn pings_past_the_ceiling_are_wasted_and_the_rule_does_not_send_them() {
        // a 3-hour pause needs 36 pings; keep-warm keeps a pause warm 15 minutes at most: always-on pays 2 pings for nothing
        let rows = [row(0, "s", 50_000, 0), row(3 * 3600, "s", 0, 50_000)];
        let s = stats(&rows.iter().collect::<Vec<_>>(), &Opts::default());
        assert_eq!((s.keep_warm_always.pings, s.keep_warm_always.saved_expiries), (2, 0));
        // with the write-up's ceiling of 12 alone (an hour warm) it would have paid 12
        let hour = stats(&rows.iter().collect::<Vec<_>>(), &Opts { max_warm_ms: 3_600_000 * 2, ..Opts::default() });
        assert_eq!(hour.keep_warm_always.pings, 12);
        assert_eq!((warm_pings(900_000, 300_000, 12), warm_pings(3_600_000, 300_000, 12), warm_pings(100, 300_000, 12)), (2, 11, 0));
        assert!(s.keep_warm_always.net < 0.0);
        // the only gap seen is 3 hours long, so the odds of a request within the next 5 minutes are 0 at every ping
        assert_eq!(s.keep_warm_rule.pings, 0);
        assert_eq!(s.keep_warm_rule.net, 0.0);
    }

    #[test]
    fn the_rule_pings_when_the_sessions_own_pauses_say_a_request_is_likely() {
        // the person keeps coming back 6–9 minutes after their last request: after 5 idle minutes the next one comes
        // within 5 more almost always, far above Anthropic's 8.7 % threshold, so the rule pings once each time
        let mut rows = vec![]; let mut t = 0;
        for i in 0..10 { rows.push(row(t, "s", 0, 40_000)); t += 360 + (i % 4) * 60; } // each pause outlived the TTL: rewritten
        let s = stats(&rows.iter().collect::<Vec<_>>(), &Opts::default());
        assert_eq!(s.expiries, 9);
        assert_eq!(s.keep_warm_rule.pings, 9);
        assert_eq!(s.keep_warm_rule.saved_expiries, 9);
        assert!(s.keep_warm_rule.net > 0.0, "{:?}", s.keep_warm_rule);
    }

    #[test]
    fn arrival_odds_come_from_the_gaps_and_the_threshold_from_the_rates() {
        let odds = arrival_odds(&[400_000, 400_000, 700_000, 10_000_000], 300_000, 3);
        assert_eq!(odds[0], 0.5, "of the 4 gaps past 5 min, 2 end before 10 min");
        assert_eq!(odds[1], 0.5, "of the 2 past 10 min, 1 ends before 15");
        assert_eq!(odds[2], 0.0);
        let t = Rates::for_model("anthropic/claude-opus-4").ping_threshold().unwrap();
        assert!((t - 0.1 / 1.15).abs() < 1e-12, "≈ 0.087");
        assert!((Rates::for_model("deepseek/deepseek-chat").ping_threshold().unwrap() - 0.1 / 0.9).abs() < 1e-12);
        assert_eq!(Rates { write: 0.5, read: 0.5, output: 1.0 }.ping_threshold(), None);
    }

    #[test]
    fn groups_split_by_any_key_and_sessions_stay_apart() {
        let mut b = row(10, "t", 0, 1_000); b.person = "bob".into(); b.engine = "work-claude".into();
        let rows = vec![row(0, "s", 0, 1_000), row(30, "s", 1_000, 0), b];
        let by_person = group(&rows, |r| r.person.clone(), &Opts::default());
        assert_eq!(by_person.iter().map(|(k, s)| (k.as_str(), s.turns)).collect::<Vec<_>>(), [("ann", 2), ("bob", 1)]);
        let team = group(&rows, |_| "team".into(), &Opts::default());
        assert_eq!((team[0].1.turns, team[0].1.sessions), (3, 2));
        assert_eq!(team[0].1.gaps.iter().sum::<u64>(), 1, "bob's request 20 s after ann's is not a gap of either session");
        assert!(table(&by_person).lines().count() == 3);
    }

    #[test]
    fn a_price_lookup_wins_over_the_family_table_where_it_knows_the_model() {
        fn lookup(m: &str) -> Option<Rates> { (m == "anthropic/claude-sonnet-4.5").then_some(Rates { write: 2.0, read: 0.2, output: 1.0 }) }
        let o = Opts { rates: Some(lookup), ..Opts::default() };
        assert_eq!(o.rates_of("anthropic/claude-sonnet-4.5"), Rates { write: 2.0, read: 0.2, output: 1.0 });
        assert_eq!(o.rates_of("claude-opus-5-5"), Rates::for_model("claude-opus-5-5"), "a model it does not know: the table");
        let rows = [row(0, "s", 0, 1_000)];
        assert!((stats(&rows.iter().collect::<Vec<_>>(), &o).cost - (100.0 + 2.0 * 1_000.0 + 50.0)).abs() < 1e-9, "priced with the lookup's rates");
    }

    #[test]
    fn window_weights_recover_how_much_a_cached_read_counts() {
        // a window where a read counts a tenth of a paid token, a write the same as paid, output five times; utilization
        // per token 1e-7. Readings every 10 minutes, the tokens in between varying.
        let (mut rows, mut samples, mut util) = (vec![], vec![], 0.0f64);
        samples.push(WindowSample { at_ms: 0, source: "hub".into(), utilization: 0.0, resets_at: 99, ..Default::default() });
        for k in 1..=20u64 {
            let u = Usage { input: 1_000 * k, output: 50 + 30 * (k % 3), cache_read: 40_000 + 7_000 * (k % 5), cache_write: 2_000 * (k % 4) };
            util += 1e-7 * (u.input as f64 + 0.1 * u.cache_read as f64 + 1.0 * u.cache_write as f64 + 5.0 * u.output as f64);
            rows.push(Row { at_ms: k * 600_000 - 1, source: "hub".into(), usage: u, ..Default::default() });
            samples.push(WindowSample { at_ms: k * 600_000, source: "hub".into(), utilization: util, resets_at: 99, ..Default::default() });
        }
        // another account's tokens do not count against this one's window
        rows.push(Row { at_ms: 300_000, source: "h:other/claude".into(), usage: Usage { input: 9_000_000, ..Default::default() }, ..Default::default() });
        let w = window_weights(&rows, &samples, 8).expect("20 intervals");
        assert_eq!(w.intervals, 20);
        assert!((w.read - 0.1).abs() < 1e-6 && (w.write - 1.0).abs() < 1e-6 && (w.output - 5.0).abs() < 1e-6, "{w:?}");
        assert!(window_weights(&rows, &samples, 50).is_none(), "too few intervals: no answer");
        // a reset in between (another resets_at) or a window going down is never an interval
        let mut reset = samples.clone(); for s in reset.iter_mut().skip(1) { s.resets_at += s.at_ms; }
        assert!(window_weights(&rows, &reset, 1).is_none());
    }

    #[test]
    fn each_window_is_fitted_from_its_own_readings() {
        // T-448: one account reports its weekly window, another its 5-hour one; the weekly moves ~1/34 as much per
        // token and its readings change less often (up to 6 hours apart still count)
        let (mut rows, mut samples, mut five, mut week) = (vec![], vec![], 0.0f64, 0.2f64);
        samples.push(WindowSample { at_ms: 0, source: "a".into(), utilization: five, resets_at: 99, window: "five_hour".into() });
        samples.push(WindowSample { at_ms: 0, source: "b".into(), utilization: week, resets_at: 7, window: "seven_day".into() });
        for k in 1..=20u64 {
            let u = Usage { input: 1_000 * k, output: 50 + 30 * (k % 3), cache_read: 40_000 + 7_000 * (k % 5), cache_write: 2_000 * (k % 4) };
            five += 1e-7 * (u.input as f64 + 0.1 * u.cache_read as f64 + u.cache_write as f64 + 5.0 * u.output as f64);
            week += 3e-9 * (u.input as f64 + 0.2 * u.cache_read as f64 + u.cache_write as f64 + 5.0 * u.output as f64);
            rows.push(Row { at_ms: k * 600_000 - 1, source: "a".into(), usage: u.clone(), ..Default::default() });
            rows.push(Row { at_ms: k * 7_200_000 - 1, source: "b".into(), usage: u, ..Default::default() });
            samples.push(WindowSample { at_ms: k * 600_000, source: "a".into(), utilization: five, resets_at: 99, window: "five_hour".into() });
            samples.push(WindowSample { at_ms: k * 7_200_000, source: "b".into(), utilization: week, resets_at: 7, window: "seven_day".into() });
        }
        let f = window_weights_of(&rows, &samples, "five_hour", 8).expect("five-hour");
        let w = window_weights_of(&rows, &samples, "seven_day", 8).expect("weekly, 2 hours apart");
        assert!((f.read - 0.1).abs() < 1e-6 && (w.read - 0.2).abs() < 1e-6, "{f:?} {w:?}");
        assert!((f.per_paid / w.per_paid - 1e-7 / 3e-9).abs() < 1e-3, "{f:?} {w:?}");
        assert_eq!(window_weights(&rows, &samples, 8), Some(f), "the old call is the 5-hour window's");
        // a line without a window (5.81.0) is a 5-hour reading
        let old: WindowSample = serde_json::from_str(r#"{"at_ms":1,"source":"a","utilization":0.5,"resets_at":9}"#).unwrap();
        assert_eq!(old.window, "five_hour");
    }

    #[test]
    fn a_ledger_turn_becomes_a_row() {
        let t = crate::ledger::Turn { at_ms: 9, provider: "openrouter".into(), model: "m".into(), account: "".into(), session: "s".into(), usage: Usage { input: 1, output: 2, cache_read: 3, cache_write: 4 } };
        let r = Row::from_turn(&t);
        assert_eq!((r.at_ms, r.engine.as_str(), r.session.as_str(), r.usage.cache_write), (9, "openrouter", "s", 4));
    }

    #[test]
    fn a_row_reads_from_json_with_missing_fields() {
        let r: Row = serde_json::from_str(r#"{"at_ms":5,"model":"m","usage":{"input":1,"output":2,"cache_read":3,"cache_write":4}}"#).unwrap();
        assert_eq!((r.at_ms, r.usage.cache_read, r.person.as_str(), r.usd), (5, 3, "", None));
    }
}
