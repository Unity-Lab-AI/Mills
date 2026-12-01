//! vr-data: a VibeRoller hub's data moved to another checkout (the old host PC → the server), exactly as it is: accounts
//! with their password hashes and device locks, chat and its keys, board, notes, rules, pictures, saved sessions,
//! settings. Nothing is reset and no code goes with it (hub laws 1, 2, 8). Windows and Linux; it replaces
//! deploy/pack-data.cmd / pack-data.sh and deploy/restore-data.sh (T-455), which stay as legacy shims that call it.
//!
//!   vr-data pack [<ssh alias>] [--root <folder>] [--out <file>] [--port <n>]
//!       with the hub STOPPED (it refuses while the hub answers on its port): packs the data paths into
//!       viberoller-data-<date>.tar.gz (Linux: the home folder; Windows: the Desktop); with an ssh alias it copies it to
//!       <alias>:/srv/apps/VibeRoller/ with scp
//!   vr-data restore <archive> [--root <folder>] [--unit <systemd user unit> | --no-unit] [--port <n>] [--wait <s>]
//!       as the hub's account (never root): refuses an archive holding anything but hub data and a checkout that already
//!       has accounts; stops the hub's service (default viberoller-hub), unpacks, makes the data group-shared (the team's
//!       accounts share the work area through its group), counts the accounts, checks Unity's chat key, starts the hub
//!       again and checks that it answers. Without a service it refuses while the hub answers and leaves the start to you.
//!   vr-data check <archive>    would restore take it? (every entry that is not data, listed)
//!   vr-data paths              the data paths, one per line
//! The folder is the VibeRoller checkout: --root, else the checkout this program is kept in (native/dist/<target>/), else
//! the current folder (or its parent, from bridge/).
use pgm_dist_internal::datamove::{self, DataSet};
use pgm_platform_internal::launcher;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The hub's data, in deploy/pack-data.sh's order (R795 keeps the two the same).
pub const PATHS: [&str; 30] = [
    "bridge/auth.json", "bridge/state.json", "bridge/work.json", "bridge/work-current.json", "bridge/api-keys.json", "bridge/hub-state.json",
    "bridge/front-sessions.json", "bridge/device-locks.json", "bridge/release-key.json", "bridge/usage.json", "bridge/assistant.json",
    "bridge/providers.json", "bridge/forgejo.json", "bridge/forgejo-users.json", "bridge/server-owners.json", "bridge/ai-hosts.json",
    "bridge/hub-signing.key", "bridge/pgm-server.secret", "bridge/gateway", "bridge/profiles", "bridge/profiles-deleted", "bridge/security",
    "Chat", "Archive", "Board", "Notes", "Rules", "Avatars", "Images", "Api",
];
/// Never packed.
const SKIP: [&str; 2] = [".tmp", ".log"];
/// Made group-shared after a restore (restore-data.sh's chmod list).
const SHARED: [&str; 10] = ["bridge/profiles", "bridge/profiles-deleted", "Chat", "Archive", "Board", "Notes", "Rules", "Avatars", "Images", "Api"];
/// The program on the team's server, for the next step a pack prints.
const ON_SERVER: &str = "/srv/apps/VibeRoller/app/native/dist/x86_64-unknown-linux-gnu/vr-data";
const STATUS: &str = "/api/status";

fn set() -> DataSet { DataSet::new(&PATHS, &SKIP) }
fn arg(args: &[String], k: &str) -> Option<String> { args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned()) }
/// The words that are not flags (or flag values).
fn words(args: &[String]) -> Vec<String> {
    let with_value = ["--root", "--out", "--port", "--unit", "--wait"];
    let mut out = vec![]; let mut skip = false;
    for a in args { if skip { skip = false; continue; } if with_value.contains(&a.as_str()) { skip = true; continue; } if a.starts_with("--") { continue; } out.push(a.clone()); }
    out
}

