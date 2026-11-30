//! When a person is actually there, and how soon they are likely back (VibeRoller T-450, plans/keep-warm-v2.md; Sponge,
//! 2026-11-30: "the system does not need to know WHAT I am doing … but it should be able to learn and understand when I
//! am actually there … the most common time frames I am gone, and correlate those time frames").
//!
//! - **What it knows:** active moments ([`Active`]: a time, the source that saw it, the local time-zone offset), never
//!   what was done. Sources are names such as `jcode`, `web`, `os`, `media`.
//! - **Absences:** gaps of at least [`MIN_AWAY_MS`] between active moments of any source (present on one is present),
//!   each with when it started, how long it lasted and which source saw the person last.
//! - **The odds of being back** within a horizon, given how long the person has been gone now ([`AwayModel::p_back_within`]):
//!   from the person's own past absences that lasted at least as long, each weighted by how alike it is to now: the hour
//!   of the day it started (circular, ±1.5 h), the same kind of day (weekday or weekend), the same last source, and how
//!   recent it is (30-day half-life). A pause that began at 23:00 is judged by the nights, one at 18:30 by the dinners.
//!
//! Pure functions over plain data: keep-warm uses it, and so can anything else that wants to know (VibeRoller's
//! `/api/activity/forecast`).
use serde::{Deserialize, Serialize};

/// A gap between active moments counts as an absence from this long on.
pub const MIN_AWAY_MS: u64 = 2 * 60_000;
/// Absences older than this are dropped.
pub const KEEP_DAYS: u64 = 90;
/// At most this many absences are kept (the newest).
pub const KEEP_MAX: usize = 5000;
/// The odds need at least this many past absences that lasted as long as the present one.
pub const MIN_SURVIVORS: usize = 5;

/// One active moment: when, which source saw it, and the local time-zone offset (minutes east of UTC: PST is -480).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Active { pub at_ms: u64, pub source: String, pub tz_min: i32 }

/// One absence: when it began (the last active moment before it), how long it lasted, the local offset then, and the
/// source that saw the person last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Absence { pub start_ms: u64, pub dur_ms: u64, pub tz_min: i32, pub source: String }

/// The absences between active moments (in any order, from any sources): every gap of at least `min_away_ms`. The time
/// after the last moment is not an absence yet (it has not ended).
pub fn absences(events: &[Active], min_away_ms: u64) -> Vec<Absence> {
    let mut e: Vec<&Active> = events.iter().filter(|a| a.at_ms > 0).collect();
    e.sort_by_key(|a| a.at_ms);
    e.windows(2).filter_map(|w| {
        let gap = w[1].at_ms - w[0].at_ms;
        (gap >= min_away_ms).then(|| Absence { start_ms: w[0].at_ms, dur_ms: gap, tz_min: w[0].tz_min, source: w[0].source.clone() })
    }).collect()
}

/// Where the present absence stands: when it began, the local offset, and the source that saw the person last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Situation { pub left_at_ms: u64, pub tz_min: i32, pub source: String }

/// A person's absences, and the odds of their return.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AwayModel { pub absences: Vec<Absence> }

fn local_minute(ms: u64, tz_min: i32) -> i64 { (ms / 60_000) as i64 + tz_min as i64 }
/// Minutes into the local day, 0..1440.
fn minute_of_day(ms: u64, tz_min: i32) -> i64 { local_minute(ms, tz_min).rem_euclid(1440) }
/// Saturday or Sunday, locally (1970-01-01 was a Thursday).
fn weekend(ms: u64, tz_min: i32) -> bool { matches!((local_minute(ms, tz_min).div_euclid(1440) + 3).rem_euclid(7), 5 | 6) }

impl AwayModel {
    /// The model over these absences: the newest [`KEEP_MAX`] within [`KEEP_DAYS`] of the newest one.
    pub fn new(mut absences: Vec<Absence>) -> AwayModel {
        absences.sort_by_key(|a| a.start_ms);
        let newest = absences.last().map(|a| a.start_ms).unwrap_or(0);
        absences.retain(|a| newest.saturating_sub(a.start_ms) <= KEEP_DAYS * 86_400_000);
        let n = absences.len();
        if n > KEEP_MAX { absences.drain(..n - KEEP_MAX); }
        AwayModel { absences }
    }

