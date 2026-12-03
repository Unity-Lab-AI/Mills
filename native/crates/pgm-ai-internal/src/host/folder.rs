//! The host folder and the files in it: the same names the JavaScript host (bridge/ai-node.js) and its control app
//! (bridge/vr-host.js) use, so the Rust host can take the place of the JavaScript one in an existing folder, and either
//! control app works with either host.
//!   ai-node.json         the settings (holds the token: private)
//!   ai-node.status.json  the running host's live status, rewritten within a second of every change
//!   ai-node.lock         the running host's pid (one host per folder)
//!   ai-node.instance     held locked (an OS file lock) by the running host: the OS lets go of it when that process ends,
//!                        a crash or a power-off too, so a leftover pid can never keep a host from starting (5.87.0)
//!   ai-node.log          what it did (the service and the background start write it)
//!   ai-host.off          paused (the knife)
//!   .stop-now / .restart-now   "now" or "quiet": requests from the control app, picked up within 2 s
//!   .update-now          look for an update now
//!   .update-trial.json / .update-bad   an update on trial / one that was put back
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Folder { pub dir: PathBuf, pub config: PathBuf }
impl Folder {
    /// The folder: --config's folder, else VR_HOST_DIR, else the program's own folder.
    pub fn find(config: Option<&str>) -> Folder {
        if let Some(c) = config { let config = std::path::absolute(c).unwrap_or_else(|_| PathBuf::from(c)); let dir = config.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")); return Folder { dir, config }; }
        let dir = std::env::var_os("VR_HOST_DIR").map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)))
            .unwrap_or_else(|| PathBuf::from("."));
        Folder { config: dir.join("ai-node.json"), dir }
    }
    pub fn f(&self, name: &str) -> PathBuf { self.dir.join(name) }
    pub fn status(&self) -> PathBuf { self.f("ai-node.status.json") }
    pub fn lock(&self) -> PathBuf { self.f("ai-node.lock") }
    pub fn log(&self) -> PathBuf { self.f("ai-node.log") }
    pub fn off(&self) -> PathBuf { self.f("ai-host.off") }
    pub fn stop_now(&self) -> PathBuf { self.f(".stop-now") }
    pub fn restart_now(&self) -> PathBuf { self.f(".restart-now") }
    pub fn update_now(&self) -> PathBuf { self.f(".update-now") }
    pub fn trial(&self) -> PathBuf { self.f(".update-trial.json") }
    pub fn bad(&self) -> PathBuf { self.f(".update-bad") }
    pub fn sandbox(&self) -> PathBuf { self.dir.join("..").join("Api").join("sandbox") }
    pub fn read_json(&self, p: &Path) -> Option<Value> { std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()) }
    pub fn status_json(&self) -> Value { self.read_json(&self.status()).unwrap_or_else(|| json!({})) }
    /// The pid in the lock file, if that process is alive.
    pub fn instance(&self) -> PathBuf { self.f("ai-node.instance") }
    /// Whether a process holds this folder's instance lock right now (an OS lock: a host that ended, however it ended,
    /// holds none).
    /// Only asks: no file is made (a folder no host ever ran in has none, and nobody holds a lock that is not there).
    pub fn instance_held(&self) -> bool {
        let Ok(f) = std::fs::OpenOptions::new().write(true).open(self.instance()) else { return false };
        match f.try_lock() { Ok(()) => { let _ = f.unlock(); false } Err(_) => true }
    }
    /// The running host's pid, when a host runs in this folder. A host holds the instance lock (5.87.0); one older than
    /// that holds none, so its pid counts only while that pid is still a host program. VibeRoller 5.87.0: a pid alone was
    /// trusted, and after a power-off Windows had often given the old pid to another program at boot, so the host waited
    /// for that program "to end" for ever and never connected until it was restarted by hand.
    pub fn host_pid(&self) -> Option<u32> {
        let pid: Option<u32> = std::fs::read_to_string(self.lock()).ok().and_then(|t| t.trim().parse().ok());
        if self.instance_held() { return Some(pid.unwrap_or(0)); }
        let pid = pid.filter(|p| *p != 0)?;
        (pid_alive(pid) && is_host_program(pid)).then_some(pid)
    }
}

/// Is that process still there? (pgm-platform-internal since 5.0.0)
pub use pgm_platform_internal::proc::pid_alive;

/// Whether a live pid runs a host program (the native vr-host / vr-hostw, or node for the JavaScript host). When the
/// program cannot be told (macOS), a live pid counts, as it always did.
pub fn is_host_program(pid: u32) -> bool {
    match pgm_platform_internal::proc::pid_image(pid) {
        Some(n) => n.starts_with("vr-host") || n.starts_with("node"),
        None => cfg!(target_os = "macos"),
    }
}

/// One line in the log: "HH:MM:SS [ai-host] …" to stdout (the service / background start send stdout to ai-node.log).
pub fn log(msg: impl AsRef<str>) {
    let t = pgm_core_internal::now_ms() / 1000;
    let (h, m, s) = ((t / 3600) % 24, (t / 60) % 60, t % 60);
    println!("{h:02}:{m:02}:{s:02} [ai-host] {}", msg.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asking_whether_a_host_runs_leaves_no_file_behind() {
        // proving ground 2026-12-02: `vr-host stop --now` (PGM Setup's uninstall) and `vr-host --version` made
        // ai-node.instance in a folder no host had ever run in, so the uninstall left the folder behind
        let d = std::env::temp_dir().join(format!("vr-folder-probe-{}", pgm_core_internal::crypto::random_hex(4)));
        std::fs::create_dir_all(&d).unwrap();
        let f = Folder { config: d.join("ai-node.json"), dir: d.clone() };
        assert!(!f.instance_held() && f.host_pid().is_none());
        assert!(!f.instance().exists(), "a question about the lock does not make the lock file");
        // a host that ran (its file is there, nobody holds it): still not running, the file stays as it was
        std::fs::write(f.instance(), b"").unwrap();
        assert!(!f.instance_held());
        let _ = std::fs::remove_dir_all(&d);
    }
}
