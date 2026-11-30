//! Keep-warm (VibeRoller T-403, phase 3 of plans/pgm-cache-proxy.md): whether to ping a session's cached prefix before
//! the provider drops it, and when. One ping (the session's latest request again, answered with one token) reads the
//! prefix at αr and keeps it one more TTL; it saves a rewrite (αw − αr) only when a real request comes in that time. So:
//! - ping only while the chance of a next request within one more TTL is above αr / (αw − αr) (8.7 % for Anthropic's
//!   5 minutes), the chance learned from the session's own pauses ([`crate::cachestats::arrival_odds`]);
//! - never more than `max_pings` per pause (the write-up's N < αw / αr ceiling: 12), and never past `max_warm_ms` of
//!   idle (Sponge, 2026-11-22: keep-warm is for short pauses, about 15 minutes; a longer one lets the cache go), never
//!   past a daily budget;
//! - only the latest request of a session (the deepest warm branch: an older branch is a prefix of it, so it stays
//!   warm too), and only where the policy is on: off on a subscription login until the window weights say a cached
//!   read is cheap there ([`crate::cachestats::window_weights`]), on for API keys and OpenRouter.
use crate::cachestats::{arrival_odds, Rates};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub enabled: bool,
    pub ttl_ms: u64,
    pub max_pings: u32,
    /// How long after its last request a session is kept warm at most (15 minutes: two pings on a 5-minute cache).
    pub max_warm_ms: u64,
    /// Pings a day, over every session (a hard stop on spend).
    pub daily_pings: u32,
    /// How long before the expiry a ping goes (network and queueing take seconds).
    pub lead_ms: u64,
    /// Pauses a session must have shown before its odds are trusted.
    pub min_history: usize,
}
impl Default for Policy {
    fn default() -> Policy { Policy { enabled: false, ttl_ms: 300_000, max_pings: 12, max_warm_ms: 900_000, daily_pings: 500, lead_ms: 20_000, min_history: 5 } }
}

/// What keep-warm knows of one session: when its latest request was, the pauses it has shown, the pings since.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session { pub last_request_ms: u64, pub gaps_ms: Vec<u64>, pub pings_since: u32,
    /// T-450: when the latest ping went (0: none this pause); the cache's life runs from the last touch.
    pub last_ping_ms: u64 }

const MAX_GAPS: usize = 200;

impl Session {
    /// A real request: the pause before it is history now, and the pings start over.
    pub fn on_request(&mut self, at_ms: u64) {
        if self.last_request_ms > 0 && at_ms > self.last_request_ms {
            self.gaps_ms.push(at_ms - self.last_request_ms);
            if self.gaps_ms.len() > MAX_GAPS { self.gaps_ms.remove(0); }
        }
        self.last_request_ms = at_ms; self.pings_since = 0; self.last_ping_ms = 0;
    }
    /// A ping went (it counts toward the ceiling; it is not a request: no pause is recorded).
    pub fn on_ping(&mut self) { self.pings_since += 1; }
    /// A ping went at `at_ms` (T-450: the cache's life runs from it).
    pub fn pinged(&mut self, at_ms: u64) { self.pings_since += 1; self.last_ping_ms = at_ms; }
    /// When the cache was last touched: the latest request or ping.
    pub fn last_touch_ms(&self) -> u64 { self.last_request_ms.max(self.last_ping_ms) }
}

/// What keep-warm weighs for one pause, in US dollars (T-450, plans/keep-warm-v2.md).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Money {
    /// One ping: the session's prefix at the serving endpoint's cache-read price (plus its one output token).
    pub ping_usd: f64,
    /// What a cold start costs if the cache is gone when the person is back: the prefix at its input (or write) price
    /// instead of the cache-read price.
    pub restart_usd: f64,
    /// The most one pause may spend on pings (Sponge, 2026-11-30: about 5 cents).
    pub cap_usd: f64,
}
/// The per-pause cap when none is set.
pub const PAUSE_CAP_USD: f64 = 0.05;
/// A cache that lives at least this long needs no ping for a pause: it outlives it, or the pause is a night anyway.
pub const OUTLIVES_MS: u64 = 4 * 3_600_000;

