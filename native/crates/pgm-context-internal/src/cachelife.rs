//! How long each endpoint's prompt cache really lives (VibeRoller T-450, plans/keep-warm-v2.md). OpenRouter does not
//! say (2026-11-30: its endpoints answer only `supports_implicit_caching`), and backends differ: DeepSeek's own keeps a
//! prompt on disk for hours, others drop it when memory runs short. So it is learned.
//!
//! Every request and every keep-warm ping is a [`Touch`]: its provider and model, how long since the session last touched
//! that cache, and whether the cache was still there (most of the prompt read from it: [`hit`]). A ping is the cleanest
//! probe: it carries no new content, so a miss means the cache died before it.
//!
//! [`learn`] puts the touches of one provider and model in time bins and reads off the [`Life`]:
//! - `Known(ms)`: alive up to `ms`, mostly gone after: pings go just before it;
//! - `AtLeast(ms)`: never seen gone yet, alive at the longest gap seen: no ping is needed before `ms`;
//! - `Unknown`: too few touches: keep-warm assumes its own default (5 minutes).
use serde::{Deserialize, Serialize};

/// One touch of a cached prefix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Touch { pub at_ms: u64, pub provider: String, pub model: String, pub gap_ms: u64, pub hit: bool, pub ping: bool }

/// What is known of a cache's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life { Unknown, AtLeast(u64), Known(u64) }

/// The bins' upper edges, minutes.
pub const BINS_MIN: [u64; 22] = [1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 30, 45, 60, 90, 120, 180, 240, 360, 480, 720, 1440];
/// A bin counts from this many touches on.
pub const MIN_TOUCHES: usize = 3;

/// Whether a request found its prefix cached: at least half of its prompt read from the cache (a new turn adds a little
/// at the end; a lost cache reads nothing or next to nothing).
pub fn hit(prompt_tokens: u64, cache_read: u64) -> bool { prompt_tokens > 0 && cache_read * 2 >= prompt_tokens }

/// The cache life of `provider`'s `model` from these touches (others are ignored). Providers match by
/// [`crate::costroute::provider_key`].
pub fn learn(touches: &[Touch], provider: &str, model: &str) -> Life {
    let key = crate::costroute::provider_key(provider);
    let mut bins = [(0usize, 0usize); BINS_MIN.len()]; // (touches, hits)
    for t in touches.iter().filter(|t| t.gap_ms > 0 && crate::costroute::provider_key(&t.provider) == key && t.model == model) {
        let i = BINS_MIN.iter().position(|e| t.gap_ms <= e * 60_000).unwrap_or(BINS_MIN.len() - 1);
        bins[i].0 += 1;
        if t.hit { bins[i].1 += 1; }
    }
    let mut alive = 0u64;
    for (i, (n, h)) in bins.iter().enumerate() {
        if *n < MIN_TOUCHES { continue; }
        let rate = *h as f64 / *n as f64;
        if rate >= 0.7 { alive = BINS_MIN[i] * 60_000; continue; }
        // mostly gone in this bin: it lived up to the last bin it was mostly alive in, else to this bin's start
        let start = if i == 0 { 0 } else { BINS_MIN[i - 1] * 60_000 };
        return Life::Known(if alive > 0 { alive } else { start.max(60_000) });
    }
    if alive > 0 { Life::AtLeast(alive) } else { Life::Unknown }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIN: u64 = 60_000;
    fn t(provider: &str, gap_min: u64, hit: bool) -> Touch { Touch { at_ms: 1, provider: provider.into(), model: "m".into(), gap_ms: gap_min * MIN, hit, ping: false } }

    #[test]
    fn a_five_minute_cache_is_learned_as_known_and_a_long_one_as_at_least() {
        let mut v = vec![];
        for _ in 0..4 { v.push(t("Pearl Research", 2, true)); v.push(t("Pearl Research", 5, true)); v.push(t("Pearl Research", 8, false)); v.push(t("Pearl Research", 30, false)); }
        for _ in 0..4 { v.push(t("DeepSeek", 5, true)); v.push(t("DeepSeek", 60, true)); v.push(t("DeepSeek", 200, true)); }
        assert_eq!(learn(&v, "pearl-research/fp8", "m"), Life::Known(5 * MIN));
        assert_eq!(learn(&v, "DeepSeek", "m"), Life::AtLeast(240 * MIN), "never seen gone: alive at least up to the longest bin seen");
        assert_eq!(learn(&v, "Tenstorrent", "m"), Life::Unknown);
        assert_eq!(learn(&v, "DeepSeek", "other"), Life::Unknown, "per model too");
    }

    #[test]
    fn too_few_touches_in_a_bin_say_nothing_and_a_hit_is_most_of_the_prompt_read() {
        let v = vec![t("A", 3, true), t("A", 3, true), t("A", 20, false)];
        assert_eq!(learn(&v, "A", "m"), Life::Unknown);
        assert!(hit(200_000, 196_000) && !hit(200_000, 1_000) && !hit(0, 0));
    }
}