    /// How much a past absence says about the present one: the hour of the day it began (a circular Gaussian, σ 1.5 h,
    /// never below 5 %), the same kind of day (else half), the same last source (else 70 %), and its age (half-life 30 days).
    pub fn weight(&self, a: &Absence, s: &Situation) -> f64 {
        let d = (minute_of_day(a.start_ms, a.tz_min) - minute_of_day(s.left_at_ms, s.tz_min)).abs();
        let hours = d.min(1440 - d) as f64 / 60.0;
        let k_hour = (-0.5 * (hours / 1.5).powi(2)).exp().max(0.05);
        let k_day = if weekend(a.start_ms, a.tz_min) == weekend(s.left_at_ms, s.tz_min) { 1.0 } else { 0.5 };
        let k_src = if s.source.is_empty() || a.source.is_empty() || a.source == s.source { 1.0 } else { 0.7 };
        let age_days = s.left_at_ms.saturating_sub(a.start_ms) as f64 / 86_400_000.0;
        k_hour * k_day * k_src * 0.5f64.powf(age_days / 30.0)
    }

    /// The chance the person is back within `horizon_ms`, having been gone `away_ms` already in situation `s`. None when
    /// fewer than [`MIN_SURVIVORS`] past absences lasted that long (too little is known).
    pub fn p_back_within(&self, s: &Situation, away_ms: u64, horizon_ms: u64) -> Option<f64> {
        let (mut alive, mut back, mut n) = (0.0, 0.0, 0usize);
        for a in self.absences.iter().filter(|a| a.dur_ms > away_ms) {
            let w = self.weight(a, s);
            alive += w; n += 1;
            if a.dur_ms <= away_ms + horizon_ms { back += w; }
        }
        (n >= MIN_SURVIVORS && alive > 0.0).then(|| back / alive)
    }

    /// The same for several horizons at once (a forecast curve).
    pub fn forecast(&self, s: &Situation, away_ms: u64, horizons_ms: &[u64]) -> Vec<Option<f64>> {
        horizons_ms.iter().map(|h| self.p_back_within(s, away_ms, *h)).collect()
    }
}

/// The absences and the last active moment as VibeRoller's `GET /api/activity/away` (and `/__pgm/away`) answers them.
pub fn view(absences: &[Absence], last: Option<&Active>) -> serde_json::Value {
    serde_json::json!({ "absences": absences.iter().map(|a| serde_json::json!({ "startMs": a.start_ms, "durMs": a.dur_ms, "tzMin": a.tz_min, "source": a.source })).collect::<Vec<_>>(),
        "last": last.map(|l| serde_json::json!({ "atMs": l.at_ms, "source": l.source, "tzMin": l.tz_min })), "minAwayMs": MIN_AWAY_MS })
}