/// The money rule (T-450): whether and when to ping a session's cache in this pause.
/// - The cache lives `life` from its last touch (learned per endpoint, [`crate::cachelife`]; unknown: `p.ttl_ms`); the
///   next ping goes just before that runs out. A cache known to live [`OUTLIVES_MS`] or more is never pinged.
/// - It goes only while the chance of the person being back before the ping's extension ends, times the restart it
///   would save, beats the ping: `back(away_ms, life_ms)` (the away model, [`crate::away`]), else the session's own
///   pauses.
/// - Never past `m.cap_usd` spent in this pause (`spent_usd`), the daily ping budget, or `p.max_pings` (an outer ceiling).
pub fn decide_money(s: &Session, life: crate::cachelife::Life, back: &dyn Fn(u64, u64) -> Option<f64>, m: &Money, spent_usd: f64, p: &Policy, pings_today: u32) -> Decision {
    use crate::cachelife::Life;
    if !p.enabled { return Decision::Stop("keep-warm is off here"); }
    if s.last_request_ms == 0 { return Decision::Stop("no request yet"); }
    let ttl = match life { Life::Known(t) => t, Life::AtLeast(t) => t.max(p.ttl_ms), Life::Unknown => p.ttl_ms }.max(60_000);
    if ttl >= OUTLIVES_MS { return Decision::Stop("this endpoint keeps its cache longer than a pause: no ping needed"); }
    if m.restart_usd <= m.ping_usd { return Decision::Stop("a ping costs as much as starting over: nothing to save"); }
    if s.pings_since >= p.max_pings { return Decision::Stop("the ceiling of pings for one pause"); }
    if pings_today >= p.daily_pings { return Decision::Stop("today's ping budget is spent"); }
    if spent_usd + m.ping_usd > m.cap_usd + 1e-9 { return Decision::Stop("this pause's keep-warm budget is spent"); }
    let at = s.last_touch_ms() + ttl - p.lead_ms.min(ttl / 2);
    let away = at.saturating_sub(s.last_request_ms);
    let odds = back(away, ttl).or_else(|| {
        // no away model yet: the session's own pauses, the share of those longer than `away` that ended within `ttl`
        let longer: Vec<u64> = s.gaps_ms.iter().copied().filter(|g| *g > away).collect();
        (s.gaps_ms.len() >= p.min_history && !longer.is_empty()).then(|| longer.iter().filter(|g| **g <= away + ttl).count() as f64 / longer.len() as f64)
            .or_else(|| (s.gaps_ms.len() >= p.min_history).then_some(0.0))
    });
    let Some(odds) = odds else { return Decision::Stop("too little is known of these pauses to tell") };
    if odds * m.restart_usd <= m.ping_usd { return Decision::Stop("coming back in time is not likely enough to pay"); }
    Decision::PingAt(at)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Send the ping at this time (now or later).
    PingAt(u64),
    /// No ping for this pause, and why (shown in the proxy's status).
    Stop(&'static str),
}

/// The next ping of a session's current pause, or why there is none. `pings_today` = pings sent today over all sessions.
pub fn decide(s: &Session, rates: &Rates, p: &Policy, pings_today: u32) -> Decision {
    if !p.enabled { return Decision::Stop("keep-warm is off here"); }
    if s.last_request_ms == 0 { return Decision::Stop("no request yet"); }
    let Some(threshold) = rates.ping_threshold() else { return Decision::Stop("a cached read costs as much as a write: nothing to save") };
    let k = s.pings_since + 1;
    if k > crate::cachestats::warm_pings(p.max_warm_ms, p.ttl_ms, p.max_pings) {
        return Decision::Stop(if k > p.max_pings { "the ceiling of pings for one pause" } else { "kept warm as long as it may be: the cache goes after this pause" });
    }
    if pings_today >= p.daily_pings { return Decision::Stop("today's ping budget is spent"); }
    if s.gaps_ms.len() < p.min_history { return Decision::Stop("too few pauses seen to tell"); }
    let odds = arrival_odds(&s.gaps_ms, p.ttl_ms, k);
    if odds.get(k as usize - 1).copied().unwrap_or(0.0) <= threshold { return Decision::Stop("a next request is not likely enough to pay"); }
    Decision::PingAt(s.last_request_ms + k as u64 * p.ttl_ms - p.lead_ms.min(p.ttl_ms / 2))
}

/// The ping for a request: the same request (so the same prefix: tools, system, messages), answered with one token, not
/// streamed. Anthropic Messages and OpenAI-style chat (OpenRouter) alike; `session_id` and the cache markers stay.
pub fn ping_body(request: &Value) -> Value {
    let mut b = request.clone();
    if let Some(o) = b.as_object_mut() {
        o.insert("max_tokens".into(), json!(1));
        o.insert("stream".into(), json!(false));
        o.remove("max_completion_tokens"); o.remove("stream_options");
        // thinking would spend tokens before the one token of the answer
        o.remove("thinking"); o.remove("reasoning");
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Policy { Policy { enabled: true, ..Policy::default() } }
    fn claude() -> Rates { Rates::for_model("claude-opus-5-5") }
    fn session(gaps_s: &[u64]) -> Session {
        let mut s = Session::default(); let mut t = 1_000_000;
        s.on_request(t); for g in gaps_s { t += g * 1000; s.on_request(t); }
        s
    }

    #[test]
    fn it_is_off_unless_turned_on_and_never_without_history() {
        let s = session(&[400, 420, 380, 450, 500, 390]);
        assert_eq!(decide(&s, &claude(), &Policy::default(), 0), Decision::Stop("keep-warm is off here"));
        assert_eq!(decide(&session(&[400, 400]), &claude(), &on(), 0), Decision::Stop("too few pauses seen to tell"));
    }

    #[test]
    fn a_person_who_comes_back_after_six_minutes_gets_one_ping_just_before_the_expiry() {
        let s = session(&[400, 420, 380, 450, 500, 390]);
        assert_eq!(decide(&s, &claude(), &on(), 0), Decision::PingAt(s.last_request_ms + 300_000 - 20_000));
        let mut after = s.clone(); after.on_ping();
        assert_eq!(decide(&after, &claude(), &on(), 0), Decision::Stop("a next request is not likely enough to pay"), "nobody came back after 10 minutes: no second ping");
    }

    /// Sponge 2026-11-22: keep-warm is for short pauses (about 15 minutes), not forever
    #[test]
    fn a_pause_is_kept_warm_fifteen_minutes_at_most() {
        // back after 6–7 minutes half the time, after 11–12 the other half: a ping at 5 and one at 10 minutes both pay
        let s = session(&[400, 700, 420, 750, 380, 720]);
        assert!(matches!(decide(&s, &claude(), &on(), 0), Decision::PingAt(_)));
        let mut one = s.clone(); one.on_ping();
        assert_eq!(decide(&one, &claude(), &on(), 0), Decision::PingAt(s.last_request_ms + 600_000 - 20_000));
        let mut two = one.clone(); two.on_ping();
        assert_eq!(decide(&two, &claude(), &on(), 0), Decision::Stop("kept warm as long as it may be: the cache goes after this pause"), "15 minutes reached");
        let hour = Policy { max_warm_ms: 3_600_000, ..on() };
        assert_eq!(decide(&two, &claude(), &hour, 0), Decision::Stop("a next request is not likely enough to pay"), "with an hour allowed, the odds decide");
    }

    #[test]
    fn long_pauses_get_no_ping_and_the_ceiling_and_the_budget_hold() {
        let s = session(&[4000, 5000, 7200, 3600, 9000, 6000]);
        assert_eq!(decide(&s, &claude(), &on(), 0), Decision::Stop("a next request is not likely enough to pay"));
        let busy = session(&[400, 420, 380, 450, 500, 390]);
        assert_eq!(decide(&busy, &claude(), &on(), 500), Decision::Stop("today's ping budget is spent"));
        let mut capped = busy.clone(); for _ in 0..12 { capped.on_ping(); }
        assert_eq!(decide(&capped, &claude(), &on(), 0), Decision::Stop("the ceiling of pings for one pause"));
        assert_eq!(decide(&busy, &Rates { write: 1.0, read: 1.0, output: 1.0 }, &on(), 0), Decision::Stop("a cached read costs as much as a write: nothing to save"));
    }

    /// T-450: priced in money. Pearl / Tenstorrent with 200k cached: a ping ~0.05¢, a restart ~1¢.
    const PEARL: Money = Money { ping_usd: 0.0005, restart_usd: 0.0103, cap_usd: PAUSE_CAP_USD };

    #[test]
    fn a_likely_return_is_kept_warm_ping_after_ping_until_the_odds_or_the_budget_say_stop() {
        use crate::cachelife::Life;
        let s = session(&[400, 420, 380, 450, 500, 390]);
        let likely = |_: u64, _: u64| Some(0.5);
        let mut cur = s.clone();
        let mut pings = 0;
        let mut spent = 0.0;
        while let Decision::PingAt(at) = decide_money(&cur, Life::Known(300_000), &likely, &PEARL, spent, &on_money(), 0) {
            assert_eq!(at, cur.last_touch_ms() + 300_000 - 20_000, "just before the learned life runs out");
            cur.pinged(at); pings += 1; spent += PEARL.ping_usd;
        }
        assert_eq!(pings, 100, "5 cents at 0.05 cent a ping");
        assert_eq!(decide_money(&cur, Life::Known(300_000), &likely, &PEARL, spent, &on_money(), 0), Decision::Stop("this pause's keep-warm budget is spent"));
        let unlikely = |_: u64, _: u64| Some(0.02);
        assert_eq!(decide_money(&s, Life::Known(300_000), &unlikely, &PEARL, 0.0, &on_money(), 0), Decision::Stop("coming back in time is not likely enough to pay"), "2% × 1¢ < 0.05¢");
    }

    #[test]
    fn the_learned_life_times_the_ping_and_a_long_lived_cache_needs_none() {
        use crate::cachelife::Life;
        let s = session(&[400, 420, 380, 450, 500, 390]);
        let likely = |_: u64, _: u64| Some(0.9);
        assert_eq!(decide_money(&s, Life::Known(120_000), &likely, &PEARL, 0.0, &on_money(), 0), Decision::PingAt(s.last_request_ms + 120_000 - 20_000));
        assert_eq!(decide_money(&s, Life::AtLeast(5 * 3_600_000), &likely, &PEARL, 0.0, &on_money(), 0), Decision::Stop("this endpoint keeps its cache longer than a pause: no ping needed"));
        assert_eq!(decide_money(&s, Life::AtLeast(20 * 60_000), &likely, &PEARL, 0.0, &on_money(), 0), Decision::PingAt(s.last_request_ms + 20 * 60_000 - 20_000), "seen alive at 20 minutes: no ping before");
        let dear = Money { ping_usd: 0.02, restart_usd: 0.015, cap_usd: 0.05 };
        assert_eq!(decide_money(&s, Life::Known(300_000), &likely, &dear, 0.0, &on_money(), 0), Decision::Stop("a ping costs as much as starting over: nothing to save"));
    }

    #[test]
    fn without_an_away_model_the_sessions_own_pauses_decide() {
        use crate::cachelife::Life;
        let none = |_: u64, _: u64| None;
        let back_at_six = session(&[400, 420, 380, 450, 500, 390]);
        assert!(matches!(decide_money(&back_at_six, Life::Unknown, &none, &PEARL, 0.0, &on_money(), 0), Decision::PingAt(_)));
        let nights = session(&[4000, 5000, 7200, 3600, 9000, 6000]);
        assert_eq!(decide_money(&nights, Life::Unknown, &none, &PEARL, 0.0, &on_money(), 0), Decision::Stop("coming back in time is not likely enough to pay"));
        assert_eq!(decide_money(&session(&[400]), Life::Unknown, &none, &PEARL, 0.0, &on_money(), 0), Decision::Stop("too little is known of these pauses to tell"));
    }

    fn on_money() -> Policy { Policy { enabled: true, max_pings: 1000, ..Policy::default() } }

    #[test]
    fn a_request_starts_the_pings_over_and_records_its_pause() {
        let mut s = session(&[400]); s.on_ping(); s.on_ping();
        let before = s.last_request_ms; s.on_request(before + 30_000);
        assert_eq!((s.pings_since, s.gaps_ms.last().copied()), (0, Some(30_000)));
    }

    #[test]
    fn the_ping_is_the_same_request_answered_with_one_token() {
        let req = json!({ "model": "m", "system": [{ "type": "text", "text": "laws", "cache_control": { "type": "ephemeral" } }], "messages": [{ "role": "user", "content": "hi" }], "max_tokens": 32000, "stream": true, "thinking": { "type": "enabled" }, "session_id": "pgm-1" });
        let p = ping_body(&req);
        assert_eq!((p["max_tokens"].clone(), p["stream"].clone()), (json!(1), json!(false)));
        assert!(p.get("thinking").is_none());
        assert_eq!((p["system"].clone(), p["messages"].clone(), p["session_id"].clone()), (req["system"].clone(), req["messages"].clone(), req["session_id"].clone()), "the prefix is the same bytes");
    }
}
