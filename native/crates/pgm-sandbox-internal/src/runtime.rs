//! The container engine behind one trait. [`Cli`] drives the `podman` or `docker` command line (Docker on Windows,
//! Podman on Linux); a program or a test may bring its own [`Runtime`].
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Which pipe a piece of output came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stream { Stdout, Stderr }

/// How a command ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ExecEnd { pub code: Option<i32>, pub timed_out: bool }

/// A container that exists (running or not) under the sandbox name prefix.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Found { pub name: String, pub running: bool }

/// Everything one copy is started with. [`RunSpec::args`] turns it into the `run` command line; the flags are the
/// security posture (see the crate README): no host mount except the exchange folders, no network unless asked,
/// resource limits, every capability dropped except the listed ones, no privilege gain.
#[derive(Clone, Debug)]
pub struct RunSpec {
    pub name: String,
    pub image: String,
    pub network: bool,
    pub cpus: String,
    pub memory: String,
    pub pids_limit: u32,
    pub cap_add: Vec<String>,
    pub in_dir: PathBuf,
    pub out_dir: PathBuf,
    /// more bind mounts (a program that keeps a workspace for its copies: the hub's MCP connectors), each one
    /// checked by [`Mount::check`] before a copy starts with it
    pub mounts: Vec<Mount>,
    /// environment inside the copy (`-e NAME=value`), each pair checked by [`env_ok`]
    pub env: Vec<(String, String)>,
}

/// One more host folder or file in a copy. The exchange folders stay what they are: nothing is mounted on or under
/// /work/in and /work/out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount { pub src: PathBuf, pub dst: String, pub read_only: bool }
impl Mount {
    pub fn check(&self) -> Result<(), String> {
        let d = &self.dst;
        if !d.starts_with('/') || d.contains("..") || d.contains(',') || d.contains('\0') || d == "/" || d == "/work" { return Err(format!("{d} cannot be mounted on.")); }
        for x in ["/work/in", "/work/out"] { if d == x || d.starts_with(&format!("{x}/")) { return Err(format!("{d} is the exchange folder.")); } }
        let src = self.src.to_string_lossy();
        if src.contains(',') || !self.src.is_absolute() { return Err(format!("{src} cannot be mounted.")); }
        if !self.src.exists() { return Err(format!("{src} is not there.")); }
        Ok(())
    }
}
/// A name for `-e`: letters, digits and _, not starting with a digit; the value has no NUL or line break.
pub fn env_ok(k: &str, v: &str) -> bool {
    !k.is_empty() && k.len() < 100 && !k.as_bytes()[0].is_ascii_digit() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !v.contains(['\0', '\n', '\r'])
}
impl RunSpec {
    /// The arguments after `run` (the same for Podman and Docker).
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["-d", "--rm", "--pull=never", "--name"].iter().map(|s| s.to_string()).collect();
        a.push(self.name.clone());
        a.push("--hostname".into()); a.push(self.name.clone());
        a.push("--label".into()); a.push("pgm.sandbox=1".into());
        if !self.network { a.push("--network".into()); a.push("none".into()); }
        if !self.cpus.is_empty() { a.push("--cpus".into()); a.push(self.cpus.clone()); }
        if !self.memory.is_empty() { a.push("--memory".into()); a.push(self.memory.clone()); }
        if self.pids_limit > 0 { a.push("--pids-limit".into()); a.push(self.pids_limit.to_string()); }
        a.push("--cap-drop".into()); a.push("ALL".into());
        for c in &self.cap_add { a.push("--cap-add".into()); a.push(c.clone()); }
        a.push("--security-opt".into()); a.push("no-new-privileges".into());
        // --mount (not -v): a Windows path has a colon in it
        for (src, dst) in [(&self.in_dir, "/work/in"), (&self.out_dir, "/work/out")] {
            a.push("--mount".into()); a.push(format!("type=bind,src={},dst={}", src.display(), dst));
        }
        for m in &self.mounts {
            a.push("--mount".into()); a.push(format!("type=bind,src={},dst={}{}", m.src.display(), m.dst, if m.read_only { ",ro" } else { "" }));
        }
        for (k, v) in &self.env { a.push("-e".into()); a.push(format!("{k}={v}")); }
        a.push("-w".into()); a.push("/work".into());
        // keep the copy alive whatever the image's own entrypoint is
        a.push("--entrypoint".into()); a.push("sleep".into());
        a.push(self.image.clone());
        a.push("infinity".into());
        a
    }
}

