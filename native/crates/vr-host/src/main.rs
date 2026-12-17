//! vr-host: the VibeRoller AI Host, native (Windows + Linux), and its heart & knife control app in one program.
//!
//!   vr-host                         the control app, one place for everything (a terminal app: first-time setup, the
//!                                   dashboard, providers, settings, doctor, install, updates); without a terminal: the status
//!   vr-host doctor [--json]         checks that everything is in place (config, private, which copy, boot, PATH, hub, logins, Ollama)
//!   vr-host path                    puts `vr-host` on the PATH (install does it too)
//!   vr-host run [--config <file>]   the host, supervised: restarted on new code / an update (exit 3) and after a crash
//!   vr-host status | start | stop [--now] | restart [--now] | pause | resume | update | log [n] | lockdown
//!           boot task [--at-boot] | service | sign-in | user | off      settings      set <setting> <value>      version
//!                                   (`boot task --at-boot` = `boot boot`: the scheduled task at boot too, as administrator once)
//!   vr-host install [--boot <mode>] install / update this download into the standard folder (an earlier install is
//!                                   found and kept: its settings and logs stay)
//!   vr-host --selftest              load everything and exit 0 (an update is tried this way first)
//!   vr-host mcp pc|board|team       the team tools for a Work run's Claude Code (MCP over stdio)
//!   vr-host machine link|run|stop|start|status   this computer as a linked machine of its owner (T-311; src/machine.rs)
//! It works in the same folder, with the same ai-node.json and the same files, as the JavaScript host
//! (bridge/ai-node.js + bridge/vr-host.js), so it can take that one's place, and either control app reads either host.
mod control;
mod files;
mod install;
mod machine;
mod mcp;
mod proc;
mod runner;
mod tui;
#[cfg(windows)]
mod winservice;
#[cfg(windows)]
mod winsys;

use files::Folder;

fn arg_value(args: &[String], flag: &str) -> Option<String> { args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned()) }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = arg_value(&args, "--config");
    if let Some(h) = arg_value(&args, "--home") { std::env::set_var("VR_LOGIN_HOME", h); }
    let folder = Folder::find(config.as_deref());
    let rt = || tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio");
    if args.iter().any(|a| a == "--selftest") { std::process::exit(rt().block_on(runner::run(folder, true, false))); }
    let words: Vec<&str> = { let mut skip = false; args.iter().filter(|a| { if skip { skip = false; return false; } if *a == "--config" || *a == "--home" { skip = true; return false; } !a.starts_with("--") }).map(String::as_str).collect() };
    // A control command run from a download (or any copy that is not the running host) acts on the host that runs: the
    // installed one, found the way `install` finds it. Without this, `./vr-host update` in the Downloads folder asked a
    // copy that was not running and nothing happened.
    let control = matches!(words.first().copied(), None | Some("status" | "start" | "stop" | "restart" | "pause" | "resume" | "update" | "log" | "settings" | "set" | "lockdown" | "doctor" | "boot"));
    let folder = if control && config.is_none() && std::env::var_os("VR_HOST_DIR").is_none() && folder.host_pid().is_none() && !args.iter().any(|a| a == "--update") {
        match running_install(&folder) {
            Some(f) => { eprintln!("(the AI host that runs is the installed one in {}: acting on it)", f.dir.display()); f }
            // a download without an ai-node.json next to an installed host that has one: that one is meant
            None if !folder.config.exists() => match configured_install(&folder) { Some(f) => { eprintln!("(there is no ai-node.json in {}; the installed AI host in {} has one: acting on it)", folder.dir.display(), f.dir.display()); f } None => folder },
            None => folder,
        }
    } else { folder };
    let now = args.iter().any(|a| a == "--now");
    let code = match words.first().copied() {
        None if args.iter().any(|a| a == "--update") => rt().block_on(runner::run(folder, false, true)),
        None => { if std::io::IsTerminal::is_terminal(&std::io::stdin()) { tui::run(&folder) } else { command(&folder, &["status"], now) } }
        Some("run") => supervise(&folder, None),
        Some("host") => {
            // an installed program completes its own setup at every start, so an update that needs more setup gets it
            for l in install::ensure_setup(&folder) { files::log(format!("setup: {l}")); }
            // how it starts at boot, for the hub (`boot` in the report): now, and every 10 minutes (a change made by hand
            // shows up without a restart)
            if !install::no_boot() {
                let f2 = folder.clone();
                std::thread::spawn(move || loop {
                    if let Some(h) = control::health(&f2) { pgm_ai_internal::host::control::set_boot(control::boot_json(&h)); }
                    std::thread::sleep(std::time::Duration::from_secs(600));
                });
            }
            rt().block_on(runner::run(folder, false, args.iter().any(|a| a == "--update")))
        }
        Some("mcp") => rt().block_on(mcp::serve(words.get(1).copied().unwrap_or(""))),
        Some("machine") => machine::run(&args),
        #[cfg(windows)]
        Some("service-run") => winservice::dispatch(folder),
        Some(_) => command(&folder, &words, now),
    };
    std::process::exit(code);
}

