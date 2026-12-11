//! A program as a service, the same way on both systems:
//!   Windows: a scheduled task (at sign-in, and at boot before anyone signs in when it was made with administrator
//!            rights once; restarted when it stops; [`crate::schtask`]) / a Windows service (from boot; administrator
//!            once) / at sign-in (a background start from the Run key, no window, nothing restarts it) / off
//!   Linux:   the systemd system service (sudo once) / a systemd user service (no sudo) / off
//! Everything that names the program comes from a [`ServiceSpec`]; the texts it gives back are for people.
//! [`boot_health`] checks the entry: there, starting the expected program, switched on, at boot or only at sign-in.
use std::path::PathBuf;

use crate::folders::home;
use crate::proc::run;
use crate::schtask;
use crate::WIN;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager → Startup apps keeps its on / off switch for each Run value here.
const APPROVED_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// What a program is as a service.
#[derive(Clone, Debug, Default)]
pub struct ServiceSpec {
    /// the Windows service name / the systemd unit name (without .service)
    pub name: String,
    /// the name people see (Windows DisplayName, the Run key value, the systemd Description)
    pub display: String,
    /// the Windows service's description
    pub description: String,
    /// the program and its arguments for a background start and for the systemd units
    pub exe: String,
    pub args: Vec<String>,
    /// Windows: the full binPath of the service (the program with its service arguments, quoted)
    pub service_bin: String,
    /// Windows: the program the Run key starts at sign-in (a window-less starter; else `exe`)
    pub signin_exe: String,
    /// Windows: the arguments this program takes to do `set_boot(mode)` itself with administrator rights ("{mode}" is
    /// replaced with the mode)
    pub elevate_args: String,
    /// the working folder and the log file the units / the background start write to (and the log's name for texts)
    pub dir: PathBuf,
    pub log: PathBuf,
    pub log_name: String,
}

#[derive(Default, Clone, Debug)]
pub struct Service { pub exists: bool, pub running: bool, pub auto: bool, pub scope: String }

fn user_unit(name: &str) -> PathBuf { home().join(".config").join("systemd").join("user").join(format!("{name}.service")) }

/// Is it installed as a service, running, started at boot? (Linux: the system unit first, then the user unit.)
pub fn status(name: &str) -> Service {
    if WIN {
        let (ok, out) = run("sc", &["query", name]);
        if !ok { return Service::default(); }
        return Service { exists: true, running: out.contains("RUNNING"), auto: run("sc", &["qc", name]).1.contains("AUTO_START"), scope: "service".into() };
    }
    let unit = format!("{name}.service");
    for user in [false, true] {
        let a = |k: &str| { let mut v: Vec<&str> = vec![]; if user { v.push("--user"); } v.push(k); v.push(name); run("systemctl", &v) };
        let mut cat: Vec<&str> = vec![]; if user { cat.push("--user"); } cat.extend(["cat", unit.as_str()]);
        if run("systemctl", &cat).0 {
            return Service { exists: true, running: a("is-active").1.trim() == "active", auto: a("is-enabled").1.trim() == "enabled", scope: if user { "user".into() } else { "system".into() } };
        }
    }
    Service::default()
}
/// The program a systemd unit's ExecStart= starts (the first word; the `-@:+!` prefixes are dropped).
pub fn exec_start_program(unit_text: &str) -> Option<String> {
    let line = unit_text.lines().map(str::trim).find(|l| l.starts_with("ExecStart="))?;
    let v = line["ExecStart=".len()..].trim_start_matches(|c| "-@:+!".contains(c)).trim();
    let w = if let Some(r) = v.strip_prefix('"') { r.split('"').next().unwrap_or("") } else { v.split_whitespace().next().unwrap_or("") };
    if w.is_empty() { None } else { Some(w.to_string()) }
}
/// The program a Windows service runs (`sc qc` text: BINARY_PATH_NAME, the first quoted part or the first word).
pub fn sc_binary_program(qc_text: &str) -> Option<String> {
    let line = qc_text.lines().find(|l| l.contains("BINARY_PATH_NAME"))?;
    let v = line.split_once(':')?.1.trim();
    let w = if let Some(r) = v.strip_prefix('"') { r.split('"').next().unwrap_or("").to_string() } else { v.split(" service-run").next().unwrap_or("").split_whitespace().next().unwrap_or("").to_string() };
    if w.is_empty() { None } else { Some(w) }
}
/// The program the installed service / unit starts (None when it is not installed or cannot be read).
pub fn program(name: &str, s: &Service) -> Option<PathBuf> {
    if !s.exists { return None; }
    if WIN { return sc_binary_program(&run("sc", &["qc", name]).1).map(PathBuf::from); }
    let unit = format!("{name}.service");
    let mut a: Vec<&str> = vec![]; if s.scope == "user" { a.push("--user"); } a.extend(["cat", unit.as_str()]);
    exec_start_program(&run("systemctl", &a).1).map(PathBuf::from)
}
/// How it starts now: "service", "task" (Windows), "user" (Linux), "sign-in" (Windows) or "off".
pub fn boot_mode(spec: &ServiceSpec, s: &Service) -> &'static str {
    if s.exists && s.auto { return if !WIN && s.scope == "user" { "user" } else { "service" }; }
    if WIN && schtask::exists(&spec.display) { return "task"; }
    if WIN && run("reg", &["query", RUN_KEY, "/v", &spec.display]).0 { return "sign-in"; }
    "off"
}
/// The ways it can start on this system (the first is the default).
pub fn boot_modes() -> &'static [&'static str] { if WIN { &["task", "service", "sign-in", "off"] } else { &["service", "user", "off"] } }
/// A mode in words ("service" on Windows names the service).
pub fn boot_label(spec: &ServiceSpec, m: &str) -> String {
    match m {
        "task" => "at boot and at sign-in (a scheduled task that restarts it if it stops; at boot needs administrator once)".into(),
        "service" if WIN => format!("the {} service (from boot, before anyone signs in)", spec.name),
        "service" => "the system service (from boot)".into(),
        "user" => "a user service (when you are signed in; from boot with lingering on)".into(),
        "sign-in" => "at sign-in (in the background, no window)".into(),
        _ => "not at boot (start it by hand)".into(),
    }
}
fn quoted(args: &[String]) -> String { args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" ") }

