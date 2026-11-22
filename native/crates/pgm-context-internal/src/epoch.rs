//! Cache-aware compaction (VibeRoller T-405, phase 4 of plans/pgm-cache-proxy.md). Compacting a conversation rewrites
//! its prefix: the summary is a new prefix, written at αw. It pays only when the turns still to come read the shorter
//! prefix often enough: with τ = compacted size / current size and M turns to come,
//! `M·αr·L > αw·τ·L + M·αr·τ·L`, i.e. `M > αw·τ / (αr·(1 − τ))` (about 5.4 turns for Anthropic at τ = 0.3). Below that,
//! the conversation goes on append-only, reading its long cached prefix, until it must compact (the window's hard limit).
//! M comes from how long this person's sessions have run ([`remaining_turns`]); a compacted summary starts a new epoch,
//! with a cache breakpoint at its end, so the next turns read it from the cache.
use crate::cachestats::Rates;

/// When a compaction is worth it at all, and when it must happen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Below this share of the window nothing is compacted (jcode's old trigger: 0.8).
    pub soft: f64,
    /// At or above this share it compacts whatever the cost (the next turns would not fit).
    pub hard: f64,
    /// What compaction leaves of the context (the summary's share; jcode's summaries: about 0.3).
    pub tau: f64,
}
impl Default for Limits { fn default() -> Limits { Limits { soft: 0.8, hard: 0.95, tau: 0.3 } } }

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Not near the window: nothing to decide.
    NotYet,
    /// Compact now (it pays, or it must: `forced`).
    Compact { forced: bool },
    /// Near the window, but compacting would cost more than it saves: go on reading the cached prefix.
    Defer { turns_to_pay: f64, expected: f64 },
}

/// The turns a compaction needs to come after it to pay: αw·τ / (αr·(1 − τ)).
pub fn turns_to_pay(rates: &Rates, tau: f64) -> f64 {
    if tau >= 1.0 || rates.read <= 0.0 { return f64::INFINITY; }
    rates.write * tau / (rates.read * (1.0 - tau))
}

/// The expected turns still to come in a session that has had `so_far`, from the lengths (in turns) of earlier sessions:
/// how many more the sessions that got this far went on for, on average. With fewer than 3 such sessions, `so_far`
/// itself (a session tends to go on about as long again as it has run).
pub fn remaining_turns(lengths: &[u64], so_far: u64) -> f64 {
    let longer: Vec<u64> = lengths.iter().copied().filter(|l| *l > so_far).collect();
    if longer.len() < 3 { return so_far as f64; }
    longer.iter().map(|l| (l - so_far) as f64).sum::<f64>() / longer.len() as f64
}

/// Whether to compact a context of `used` tokens in a window of `window`, `expected` turns still to come.
pub fn decide(used: u64, window: u64, expected: f64, rates: &Rates, l: &Limits) -> Decision {
    if window == 0 { return Decision::NotYet; }
    let share = used as f64 / window as f64;
    if share >= l.hard { return Decision::Compact { forced: true }; }
    if share < l.soft { return Decision::NotYet; }
    let need = turns_to_pay(rates, l.tau);
    if expected > need { Decision::Compact { forced: false } } else { Decision::Defer { turns_to_pay: need, expected } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude() -> Rates { Rates::for_model("claude-opus-5-5") }

    #[test]
    fn the_break_even_is_the_plans_five_and_a_half_turns_for_anthropic() {
        assert!((turns_to_pay(&claude(), 0.3) - 1.25 * 0.3 / (0.1 * 0.7)).abs() < 1e-12);
        assert!((turns_to_pay(&claude(), 0.3) - 5.357).abs() < 0.001);
        assert_eq!(turns_to_pay(&claude(), 1.0), f64::INFINITY, "a compaction that keeps everything never pays");
        // no write penalty (OpenAI-style): it pays much sooner
        assert!(turns_to_pay(&Rates::for_model("gpt-5"), 0.3) < 1.0);
    }

    #[test]
    fn near_the_window_it_compacts_only_when_enough_turns_are_likely_to_follow() {
        let l = Limits::default();
        assert_eq!(decide(100_000, 200_000, 50.0, &claude(), &l), Decision::NotYet);
        assert_eq!(decide(170_000, 200_000, 20.0, &claude(), &l), Decision::Compact { forced: false });
        assert!(matches!(decide(170_000, 200_000, 3.0, &claude(), &l), Decision::Defer { .. }), "3 turns to come: reading the long cached prefix is cheaper");
        assert_eq!(decide(192_000, 200_000, 1.0, &claude(), &l), Decision::Compact { forced: true }, "at the hard limit it must");
        assert_eq!(decide(1, 0, 1.0, &claude(), &l), Decision::NotYet);
    }

    #[test]
    fn the_turns_to_come_are_learned_from_earlier_sessions() {
        assert_eq!(remaining_turns(&[10, 40, 60, 100], 30), (10.0 + 30.0 + 70.0) / 3.0);
        assert_eq!(remaining_turns(&[10, 40], 30), 30.0, "too few sessions that got this far: as long again");
        assert_eq!(remaining_turns(&[], 12), 12.0);
    }
}