/// Another folder on this machine whose host is running (the service's, the standard install …), if this one is not it.
fn running_install(here: &Folder) -> Option<Folder> {
    let me = std::fs::canonicalize(&here.dir).unwrap_or(here.dir.clone());
    install::earlier().into_iter().filter(|d| std::fs::canonicalize(d).unwrap_or(d.clone()) != me)
        .map(|d| Folder { config: d.join("ai-node.json"), dir: d }).find(|f| f.host_pid().is_some())
}

/// An installed host folder (not this one) that has an ai-node.json.
fn configured_install(here: &Folder) -> Option<Folder> {
    let me = std::fs::canonicalize(&here.dir).unwrap_or(here.dir.clone());
    install::earlier().into_iter().filter(|d| std::fs::canonicalize(d).unwrap_or(d.clone()) != me)
        .map(|d| Folder { config: d.join("ai-node.json"), dir: d }).find(|f| f.config.exists())
}

fn command(f: &Folder, w: &[&str], now: bool) -> i32 {
    let out = |s: String| println!("{s}");
    match w[0] {
        "status" if std::env::args().any(|a| a == "--json") => { // for the desktop app's AI host switch
            let s = control::snapshot(f);
            out(serde_json::json!({ "running": s.pid.is_some(), "pid": s.pid, "connected": s.connected, "paused": s.paused, "boot": s.boot, "bootHealth": s.health.as_ref().map(control::boot_json), "configured": s.cfg.is_some(),
                "nickname": s.st["nickname"], "hub": s.cfg.as_ref().map(|c| c.hub()), "version": s.version, "lastError": s.st["lastError"], "active": s.st["active"], "lastOkAt": s.st["lastOkAt"] }).to_string());
            if s.pid.is_some() { 0 } else { 3 }
        }
        "status" => { let s = control::snapshot(f); out(format!("VibeRoller AI Host (native) {} · {}", s.version, f.dir.display())); for (l, t, _) in control::rows(&s, f) { out(format!("{l:<10} {t}")); } if s.pid.is_some() { 0 } else { 3 } }
        "start" => { out(control::start(f)); 0 }
        "stop" => { out(control::stop(f, now)); 0 }
        "restart" => { out(control::restart(f, now)); 0 }
        "pause" => { out(control::pause(f)); 0 }
        "resume" => { out(control::resume(f)); 0 }
        "update" => { out(control::update_now(f)); 0 }
        "log" => { for l in control::log_tail(f, w.get(1).and_then(|n| n.parse().ok()).unwrap_or(40)) { out(l); } 0 }
        "lockdown" => { out(control::lockdown(f)); 0 }
        "boot" => {
            let m = w.get(1).copied().unwrap_or("");
            // `boot boot` = `boot task --at-boot`
            let (m, at_boot) = if m == "boot" { ("task", true) } else { (m, std::env::args().any(|a| a == "--at-boot")) };
            if !control::boot_modes().contains(&m) || (at_boot && m != "task") { out(format!("boot {}   (task --at-boot, or boot boot: at boot too, administrator once)", control::boot_modes().join(" | "))); return 1; }
            for l in control::set_boot_at(f, m, at_boot) { out(l); } 0
        }
        "settings" => match vr_core::settings::HostSettings::load(&f.config) { Ok(c) => { for (k, v, l) in c.list() { out(format!("{k:<34} {v:<24} {l}")); } 0 } Err(e) => { out(e.to_string()); 1 } },
        "set" => {
            let (Some(k), true) = (w.get(1), w.len() >= 2) else { out("vr-host set <setting> <value>".into()); return 1 };
            let v = w[2..].join(" ");
            match vr_core::settings::HostSettings::load(&f.config).and_then(|mut c| { c.set(k, &v)?; c.save()?; Ok(c) }) {
                Ok(c) => { let shown = c.list().into_iter().find(|(key, _, _)| key == k).map(|(_, v, l)| format!("{l}: {v}.")).unwrap_or_default(); out(format!("{shown} {}", if f.host_pid().is_some() { "The host applies it at its next quiet moment." } else { "" })); 0 }
                Err(e) => { out(e.to_string()); 1 }
            }
        }
        "version" => { out(format!("{} {} {}", runner::VERSION, runner::COMMIT, runner::TARGET)); 0 }
        "doctor" => {
            let checks = control::doctor(f);
            if std::env::args().any(|a| a == "--json") { out(serde_json::Value::Array(checks.iter().map(control::Check::json).collect()).to_string()); }
            else { for c in &checks { out(format!("{} {}", c.tag(), c.text)); } }
            0
        }
        "path" => match std::env::current_exe().map(|e| std::fs::canonicalize(&e).unwrap_or(e)) {
            Ok(exe) => match pgm_platform_internal::path::ensure_on_path(&exe, "vr-host") { Ok(m) => { out(format!("vr-host: {m}")); 0 } Err(e) => { out(format!("Could not put vr-host on the PATH: {e}")); 1 } },
            Err(e) => { out(format!("Cannot tell where this program is: {e}")); 1 }
        },
        // what the installed program does at every start (see install::ensure_setup), by hand
        "setup" => { let l = install::ensure_setup(f); if l.is_empty() { out("Nothing to set up: everything is in place (or this is not the installed copy; `vr-host install` installs it).".into()); } for x in l { out(x); } 0 }
        "install" => { let all: Vec<String> = std::env::args().collect(); install::install(&all.iter().map(String::as_str).collect::<Vec<_>>()) }
        "tools" => { out(mcp::tool_names().to_string()); 0 }
        _ => { out("vr-host [run | status | start | stop [--now] | restart [--now] | pause | resume | update | log [n] | lockdown | boot <mode> [--at-boot] | settings | set <setting> <value> | doctor [--json] | path | install | version]   (no word: the control app)".into()); 1 }
    }
}