/// Is the start-at-boot entry there, does it start the expected program, and will it start? What [`boot_health`] finds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BootHealth {
    /// [`boot_mode`]'s word: "task", "service", "sign-in", "user" or "off"
    pub mode: String,
    /// the program the entry starts (None: no entry, or it cannot be read)
    pub program: Option<PathBuf>,
    /// it starts before anyone signs in (Windows: the service, or the task's boot trigger; Linux: the system service, or
    /// the user service with lingering on)
    pub at_boot: bool,
    /// the entry is there but switched off (the task disabled, the Run value disabled in Task Manager → Startup apps, the
    /// unit not enabled)
    pub disabled: bool,
    /// it starts the expected program and is switched on
    pub ok: bool,
    /// in words: what it is when ok, else what is wrong
    pub why: String,
}

/// A program path the same way however it was written: quotes gone; on Windows %VARIABLES% expanded, `/` as `\`, the
/// `\\?\` prefix (what canonicalize gives) dropped, any case.
pub fn norm_program(p: &str, win: bool) -> String {
    let mut s = p.trim().trim_matches('"').trim().to_string();
    if win {
        while let Some(i) = s.find('%') {
            let Some(j) = s[i + 1..].find('%').map(|j| i + 1 + j) else { break };
            match std::env::var(&s[i + 1..j]) { Ok(v) => s = format!("{}{v}{}", &s[..i], &s[j + 1..]), Err(_) => break }
        }
        s = s.replace('/', "\\");
        if let Some(r) = s.strip_prefix(r"\\?\") { s = r.to_string(); }
        s = s.to_lowercase();
    }
    s
}
/// Are these the same program? ([`norm_program`], else both canonicalized.)
pub fn same_program(a: &str, b: &str) -> bool {
    norm_program(a, WIN) == norm_program(b, WIN) || matches!((std::fs::canonicalize(a.trim_matches('"')), std::fs::canonicalize(b.trim_matches('"'))), (Ok(x), Ok(y)) if x == y)
}
/// The program of a command line: the first quoted part, else the first word.
pub fn command_program(cmd: &str) -> Option<String> {
    let v = cmd.trim();
    let w = if let Some(r) = v.strip_prefix('"') { r.split('"').next().unwrap_or("") } else { v.split_whitespace().next().unwrap_or("") };
    if w.is_empty() { None } else { Some(w.to_string()) }
}
/// The data of one value in `reg query <key> /v <name>` output (the text after its REG_ type), or None.
pub fn reg_value(text: &str, name: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix(name) else { continue };
        let rest = rest.trim_start();
        if !rest.starts_with("REG_") { continue; }
        let data = rest.split_once(char::is_whitespace).map(|(_, d)| d.trim()).unwrap_or("");
        return Some(data.to_string());
    }
    None
}
/// Is a Run value switched off in Task Manager → Startup apps? (`reg query …\StartupApproved\Run /v <name>`: a
/// REG_BINARY whose first byte is odd, 03, means disabled; 02 / 06 enabled; no value = never touched = enabled.)
pub fn startup_disabled(text: &str, name: &str) -> bool {
    reg_value(text, name).and_then(|d| u8::from_str_radix(d.get(..2)?, 16).ok()).map(|b| b & 1 == 1).unwrap_or(false)
}
/// The verdict on an entry, from what was read (pure): the mode, the program it starts, the programs it may start
/// (the window-less starter and the program itself), whether it starts at boot, whether it is switched off, and
/// anything else wrong with it.
pub fn assess(mode: &str, program: Option<&str>, expected: &[&str], at_boot: bool, disabled: bool, also: Option<&str>, same: &dyn Fn(&str, &str) -> bool) -> BootHealth {
    let mut h = BootHealth { mode: mode.to_string(), program: program.map(PathBuf::from), at_boot, disabled, ok: false, why: String::new() };
    let want = expected.first().copied().unwrap_or("");
    h.why = if mode == "off" { "nothing starts it at boot or at sign-in".into() }
        else if program.is_none() { "cannot tell which program it starts".into() }
        else if !expected.iter().any(|e| same(program.unwrap_or(""), e)) { format!("points at {}, not the installed program {want}", program.unwrap_or("")) }
        else if disabled { match mode { "task" => "the scheduled task is disabled".into(), "sign-in" => "it is disabled in Task Manager → Startup apps".into(), _ => "it is not enabled to start by itself".into() } }
        else if let Some(a) = also { a.to_string() }
        else {
            h.ok = true;
            match (mode, at_boot) {
                ("task", true) => "a scheduled task, at boot and at sign-in".into(),
                ("task", false) => "a scheduled task, only at sign-in".into(),
                ("sign-in", _) => "the Run key, only at sign-in, not restarted if it stops".into(),
                ("user", true) => "a user service, from boot (lingering on)".into(),
                ("user", false) => "a user service, only while you are signed in (lingering off)".into(),
                _ => "a service, from boot".into(),
            }
        };
    h
}
/// The Run value's command line, if there is one.
fn run_value(name: &str) -> Option<String> { let (ok, out) = run("reg", &["query", RUN_KEY, "/v", name]); if ok { reg_value(&out, name) } else { None } }
/// Checks the entry that starts it: there, the expected program (`spec.signin_exe` or `spec.exe`), switched on, and
/// (the task) whether it has the boot trigger.
pub fn boot_health(spec: &ServiceSpec) -> BootHealth {
    let s = status(&spec.name);
    let expected: Vec<&str> = [spec.signin_exe.as_str(), spec.exe.as_str()].into_iter().filter(|e| !e.is_empty()).collect();
    let same = |a: &str, b: &str| same_program(a, b);
    if WIN {
        if s.exists && s.auto { let p = sc_binary_program(&run("sc", &["qc", &spec.name]).1); return assess("service", p.as_deref(), &expected, true, false, None, &same); }
        if let Some(x) = schtask::query_xml(&spec.display) {
            let i = schtask::parse(&x);
            let run_too = run_value(&spec.display).is_some().then_some("it also starts from the Run key at sign-in (a second start)");
            return assess("task", i.command.as_deref(), &expected, i.at_boot, !i.enabled, run_too, &same);
        }
        if let Some(cmd) = run_value(&spec.display) {
            let disabled = startup_disabled(&run("reg", &["query", APPROVED_KEY, "/v", &spec.display]).1, &spec.display);
            return assess("sign-in", command_program(&cmd).as_deref(), &expected, false, disabled, None, &same);
        }
        return assess("off", None, &expected, false, false, None, &same);
    }
    if !s.exists { return assess("off", None, &expected, false, false, None, &same); }
    let user = s.scope == "user";
    let linger = || { let me = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default(); run("loginctl", &["show-user", &me, "-p", "Linger", "--value"]).1.trim() == "yes" };
    let p = program(&spec.name, &s).map(|p| p.display().to_string());
    assess(if user { "user" } else { "service" }, p.as_deref(), &expected, !user || linger(), !s.auto, None, &same)
}

