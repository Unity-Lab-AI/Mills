//! The hub's launcher on a PC (T-455), what bridge/start.bat / start.sh and bridge/autostart-windows.cmd did, as one
//! native program on Windows and Linux:
//!
//!   vr-run start [--root <bridge>] [--port <p>] [--background] [--wait <s>]
//!       checks Node.js and Claude Code, asks for the first password on the first run (no bridge/auth.json; it goes to
//!       set-password.js, as before), then runs the hub: from the kept Rust builds when this checkout has them
//!       (native/dist/<target>/current: the supervisor in this same process, with its fallbacks), else the JavaScript
//!       supervisor bridge/run.js. In the foreground it runs until Ctrl+C (or `vr-run stop`); --background starts it
//!       detached (output in bridge/vr-run.log) and waits until the hub answers.
//!   vr-run stop [--root <bridge>]       stops the launcher that runs from this folder and everything it started
//!   vr-run status [--root <bridge>] [--json]   is it running, does it answer on its port (exit 0 = answers, 3 = not)
//!   vr-run autostart [on | off]         start it by itself: Windows at sign-in (a minimized window), Linux a systemd user
//!                                       service; `off` (or `remove`) undoes it
//!
//! The bridge folder: --root, else the checkout this program is kept in (native/dist/<target>/ → ../../../bridge), else
//! the current folder (bridge/ itself or the checkout). While it runs, bridge/.vr-run.pid names it.
use pgm_platform_internal::launcher::{self, PidFile};
use pgm_platform_internal::proc::which;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STATUS: &str = "/api/status";
const TARGET: &str = env!("VR_TARGET");

fn arg(args: &[String], k: &str) -> Option<String> { args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned()) }
fn has(args: &[String], k: &str) -> bool { args.iter().any(|a| a == k) }

/// The bridge folder this launcher works on.
pub fn find_bridge(args: &[String]) -> Result<PathBuf, String> {
    if let Some(r) = arg(args, "--root") { let p = PathBuf::from(&r); return Ok(std::fs::canonicalize(&p).unwrap_or(p)); }
    if let Some(c) = launcher::exe_dir().and_then(|d| launcher::checkout_of(&d, "bridge")) { return Ok(c.join("bridge")); }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    bridge_from(&cwd).ok_or_else(|| format!("Cannot tell which VibeRoller folder to run ({}): run it from the VibeRoller folder or its bridge folder, or give --root <bridge folder>.", cwd.display()))
}
fn bridge_from(cwd: &Path) -> Option<PathBuf> {
    if cwd.join("run.js").is_file() || cwd.join("server.js").is_file() { return Some(cwd.to_path_buf()); }
    let b = cwd.join("bridge");
    if b.join("run.js").is_file() || b.join("server.js").is_file() { return Some(b); }
    None
}
/// The kept Rust builds for this checkout: this program's own folder when it is one (it has `current`), else
/// <checkout>/native/dist/<target>/ when that has `current`. None = run bridge/run.js.
pub fn builds_for(bridge: &Path, exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(d) = exe_dir.filter(|d| d.join("current").is_file()) { return Some(d.to_path_buf()); }
    let d = bridge.parent()?.join("native").join("dist").join(TARGET);
    if d.join("current").is_file() { Some(d) } else { None }
}
fn pid_file(bridge: &Path) -> PidFile { PidFile::new(bridge.join(".vr-run.pid")) }

/// The hub's port: --port, else what the hub itself reads (common.js loadProfile, through node), else the settings
/// files, else 7777.
fn port(bridge: &Path, args: &[String], node: Option<&Path>) -> u16 {
    if let Some(p) = arg(args, "--port").and_then(|p| p.parse().ok()) { return p; }
    if let Some(n) = node {
        let o = pgm_platform_internal::proc::std_command(&n.display().to_string()).args(["-e", "console.log(require('./common').loadProfile('').config.port)"]).current_dir(bridge).stdin(std::process::Stdio::null()).output();
        if let Some(p) = o.ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()) { return p; }
    }
    launcher::port_in(&[bridge.join("config.local.json"), bridge.join("config.json")]).unwrap_or(7777)
}

pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("start") => start(args),
        Some("stop") => stop(args),
        Some("status") => status(args),
        Some("autostart") => autostart(args),
        _ => 2,
    }
}

fn start(args: &[String]) -> i32 {
    // the PATH an autostart recorded (a systemd user service starts with a short one)
    if let Some(p) = arg(args, "--path") { std::env::set_var("PATH", p); }
    let bridge = match find_bridge(args) { Ok(b) => b, Err(e) => { println!("{e}"); return 1; } };
    let Some(node) = which("node") else { println!("Node.js is required: https://nodejs.org"); return 1 };
    if which("claude").is_none() { println!("Claude Code is required: npm install -g @anthropic-ai/claude-code"); return 1; }
    let pidf = pid_file(&bridge);
    if let Some(pid) = pidf.running() { println!("VibeRoller already runs from {} (pid {pid}): vr-run status, vr-run stop.", bridge.display()); return 2; }
    let port = port(&bridge, args, Some(&node));
    if launcher::answers(port, STATUS, Duration::from_secs(2)).is_ok() { println!("Something already answers on port {port} (another hub, or a service that runs it): vr-run status."); return 2; }
    if !bridge.join("auth.json").is_file() {
        print!("First run: enter the VibeRoller password for the \"mills\" account: ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let mut pw = String::new();
        let _ = std::io::stdin().read_line(&mut pw);
        let pw = pw.trim_end_matches(['\r', '\n']).to_string();
        if pw.is_empty() { println!("\nNo password given: the first run needs the password for the \"mills\" account. Run vr-run start in a terminal (or a window) once."); return 1; }
        let ok = std::process::Command::new(&node).arg("set-password.js").arg(&pw).current_dir(&bridge).status().map(|s| s.success()).unwrap_or(false);
        if !ok { return 1; }
    }
    if has(args, "--background") { return background(args, &bridge, port); }
    if let Err(e) = pidf.write_mine() { println!("Cannot write {}: {e}", pidf.path.display()); return 1; }
    let exe_dir = launcher::exe_dir();
    let code = match builds_for(&bridge, exe_dir.as_deref()) {
        Some(builds) => {
            // the Rust supervisor, here (what start.sh exec'd): VR_NODE for the JavaScript fallback; rustHub.alone is read from config
            std::env::set_var("VR_NODE", &node);
            println!("VibeRoller: the hub from the kept builds in {} on port {port} (leave this running; Ctrl+C or vr-run stop ends it)", builds.display());
            let sup: Vec<String> = vec!["--root".into(), bridge.display().to_string(), "--port".into(), port.to_string(), "--builds".into(), builds.display().to_string()];
            match tokio::runtime::Builder::new_multi_thread().enable_all().build() { Ok(rt) => { rt.block_on(crate::supervise(sup)); 0 } Err(e) => { println!("{e}"); 1 } }
        }
        None => run_js(&bridge, &node),
    };
    pidf.remove_mine();
    code
}

/// bridge/run.js, the JavaScript supervisor (no Rust builds here): runs until it ends; Ctrl+C / SIGTERM is passed on.
fn run_js(bridge: &Path, node: &Path) -> i32 {
    println!("VibeRoller: the hub through bridge/run.js (leave this running; Ctrl+C or vr-run stop ends it)");
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() { Ok(r) => r, Err(e) => { println!("{e}"); return 1; } };
    rt.block_on(async {
        let mut child = match tokio::process::Command::new(node).arg("run.js").current_dir(bridge).spawn() { Ok(c) => c, Err(e) => { println!("Could not start node run.js: {e}"); return 1; } };
        let term = async {
            #[cfg(unix)]
            { if let Ok(mut t) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) { tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = t.recv() => {} } } else { let _ = tokio::signal::ctrl_c().await; } }
            #[cfg(not(unix))]
            { let _ = tokio::signal::ctrl_c().await; }
        };
        tokio::select! {
            st = child.wait() => st.ok().and_then(|s| s.code()).unwrap_or(1),
            _ = term => {
                #[cfg(unix)]
                if let Some(pid) = child.id() { unsafe { libc::kill(pid as i32, libc::SIGTERM); } }
                match tokio::time::timeout(Duration::from_secs(15), child.wait()).await { Ok(_) => {}, Err(_) => { let _ = child.kill().await; } }
                0
            }
        }
    })
}

