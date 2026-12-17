//! A person's active minutes, from every place they work, for the away model (T-450, plans/keep-warm-v2.md): when they
//! are actually there, never what they do.
//!
//! - `POST /api/activity` `{ events: [{ atMs, source }], tzMin }` (or `{ source, tzMin }` for "now"): the page sends one a
//!   minute while there is input or a video plays on it (`web`, `desktop`); Jcode PGM sends its own minutes (`jcode`,
//!   `os`, `media`) in batches. Kept per person in `<account>/activity/minutes.jsonl`, one line per minute and source,
//!   90 days.
//! - `GET /api/activity/away`: the person's absences (gaps of 2 minutes or more over all sources) and their last active
//!   moment: what a client builds its away model from.
//! - `GET /api/activity/forecast?horizonsMin=5,15,60`: the odds they are back within each horizon, from now.
//! - The Jcode PGM Server asks `/__pgm/away?user=` for the person whose session it keeps warm.
//!
//! Only the person themself (or the server for its own requests) reads them: never another person, not even an admin.
use pgm_context_internal::away::{self, Active, Absence, AwayModel, Situation};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// At most this many events in one call.
pub const BATCH_MAX: usize = 2000;
/// Events older than this are refused (a batch that waited a week is history the model no longer weighs much).
pub const MAX_AGE_MS: u64 = 7 * 86_400_000;

fn file(dir: &Path) -> PathBuf { dir.join("activity").join("minutes.jsonl") }

/// A source name: 1 to 16 of a-z, 0-9 and -.
pub fn source_ok(s: &str) -> bool { !s.is_empty() && s.len() <= 16 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') }

/// The newest minute written per (person dir, source): a page that sends twice in a minute writes once.
static LAST: LazyLock<Mutex<HashMap<(PathBuf, String), u64>>> = LazyLock::new(Default::default);

/// When each person was last seen at their keyboard, in memory (T-528): the page sends `/api/activity` while there is
/// input (a mouse move, a key, a touch, a wheel, a video playing), so this is "the person is here now" at minute
/// granularity, and the attention ladder of a Work run is what reads it. Not kept on disk: a hub restart means nobody
/// is known to be here, and every run then asks before it lets go of its work.
static SEEN: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);

/// Notes that `user` was at their keyboard at `at` (ms since the epoch).
pub fn mark_seen(user: &str, at: u64) {
    if user.is_empty() || at == 0 { return; }
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(user.to_string(), at);
}

/// When `user` was last seen here, or 0 when this hub has not seen them since it started.
pub fn seen_at(user: &str) -> u64 { SEEN.lock().unwrap_or_else(|e| e.into_inner()).get(user).copied().unwrap_or(0) }

/// Notes a body's events for the person whose account dir is `dir`, at `now_ms`. Returns how many minutes were written.
pub fn note(dir: &Path, b: &Value, now_ms: u64) -> Result<usize, String> {
    let tz = b["tzMin"].as_i64().filter(|t| (-14 * 60..=14 * 60).contains(t)).unwrap_or(0) as i32;
    let events: Vec<(u64, String)> = match b["events"].as_array() {
        Some(a) if a.len() > BATCH_MAX => return Err(format!("at most {BATCH_MAX} events a call")),
        Some(a) => a.iter().map(|e| (e["atMs"].as_u64().unwrap_or(0), e["source"].as_str().unwrap_or("").to_string())).collect(),
        None => vec![(now_ms, b["source"].as_str().unwrap_or("").to_string())],
    };
    let mut lines = String::new();
    let mut n = 0;
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        for (at, src) in events {
            if !source_ok(&src) || at == 0 || at > now_ms + 60_000 || now_ms.saturating_sub(at) > MAX_AGE_MS { continue; }
            let minute = at / 60_000 * 60_000;
            let k = (dir.to_path_buf(), src.clone());
            if last.get(&k) == Some(&minute) { continue; }
            last.insert(k, minute);
            let a = Active { at_ms: minute, source: src, tz_min: tz };
            lines.push_str(&serde_json::to_string(&a).unwrap_or_default());
            lines.push('\n');
            n += 1;
        }
    }
    if n == 0 { return Ok(0); }
    let f = file(dir);
    if let Some(p) = f.parent() { let _ = std::fs::create_dir_all(p); }
    let mut h = std::fs::OpenOptions::new().create(true).append(true).open(&f).map_err(|e| e.to_string())?;
    h.write_all(lines.as_bytes()).map_err(|e| e.to_string())?;
    Ok(n)
}