/// `vr-host run`: keeps the host running. It starts `vr-host host` (from this program's path, so an update that swapped
/// the file starts the new version), starts it again right away after exit 3 (new code, an update, a restart asked for)
/// and 5 s after a crash, waits 30 s and tries again while the settings are missing or wrong, and ends on exit 0 / 2.
/// `stop`: set when the Windows service is asked to stop.
pub fn supervise(f: &Folder, stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) -> i32 {
    use std::sync::atomic::Ordering;
    let exe = std::env::current_exe().unwrap_or_else(|_| "vr-host".into());
    let stopped = stop.unwrap_or_else(|| { let s = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)); let s2 = s.clone(); let _ = ctrlc_hook(move || s2.store(true, Ordering::SeqCst)); s });
    let mut fast_fails = 0u32;
    let mut waiting_for: Option<u32> = None;
    loop {
        if stopped.load(Ordering::SeqCst) { return 0; }
        let started = std::time::Instant::now();
        let mut c = std::process::Command::new(&exe);
        c.args(["host", "--config", &f.config.display().to_string()]).current_dir(&f.dir);
        // no terminal (the Windows service, a background start): the host's lines go to ai-node.log, kept under 5 MB
        // (systemd units send it there themselves)
        if !std::io::IsTerminal::is_terminal(&std::io::stdout()) && std::env::var_os("INVOCATION_ID").is_none() {
            if std::fs::metadata(f.log()).map(|m| m.len() > 5 << 20).unwrap_or(false) { let _ = std::fs::rename(f.log(), f.f("ai-node.log.1")); }
            if let Ok(log) = std::fs::OpenOptions::new().create(true).append(true).open(f.log()) { if let Ok(l2) = log.try_clone() { c.stdout(log).stderr(l2); } }
        }
        #[cfg(windows)]
        { use std::os::windows::process::CommandExt; c.creation_flags(winsys::CREATE_NO_WINDOW); }
        let mut child = match c.spawn() { Ok(ch) => ch, Err(e) => { say(f, &format!("could not start the host: {e}")); std::thread::sleep(std::time::Duration::from_secs(5)); continue; } };
        let code = loop {
            if let Ok(Some(s)) = child.try_wait() { break s.code().unwrap_or(1); }
            if stopped.load(Ordering::SeqCst) { let _ = std::fs::write(f.stop_now(), "now"); for _ in 0..50 { if let Ok(Some(_)) = child.try_wait() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); } let _ = child.kill(); let _ = child.wait(); return 0; }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        match code {
            0 => return 0,
            // another host already runs in this folder (one started by hand next to the service): wait for it to end and
            // take over then, instead of ending, which made systemd start this one again every 5 s, for ever
            2 => {
                let pid = f.host_pid();
                if pid.is_some() && pid != waiting_for { say(f, &format!("another AI host runs in this folder (pid {}): waiting for it to end, then this one takes over", pid.unwrap_or(0))); }
                waiting_for = pid;
                sleep_unless(&stopped, 30);
            }
            3 => { fast_fails = 0; continue; }
            1 => { say(f, "the host cannot start with these settings; trying again in 30 s"); sleep_unless(&stopped, 30); }
            _ => {
                fast_fails = if started.elapsed().as_secs() < 30 { fast_fails + 1 } else { 0 };
                let wait = (5 * (1 + fast_fails.min(11))) as u64; // 5 s, 10 s … at most a minute when it keeps failing at once
                say(f, &format!("the host stopped (code {code}); starting it again in {wait} s"));
                sleep_unless(&stopped, wait);
            }
        }
    }
}
/// One line of the supervisor's own ("HH:MM:SS [vr-host] ...", the host's own log style). Under vr-hostw, the Windows
/// service or a background start its stderr goes nowhere (or is ai-node.log itself), so the line is appended to the
/// folder's ai-node.log whenever the host's output goes there; it is printed to stderr when that is a terminal, or (not
/// on Windows) a file or pipe of its own (a systemd journal, a test's capture): never twice into ai-node.log.
fn say(f: &Folder, msg: &str) {
    let line = supervisor_line(msg, vr_core::now_ms() / 1000);
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let to_log = !std::io::IsTerminal::is_terminal(&std::io::stdout()) && std::env::var_os("INVOCATION_ID").is_none(); // as the host's own output (supervise)
    if to_log { append_line(&f.log(), &line); }
    if terminal || (!cfg!(windows) && !(to_log && stderr_is(&f.log()))) { eprintln!("{line}"); }
}
/// "HH:MM:SS [vr-host] msg" at that time (seconds since 1970; UTC, as the host's own lines).
fn supervisor_line(msg: &str, secs: u64) -> String { format!("{:02}:{:02}:{:02} [vr-host] {msg}", (secs / 3600) % 24, (secs / 60) % 60, secs % 60) }
/// Appends one line to a file (made when missing); a failure is ignored (a log never stops the supervisor).
fn append_line(p: &std::path::Path, line: &str) { use std::io::Write; if let Ok(mut o) = std::fs::OpenOptions::new().create(true).append(true).open(p) { let _ = writeln!(o, "{line}"); } }
/// Whether this process's stderr is that file (a background start sends it to ai-node.log).
#[cfg(unix)]
fn stderr_is(p: &std::path::Path) -> bool {
    use std::os::fd::AsFd; use std::os::unix::fs::MetadataExt;
    let Ok(fd) = std::io::stderr().as_fd().try_clone_to_owned() else { return false };
    match (std::fs::File::from(fd).metadata(), std::fs::metadata(p)) { (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(), _ => false }
}
#[cfg(not(unix))]
fn stderr_is(_: &std::path::Path) -> bool { false }
fn sleep_unless(stop:&std::sync::atomic::AtomicBool, secs: u64) { for _ in 0..secs * 5 { if stop.load(std::sync::atomic::Ordering::SeqCst) { return; } std::thread::sleep(std::time::Duration::from_millis(200)); } }
/// Ctrl+C / SIGTERM set the flag (the supervisor then stops the host gently).
fn ctrlc_hook(f: impl Fn() + Send + 'static) -> std::io::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    std::thread::spawn(move || rt.block_on(async move {
        #[cfg(unix)]
        { use tokio::signal::unix::{signal, SignalKind}; let mut t = signal(SignalKind::terminate()).expect("signal"); tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = t.recv() => {} } }
        #[cfg(not(unix))]
        { let _ = tokio::signal::ctrl_c().await; }
        f();
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_supervisors_lines_go_to_the_folders_log_in_the_hosts_style() {
        assert_eq!(supervisor_line("the host stopped (code 7); starting it again in 5 s", 86_400 * 3 + 3_600 * 13 + 60 * 4 + 9), "13:04:09 [vr-host] the host stopped (code 7); starting it again in 5 s");
        let dir = std::env::temp_dir().join(format!("vr-host-say-{}", std::process::id())); let _ = std::fs::create_dir_all(&dir);
        let log = dir.join("ai-node.log");
        std::fs::write(&log, "12:00:00 [ai-host] connected\n").unwrap();
        append_line(&log, "12:00:01 [vr-host] one"); append_line(&log, "12:00:02 [vr-host] two");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "12:00:00 [ai-host] connected\n12:00:01 [vr-host] one\n12:00:02 [vr-host] two\n", "appended, nothing lost");
        // say(): a test's stdout is captured (no terminal, no systemd), so the line lands in the folder's log
        if std::env::var_os("INVOCATION_ID").is_none() && !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
            let f = Folder { dir: dir.clone(), config: dir.join("ai-node.json") };
            say(&f, "another AI host runs in this folder (pid 42): waiting for it to end, then this one takes over");
            let t = std::fs::read_to_string(&log).unwrap();
            assert!(t.lines().last().map(|l| l.ends_with(" [vr-host] another AI host runs in this folder (pid 42): waiting for it to end, then this one takes over") && l.len() > 20 && &l[2..3] == ":").unwrap_or(false), "{t}");
        }
        #[cfg(unix)]
        { assert!(!stderr_is(&log), "a test's stderr is not that log"); }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