/// [`view`] read back (what a client gets from the hub); entries without a start or a length are dropped.
pub fn from_view(v: &serde_json::Value) -> (Vec<Absence>, Option<Active>) {
    let n = |x: &serde_json::Value, k: &str| x[k].as_u64().unwrap_or(0);
    let tz = |x: &serde_json::Value| x["tzMin"].as_i64().unwrap_or(0) as i32;
    let src = |x: &serde_json::Value| x["source"].as_str().unwrap_or("").to_string();
    let abs = v["absences"].as_array().into_iter().flatten().map(|a| Absence { start_ms: n(a, "startMs"), dur_ms: n(a, "durMs"), tz_min: tz(a), source: src(a) }).filter(|a| a.start_ms > 0 && a.dur_ms > 0).collect();
    let last = v["last"].as_object().map(|_| Active { at_ms: n(&v["last"], "atMs"), source: src(&v["last"]), tz_min: tz(&v["last"]) }).filter(|l| l.at_ms > 0);
    (abs, last)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PST: i32 = -480;
    const MIN: u64 = 60_000;
    const HOUR: u64 = 3_600_000;
    /// 2026-11-30 00:00 PST (a Monday).
    const MONDAY: u64 = 1_795_996_800_000 + 8 * HOUR;

    #[test]
    fn absences_are_the_gaps_between_active_moments_of_any_source() {
        let a = |m: u64, src: &str| Active { at_ms: MONDAY + m * MIN, source: src.into(), tz_min: PST };
        let ev = vec![a(0, "jcode"), a(1, "web"), a(10, "web"), a(11, "os"), a(12, "jcode"), a(100, "jcode")];
        let got = absences(&ev, MIN_AWAY_MS);
        assert_eq!(got.iter().map(|x| (x.start_ms, x.dur_ms / MIN, x.source.as_str())).collect::<Vec<_>>(),
            vec![(MONDAY + MIN, 9, "web"), (MONDAY + 12 * MIN, 88, "jcode")], "a one-minute gap is no absence; the last source is kept");
    }

    /// Coffee breaks in the afternoon are short; the pause that begins at 23:00 lasts the night.
    #[test]
    fn the_odds_follow_the_time_of_day_the_pause_began() {
        let mut abs = vec![];
        for day in 0..20u64 {
            let d = MONDAY + day * 24 * HOUR;
            abs.push(Absence { start_ms: d + 15 * HOUR, dur_ms: 6 * MIN, tz_min: PST, source: "jcode".into() }); // 15:00 coffee
            abs.push(Absence { start_ms: d + 23 * HOUR, dur_ms: 8 * HOUR, tz_min: PST, source: "jcode".into() }); // 23:00 bed
        }
        let m = AwayModel::new(abs);
        let now = MONDAY + 21 * 24 * HOUR;
        let afternoon = Situation { left_at_ms: now + 15 * HOUR, tz_min: PST, source: "jcode".into() };
        let night = Situation { left_at_ms: now + 23 * HOUR, tz_min: PST, source: "jcode".into() };
        let p_day = m.p_back_within(&afternoon, 4 * MIN, 5 * MIN).unwrap();
        let p_night = m.p_back_within(&night, 4 * MIN, 5 * MIN).unwrap();
        assert!(p_day > 0.8, "gone 4 minutes at 15:00: back soon ({p_day})");
        assert!(p_night < 0.1, "gone 4 minutes at 23:00: not back soon ({p_night})");
        assert!(m.p_back_within(&night, 7 * HOUR + 30 * MIN, 45 * MIN).unwrap() > 0.8, "but by morning, yes");
        assert_eq!(m.p_back_within(&afternoon, 9 * HOUR, 5 * MIN), None, "no pause ever lasted that long: not known");
    }

    #[test]
    fn recent_and_alike_absences_count_more() {
        let m = AwayModel::default();
        let s = Situation { left_at_ms: MONDAY + 100 * 24 * HOUR + 12 * HOUR, tz_min: PST, source: "web".into() };
        let a = |days_ago: u64, hour: u64, src: &str| Absence { start_ms: s.left_at_ms - days_ago * 24 * HOUR + hour * HOUR - 12 * HOUR, dur_ms: MIN, tz_min: PST, source: src.into() };
        assert!(m.weight(&a(1, 12, "web"), &s) > m.weight(&a(60, 12, "web"), &s));
        assert!(m.weight(&a(7, 12, "web"), &s) > m.weight(&a(7, 18, "web"), &s));
        assert!(m.weight(&a(7, 12, "web"), &s) > m.weight(&a(7, 12, "jcode"), &s));
        assert!(m.weight(&a(7, 12, "web"), &s) > m.weight(&a(6, 12, "web"), &s) * 0.9, "a week ago is the same kind of day");
    }

    #[test]
    fn the_hubs_view_reads_back_as_it_was_written() {
        let abs = vec![Absence { start_ms: MONDAY, dur_ms: 9 * MIN, tz_min: PST, source: "web".into() }];
        let last = Active { at_ms: MONDAY + HOUR, source: "jcode".into(), tz_min: PST };
        assert_eq!(from_view(&view(&abs, Some(&last))), (abs, Some(last)));
        assert_eq!(from_view(&serde_json::json!({ "absences": [{ "startMs": 0, "durMs": 5 }], "last": null })), (vec![], None));
    }

    #[test]
    fn the_model_keeps_ninety_days_and_the_newest_five_thousand() {
        let abs: Vec<Absence> = (0..200u64).map(|d| Absence { start_ms: MONDAY + d * 24 * HOUR, dur_ms: MIN, tz_min: 0, source: String::new() }).collect();
        let m = AwayModel::new(abs);
        assert_eq!(m.absences.len(), 91);
    }
}
