//! Which endpoint of a model is cheapest **for the way it is actually used** (VibeRoller T-449, Sponge 2026-11-29: "we
//! need to improve some of our auto methods for cheapest to not rely on discounts alone").
//!
//! A listed input / output price says little about an agent loop: with ~200k of context resent every step and ~98 % of
//! it read from the provider's cache, the cache-read price is most of the bill, and an endpoint that is cheapest on plain
//! input can cost twice as much per turn. So an endpoint is scored by what one turn of *this* workload costs there:
//!
//! `cost = I·((1 − h − w)·P_in + h·P_read + w·P_write) + O·P_out`
//!
//! with the workload's [`Shape`] (prompt tokens `I`, the share `h` read from the cache, the share `w` written to it, output
//! tokens `O`), learned from the cache ledger's own rows, and the endpoint's [`Prices`] in force now (time-of-day and
//! prompt-size tiers applied). An endpoint that does not cache pays `P_in` for all of `I`.
//!
//! Around the score:
//! - [`healthy`]: the gate an endpoint must pass (uptime over 30 minutes and 5 minutes, speed and context when asked for);
//! - [`switch_pays`] / [`cold_penalty`]: a session whose cache is warm on one endpoint moves to a cheaper one only when
//!   the saving over the turns it is likely to have left beats the cold start there (cache-affinity hysteresis);
//! - [`Breaker`]: a local backoff per endpoint (5 → 15 → 60 minutes) after it failed us (a 429 / 5xx naming it, or
//!   answers served by someone else again and again), which OpenRouter's global uptime cannot see.
//!
//! Pure functions and a small state type: the hub's vr-auto-cheap uses them, and so can Jcode PGM's own routing.
use crate::cachestats::Row;
use serde_json::Value;
use std::collections::HashMap;

/// A workload's average turn: prompt tokens, the share of them read from the cache and written to it, output tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape { pub input: f64, pub hit: f64, pub write: f64, pub output: f64 }

impl Shape {
    /// A coding agent's loop, used until a model has [`Shape::MIN_ROWS`] answers of its own: a long context mostly read
    /// from the cache, a short answer (a tool call).
    pub const AGENT: Shape = Shape { input: 100_000.0, hit: 0.95, write: 0.0, output: 300.0 };
    /// A model's own shape needs at least this many answers.
    pub const MIN_ROWS: usize = 20;
    /// The newest this many answers make the shape.
    pub const WINDOW: usize = 100;

    /// The shape of the newest [`Shape::WINDOW`] rows (sorted by time or not); None with fewer than [`Shape::MIN_ROWS`]
    /// or nothing read.
    pub fn from_rows(rows: &[Row]) -> Option<Shape> {
        let mut r: Vec<&Row> = rows.iter().filter(|r| r.usage.total_input() > 0).collect();
        if r.len() < Self::MIN_ROWS { return None; }
        r.sort_by_key(|x| x.at_ms);
        let r = &r[r.len().saturating_sub(Self::WINDOW)..];
        let (mut t, mut read, mut write, mut out) = (0u64, 0u64, 0u64, 0u64);
        for x in r { t += x.usage.total_input(); read += x.usage.cache_read; write += x.usage.cache_write; out += x.usage.output; }
        let n = r.len() as f64;
        Some(Shape { input: t as f64 / n, hit: read as f64 / t as f64, write: write as f64 / t as f64, output: out as f64 / n })
    }
}

/// An endpoint's prices in force, USD per million tokens. `read` / `write`: None when it lists none (a write then costs
/// the input price). `caches`: whether it keeps a prompt cache at all (OpenRouter's `supports_implicit_caching`, or a
/// listed read price).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prices { pub input: f64, pub output: f64, pub read: Option<f64>, pub write: Option<f64>, pub caches: bool }