/// How [`set_boot_with`] may go about it.
#[derive(Clone, Copy, Debug, Default)]
pub struct BootOpts {
    /// Windows "task": also at boot (asks for administrator rights when this program does not have them)
    pub at_boot: bool,
    /// never ask for administrator rights (a repair the program does by itself): what needs them is said instead
    pub no_elevate: bool,
}
#[cfg(windows)]
fn admin() -> bool { crate::proc::is_admin() }
#[cfg(not(windows))]
fn admin() -> bool { false }
/// Windows: does this again with administrator rights (`spec.elevate_args`, "{mode}" replaced): false when it could
/// not be asked (not Windows).
#[allow(unused_variables)]
fn elevate(spec: &ServiceSpec, mode: &str, why: &str, lines: &mut Vec<String>) -> bool {
    #[cfg(windows)]
    {
        lines.push(format!("Windows asks for administrator rights once {why} …"));
        if !crate::proc::run_elevated(&spec.exe, &spec.elevate_args.replace("{mode}", mode)) { lines.push("It was not allowed.".into()); }
        return true;
    }
    #[allow(unreachable_code)]
    false
}
/// The task that starts it (Windows "task").
fn task_def(spec: &ServiceSpec, at_boot: bool) -> schtask::TaskDef {
    schtask::TaskDef { description: format!("{}: {}", spec.display, spec.description), account: schtask::current_account(), command: if spec.signin_exe.is_empty() { spec.exe.clone() } else { spec.signin_exe.clone() },
        args: quoted(&spec.args), working_dir: spec.dir.display().to_string(), at_boot, restart_count: 999, hidden: false }
}

