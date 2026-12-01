//! The stamp a hub appends to PGM Setup when someone downloads it: which hub, which single-use install code and which
//! product, so a double-click needs no address and no sign-in. ELF and PE programs ignore data after their last section,
//! so the stamped file still runs as it is.
//!
//! Layout at the very end of the file: `<program> <json> <u32 little-endian length of json> <MAGIC>`, the JSON being
//! `{"hub": "...", "code": "...", "product": "..."}`. A file is stamped at most once ([`stamp`] takes an old stamp off
//! first), and [`strip`] gives the program without it (what PGM Setup keeps of itself: the code never stays on disk).
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The last 16 bytes of a stamped file.
pub const MAGIC: &[u8; 16] = b"PGM-SETUP-STAMP1";
/// The JSON is never longer than this.
pub const MAX_JSON: usize = 4096;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp { pub hub: String, pub code: String, pub product: String }
// never the code in a log line or a panic message
impl std::fmt::Debug for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Stamp {{ hub: {:?}, product: {:?}, code: <hidden> }}", self.hub, self.product) }
}
impl Stamp {
    /// A hub address, a 48-hex code and a known product: anything else is not a stamp of ours.
    pub fn valid(&self) -> bool {
        (self.hub.starts_with("https://") || self.hub.starts_with("http://")) && self.hub.len() <= 300 && !self.hub.chars().any(|c| c.is_whitespace() || c.is_control())
            && self.code.len() == 48 && self.code.bytes().all(|b| b.is_ascii_hexdigit())
            && super::Product::from_id(&self.product).is_some()
    }
}

/// The program with this stamp at its end (an earlier stamp taken off first).
pub fn stamp(program: &[u8], s: &Stamp) -> Vec<u8> {
    let body = strip(program);
    let json = serde_json::to_vec(s).unwrap_or_default();
    let mut out = Vec::with_capacity(body.len() + json.len() + 20);
    out.extend_from_slice(body);
    out.extend_from_slice(&json);
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(MAGIC);
    out
}
/// Where the stamp starts (the JSON's first byte), when the bytes end with one.
fn start_of(tail: &[u8]) -> Option<usize> {
    let n = tail.len();
    if n < 20 || &tail[n - 16..] != MAGIC { return None; }
    let len = u32::from_le_bytes(tail[n - 20..n - 16].try_into().ok()?) as usize;
    if len == 0 || len > MAX_JSON || len + 20 > n { return None; }
    Some(n - 20 - len)
}
/// The stamp at the end of these bytes, if there is a valid one.
pub fn read(bytes: &[u8]) -> Option<Stamp> {
    let at = start_of(bytes)?;
    let s: Stamp = serde_json::from_slice(&bytes[at..bytes.len() - 20]).ok()?;
    s.valid().then_some(s)
}
/// The bytes without a stamp (as they are when there is none).
pub fn strip(bytes: &[u8]) -> &[u8] { match start_of(bytes) { Some(at) => &bytes[..at], None => bytes } }
/// The stamp at the end of a file (reads only its last few KB).
pub fn read_file(path: &Path) -> Option<Stamp> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let take = len.min((MAX_JSON + 20) as u64);
    f.seek(SeekFrom::Start(len - take)).ok()?;
    let mut tail = Vec::with_capacity(take as usize);
    f.take(take).read_to_end(&mut tail).ok()?;
    read(&tail)
}
/// This running program's own stamp.
pub fn read_self() -> Option<Stamp> { read_file(&std::env::current_exe().ok()?) }

#[cfg(test)]
mod tests {
    use super::*;
    fn s() -> Stamp { Stamp { hub: "https://hub.example:7777".into(), code: "ab".repeat(24), product: "jcode-pgm".into() } }
    #[test]
    fn a_stamp_round_trips_and_leaves_the_program_as_it_was() {
        let prog: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let st = stamp(&prog, &s());
        assert_eq!(read(&st), Some(s()));
        assert_eq!(strip(&st), &prog[..]);
        assert_eq!(read(&prog), None, "an unstamped program has none");
        assert_eq!(strip(&prog), &prog[..]);
        // stamped again: one stamp, the newest
        let s2 = Stamp { product: "ai-host".into(), ..s() };
        let again = stamp(&st, &s2);
        assert_eq!(read(&again), Some(s2.clone()));
        assert_eq!(again.len(), st.len() - 2, "\"ai-host\" is 2 bytes shorter than \"jcode-pgm\"");
        assert_eq!(strip(&again), &prog[..]);
        // from a file, reading only its end
        let f = std::env::temp_dir().join(format!("pgm-trailer-{}", pgm_core_internal::crypto::random_hex(4)));
        std::fs::write(&f, &again).unwrap();
        assert_eq!(read_file(&f), Some(s2));
        let _ = std::fs::remove_file(&f);
    }
    #[test]
    fn junk_and_bad_stamps_are_no_stamps() {
        let prog = b"\x7fELF program".to_vec();
        let mut bad = stamp(&prog, &Stamp { code: "zz".repeat(24), ..s() });
        assert_eq!(read(&bad), None, "a code that is not hex");
        bad = stamp(&prog, &Stamp { product: "rm -rf".into(), ..s() });
        assert_eq!(read(&bad), None, "an unknown product");
        bad = stamp(&prog, &Stamp { hub: "file:///etc".into(), ..s() });
        assert_eq!(read(&bad), None, "not a web address");
        let mut long = prog.clone(); long.extend_from_slice(&(u32::MAX).to_le_bytes()); long.extend_from_slice(MAGIC);
        assert_eq!(read(&long), None); assert_eq!(strip(&long), &long[..]);
        assert_eq!(read(MAGIC), None);
        assert!(!format!("{:?}", s()).contains(&"ab".repeat(24)), "the code never shows in Debug");
    }
}