/// The person's active minutes of the last 90 days (a file older lines are pruned from, now and then).
pub fn minutes(dir: &Path, now_ms: u64) -> Vec<Active> {
    let f = file(dir);
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    let since = now_ms.saturating_sub(away::KEEP_DAYS * 86_400_000);
    let all: Vec<Active> = text.lines().filter_map(|l| serde_json::from_str::<Active>(l).ok()).collect();
    let kept: Vec<Active> = all.iter().filter(|a| a.at_ms >= since).cloned().collect();
    // more than a tenth too old: write the file again without them
    if kept.len() + kept.len() / 10 < all.len() {
        let tmp = f.with_extension("jsonl.tmp");
        let body: String = kept.iter().map(|a| format!("{}\n", serde_json::to_string(a).unwrap_or_default())).collect();
        if std::fs::write(&tmp, body).is_ok() { let _ = std::fs::rename(&tmp, &f); }
    }
    kept
}

/// The person's absences and their last active moment.
pub fn away_of(dir: &Path, now_ms: u64) -> (Vec<Absence>, Option<Active>) {
    let mut m = minutes(dir, now_ms);
    m.sort_by_key(|a| a.at_ms);
    let last = m.last().cloned();
    (away::absences(&m, away::MIN_AWAY_MS), last)
}

/// `GET /api/activity/away` (and `/__pgm/away`): the absences and the last active moment, as clients read them.
pub fn away_view(dir: &Path, now_ms: u64) -> Value {
    let (abs, last) = away_of(dir, now_ms);
    away::view(&abs, last.as_ref())
}

/// `GET /api/activity/forecast`: how long the person has been away now, and the odds they are back within each horizon.
pub fn forecast(dir: &Path, now_ms: u64, horizons_min: &[u64]) -> Value {
    let (abs, last) = away_of(dir, now_ms);
    let Some(last) = last else { return json!({ "awayMs": Value::Null, "back": [] }) };
    let away_ms = now_ms.saturating_sub(last.at_ms);
    let m = AwayModel::new(abs);
    let s = Situation { left_at_ms: last.at_ms, tz_min: last.tz_min, source: last.source.clone() };
    let back: Vec<Value> = horizons_min.iter().map(|h| json!({ "horizonMin": h, "p": m.p_back_within(&s, away_ms, h * 60_000) })).collect();
    json!({ "awayMs": away_ms, "absencesKnown": m.absences.len(), "back": back })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A scratch folder of its own, removed when dropped.
    struct Tmp(PathBuf);
    impl Tmp { fn path(&self) -> &Path { &self.0 } }
    impl Drop for Tmp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    fn tmp() -> Tmp { let d = std::env::temp_dir().join(format!("vr-activity-{}", pgm_core_internal::crypto::random_hex(6))); std::fs::create_dir_all(&d).unwrap(); Tmp(d) }

    #[test]
    fn minutes_are_kept_once_per_source_and_the_absences_come_back() {
        let d = tmp();
        let t0 = 1_796_000_000_000u64;
        assert_eq!(note(d.path(), &json!({ "source": "web", "tzMin": -480 }), t0).unwrap(), 1);
        assert_eq!(note(d.path(), &json!({ "source": "web", "tzMin": -480 }), t0 + 5_000).unwrap(), 0, "the same minute twice");
        let batch = json!({ "tzMin": -480, "events": [{ "atMs": t0 + 60_000, "source": "jcode" }, { "atMs": t0 + 20 * 60_000, "source": "jcode" },
            { "atMs": t0, "source": "Bad Source!" }, { "atMs": t0 - 30 * 86_400_000, "source": "jcode" }, { "atMs": t0 + 3_600_000, "source": "os" }] });
        assert_eq!(note(d.path(), &batch, t0 + 21 * 60_000).unwrap(), 2, "a bad source, a month-old and a future event are dropped");
        let v = away_view(d.path(), t0 + 21 * 60_000);
        assert_eq!(v["absences"].as_array().unwrap().len(), 1);
        assert_eq!((v["absences"][0]["durMs"].as_u64(), v["absences"][0]["source"].as_str()), (Some(19 * 60_000), Some("jcode")));
        assert_eq!(v["last"]["source"], "jcode");
        assert!(note(d.path(), &json!({ "events": vec![json!({}); BATCH_MAX + 1] }), t0).is_err());
    }

    #[test]
    fn the_forecast_says_how_long_and_how_likely() {
        let d = tmp();
        let t0 = 1_795_999_980_000u64; // on a minute: the store keeps minutes
        // twenty short breaks of 6 minutes, then away 3 minutes now
        let mut ev = vec![];
        for i in 0..20u64 { ev.push(json!({ "atMs": t0 + i * 20 * 60_000, "source": "jcode" })); ev.push(json!({ "atMs": t0 + i * 20 * 60_000 + 6 * 60_000, "source": "jcode" })); }
        let now = t0 + 19 * 20 * 60_000 + 6 * 60_000 + 3 * 60_000;
        note(d.path(), &json!({ "tzMin": 0, "events": ev }), now).unwrap();
        let f = forecast(d.path(), now, &[5, 60]);
        assert_eq!(f["awayMs"], 3 * 60_000);
        assert!(f["back"][1]["p"].as_f64().unwrap() > 0.9, "{f}");
    }
}
