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
    /// The instance lock file.
    pub fn instance(&self) -> PathBuf { self.f("ai-node.instance") }
    /// Whether a process holds this folder's instance lock right now (an OS lock: a host that ended, however it ended,
    /// holds none).
    /// Only asks: no file is made (a folder no host ever ran in has none, and nobody holds a lock that is not there).
    pub fn instance_held(&self) -> bool { self.instance_state() == Instance::Held }
    /// The instance lock's state: no file, held by a process, or there and free.
    pub fn instance_state(&self) -> Instance {
        let Ok(f) = std::fs::OpenOptions::new().write(true).open(self.instance()) else { return Instance::Missing };
        match f.try_lock() { Ok(()) => { let _ = f.unlock(); Instance::Free } Err(_) => Instance::Held }
    }
    /// The running host's pid, when a host runs in this folder. A host holds the instance lock (5.87.0), so the pid in
    /// ai-node.lock counts only while that lock is held. When the lock can be taken, nothing runs here and ai-node.lock
    /// is a leftover (a crash, a power cut): it is removed. Only a folder with no instance file at all (an older host,
    /// the JavaScript host) falls back to the pid: alive, a host program, and neither this process, its parent (the
    /// supervisor) nor that one's parent (vr-hostw). VibeRoller 5.87.0: a pid alone was trusted, and after a power-off
    /// Windows had often given the old pid to another program at boot (the supervisor itself among them), so the host
    /// waited for it "to end" for ever and never connected until it was restarted by hand.
    pub fn host_pid(&self) -> Option<u32> {
        let pid: Option<u32> = std::fs::read_to_string(self.lock()).ok().and_then(|t| t.trim().parse().ok());
        let me = std::process::id();
        let parent = pgm_platform_internal::proc::parent_pid(me);
        let grandparent = parent.and_then(pgm_platform_internal::proc::parent_pid);
        let ours: Vec<u32> = [Some(me), parent, grandparent].into_iter().flatten().collect();
        let (out, stale) = judge_lock(self.instance_state(), pid, &ours, &|p| pid_alive(p) && is_host_program(p));
        // only the leftover read here (a host that took the lock since has written its own pid)
        if stale && std::fs::read_to_string(self.lock()).ok().and_then(|t| t.trim().parse::<u32>().ok()) == pid { let _ = std::fs::remove_file(self.lock()); }
        out
    }
}

/// The folder's instance lock (ai-node.instance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance { Missing, Held, Free }
/// Which host runs, from the instance lock and the pid in ai-node.lock (pure): (the pid, or 0 when a host holds the lock
/// and its pid is unknown; whether ai-node.lock is a leftover to remove). `ours` = this process and its parents, never a
/// host that runs; `host_alive` = that pid is alive and a host program.
pub fn judge_lock(state: Instance, pid: Option<u32>, ours: &[u32], host_alive: &dyn Fn(u32) -> bool) -> (Option<u32>, bool) {
    match state {
        Instance::Held => (Some(pid.unwrap_or(0)), false),
        Instance::Free => (None, pid.is_some()),
        Instance::Missing => (pid.filter(|p| *p != 0 && !ours.contains(p) && host_alive(*p)), false),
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
    #[test]
    fn a_leftover_lock_is_removed_and_a_held_one_is_trusted() {
        let d = std::env::temp_dir().join(format!("vr-folder-stale-{}", pgm_core_internal::crypto::random_hex(4)));
        std::fs::create_dir_all(&d).unwrap();
        let f = Folder { config: d.join("ai-node.json"), dir: d.clone() };
        // after a power cut: the lock file names a pid (here this very test, alive), nobody holds the instance lock
        std::fs::write(f.instance(), b"").unwrap();
        std::fs::write(f.lock(), std::process::id().to_string()).unwrap();
        assert_eq!(f.instance_state(), Instance::Free);
        assert_eq!(f.host_pid(), None, "a free instance lock: nothing runs, whatever the pid");
        assert!(!f.lock().exists(), "the leftover is removed");
        // a host that runs holds the instance lock: its pid counts
        let held = std::fs::OpenOptions::new().write(true).open(f.instance()).unwrap();
        held.try_lock().unwrap();
        std::fs::write(f.lock(), "4242").unwrap();
        assert_eq!(f.host_pid(), Some(4242));
        assert!(f.lock().exists());
        drop(held);
        assert_eq!(f.host_pid(), None);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn the_supervisor_and_its_parent_are_never_the_host() {
        let alive = |_: u32| true;
        assert_eq!(judge_lock(Instance::Missing, Some(500), &[700, 600, 500], &alive), (None, false), "the pid is our own parent's");
        assert_eq!(judge_lock(Instance::Missing, Some(501), &[700, 600, 500], &alive), (Some(501), false), "an older host without the instance lock");
        assert_eq!(judge_lock(Instance::Missing, Some(501), &[700], &|_| false), (None, false), "dead, or not a host program");
        assert_eq!(judge_lock(Instance::Missing, Some(0), &[], &alive), (None, false));
        assert_eq!(judge_lock(Instance::Free, Some(501), &[], &alive), (None, true), "stale: remove it");
        assert_eq!(judge_lock(Instance::Free, None, &[], &alive), (None, false));
        assert_eq!(judge_lock(Instance::Held, None, &[], &alive), (Some(0), false));
        assert_eq!(judge_lock(Instance::Held, Some(700), &[700], &alive), (Some(700), false), "held: the host itself asks too");
    }
}