/// Sets how it starts: "task" / "service" / "sign-in" / "off" (Windows), "service" / "user" / "off" (Linux). What
/// happened, line by line.
pub fn set_boot(spec: &ServiceSpec, mode: &str) -> Vec<String> { set_boot_with(spec, mode, BootOpts::default()) }
/// [`set_boot`], with the options.
pub fn set_boot_with(spec: &ServiceSpec, mode: &str, o: BootOpts) -> Vec<String> {
    let mut lines = vec![];
    let svc = status(&spec.name);
    let name = spec.name.as_str();
    if WIN {
        let admin = admin();
        if mode == "service" {
            if !admin && elevate(spec, mode, "to install the service", &mut lines) { return lines; }
            let _ = run("reg", &["delete", RUN_KEY, "/v", &spec.display, "/f"]);
            if !schtask::delete(&spec.display) { lines.push("Could not remove the scheduled task (Task Scheduler → VibeRoller AI Host → Delete).".into()); }
            if svc.exists { remove_windows_service(name); }
            let (ok, out) = run("sc", &["create", name, "binPath=", &spec.service_bin, "start=", "auto", "DisplayName=", &spec.display, "obj=", "LocalSystem"]);
            if !ok { lines.push(format!("Could not create the service: {}", out.trim().lines().last().unwrap_or(""))); return lines; }
            let _ = run("sc", &["description", name, &spec.description]);
            let _ = run("sc", &["failure", name, "reset=", "86400", "actions=", "restart/5000/restart/10000/restart/30000"]);
            // signed-in users (not only administrators) may start and stop it (the access list only: an audit part would
            // need a privilege an elevated prompt does not have switched on)
            let _ = run("sc", &["sdset", name, "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPWPDTLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)"]);
            let (ok, _) = run("sc", &["start", name]);
            lines.push(if ok { format!("The {name} service is installed, running, and starts at every boot. Log: {}", spec.log_name) } else { format!("The service is installed; it starts at the next boot (or: sc start {name}).") });
        } else if mode == "task" {
            // at boot (and a service of the same name removed) needs administrator rights: asked for, unless told not to
            if !admin && (o.at_boot || svc.exists) && !o.no_elevate && elevate(spec, "task --at-boot", if o.at_boot { "so it also starts at boot" } else { "to remove the service" }, &mut lines) { return lines; }
            // (the Run value and an old service go only once the task exists: a task Windows refuses must never leave the
            // program with no way to start by itself)
            // a task made at boot (with administrator rights) that already starts this program stays as it is: without
            // those rights it could only be made again for sign-in alone
            let def = task_def(spec, admin);
            let made = schtask::query_xml(&spec.display).map(|x| schtask::parse(&x));
            if !admin && made.as_ref().map(|i| i.at_boot && i.enabled && i.command.as_deref().map(|c| same_program(c, &def.command)).unwrap_or(false)).unwrap_or(false) {
                lines.push("The scheduled task already starts it at boot and at sign-in; left as it is.".into());
                return lines;
            }
            let made_ok = schtask::create(&spec.display, &def);
            if made_ok.is_ok() {
                let _ = run("reg", &["delete", RUN_KEY, "/v", &spec.display, "/f"]);
                if svc.exists {
                    if admin { remove_windows_service(name); lines.push(format!("The {name} service is removed.")); }
                    else { lines.push(format!("The old {name} service stays (removing it needs administrator rights: run this once as administrator).")); }
                }
            }
            match made_ok {
                Ok(()) if admin => lines.push(format!("It starts at boot (30 s after, before anyone signs in) and at sign-in, as {}, from a scheduled task that restarts it if it stops.", schtask::current_account())),
                Ok(()) => lines.push(format!("It starts at your sign-in, from a scheduled task that restarts it if it stops.{}", if o.at_boot { " Starting it at boot too needs administrator rights." } else { " To start it at boot before anyone signs in: once, as administrator, the task with --at-boot." } )),
                Err(e) => lines.push(format!("Could not create the scheduled task ({e}); it keeps starting the way it did.")),
            }
        } else {
            if svc.exists {
                if !admin && elevate(spec, mode, "to remove the service", &mut lines) { return lines; }
                remove_windows_service(name); lines.push("The service is removed.".into());
            }
            if !schtask::delete(&spec.display) {
                if !admin && !o.no_elevate && elevate(spec, mode, "to remove the scheduled task made at boot", &mut lines) { return lines; }
                lines.push("Could not remove the scheduled task (Task Scheduler → VibeRoller AI Host → Delete).".into());
            }
            if mode == "sign-in" {
                let cmd = format!("\"{}\" {}", spec.signin_exe, quoted(&spec.args));
                let (ok, out) = run("reg", &["add", RUN_KEY, "/v", &spec.display, "/t", "REG_SZ", "/d", &cmd, "/f"]);
                lines.push(if ok { "It starts at sign-in now, in the background (no window).".into() } else { format!("Could not set it: {}", out.trim()) });
            } else { let _ = run("reg", &["delete", RUN_KEY, "/v", &spec.display, "/f"]); lines.push("It no longer starts by itself; start it here when you want it.".into()); }
        }
        return lines;
    }
    let exec = format!("{} {}", spec.exe, quoted(&spec.args));
    let unit = |desc: &str, extra: &str, wanted: &str| format!("[Unit]\nDescription={desc}\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nWorkingDirectory={}\nExecStart={exec}\n{extra}Restart=always\nRestartSec=5\nStandardOutput=append:{}\nStandardError=append:{}\n\n[Install]\nWantedBy={wanted}\n", spec.dir.display(), spec.log.display(), spec.log.display());
    if mode == "service" {
        if svc.exists && svc.scope == "user" { let _ = run("systemctl", &["--user", "disable", "--now", name]); let _ = std::fs::remove_file(user_unit(name)); }
        let me = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default();
        let tmp = std::env::temp_dir().join(format!("{name}.service"));
        let _ = std::fs::write(&tmp, unit(&spec.display, &format!("User={me}\nEnvironment=HOME={}\n", home().display()), "multi-user.target"));
        lines.push("Installing the system service (sudo asks for your password) …".into());
        let ok = std::process::Command::new("sudo").args(["sh", "-c", &format!("install -m 644 '{}' /etc/systemd/system/{name}.service && systemctl daemon-reload && systemctl enable --now {name}", tmp.display())]).status().map(|s| s.success()).unwrap_or(false);
        let _ = std::fs::remove_file(&tmp);
        lines.push(if ok { "The system service is installed, running, and starts at every boot.".into() } else { "Could not install the system service (sudo was refused or failed).".into() });
    } else {
        if svc.exists && svc.scope == "system" {
            lines.push("Removing the system service (sudo asks for your password) …".into());
            let _ = std::process::Command::new("sudo").args(["sh", "-c", &format!("systemctl disable --now {name}; rm -f /etc/systemd/system/{name}.service; systemctl daemon-reload")]).status();
        }
        if mode == "user" {
            let _ = std::fs::create_dir_all(user_unit(name).parent().unwrap_or(&home()));
            let _ = std::fs::write(user_unit(name), unit(&format!("{} (user service)", spec.display), "", "default.target"));
            let _ = run("systemctl", &["--user", "daemon-reload"]);
            let (ok, out) = run("systemctl", &["--user", "enable", "--now", name]);
            let me = std::env::var("USER").unwrap_or_default();
            lines.push(if ok { format!("It runs as your user service now, and starts when you sign in. To start it at boot without signing in: sudo loginctl enable-linger {me}") } else { format!("Could not enable the user service: {}", out.trim().lines().last().unwrap_or("")) });
        } else {
            if svc.exists && svc.scope == "user" { let _ = run("systemctl", &["--user", "disable", "--now", name]); }
            let _ = std::fs::remove_file(user_unit(name));
            lines.push("It no longer starts by itself; start it here when you want it.".into());
        }
    }
    lines
}
/// Windows: stops the service, waits until it has stopped (up to 20 s), deletes it and waits until it is gone: a
/// service only marked for deletion cannot be made again (error 1072).
pub fn remove_windows_service(name: &str) {
    let wait = |done: &dyn Fn() -> bool, secs: u64| { for _ in 0..secs * 4 { if done() { return; } std::thread::sleep(std::time::Duration::from_millis(250)); } };
    let _ = run("sc", &["stop", name]);
    wait(&|| { let (ok, out) = run("sc", &["query", name]); !ok || out.contains("STOPPED") }, 20);
    let _ = run("sc", &["delete", name]);
    wait(&|| !run("sc", &["query", name]).0, 15);
}
/// Starts / stops the installed service: (worked, what the system said).
pub fn start(name: &str, s: &Service) -> (bool, String) { if WIN { run("sc", &["start", name]) } else if s.scope == "user" { run("systemctl", &["--user", "start", name]) } else { run("systemctl", &["start", name]) } }
pub fn stop(name: &str, s: &Service) -> (bool, String) { if WIN { run("sc", &["stop", name]) } else if s.scope == "user" { run("systemctl", &["--user", "stop", name]) } else { run("systemctl", &["stop", name]) } }

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_program_of_a_unit_and_a_service() {
        assert_eq!(super::exec_start_program("[Service]\nExecStart=/home/a/ai-host/vr-host run --config /x/ai-node.json\nRestart=always\n").as_deref(), Some("/home/a/ai-host/vr-host"));
        assert_eq!(super::exec_start_program("ExecStart=\"/a b/vr-host\" run").as_deref(), Some("/a b/vr-host"));
        assert_eq!(super::exec_start_program("[Unit]\n"), None);
        assert_eq!(super::sc_binary_program("        BINARY_PATH_NAME   : \"D:\\Apps\\vr-host.exe\" service-run --config x\n").as_deref(), Some("D:\\Apps\\vr-host.exe"));
    }
    /// `reg query HKCU\...\Run /v "VibeRoller AI Host"` and the StartupApproved twin, as Windows prints them.
    const RUN_OUT: &str = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    VibeRoller AI Host    REG_SZ    \"C:\\Users\\gee\\AppData\\Local\\VibeRoller\\AIHost\\vr-hostw.exe\" run --config \"C:\\Users\\gee\\AppData\\Local\\VibeRoller\\AIHost\\ai-node.json\"\r\n\r\n";
    const APPROVED_OFF: &str = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run\r\n    VibeRoller AI Host    REG_BINARY    030000006D2F4A1C8B5ADB01\r\n\r\n";
    const APPROVED_ON: &str = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run\r\n    OneDrive    REG_BINARY    030000000000000000000000\r\n    VibeRoller AI Host    REG_BINARY    020000000000000000000000\r\n\r\n";
    #[test]
    fn reads_the_run_value_and_whether_task_manager_switched_it_off() {
        let cmd = super::reg_value(RUN_OUT, "VibeRoller AI Host").unwrap();
        assert!(cmd.starts_with("\"C:\\Users\\gee\\AppData\\Local\\VibeRoller\\AIHost\\vr-hostw.exe\" run --config"), "{cmd}");
        assert_eq!(super::command_program(&cmd).as_deref(), Some("C:\\Users\\gee\\AppData\\Local\\VibeRoller\\AIHost\\vr-hostw.exe"));
        assert_eq!(super::command_program("C:\\vr\\vr-hostw.exe run").as_deref(), Some("C:\\vr\\vr-hostw.exe"));
        assert!(super::reg_value(RUN_OUT, "Other").is_none() && super::reg_value("ERROR: The system was unable to find the specified registry key or value.", "VibeRoller AI Host").is_none());
        assert!(super::startup_disabled(APPROVED_OFF, "VibeRoller AI Host"), "03… = disabled");
        assert!(!super::startup_disabled(APPROVED_ON, "VibeRoller AI Host"), "02… = enabled (OneDrive's 03 is another value)");
        assert!(!super::startup_disabled("", "VibeRoller AI Host"), "no value: never switched off");
    }
    #[test]
    fn paths_compare_the_way_windows_reads_them() {
        assert_eq!(super::norm_program("\"\\\\?\\C:/Users/Gee/AppData/Local/VibeRoller/AIHost/VR-HOSTW.EXE\"", true), "c:\\users\\gee\\appdata\\local\\viberoller\\aihost\\vr-hostw.exe");
        assert_eq!(super::norm_program("/home/a/VR-host", false), "/home/a/VR-host", "Linux keeps its case");
    }
    #[test]
    fn the_verdict_on_an_entry() {
        let want = ["C:\\AIHost\\vr-hostw.exe", "C:\\AIHost\\vr-host.exe"];
        let same = |a: &str, b: &str| super::norm_program(a, true) == super::norm_program(b, true);
        let a = |mode: &str, p: Option<&str>, boot: bool, dis: bool, also: Option<&str>| super::assess(mode, p, &want, boot, dis, also, &same);
        let h = a("task", Some("c:\\aihost\\VR-HOSTW.exe"), true, false, None);
        assert!(h.ok && h.at_boot && h.why == "a scheduled task, at boot and at sign-in", "{h:?}");
        let h = a("task", Some("C:\\AIHost\\vr-hostw.exe"), false, false, None);
        assert!(h.ok && !h.at_boot && h.why.contains("only at sign-in"));
        let h = a("task", Some("C:\\AIHost\\vr-hostw.exe"), true, true, None);
        assert!(!h.ok && h.disabled && h.why.contains("disabled"));
        let h = a("sign-in", Some("C:\\Program Files\\VibeRoller\\vr-hostw.exe"), false, false, None);
        assert!(!h.ok && h.why.contains("points at C:\\Program Files\\VibeRoller\\vr-hostw.exe") && h.why.contains("C:\\AIHost\\vr-hostw.exe"), "{h:?}");
        let h = a("sign-in", Some("C:\\AIHost\\vr-host.exe"), false, true, None);
        assert!(!h.ok && h.why.contains("Startup apps"));
        let h = a("sign-in", Some("C:\\AIHost\\vr-hostw.exe"), false, false, None);
        assert!(h.ok && h.why.contains("not restarted"));
        let h = a("task", Some("C:\\AIHost\\vr-hostw.exe"), true, false, Some("it also starts from the Run key"));
        assert!(!h.ok && h.why == "it also starts from the Run key");
        let h = a("off", None, false, false, None);
        assert!(!h.ok && h.why.contains("nothing starts it") && h.program.is_none());
        assert!(!a("service", None, true, false, None).ok);
    }
}