impl Prices {
    /// An OpenRouter endpoint's `pricing` (per-token strings) as in force at `now_ms` for a prompt of `prompt_tokens`:
    /// the listed prices (any deal already taken off), then each `overrides` entry that applies (a `min_prompt_tokens`
    /// the prompt reaches, the highest one; a `utc_days` / `utc_start` / `utc_end` window `now_ms` is in), its prices
    /// over the listed ones. None without both an input and an output price. `implicit`: the endpoint's
    /// `supports_implicit_caching`.
    pub fn openrouter(pricing: &Value, implicit: Option<bool>, prompt_tokens: f64, now_ms: u64) -> Option<Prices> {
        let per_m = |v: &Value| -> Option<f64> {
            let x = match v { Value::String(t) => t.trim().parse::<f64>().ok(), Value::Number(n) => n.as_f64(), _ => None }?;
            (x.is_finite() && x >= 0.0).then_some(x * 1e6)
        };
        let mut p = Prices { input: per_m(&pricing["prompt"])?, output: per_m(&pricing["completion"])?, read: per_m(&pricing["input_cache_read"]), write: per_m(&pricing["input_cache_write"]), caches: false };
        let mut best_min: Option<u64> = None;
        for o in pricing["overrides"].as_array().into_iter().flatten() {
            let applies = if let Some(min) = o["min_prompt_tokens"].as_u64() {
                if prompt_tokens < min as f64 || best_min.is_some_and(|b| b > min) { false } else { best_min = Some(min); true }
            } else { in_window(o, now_ms) };
            if !applies { continue; }
            if let Some(x) = per_m(&o["prompt"]) { p.input = x; }
            if let Some(x) = per_m(&o["completion"]) { p.output = x; }
            if let Some(x) = per_m(&o["input_cache_read"]) { p.read = Some(x); }
            if let Some(x) = per_m(&o["input_cache_write"]) { p.write = Some(x); }
        }
        p.caches = implicit.unwrap_or(false) || p.read.is_some();
        if implicit == Some(false) && p.write.is_none() { p.caches = false; } // says it does not cache, and takes no explicit write
        Some(p)
    }
}

/// Whether a time-of-day override applies at `now_ms` (UTC): its `utc_days` (names, any case; none = every day) and its
/// `utc_start` .. `utc_end` (hhmm; an end of 0 or 2400 is midnight, an end before the start runs over midnight).
fn in_window(o: &Value, now_ms: u64) -> bool {
    let (Some(a), Some(b)) = (o["utc_start"].as_u64(), o["utc_end"].as_u64()) else { return false };
    let mins = |x: u64| (x / 100) * 60 + x % 100;
    let day = now_ms / 86_400_000;
    let t = (now_ms % 86_400_000) / 60_000;
    let (a, b) = (mins(a), if b == 0 { 24 * 60 } else { mins(b) });
    // a window that runs over midnight counts from the day it starts on
    let (inside, start_day) = if a < b { (t >= a && t < b, day) } else if t >= a { (true, day) } else { (t < b, day.saturating_sub(1)) };
    if !inside { return false; }
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let name = DAYS[((start_day + 3) % 7) as usize]; // 1970-01-01 was a Thursday
    match o["utc_days"].as_array() { Some(d) if !d.is_empty() => d.iter().any(|x| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(name))), _ => true }
}

/// What one turn of `s` costs on `p`, in USD.
pub fn turn_cost(p: &Prices, s: &Shape) -> f64 {
    let (h, w) = if p.caches { (s.hit.clamp(0.0, 1.0), s.write.clamp(0.0, 1.0)) } else { (0.0, 0.0) };
    let paid = (1.0 - h - w).max(0.0);
    (s.input * (paid * p.input + h * p.read.unwrap_or(p.input) + w * p.write.unwrap_or(p.input)) + s.output * p.output) / 1e6
}

/// What moving a session's `input_tokens` of warm context from `from` to `to` costs once: they are read from the cache
/// where it is (`from`'s read price) but paid in full where it goes (`to`'s input price). Never below 0.
pub fn cold_penalty(input_tokens: f64, to: &Prices, from: &Prices) -> f64 {
    let read_here = if from.caches { from.read.unwrap_or(from.input) } else { from.input };
    (input_tokens * (to.input - read_here) / 1e6).max(0.0)
}

/// Whether a session should leave the endpoint its cache is on: only when what it saves per turn, over the turns it is
/// likely to have left, beats the cold start (`penalty`). With nothing known about what is left, a session is assumed
/// to have as many turns ahead as behind it (at least one).
pub fn switch_pays(stay_cost: f64, move_cost: f64, penalty: f64, turns_left: f64) -> bool {
    (stay_cost - move_cost) * turns_left.max(1.0) > penalty
}