fn background(args: &[String], bridge: &Path, port: u16) -> i32 {
    let exe = std::env::current_exe().map(|e| std::fs::canonicalize(&e).unwrap_or(e)).unwrap_or_else(|_| "vr-run".into());
    let log = bridge.join("vr-run.log");
    let mut a: Vec<String> = vec!["start".into(), "--root".into(), bridge.display().to_string(), "--port".into(), port.to_string()];
    if let Some(p) = arg(args, "--path") { a.extend(["--path".into(), p]); }
    if let Err(e) = pgm_platform_internal::proc::spawn_detached(&exe.display().to_string(), &a, bridge, &log) { println!("Could not start it in the background: {e}"); return 1; }
    let wait = arg(args, "--wait").and_then(|s| s.parse().ok()).unwrap_or(60u64);
    let end = std::time::Instant::now() + Duration::from_secs(wait);
    let pidf = pid_file(bridge);
    let mut seen = false;
    while std::time::Instant::now() < end {
        let pid = pidf.running();
        seen |= pid.is_some();
        if let (Some(pid), Ok(())) = (pid, launcher::answers(port, STATUS, Duration::from_secs(2))) {
            println!("VibeRoller runs in the background (pid {pid}) and answers on port {port}. Log: {}. Stop it with vr-run stop.", log.display());
            return 0;
        }
        if seen && pid.is_none() { break; }
        std::thread::sleep(Duration::from_millis(300));
    }
    let tail: Vec<String> = std::fs::read_to_string(&log).unwrap_or_default().lines().rev().take(8).map(String::from).collect::<Vec<_>>().into_iter().rev().collect();
    println!("The hub did not come up on port {port} within {wait} s. Log: {}\n{}", log.display(), tail.join("\n"));
    1
}

fn stop(args: &[String]) -> i32 {
    let bridge = match find_bridge(args) { Ok(b) => b, Err(e) => { println!("{e}"); return 1; } };
    let pidf = pid_file(&bridge);
    let port = port(&bridge, args, None);
    match pidf.running() {
        Some(pid) => {
            let gone = launcher::stop(pid, Duration::from_secs(30));
            for _ in 0..50 { if launcher::answers(port, STATUS, Duration::from_millis(500)).is_err() { break; } std::thread::sleep(Duration::from_millis(200)); }
            if gone { let _ = std::fs::remove_file(&pidf.path); println!("VibeRoller stopped (pid {pid})."); 0 } else { println!("VibeRoller (pid {pid}) did not stop within 30 s."); 1 }
        }
        None if launcher::answers(port, STATUS, Duration::from_secs(2)).is_ok() => { println!("Something answers on port {port}, but vr-run did not start it from {} (a service? systemctl --user stop viberoller-hub). Nothing stopped.", bridge.display()); 1 }
        None => { let _ = std::fs::remove_file(&pidf.path); println!("VibeRoller is not running from {}.", bridge.display()); 0 }
    }
}

fn status(args: &[String]) -> i32 {
    let bridge = match find_bridge(args) { Ok(b) => b, Err(e) => { println!("{e}"); return 1; } };
    let pid = pid_file(&bridge).running();
    let port = port(&bridge, args, which("node").as_deref());
    let ans = launcher::answers(port, STATUS, Duration::from_secs(3));
    if has(args, "--json") {
        println!("{}", serde_json::json!({ "running": pid.is_some(), "pid": pid, "port": port, "answers": ans.is_ok(), "why": ans.as_ref().err(), "root": bridge.display().to_string() }));
    } else {
        println!("VibeRoller hub · {}", bridge.display());
        println!("launcher  {}", pid.map(|p| format!("running (pid {p})")).unwrap_or_else(|| "not running from here".into()));
        println!("port      {port}: {}", match &ans { Ok(()) => "answers /api/status".to_string(), Err(w) => w.clone() });
    }
    if ans.is_ok() { 0 } else { 3 }
}