/// The VibeRoller checkout to work on (see the top of this file).
fn find_root(args: &[String]) -> Result<PathBuf, String> {
    if let Some(r) = arg(args, "--root") { return Ok(std::path::absolute(&r).unwrap_or_else(|_| PathBuf::from(r))); }
    if let Some(d) = launcher::exe_dir().and_then(|d| launcher::checkout_of(&d, "bridge")) { return Ok(d); }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    root_from_cwd(&cwd).ok_or_else(|| format!("Cannot tell which VibeRoller folder this is ({}): run it from the VibeRoller folder, or give --root <folder>.", cwd.display()))
}
fn root_from_cwd(cwd: &Path) -> Option<PathBuf> {
    if cwd.join("bridge").is_dir() { return Some(cwd.to_path_buf()); }
    if cwd.file_name().map(|n| n == "bridge").unwrap_or(false) { return cwd.parent().map(Path::to_path_buf); }
    None
}
/// The hub's port: --port, else bridge/config.local.json, then bridge/config.json, else 7777.
fn port(root: &Path, args: &[String]) -> u16 {
    arg(args, "--port").and_then(|p| p.parse().ok())
        .or_else(|| launcher::port_in(&[root.join("bridge").join("config.local.json"), root.join("bridge").join("config.json")]))
        .unwrap_or(7777)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let w = words(&args);
    let code = match w.first().map(String::as_str) {
        Some("pack") => pack(&args, w.get(1).cloned()),
        Some("restore") => restore(&args, w.get(1).cloned()),
        Some("check") => check(w.get(1).cloned()),
        Some("paths") => { for p in PATHS { println!("{p}"); } 0 }
        Some("version") => { println!("vr-data {}", env!("CARGO_PKG_VERSION")); 0 }
        _ => { println!("vr-data pack [<ssh alias>] [--root <folder>] [--out <file>]      (with the hub stopped)\nvr-data restore <viberoller-data-*.tar.gz> [--root <folder>] [--unit <unit> | --no-unit]\nvr-data check <archive>\nvr-data paths"); if w.is_empty() || args.iter().any(|a| a == "--help" || a == "help") { 0 } else { 2 } }
    };
    std::process::exit(code);
}

/// The default archive: viberoller-data-<yyyymmdd-hhmm>.tar.gz in the home folder (Windows: on the Desktop).
fn default_out() -> PathBuf {
    let home = pgm_platform_internal::folders::home();
    let dir = if cfg!(windows) && home.join("Desktop").is_dir() { home.join("Desktop") } else { home };
    dir.join(format!("viberoller-data-{}.tar.gz", chrono::Local::now().format("%Y%m%d-%H%M")))
}

fn pack(args: &[String], alias: Option<String>) -> i32 {
    let root = match find_root(args) { Ok(r) => r, Err(e) => { println!("{e}"); return 1; } };
    let port = port(&root, args);
    if launcher::answers(port, STATUS, Duration::from_secs(2)).is_ok() { println!("The hub is still running here (it answers on port {port}). Stop it first (close its window, or: vr-run stop), then run this again."); return 1; }
    let out = arg(args, "--out").map(PathBuf::from).unwrap_or_else(default_out);
    let done = match datamove::pack(&root, &set(), &out) { Ok(d) => d, Err(e) => { println!("{e}"); return 1; } };
    println!("Packed: {}", done.paths.join(" "));
    println!("→ {} ({} files)", out.display(), done.files);
    if !done.links_left_out.is_empty() { println!("Left out (links are never data): {}", done.links_left_out.join(", ")); }
    let name = out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let code = match alias {
        Some(a) => {
            println!("Copying to {a}:/srv/apps/VibeRoller/ …");
            let ok = std::process::Command::new(pgm_platform_internal::proc::which("scp").unwrap_or_else(|| "scp".into())).arg(&out).arg(format!("{a}:/srv/apps/VibeRoller/")).status().map(|s| s.success()).unwrap_or(false);
            if ok { println!("Copied. On the server: {ON_SERVER} restore /srv/apps/VibeRoller/{name}"); 0 } else { println!("The copy failed; copy the file to the server by hand."); 1 }
        }
        None => { println!("Copy that file to the server (e.g. scp \"{}\" ovh:/srv/apps/VibeRoller/), then there: {ON_SERVER} restore /srv/apps/VibeRoller/{name}", out.display()); 0 }
    };
    println!("(bridge/config.json, bridge/tunnel.json and the code are not included on purpose.)");
    code
}