/// A long-running command inside a copy with its three pipes held open (`exec -i`): what an MCP stdio server needs.
/// `kill` ends it (and reaps it); dropping the struct without calling it leaves that to the engine (the copy is removed).
pub struct Proc {
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
    pub kill: Box<dyn FnMut() + Send>,
}

/// The container engine.
pub trait Runtime: Send + Sync {
    /// "podman" or "docker" (for messages).
    fn name(&self) -> &str;
    /// Whether the engine answers at all (Err = why not).
    fn available(&self) -> Result<(), String>;
    fn image_present(&self, image: &str) -> bool;
    /// `run -d` the copy; Ok once it is started.
    fn run(&self, spec: &RunSpec) -> Result<(), String>;
    /// Run a command inside, passing its output to `sink` as it comes; killed when `timeout` passes.
    fn exec(&self, name: &str, argv: &[String], timeout: Duration, sink: &mut dyn FnMut(Stream, &[u8])) -> Result<ExecEnd, String>;
    /// Start a command inside and keep its pipes open (`exec -i`); the caller talks to it until `kill`. An engine that cannot say so.
    fn spawn(&self, _name: &str, _argv: &[String]) -> Result<Proc, String> { Err("This engine cannot keep a command open.".into()) }
    /// The full command line (program and arguments) that `spawn` runs, for a program that starts the process itself
    /// (Jcode's MCP config entry). None where the engine is not a command line.
    fn exec_line(&self, _name: &str, _argv: &[String]) -> Option<Vec<String>> { None }
    /// Remove the copy (forced). Ok when it is already gone.
    fn remove(&self, name: &str) -> Result<(), String>;
    /// The containers whose name starts with `prefix`.
    fn list(&self, prefix: &str) -> Result<Vec<Found>, String>;
    /// Delete a folder a copy wrote into (the engine may need its own user mapping for that).
    fn purge_dir(&self, dir: &Path) { let _ = std::fs::remove_dir_all(dir); }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flavour { Podman, Docker }

/// The `podman` / `docker` command line.
pub struct Cli { program: String, flavour: Flavour, env: Vec<(String, String)>, args: Vec<String> }
impl Cli {
    pub fn podman() -> Cli { Cli { program: "podman".into(), flavour: Flavour::Podman, env: vec![], args: vec![] } }
    pub fn docker() -> Cli { Cli { program: "docker".into(), flavour: Flavour::Docker, env: vec![], args: vec![] } }
    /// Global engine arguments put before every subcommand (Podman: `--root DIR --runroot DIR` for a storage this account can run containers from).
    pub fn with_args(mut self, args: Vec<String>) -> Cli { self.args = args; self }
    /// "podman" / "docker" by name; "" or "auto": Podman on Linux and macOS, Docker on Windows.
    pub fn named(which: &str) -> Cli {
        match which.to_lowercase().as_str() { "docker" => Cli::docker(), "podman" => Cli::podman(), _ => if cfg!(windows) { Cli::docker() } else { Cli::podman() } }
    }
    /// Extra environment for every engine command (a HOME whose storage works, DOCKER_HOST, CONTAINERS_STORAGE_CONF).
    pub fn with_env(mut self, env: Vec<(String, String)>) -> Cli { self.env = env; self }
    /// The engine's program ("podman" / "docker", or a path), for a caller that starts a process itself (a foreground run, T-460).
    pub fn program(&self) -> &str { &self.program }
    /// Podman or Docker.
    pub fn flavour(&self) -> Flavour { self.flavour }
    /// The global arguments put before every subcommand ([`Cli::with_args`]).
    pub fn global_args(&self) -> &[String] { &self.args }
    /// The extra environment of every engine command ([`Cli::with_env`]).
    pub fn engine_env(&self) -> &[(String, String)] { &self.env }
    fn cmd(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args);
        c.envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); } // no console window
        c.stdin(Stdio::null());
        c
    }
    fn out(&self, args: &[&str]) -> Result<(bool, String, String), String> {
        let o = self.cmd().args(args).output().map_err(|e| format!("{} is not available: {e}", self.program))?;
        Ok((o.status.success(), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).trim().to_string()))
    }

    /// Fetch the published image `from` (a registry reference) and tag it `to` (the local name the copies start
    /// from), so a machine that never built the base image gets it by itself (Jcode PGM T-445). `creds` is
    /// `(user, token)` for a private registry: Podman takes it per pull (`--creds`), Docker logs in first (the token
    /// goes in on stdin, never on the command line).
    pub fn pull_as(&self, from: &str, to: &str, creds: Option<(&str, &str)>) -> Result<(), String> {
        let registry = from.split('/').next().unwrap_or(from);
        let mut pull = self.cmd();
        pull.arg("pull");
        match (self.flavour, creds) {
            (Flavour::Podman, Some((user, token))) => {
                pull.arg("--creds").arg(format!("{user}:{token}"));
            }
            (Flavour::Docker, Some((user, token))) => {
                use std::io::Write;
                let mut login = self.cmd();
                login.args(["login", registry, "--username", user, "--password-stdin"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
                let mut child = login.spawn().map_err(|e| format!("{} is not available: {e}", self.program))?;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(token.as_bytes());
                }
                let o = child.wait_with_output().map_err(|e| e.to_string())?;
                if !o.status.success() {
                    return Err(format!("{} login {registry} failed: {}", self.program, String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("")));
                }
            }
            _ => {}
        }
        // a pull of a GB-sized image takes a while: its progress goes to this process's stderr, the person sees it
        let st = pull.arg(from).stdout(Stdio::null()).stderr(Stdio::inherit()).status().map_err(|e| format!("{} is not available: {e}", self.program))?;
        if !st.success() {
            return Err(format!("{} pull {from} failed (a private registry needs FORGEJO_TOKEN, or `{} login {registry}`)", self.program, self.program));
        }
        let (ok, _, err) = self.out(&["tag", from, to])?;
        if ok { Ok(()) } else { Err(format!("{} tag {from} {to} failed: {err}", self.program)) }
    }

    /// Whether the image really starts (not only whether it is registered: an engine store whose files were cleaned
    /// away still lists the image, T-445). Runs `true` in a throw-away container with no network.
    pub fn image_starts(&self, image: &str) -> bool {
        self.out(&["run", "--rm", "--network", "none", "--pull=never", "--entrypoint", "true", image]).map(|o| o.0).unwrap_or(false)
    }
}
impl Runtime for Cli {
    fn name(&self) -> &str { &self.program }
    fn available(&self) -> Result<(), String> {
        match self.out(&["version"]) { Ok((true, ..)) => Ok(()), Ok((_, _, e)) => Err(format!("{} does not answer: {}", self.program, e.lines().next().unwrap_or(""))), Err(e) => Err(e) }
    }
    fn image_present(&self, image: &str) -> bool {
        let args: [&str; 3] = match self.flavour { Flavour::Podman => ["image", "exists", image], Flavour::Docker => ["image", "inspect", image] };
        self.out(&args).map(|o| o.0).unwrap_or(false)
    }
    fn run(&self, spec: &RunSpec) -> Result<(), String> {
        let args = spec.args();
        let o = self.cmd().arg("run").args(&args).output().map_err(|e| format!("{} is not available: {e}", self.program))?;
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("the container did not start").to_string()) }
    }
    fn exec(&self, name: &str, argv: &[String], timeout: Duration, sink: &mut dyn FnMut(Stream, &[u8])) -> Result<ExecEnd, String> {
        let mut child = self.cmd().args(["exec", "-w", "/work", name]).args(argv).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{} is not available: {e}", self.program))?;
        let (tx, rx) = mpsc::channel::<(Stream, Vec<u8>)>();
        let mut readers = vec![];
        for (which, pipe) in [(Stream::Stdout, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)), (Stream::Stderr, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>))] {
            let Some(mut pipe) = pipe else { continue };
            let tx = tx.clone();
            readers.push(std::thread::spawn(move || { let mut buf = [0u8; 8192]; while let Ok(n) = pipe.read(&mut buf) { if n == 0 || tx.send((which, buf[..n].to_vec())).is_err() { break; } } }));
        }
        drop(tx);
        let deadline = Instant::now() + timeout;
        let mut timed_out = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((w, bytes)) => sink(w, &bytes),
                Err(mpsc::RecvTimeoutError::Disconnected) => break, // both pipes closed: the command ended
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= deadline && !timed_out { timed_out = true; let _ = child.kill(); }
            if timed_out && Instant::now() >= deadline + Duration::from_secs(3) { break; } // a grandchild holds the pipes open: give up on them
        }
        let status = if timed_out { child.kill().ok(); child.wait().ok() } else { child.wait().ok() };
        for r in readers { if !timed_out { let _ = r.join(); } }
        // what arrived while the last poll was waiting
        while let Ok((w, bytes)) = rx.try_recv() { sink(w, &bytes); }
        Ok(ExecEnd { code: status.and_then(|s| s.code()), timed_out })
    }
    fn exec_line(&self, name: &str, argv: &[String]) -> Option<Vec<String>> {
        let mut l = vec![self.program.clone()]; l.extend(self.args.iter().cloned());
        l.extend(["exec", "-i", "-w", "/work", name].iter().map(|s| s.to_string())); l.extend(argv.iter().cloned());
        Some(l)
    }
    fn spawn(&self, name: &str, argv: &[String]) -> Result<Proc, String> {
        let mut child = self.cmd().args(["exec", "-i", "-w", "/work", name]).args(argv).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{} is not available: {e}", self.program))?;
        let (stdin, stdout, stderr) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
        Ok(Proc { stdin: Box::new(stdin), stdout: Box::new(stdout), stderr: Box::new(stderr), kill: Box::new(move || { let _ = child.kill(); let _ = child.wait(); }) })
    }
    fn remove(&self, name: &str) -> Result<(), String> {
        let (ok, _, err) = self.out(&["rm", "-f", "-t", "0", name])?;
        if ok || err.to_lowercase().contains("no such") { Ok(()) } else { Err(err.lines().last().unwrap_or("could not remove the container").to_string()) }
    }
    fn list(&self, prefix: &str) -> Result<Vec<Found>, String> {
        let (ok, out, err) = self.out(&["ps", "-a", "--filter", &format!("name={prefix}"), "--format", "{{.Names}}\t{{.State}}"])?;
        if !ok { return Err(err.lines().last().unwrap_or("could not list containers").to_string()); }
        Ok(out.lines().filter_map(|l| { let (n, s) = l.split_once('\t')?; let n = n.trim(); if n.starts_with(prefix) { Some(Found { name: n.to_string(), running: s.trim().eq_ignore_ascii_case("running") }) } else { None } }).collect())
    }
    fn purge_dir(&self, dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
        // files written by a container user are owned by a sub-uid of the person (rootless Podman): remove them from inside the user namespace
        if dir.exists() && self.flavour == Flavour::Podman {
            let _ = self.cmd().args(["unshare", "rm", "-rf"]).arg(dir).output();
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_args_are_locked_down() {
        let s = RunSpec { name: "pgm-re-ab12cd34".into(), image: "localhost/pgm-re-base:1.0.1".into(), network: false, cpus: "2".into(), memory: "4g".into(), pids_limit: 1024, cap_add: vec!["SYS_PTRACE".into()], in_dir: "/x/in".into(), out_dir: "/x/out".into(), mounts: vec![], env: vec![] };
        let a = s.args().join(" ");
        for must in ["--rm", "--network none", "--cap-drop ALL", "--cap-add SYS_PTRACE", "--security-opt no-new-privileges", "--pids-limit 1024", "--memory 4g", "--cpus 2", "dst=/work/in", "dst=/work/out", "--pull=never", "--name pgm-re-ab12cd34"] { assert!(a.contains(must), "{must} missing in {a}"); }
        assert!(!a.contains("--privileged") && !a.contains("-v "));
        assert_eq!(a.matches("--mount").count(), 2, "only the two exchange mounts");
        let mut on = s.clone(); on.network = true;
        assert!(!on.args().join(" ").contains("--network"), "network on = the engine's default network");
        assert!(a.ends_with("localhost/pgm-re-base:1.0.1 infinity"));
    }
    #[test]
    fn more_mounts_and_env_go_in_as_asked_and_the_exchange_folders_stay_theirs() {
        let mut s = RunSpec { name: "pgm-mcp-ab12cd34".into(), image: "img".into(), network: false, cpus: "2".into(), memory: "4g".into(), pids_limit: 0, cap_add: vec![], in_dir: "/x/in".into(), out_dir: "/x/out".into(), mounts: vec![], env: vec![] };
        s.mounts = vec![Mount { src: "/srv/ws".into(), dst: "/work/ws".into(), read_only: false }, Mount { src: "/srv/bin/jcodepgm".into(), dst: "/opt/jcodepgm/jcodepgm".into(), read_only: true }];
        s.env = vec![("HOME".into(), "/work/home".into())];
        let a = s.args().join(" ");
        assert!(a.contains("type=bind,src=/srv/ws,dst=/work/ws ") && a.contains("dst=/opt/jcodepgm/jcodepgm,ro") && a.contains("-e HOME=/work/home"), "{a}");
        assert!(a.ends_with("img infinity"));
        let tmp = std::env::temp_dir();
        for bad in ["/work/in", "/work/out/x", "/work", "/", "rel", "/a/../b", "/a,b"] { assert!(Mount { src: tmp.clone(), dst: bad.into(), read_only: false }.check().is_err(), "{bad} must be refused"); }
        assert!(Mount { src: tmp.clone(), dst: "/work/ws".into(), read_only: false }.check().is_ok());
        assert!(Mount { src: tmp.join("not-there-pgm-sandbox"), dst: "/work/ws".into(), read_only: false }.check().is_err());
        assert!(env_ok("HOME", "/x") && !env_ok("1A", "x") && !env_ok("A-B", "x") && !env_ok("A", "x\ny"));
    }

    /// A stand-in engine: a shell script that logs its arguments (and, for `login`, what came in on stdin).
    #[cfg(unix)]
    fn fake_engine(dir: &std::path::Path, fail_pull: bool) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("engine");
        let log = dir.join("log");
        std::fs::write(&script, format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = login ]; then echo \"stdin:$(cat)\" >> '{}'; fi\nif [ \"$1\" = pull ] && [ {} = 1 ]; then exit 1; fi\nexit 0\n",
            log.display(), log.display(), if fail_pull { 1 } else { 0 }
        )).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[test]
    fn pull_as_fetches_with_the_token_and_tags_the_local_name_podman_and_docker() {
        let d = std::env::temp_dir().join(format!("pgm-sandbox-pull-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let podman = Cli { program: fake_engine(&d, false).display().to_string(), flavour: Flavour::Podman, env: vec![], args: vec!["--root".into(), "/s".into()] };
        podman.pull_as("reg.example/team/base:1", "localhost/base:1", Some(("u", "tok"))).unwrap();
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(log.contains("--root /s pull --creds u:tok reg.example/team/base:1"), "{log}");
        assert!(log.contains("--root /s tag reg.example/team/base:1 localhost/base:1"), "{log}");
        std::fs::remove_file(d.join("log")).unwrap();
        let docker = Cli { program: fake_engine(&d, false).display().to_string(), flavour: Flavour::Docker, env: vec![], args: vec![] };
        docker.pull_as("reg.example/team/base:1", "localhost/base:1", Some(("u", "tok"))).unwrap();
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(log.contains("login reg.example --username u --password-stdin") && log.contains("stdin:tok"), "the token goes in on stdin: {log}");
        assert!(!log.lines().any(|l| l.starts_with("pull") && l.contains("tok")), "never on a command line: {log}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_pull_says_how_to_sign_in_and_tags_nothing() {
        let d = std::env::temp_dir().join(format!("pgm-sandbox-pull-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cli = Cli { program: fake_engine(&d, true).display().to_string(), flavour: Flavour::Podman, env: vec![], args: vec![] };
        let e = cli.pull_as("reg.example/team/base:1", "localhost/base:1", None).unwrap_err();
        assert!(e.contains("FORGEJO_TOKEN"), "{e}");
        let log = std::fs::read_to_string(d.join("log")).unwrap();
        assert!(!log.contains("tag "), "{log}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
