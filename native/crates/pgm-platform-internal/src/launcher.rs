//! A program that serves on a local port, started, found and stopped the same way on Windows and Linux (what a
//! launcher script did with `curl`, `sed` and a window to close):
//! - [`answers`]: does something answer `GET <path>` with 200 on 127.0.0.1:<port> within a time? (std only, no HTTP crate)
//! - [`port_in`]: the first `"port": <n>` in a list of settings files (the files a launcher script read with sed)
//! - [`PidFile`]: the launcher's own pid, written while it runs; [`PidFile::running`] reads it back only while that
//!   process is still the same program (a pid in a file says nothing after a reboot)
//! - [`stop`]: asks a process to stop (SIGTERM / taskkill of its tree) and waits until it is gone
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `GET <path>` on 127.0.0.1:<port>: Ok(()) when it answers 200 within `timeout`, else why not (in words).
pub fn answers(port: u16, path: &str, timeout: Duration) -> Result<(), String> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + timeout;
    let mut s = std::net::TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("nothing answers on port {port} ({e})"))?;
    let left = || deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    let _ = s.set_write_timeout(Some(left()));
    s.write_all(format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").as_bytes()).map_err(|e| format!("send: {e}"))?;
    let _ = s.set_read_timeout(Some(left()));
    let mut head = [0u8; 64];
    let mut got = 0;
    while got < 12 {
        match s.read(&mut head[got..]) { Ok(0) => break, Ok(n) => got += n, Err(e) => return Err(format!("no answer within {} s ({e})", timeout.as_secs())) }
    }
    let text = String::from_utf8_lossy(&head[..got]);
    match text.split_whitespace().nth(1) { Some("200") => Ok(()), Some(c) => Err(format!("it answered {c}")), None => Err("it answered nothing".into()) }
}
/// Waits up to `within` for [`answers`] to say Ok (asking every half second).
pub fn wait_answers(port: u16, path: &str, within: Duration) -> Result<(), String> {
    let end = Instant::now() + within;
    loop {
        let r = answers(port, path, Duration::from_secs(2));
        if r.is_ok() || Instant::now() >= end { return r; }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The first `"port": <number>` in these files, in order (a missing or unreadable file is skipped).
pub fn port_in(files: &[PathBuf]) -> Option<u16> {
    files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).find_map(|t| port_of(&t))
}
fn port_of(text: &str) -> Option<u16> {
    let mut rest = text;
    while let Some(i) = rest.find("\"port\"") {
        let after = rest[i + 6..].trim_start();
        if let Some(v) = after.strip_prefix(':') {
            let digits: String = v.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(p) = digits.parse() { return Some(p); }
        }
        rest = &rest[i + 6..];
    }
    None
}

/// A launcher's pid file: `{pid} {program file name}` while it runs.
pub struct PidFile { pub path: PathBuf }
impl PidFile {
    pub fn new(path: impl Into<PathBuf>) -> PidFile { PidFile { path: path.into() } }
    /// Writes this process's pid (and its program's name, so a reused pid is not mistaken for it).
    pub fn write_mine(&self) -> std::io::Result<()> {
        let name = std::env::current_exe().ok().and_then(|e| e.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase())).unwrap_or_default();
        std::fs::write(&self.path, format!("{} {name}\n", std::process::id()))
    }
    /// The pid in the file while that process is alive and (where it can be read) still runs the same program.
    pub fn running(&self) -> Option<u32> {
        let t = std::fs::read_to_string(&self.path).ok()?;
        let mut w = t.split_whitespace();
        let pid: u32 = w.next()?.parse().ok()?;
        let name = w.next().unwrap_or("");
        if !crate::proc::pid_alive(pid) { return None; }
        match crate::proc::pid_image(pid) { Some(img) if !name.is_empty() && img != name => None, _ => Some(pid) }
    }
    /// Removes the file when it still names this process (a newer launcher's file is left alone).
    pub fn remove_mine(&self) {
        let mine = std::fs::read_to_string(&self.path).ok().and_then(|t| t.split_whitespace().next().and_then(|p| p.parse::<u32>().ok())) == Some(std::process::id());
        if mine { let _ = std::fs::remove_file(&self.path); }
    }
}

/// Asks the process to stop (Unix: SIGTERM, which a launcher passes on; Windows: taskkill of it and its children) and
/// waits up to `within` until it is gone. True when it is gone.
pub fn stop(pid: u32, within: Duration) -> bool {
    crate::proc::kill_pid(pid);
    let end = Instant::now() + within;
    while Instant::now() < end {
        if !crate::proc::pid_alive(pid) { return true; }
        std::thread::sleep(Duration::from_millis(200));
    }
    !crate::proc::pid_alive(pid)
}