/// The gate an endpoint must pass. Uptimes are percentages (OpenRouter's `uptime_last_30m` / `_5m`); a value OpenRouter
/// does not give passes (no data is not bad data).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate { pub min_up_30m: f64, pub min_up_5m: f64, pub min_tps: Option<f64>, pub min_context: Option<u64> }
impl Default for Gate {
    /// 98 % over 30 minutes; a dip under 90 % in the last 5 minutes; no speed or context floor.
    fn default() -> Self { Gate { min_up_30m: 98.0, min_up_5m: 90.0, min_tps: None, min_context: None } }
}

/// What OpenRouter says about an endpoint's health now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Health { pub up_30m: Option<f64>, pub up_5m: Option<f64>, pub tps: Option<f64>, pub context: Option<u64> }

/// Ok, or why the endpoint is left out now.
pub fn healthy(h: &Health, g: &Gate) -> Result<(), String> {
    if let Some(u) = h.up_30m.filter(|u| *u < g.min_up_30m) { return Err(format!("up {u:.1}% over 30 minutes (needs {:.0}%)", g.min_up_30m)); }
    if let Some(u) = h.up_5m.filter(|u| *u < g.min_up_5m) { return Err(format!("a dip to {u:.1}% in the last 5 minutes")); }
    if let (Some(min), Some(t)) = (g.min_tps, h.tps) { if t < min { return Err(format!("{t:.0} tokens/s (needs {min:.0})")); } }
    if let (Some(min), Some(c)) = (g.min_context, h.context) { if c < min { return Err(format!("a {c}-token context (needs {min})")); } }
    Ok(())
}