/// How the hub starts by itself on this system: (the service spec, what it runs).
pub fn autostart_spec(exe: &str, bridge: &Path, win: bool, path_env: &str) -> pgm_platform_internal::service::ServiceSpec {
    let root = bridge.display().to_string();
    let log = bridge.join("vr-run.log");
    let mut s = pgm_platform_internal::service::ServiceSpec {
        name: if win { "VibeRollerHub".into() } else { "viberoller-hub".into() }, display: "VibeRoller hub".into(),
        description: "VibeRoller's hub on this PC (vr-run start)".into(), exe: exe.into(), dir: bridge.to_path_buf(), log: log.clone(), log_name: "bridge/vr-run.log".into(), ..Default::default()
    };
    if win {
        // at sign-in, in a minimized window of its own (as the old Startup launcher did), so it can be seen and closed
        s.signin_exe = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
        s.args = vec!["/c".into(), "start".into(), "VibeRoller (leave this window open)".into(), "/min".into(), exe.into(), "start".into(), "--root".into(), root];
    } else {
        // a user service starts with a short PATH: the one this was set up with goes along (node, claude)
        s.args = vec!["start".into(), "--root".into(), root, "--path".into(), path_env.into()];
    }
    s
}

fn autostart(args: &[String]) -> i32 {
    let bridge = match find_bridge(args) { Ok(b) => b, Err(e) => { println!("{e}"); return 1; } };
    let off = args.iter().skip(1).any(|a| a == "off" || a == "remove");
    if !off && bridge.join("ai-node.json").is_file() {
        println!("This checkout runs an AI node (bridge/ai-node.json), not the hub: the AI host starts itself with `vr-host boot sign-in` (Windows) or `vr-host boot user` (Linux), or `vr-host boot service` from boot. Nothing changed.");
        return 1;
    }
    let exe = std::env::current_exe().map(|e| std::fs::canonicalize(&e).unwrap_or(e)).map(|e| e.display().to_string()).unwrap_or_default();
    let spec = autostart_spec(&exe, &bridge, cfg!(windows), &std::env::var("PATH").unwrap_or_default());
    let svc = pgm_platform_internal::service::status(&spec.name);
    if !cfg!(windows) && svc.exists {
        // the server's own viberoller-hub service (deploy/setup-server.sh) is never replaced or removed from here
        let prog = pgm_platform_internal::service::program(&spec.name, &svc).map(|p| p.display().to_string()).unwrap_or_default();
        if svc.scope != "user" || prog != exe { println!("This machine already starts the hub with its own {} service {} (it runs {}): leave it, or change that service. Nothing changed.", svc.scope, spec.name, if prog.is_empty() { "something else".into() } else { prog }); return 1; }
    }
    let mut lines = vec![];
    if cfg!(windows) { lines.extend(remove_legacy_startup(&startup_folder())); }
    lines.extend(pgm_platform_internal::service::set_boot(&spec, if off { "off" } else if cfg!(windows) { "sign-in" } else { "user" }));
    for l in lines { println!("{l}"); }
    0
}
fn startup_folder() -> PathBuf { std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("Microsoft").join("Windows").join("Start Menu").join("Programs").join("Startup") }
/// The Startup-folder launcher bridge/autostart-windows.cmd wrote for the hub (VibeRoller.cmd starting start.bat): it
/// would start a second copy next to the native start. One that starts the AI node (start-node.bat) is vr-host's.
pub fn remove_legacy_startup(dir: &Path) -> Vec<String> {
    let f = dir.join("VibeRoller.cmd");
    match std::fs::read_to_string(&f) {
        Ok(t) if t.contains("start.bat") && !t.contains("start-node.bat") => match std::fs::remove_file(&f) { Ok(()) => vec![format!("removed the old Startup launcher {}", f.display())], Err(e) => vec![format!("could not remove the old Startup launcher {}: {e}", f.display())] },
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scratch(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("vr-run-launch-{tag}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    #[test]
    fn the_bridge_folder_is_found_from_the_checkout_or_bridge_itself() {
        let d = scratch("find");
        assert_eq!(bridge_from(&d), None);
        std::fs::create_dir_all(d.join("bridge")).unwrap(); std::fs::write(d.join("bridge").join("run.js"), "").unwrap();
        assert_eq!(bridge_from(&d), Some(d.join("bridge")));
        assert_eq!(bridge_from(&d.join("bridge")), Some(d.join("bridge")));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn kept_builds_are_used_only_when_current_names_one() {
        let d = scratch("builds");
        let b = d.join("bridge"); std::fs::create_dir_all(&b).unwrap();
        let dist = d.join("native").join("dist").join(TARGET); std::fs::create_dir_all(&dist).unwrap();
        assert_eq!(builds_for(&b, Some(&dist)), None, "no current: run.js");
        std::fs::write(dist.join("current"), "abc\n").unwrap();
        assert_eq!(builds_for(&b, None), Some(dist.clone()), "found from the checkout");
        let other = scratch("builds-own"); std::fs::write(other.join("current"), "x\n").unwrap();
        assert_eq!(builds_for(&b, Some(&other)), Some(other.clone()), "its own folder first");
        for x in [d, other] { let _ = std::fs::remove_dir_all(x); }
    }
    #[test]
    fn the_port_comes_from_the_flag_then_the_settings() {
        let d = scratch("port");
        assert_eq!(port(&d, &[], None), 7777);
        std::fs::write(d.join("config.json"), "{\"port\": 7801}").unwrap();
        assert_eq!(port(&d, &[], None), 7801);
        assert_eq!(port(&d, &["--port".into(), "9".into()], None), 9);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn autostart_runs_vr_run_start_at_sign_in_or_as_a_user_service() {
        let b = PathBuf::from("/pc/VibeRoller/bridge");
        let w = autostart_spec("C:\\vr\\vr-run.exe", &b, true, "");
        assert_eq!(w.name, "VibeRollerHub");
        assert!(w.signin_exe.to_ascii_lowercase().ends_with("cmd.exe"));
        assert_eq!(&w.args[..5], &["/c", "start", "VibeRoller (leave this window open)", "/min", "C:\\vr\\vr-run.exe"]);
        assert_eq!(&w.args[5..], &["start", "--root", "/pc/VibeRoller/bridge"]);
        let l = autostart_spec("/pc/vr-run", &b, false, "/usr/bin:/home/a/.local/bin");
        assert_eq!(l.name, "viberoller-hub");
        assert_eq!(l.args, vec!["start", "--root", "/pc/VibeRoller/bridge", "--path", "/usr/bin:/home/a/.local/bin"]);
        assert_eq!(l.log, b.join("vr-run.log"));
    }
    #[test]
    fn the_old_hub_startup_launcher_goes_and_the_ai_nodes_stays() {
        let d = scratch("startup");
        std::fs::write(d.join("VibeRoller.cmd"), "start \"VibeRoller\" /min cmd /c \"\"C:\\vr\\bridge\\start-node.bat\"\"\r\n").unwrap();
        assert!(remove_legacy_startup(&d).is_empty() && d.join("VibeRoller.cmd").exists(), "the AI node's stays (vr-host handles it)");
        std::fs::write(d.join("VibeRoller.cmd"), "start \"VibeRoller\" /min cmd /c \"\"C:\\vr\\bridge\\start.bat\"\"\r\n").unwrap();
        assert_eq!(remove_legacy_startup(&d).len(), 1); assert!(!d.join("VibeRoller.cmd").exists());
        assert!(remove_legacy_startup(&d.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
