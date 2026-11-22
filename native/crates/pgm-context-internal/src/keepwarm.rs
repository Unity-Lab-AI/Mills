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
pub struct Session { pub last_request_ms: u64, pub gaps_ms: Vec<u64>, pub pings_since: u32 }

const MAX_GAPS: usize = 200;

impl Session {
    /// A real request: the pause before it is history now, and the pings start over.
    pub fn on_request(&mut self, at_ms: u64) {
        if self.last_request_ms > 0 && at_ms > self.last_request_ms {
            self.gaps_ms.push(at_ms - self.last_request_ms);
            if self.gaps_ms.len() > MAX_GAPS { self.gaps_ms.remove(0); }
        }
        self.last_request_ms = at_ms; self.pings_since = 0;
    }
    /// A ping went (it counts toward the ceiling; it is not a request: no pause is recorded).
    pub fn on_ping(&mut self) { self.pings_since += 1; }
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