/// Every entry of the archive that is not hub data, or why the archive cannot be read.
fn refusal(archive: &Path) -> Result<(), String> {
    let entries = datamove::list(archive)?;
    let bad = datamove::foreign(&entries, &set());
    if !bad.is_empty() { return Err(format!("The archive holds more than hub data (code or unknown folders: {}{}): refusing. Pack it with vr-data pack.", bad.iter().take(5).cloned().collect::<Vec<_>>().join(", "), if bad.len() > 5 { format!(" and {} more", bad.len() - 5) } else { String::new() })); }
    if !entries.iter().any(|e| e.kind == datamove::Kind::File) { return Err("The archive holds no hub data: refusing. Pack it with vr-data pack.".into()); }
    Ok(())
}

fn check(archive: Option<String>) -> i32 {
    let Some(a) = archive.map(PathBuf::from).filter(|a| a.is_file()) else { println!("Usage: vr-data check <viberoller-data-*.tar.gz>"); return 1 };
    match refusal(&a) { Ok(()) => { println!("{}: only hub data; vr-data restore takes it.", a.display()); 0 } Err(e) => { println!("{e}"); 1 } }
}

/// Accounts with a password file: bridge/auth.json (the default account) and bridge/profiles/<name>/auth.json.
fn accounts(root: &Path) -> usize {
    let b = root.join("bridge");
    usize::from(b.join("auth.json").is_file()) + std::fs::read_dir(b.join("profiles")).map(|rd| rd.flatten().filter(|e| e.path().join("auth.json").is_file()).count()).unwrap_or(0)
}

fn is_root() -> bool {
    #[cfg(unix)]
    { unsafe { libc::geteuid() == 0 } }
    #[cfg(not(unix))]
    { false }
}

fn systemctl(a: &[&str]) -> (bool, String) { pgm_platform_internal::proc::run("systemctl", a) }