/// A provider's name as a key: OpenRouter's display name ("Pearl Research"), an endpoint's tag ("pearl-research/fp8")
/// and a slug ("pearl_research") all give `pearlresearch`, so a 429 naming a provider can find the endpoints sent.
pub fn provider_key(name: &str) -> String {
    name.split('/').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The provider OpenRouter names in a failed answer (`error.metadata.provider_name`), when the failure is one that
/// provider caused: a 429 or a 5xx. A 429 naming nobody is the key's own limit, a 4xx the request's fault: None.
pub fn failed_provider(status: u16, body: &str) -> Option<String> {
    if !(status == 429 || (500..600).contains(&status)) { return None; }
    let j: Value = serde_json::from_str(body).ok().or_else(|| body.find('{').and_then(|i| serde_json::from_str(&body[i..]).ok()))?;
    j["error"]["metadata"]["provider_name"].as_str().filter(|n| !n.trim().is_empty()).map(String::from)
}

/// The local backoff per endpoint (a route name such as `deepinfra/fp8`). Each strike cools it for the next step of
/// [`Breaker::STEPS_MS`]; strikes are forgotten [`Breaker::FORGET_MS`] after the last one. A soft signal (it was skipped:
/// someone else served a request it was first for) strikes only once it has come [`Breaker::SOFT_STRIKE`] times within
/// [`Breaker::SOFT_WITHIN_MS`].
#[derive(Debug, Default, Clone)]
pub struct Breaker { routes: HashMap<String, Cool>, soft: HashMap<String, Vec<u64>> }
#[derive(Debug, Default, Clone, Copy)]
struct Cool { until_ms: u64, strikes: u32, last_ms: u64 }

impl Breaker {
    pub const STEPS_MS: [u64; 3] = [5 * 60_000, 15 * 60_000, 60 * 60_000];
    pub const FORGET_MS: u64 = 2 * 3_600_000;
    pub const SOFT_STRIKE: usize = 3;
    pub const SOFT_WITHIN_MS: u64 = 10 * 60_000;

    /// It failed us (a 429 / 5xx that names it): cool it for the next step. Returns until when.
    pub fn strike(&mut self, route: &str, now_ms: u64) -> u64 {
        let c = self.routes.entry(route.to_string()).or_default();
        if c.strikes > 0 && now_ms.saturating_sub(c.last_ms) > Self::FORGET_MS { c.strikes = 0; }
        let step = Self::STEPS_MS[(c.strikes as usize).min(Self::STEPS_MS.len() - 1)];
        c.strikes += 1; c.last_ms = now_ms; c.until_ms = now_ms + step;
        c.until_ms
    }
    /// It was first for a request someone else answered. Returns Some(until) when that made it a strike.
    pub fn skipped(&mut self, route: &str, now_ms: u64) -> Option<u64> {
        let v = self.soft.entry(route.to_string()).or_default();
        v.retain(|t| now_ms.saturating_sub(*t) <= Self::SOFT_WITHIN_MS);
        v.push(now_ms);
        if v.len() < Self::SOFT_STRIKE { return None; }
        v.clear();
        Some(self.strike(route, now_ms))
    }
    /// It answered: its skips are forgotten (a cooling, once over, is not renewed).
    pub fn answered(&mut self, route: &str) { self.soft.remove(route); }
    /// Whether it is cooling now.
    pub fn cooling(&self, route: &str, now_ms: u64) -> bool { self.routes.get(route).is_some_and(|c| c.until_ms > now_ms) }
    /// Until when it cools (None when it does not).
    pub fn until(&self, route: &str, now_ms: u64) -> Option<u64> { self.routes.get(route).map(|c| c.until_ms).filter(|u| *u > now_ms) }
    /// `order` with the cooling routes moved to the end (their own order kept): they are still tried, last.
    pub fn reorder(&self, order: &[String], now_ms: u64) -> Vec<String> { self.reorder_by(order, now_ms, |r| r.to_string()) }
    /// The same, with each route looked up under `key(route)` (e.g. [`provider_key`], when strikes are kept per provider).
    pub fn reorder_by(&self, order: &[String], now_ms: u64, key: impl Fn(&str) -> String) -> Vec<String> {
        let (warm, cool): (Vec<String>, Vec<String>) = order.iter().cloned().partition(|r| !self.cooling(&key(r), now_ms));
        warm.into_iter().chain(cool).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::Usage;
    use serde_json::json;

    fn p(input: f64, read: Option<f64>, output: f64) -> Prices { Prices { input, output, read, write: None, caches: read.is_some() } }
    const WARM: Shape = Shape { input: 200_000.0, hit: 0.982, write: 0.0, output: 270.0 };

    #[test]
    fn a_warm_agent_loop_is_scored_by_its_cache_read_price_not_its_input_price() {
        // OpenRouter's DeepSeek V4.1 Flash 1017 endpoints, 2026-11-29: cheapest input vs cheapest cache read
        let sail = p(0.040, Some(0.0070), 0.100);
        let tenstorrent = p(0.054, Some(0.0024), 0.300);
        assert!(turn_cost(&tenstorrent, &WARM) < turn_cost(&sail, &WARM), "warm: {} vs {}", turn_cost(&tenstorrent, &WARM), turn_cost(&sail, &WARM));
        let cold = Shape { hit: 0.0, ..WARM };
        assert!(turn_cost(&sail, &cold) < turn_cost(&tenstorrent, &cold), "a cold one-shot call is the other way round");
        assert!((turn_cost(&sail, &WARM) / turn_cost(&tenstorrent, &WARM) - 2.07).abs() < 0.02);
    }

    #[test]
    fn an_endpoint_without_a_cache_pays_full_input_and_a_write_costs_the_input_price_unless_listed() {
        let none = Prices { input: 1.0, output: 2.0, read: None, write: None, caches: false };
        let s = Shape { input: 1_000_000.0, hit: 0.9, write: 0.05, output: 1_000_000.0 };
        assert!((turn_cost(&none, &s) - 3.0).abs() < 1e-9);
        let ant = Prices { input: 3.0, output: 15.0, read: Some(0.3), write: Some(3.75), caches: true };
        // 5 % paid at 3, 90 % read at 0.3, 5 % written at 3.75, plus 1M out at 15
        assert!((turn_cost(&ant, &s) - (0.05 * 3.0 + 0.9 * 0.3 + 0.05 * 3.75 + 15.0)).abs() < 1e-9);
    }

    #[test]
    fn the_shape_comes_from_the_newest_answers_and_needs_enough_of_them() {
        let row = |at: u64, input: u64, read: u64, out: u64| Row { at_ms: at, person: String::new(), session: String::new(), engine: "openrouter".into(), model: "m".into(), usage: Usage { input, output: out, cache_read: read, cache_write: 0 }, usd: None, source: String::new() };
        let few: Vec<Row> = (0..5).map(|i| row(i, 10, 90, 1)).collect();
        assert_eq!(Shape::from_rows(&few), None);
        let mut rows: Vec<Row> = (0..200).map(|i| row(i, 1000, 0, 50)).collect(); // older, cold
        rows.extend((200..300).map(|i| row(i, 2_000, 98_000, 300))); // the newest 100, warm
        let s = Shape::from_rows(&rows).unwrap();
        assert_eq!((s.input, s.output), (100_000.0, 300.0));
        assert!((s.hit - 0.98).abs() < 1e-9 && s.write == 0.0);
    }

    #[test]
    fn the_price_in_force_takes_the_time_of_day_and_prompt_size_tiers() {
        // DeepSeek's own endpoint: double on weekdays 01:00-04:00 UTC; 2026-11-30 is a Monday
        let pricing = json!({ "prompt": "0.00000015", "completion": "0.0000006", "input_cache_read": "0.000000003", "overrides": [
            { "utc_days": ["monday", "tuesday", "wednesday", "thursday", "friday"], "utc_start": 100, "utc_end": 400, "prompt": "0.0000003", "completion": "0.0000012", "input_cache_read": "0.000000006" },
            { "min_prompt_tokens": 128000, "prompt": "0.0000002" }, { "min_prompt_tokens": 256000, "prompt": "0.00000025" } ] });
        let monday: u64 = 1_795_996_800_000; // 2026-11-30 00:00 UTC
        let at = |h: u64| monday + h * 3_600_000;
        let r = |pt: f64, t: u64| { let x = Prices::openrouter(&pricing, Some(true), pt, t).unwrap(); (x.input, x.read) };
        assert_eq!(r(1000.0, at(0)), (0.15, Some(0.003)), "Monday 00:00: the listed price");
        let peak = r(1000.0, at(2));
        assert!((peak.0 - 0.3).abs() < 1e-9 && (peak.1.unwrap() - 0.006).abs() < 1e-12, "Monday 02:00 is peak: {peak:?}");
        assert_eq!(r(1000.0, at(2 + 24 * 5)).0, 0.15, "Saturday 02:00 is not");
        assert!((r(130_000.0, at(0)).0 - 0.2).abs() < 1e-9 && (r(300_000.0, at(0)).0 - 0.25).abs() < 1e-9, "the highest tier the prompt reaches");
        let night = json!({ "prompt": "0.000001", "completion": "0.000001", "overrides": [{ "utc_start": 2200, "utc_end": 200, "prompt": "0.0000005" }] });
        assert_eq!(Prices::openrouter(&night, None, 1.0, at(23)).unwrap().input, 0.5);
        assert_eq!(Prices::openrouter(&night, None, 1.0, at(1)).unwrap().input, 0.5, "a window over midnight");
        assert_eq!(Prices::openrouter(&night, None, 1.0, at(3)).unwrap().input, 1.0);
        assert!(!Prices::openrouter(&night, None, 1.0, at(3)).unwrap().caches && !Prices::openrouter(&pricing, Some(false), 1.0, at(0)).unwrap().caches);
    }

    #[test]
    fn a_warm_session_moves_only_when_the_saving_beats_the_cold_start() {
        let (here, there) = (p(0.054, Some(0.0030), 0.3), p(0.054, Some(0.0024), 0.3));
        let s = WARM;
        let pen = cold_penalty(s.input, &there, &here);
        assert!((pen - 200_000.0 * (0.054 - 0.003) / 1e6).abs() < 1e-12);
        let (stay, go) = (turn_cost(&here, &s), turn_cost(&there, &s));
        assert!(!switch_pays(stay, go, pen, 10.0), "a 20% cheaper read does not pay back a 200k cold start in 10 turns");
        assert!(switch_pays(stay, go, pen, 200.0), "it does over 200");
        assert!(!switch_pays(go, stay, 0.0, 1000.0), "never towards a dearer one");
    }

    #[test]
    fn the_gate_leaves_out_an_endpoint_that_is_down_or_dipping_and_passes_one_without_data() {
        let g = Gate { min_tps: Some(60.0), ..Gate::default() };
        assert!(healthy(&Health::default(), &g).is_ok());
        assert!(healthy(&Health { up_30m: Some(97.0), ..Default::default() }, &g).unwrap_err().contains("30 minutes"));
        assert!(healthy(&Health { up_30m: Some(100.0), up_5m: Some(80.0), ..Default::default() }, &g).unwrap_err().contains("dip"));
        assert!(healthy(&Health { tps: Some(20.0), ..Default::default() }, &g).unwrap_err().contains("tokens/s"));
        assert!(healthy(&Health { context: Some(128_000), ..Default::default() }, &Gate { min_context: Some(200_000), ..Gate::default() }).is_err());
    }

    #[test]
    fn a_failing_endpoint_cools_for_longer_each_time_and_goes_last_while_it_does() {
        let mut b = Breaker::default();
        let t0 = 10_000_000;
        assert_eq!(b.strike("a/x", t0), t0 + 5 * 60_000);
        assert_eq!(b.strike("a/x", t0 + 1), t0 + 1 + 15 * 60_000);
        assert_eq!(b.strike("a/x", t0 + 2), t0 + 2 + 60 * 60_000);
        assert_eq!(b.strike("a/x", t0 + 3), t0 + 3 + 60 * 60_000, "60 minutes is the longest");
        let order: Vec<String> = ["a/x", "b/y", "c/z"].iter().map(|s| s.to_string()).collect();
        assert_eq!(b.reorder(&order, t0 + 10), vec!["b/y", "c/z", "a/x"]);
        assert_eq!(b.reorder(&order, t0 + 3 + 60 * 60_000), order, "back in its place once it has cooled");
        let later = t0 + 3 + Breaker::FORGET_MS + 1;
        assert_eq!(b.strike("a/x", later), later + 5 * 60_000, "strikes are forgotten after two quiet hours");
    }

    #[test]
    fn a_failure_names_the_provider_only_when_it_is_the_providers_doing() {
        assert_eq!(provider_key("Pearl Research"), provider_key("pearl-research/fp8"));
        assert_eq!(provider_key("Particle AI"), "particleai");
        assert_eq!(failed_provider(429, r#"{"error":{"code":429,"metadata":{"provider_name":"Tenstorrent"}}}"#).as_deref(), Some("Tenstorrent"));
        assert_eq!(failed_provider(502, r#"HTTP error: {"error":{"metadata":{"provider_name":"Wafer"}}}"#).as_deref(), Some("Wafer"), "a body with words before the JSON");
        assert_eq!(failed_provider(429, r#"{"error":{"message":"Rate limit"}}"#), None, "the key's own limit");
        assert_eq!(failed_provider(400, r#"{"error":{"metadata":{"provider_name":"Wafer"}}}"#), None, "the request's fault");
        let mut b = Breaker::default();
        b.strike("wafer", 0);
        let order: Vec<String> = ["wafer/us", "tenstorrent/fp8"].iter().map(|s| s.to_string()).collect();
        assert_eq!(b.reorder_by(&order, 1, provider_key), vec!["tenstorrent/fp8", "wafer/us"]);
    }

    #[test]
    fn being_skipped_strikes_only_when_it_keeps_happening() {
        let mut b = Breaker::default();
        assert_eq!(b.skipped("a/x", 0), None);
        assert_eq!(b.skipped("a/x", 60_000), None);
        b.answered("a/x");
        assert_eq!(b.skipped("a/x", 120_000), None, "an answer in between forgets the skips");
        assert_eq!(b.skipped("a/x", 180_000), None);
        assert_eq!(b.skipped("a/x", 240_000), Some(240_000 + 5 * 60_000));
        assert!(b.cooling("a/x", 250_000));
        assert_eq!(b.skipped("b/y", 0), None); assert_eq!(b.skipped("b/y", 11 * 60_000), None); assert_eq!(b.skipped("b/y", 22 * 60_000), None);
        assert!(!b.cooling("b/y", 22 * 60_000), "skips spread over more than 10 minutes do not add up");
    }
}