/// The checkout a program file is kept in: the folder itself or one of its 3 parents (a build kept at
/// `<checkout>/native/dist/<target>/`), the first that holds `marker` (e.g. `bridge`). None when none does.
pub fn checkout_of(dir: &Path, marker: &str) -> Option<PathBuf> { dir.ancestors().take(4).find(|d| d.join(marker).is_dir()).map(Path::to_path_buf) }
/// The folder this program's file is in (None when it cannot be told).
pub fn exe_dir() -> Option<PathBuf> { std::env::current_exe().ok().map(|e| real(&e)).and_then(|e| e.parent().map(Path::to_path_buf)) }
/// A path made absolute with `.` and `..` worked out, for handing to other programs and to people: Linux resolves links
/// too (canonicalize); Windows does it by the text only, because canonicalize gives `\\?\C:\…` paths that `cmd`, Node
/// and the Run key do not take.
pub fn real(p: &Path) -> PathBuf {
    if !cfg!(windows) { if let Ok(c) = std::fs::canonicalize(p) { return c; } }
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c { std::path::Component::CurDir => {}, std::path::Component::ParentDir => { out.pop(); }, other => out.push(other.as_os_str()) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_port_the_way_the_scripts_did() {
        assert_eq!(port_of("{\n  \"name\": \"x\",\n  \"port\": 7778,\n}"), Some(7778));
        assert_eq!(port_of("{\"port\":7777}"), Some(7777));
        assert_eq!(port_of("{\"portal\": 1, \"port\" : 81}"), Some(81));
        assert_eq!(port_of("{\"port\": \"x\"}"), None);
        let d = std::env::temp_dir().join(format!("pgm-launcher-port-{}", std::process::id())); let _ = std::fs::create_dir_all(&d);
        std::fs::write(d.join("b.json"), "{\"port\": 9001}").unwrap();
        assert_eq!(port_in(&[d.join("missing.json"), d.join("b.json")]), Some(9001), "a missing file is skipped");
        assert_eq!(port_in(&[d.join("missing.json")]), None);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_kept_build_finds_its_checkout() {
        let d = std::env::temp_dir().join(format!("pgm-launcher-co-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let dist = d.join("native").join("dist").join("x86_64-unknown-linux-gnu"); std::fs::create_dir_all(&dist).unwrap();
        assert_eq!(checkout_of(&dist, "bridge"), None, "no bridge anywhere");
        std::fs::create_dir_all(d.join("bridge")).unwrap();
        assert_eq!(checkout_of(&dist, "bridge"), Some(d.clone()));
        assert_eq!(checkout_of(&d, "bridge"), Some(d.clone()), "the checkout itself");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn real_paths_have_no_dots() {
        let d = std::env::temp_dir().join(format!("pgm-launcher-real-{}", std::process::id())); std::fs::create_dir_all(d.join("a").join("b")).unwrap();
        let r = real(&d.join("a").join("b").join("..").join("."));
        assert_eq!(r, real(&d.join("a")));
        assert!(!r.display().to_string().starts_with(r"\\?\"), "no verbatim prefix");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_local_server_answers_and_a_closed_port_does_not() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            for code in ["200 OK", "503 Busy"] {
                let (mut c, _) = l.accept().unwrap();
                let mut b = [0u8; 256]; let _ = c.read(&mut b);
                let _ = c.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes());
            }
        });
        assert_eq!(answers(port, "/api/status", Duration::from_secs(3)), Ok(()));
        assert_eq!(answers(port, "/api/status", Duration::from_secs(3)), Err("it answered 503".into()));
        t.join().unwrap();
        // a closed port: 1 (only root may bind below 1024, so nothing a test run starts can answer there; a port bound and let
        // go again was taken by a scratch hub of the nightly's suite in between, 2026-12-05)
        let e = answers(1, "/api/status", Duration::from_secs(1)).unwrap_err();
        assert!(e.starts_with("nothing answers on port 1"), "{e}");
    }
    #[test]
    fn a_pid_file_names_a_live_launcher_only() {
        let d = std::env::temp_dir().join(format!("pgm-launcher-pid-{}", std::process::id())); let _ = std::fs::create_dir_all(&d);
        let f = PidFile::new(d.join("x.pid"));
        assert_eq!(f.running(), None, "no file");
        f.write_mine().unwrap();
        assert_eq!(f.running(), Some(std::process::id()));
        std::fs::write(&f.path, format!("{} some-other-program\n", std::process::id())).unwrap();
        if cfg!(target_os = "linux") { assert_eq!(f.running(), None, "the pid runs another program now"); }
        std::fs::write(&f.path, "99999999 x\n").unwrap();
        assert_eq!(f.running(), None, "a dead pid");
        f.remove_mine(); assert!(f.path.exists(), "not mine: left");
        f.write_mine().unwrap(); f.remove_mine(); assert!(!f.path.exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