fn restore(args: &[String], archive: Option<String>) -> i32 {
    if is_root() { println!("Run as the hub's account, not root."); return 1; }
    let Some(archive) = archive.map(PathBuf::from).filter(|a| a.is_file()) else { println!("Usage: vr-data restore <viberoller-data-*.tar.gz>"); return 1 };
    let root = match find_root(args) { Ok(r) => r, Err(e) => { println!("{e}"); return 1; } };
    if !root.join("bridge").is_dir() { println!("{} is not the live checkout: run deploy/setup-server.sh first.", root.display()); return 1; }
    if let Err(e) = refusal(&archive) { println!("{e}"); return 1; }
    let (auth, profiles) = (root.join("bridge").join("auth.json"), root.join("bridge").join("profiles"));
    if auth.exists() || profiles.is_dir() {
        println!("This checkout already has account data. Refusing to overwrite it. Move it away first if that is what you want:");
        println!("  {} {} {}", if cfg!(windows) { "dir" } else { "ls -la" }, profiles.display(), auth.display());
        return 1;
    }
    let port = port(&root, args);
    // the hub's systemd user service, when this machine has one (the server); --no-unit: the hub is started by hand
    let unit = if args.iter().any(|a| a == "--no-unit") || cfg!(windows) { None } else {
        let name = arg(args, "--unit").unwrap_or_else(|| "viberoller-hub".into());
        if systemctl(&["--user", "cat", &name]).0 { Some(name) } else { None }
    };
    match &unit {
        Some(u) => { let _ = systemctl(&["--user", "stop", u]); }
        None => if launcher::answers(port, STATUS, Duration::from_secs(2)).is_ok() { println!("The hub is still running here (it answers on port {port}). Stop it first (vr-run stop), then run this again."); return 1; },
    }
    let files = match datamove::unpack(&archive, &root, &set()) {
        Ok(n) => n,
        Err(e) => { println!("{e}"); if let Some(u) = &unit { let _ = systemctl(&["--user", "start", u]); } return 1; }
    };
    for d in SHARED { datamove::share_with_group(&root.join(d)); }
    #[cfg(unix)]
    if let Ok(rd) = std::fs::read_dir(root.join("bridge")) {
        use std::os::unix::fs::PermissionsExt;
        for e in rd.flatten() { let p = e.path(); if p.is_file() && p.extension().map(|x| x == "json").unwrap_or(false) { let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o660)); } }
    }
    println!("unpacked {files} files into {}", root.display());
    println!("accounts with a password file: {}", accounts(&root));
    println!("{}", if root.join("Chat").join("agent-key.json").is_file() { "Unity's chat key: present".to_string() } else { "Unity's chat key: MISSING (Chat/agent-key.json): Unity could not read the chat; check the archive".to_string() });
    match &unit {
        Some(u) => {
            let _ = systemctl(&["--user", "start", u]);
            let wait = arg(args, "--wait").and_then(|s| s.parse().ok()).unwrap_or(30u64);
            match launcher::wait_answers(port, STATUS, Duration::from_secs(wait)) {
                Ok(()) => println!("the hub is up with the data"),
                Err(why) => { println!("the hub did not answer ({why}): journalctl --user -u {u} -n 50"); return 1; }
            }
        }
        None => println!("Start the hub now (vr-run start, or the service that runs it): it serves this data."),
    }
    println!("Now sign in at the public address with every account (a right password from a new device answers 'locked to another device': that proves it without touching the lock).");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> { v.iter().map(|x| x.to_string()).collect() }
    #[test]
    fn the_data_list_is_the_one_the_old_scripts_had() {
        let deploy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../deploy");
        let pack = std::fs::read_to_string(deploy.join("pack-data.sh")).unwrap();
        let list = pack.split("for p in ").nth(1).and_then(|r| r.split("; do").next()).unwrap();
        assert_eq!(list.split_whitespace().collect::<Vec<_>>(), PATHS.to_vec(), "deploy/pack-data.sh");
        let cmd = std::fs::read_to_string(deploy.join("pack-data.cmd")).unwrap();
        for p in PATHS { assert!(cmd.contains(&p.replace('/', "\\")), "pack-data.cmd has {p}"); }
        let restore = std::fs::read_to_string(deploy.join("restore-data.sh")).unwrap();
        for d in SHARED { assert!(restore.contains(&format!("\"$APP/{d}\"")), "restore-data.sh makes {d} group-shared"); }
    }
    #[test]
    fn flags_and_words() {
        let a = s(&["restore", "--root", "/x", "data.tar.gz", "--no-unit", "--wait", "3"]);
        assert_eq!(words(&a), s(&["restore", "data.tar.gz"]));
        assert_eq!(arg(&a, "--wait").as_deref(), Some("3"));
        assert_eq!(words(&s(&["pack", "ovh", "--out", "o.tgz"])), s(&["pack", "ovh"]));
    }
    #[test]
    fn the_checkout_is_found_from_the_folder_or_its_bridge() {
        let d = std::env::temp_dir().join(format!("vr-data-root-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bridge")).unwrap();
        assert_eq!(root_from_cwd(&d), Some(d.clone()));
        assert_eq!(root_from_cwd(&d.join("bridge")), Some(d.clone()));
        assert_eq!(root_from_cwd(&std::env::temp_dir().join("nowhere-vr-data")), None);
        std::fs::write(d.join("bridge").join("config.json"), "{\"port\": 7790}").unwrap();
        assert_eq!(port(&d, &[]), 7790);
        std::fs::write(d.join("bridge").join("config.local.json"), "{\"port\": 7791}").unwrap();
        assert_eq!(port(&d, &[]), 7791, "config.local.json first");
        assert_eq!(port(&d, &s(&["--port", "8000"])), 8000);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn accounts_are_counted_like_the_script() {
        let d = std::env::temp_dir().join(format!("vr-data-acc-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bridge/profiles/a")).unwrap(); std::fs::create_dir_all(d.join("bridge/profiles/b")).unwrap();
        assert_eq!(accounts(&d), 0);
        std::fs::write(d.join("bridge/auth.json"), "{}").unwrap(); std::fs::write(d.join("bridge/profiles/a/auth.json"), "{}").unwrap();
        assert_eq!(accounts(&d), 2, "b has no password file");
        let _ = std::fs::remove_dir_all(&d);
    }
}
