//! Work in a container for accounts outside the team (T-460). Such an account (config.json `"team": false`) uses Work
//! like anyone, but its run must not reach the team's projects, anyone's private things or the hub's data (bridge/:
//! providers.json with every API key, the other accounts' folders). Claude Code's and jcode's own file tools read any
//! path the hub's OS user can (R-c72831), so a tool list cannot confine it: the run's process itself goes into a
//! throw-away container (`podman run --rm -i --name pgm-work-<port>-<run id> …`, pgm-sandbox-internal's
//! [`Foreground`]).
//!
//! What is inside, and nothing else:
//! - the session's worktree (read-write, at its own path) and, for a project, the project's git folder
//!   (`<project>/_repo/.git`, read-write: commits, branches; it holds the project's other branches too, which a member
//!   of the project may see anyway);
//! - the person's private jcode home (read-write: jcode's sessions, the run's mcp.json and prompt overlay), with HOME
//!   in it;
//! - read-only: the jcode binary (and the files its configured arguments name), the MCP relay scripts and the node
//!   that runs them, the files attached to the message.
//!
//! Never: bridge/ as a whole, the shared projects area as a whole, another account's folder ([`Plan::never_whole`] is
//! checked for every mount).
//!
//! Network: Podman's `slirp4netns:allow_host_loopback=true`: the internet (git to Forgejo), and the hub's own port on
//! the host's 127.0.0.1 as 10.0.2.2 (the run's /or-relay for its model calls, /internal/* for its MCP tools, each with
//! the run's own token or secret). Every 127.0.0.1 address in the run's environment and MCP config is rewritten to
//! 10.0.2.2. Trade-off: every service on the host's loopback is reachable from inside (each must still authenticate);
//! Docker cannot reach the host's loopback that way, so with Docker the run gets `--network host` (wider: every host
//! port), which config `work.containerRuntime: "podman"` avoids.
//!
//! Secrets (the Forgejo token, the relay token) travel by NAME only (`-e NAME`, the value in the engine process's own
//! environment), never on a command line. The container keeps the hub user's ids (`--userns=keep-id`), so what the run
//! writes into the worktree belongs to the hub's user as before.
//!
//! A hub that cannot do it (not Linux, no Podman / Docker, no image) refuses the run with a sentence: an outside
//! account's run never runs unconfined. Only OpenRouter models run (Jcode PGM on this hub, [`provider_ok`]); Claude
//! Code, Host Claude, the AI hosts and the Jcode PGM Server are not for it.
//!
//! Config (hub config.json / config.local.json, all optional): `work.containerImage` (default [`DEFAULT_IMAGE`], built
//! once on the server from deploy/work-container/Containerfile), `work.containerRuntime` ("podman" / "docker" /
//! "auto"; else `re.runtime`), `work.containerEngineArgs` and `work.containerEnv` (else `re.engineArgs` / `re.env`: a
//! Podman storage the hub's user can run containers from), `work.containerMemory` ("2g"), `work.containerCpus` ("2"),
//! `work.containerPids` (512).
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use pgm_core_internal::config::Config;
use pgm_sandbox_internal::foreground::{loopback_net, mount_allowed, rewrite_loopback};
use pgm_sandbox_internal::{Cli, Flavour, Foreground, Mount, Runtime};

/// Every Work container's name starts with this, then the hub's port (so a dev hub and a live hub on one machine never
/// remove each other's), then the run id.
pub const PREFIX: &str = "pgm-work-";
/// The image when config `work.containerImage` names none: Debian slim with git, bash and the libraries jcode needs
/// (deploy/work-container/Containerfile; the server builds it once).
pub const DEFAULT_IMAGE: &str = "localhost/vr-work:1";
/// The refusal on a hub that has no container engine it can use.
pub const NEEDS_ENGINE: &str = "Work for accounts outside the team needs Podman or Docker on the hub, and this hub has none it can use, so Work is not available to your account here. The hub's admin installs Podman (Linux) and builds the Work image once (podman build -t localhost/vr-work:1 deploy/work-container).";
/// The refusal for any AI but OpenRouter.
pub const ONLY_OPENROUTER: &str = "Your account is outside the team, so Work runs through OpenRouter (Jcode PGM, in a container of its own): Claude Code, Host Claude and the AI hosts are not available to it. Pick an OpenRouter model in the dropdown.";
/// Where the read-only programs go inside.
const IN_BIN: &str = "/opt/vr/bin";
/// Where the MCP relay scripts go inside.
const IN_MCP: &str = "/opt/vr/mcp";

/// The container settings of one hub (see the module's doc for the config keys).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings { pub runtime: String, pub engine_args: Vec<String>, pub engine_env: Vec<(String, String)>, pub image: String, pub memory: String, pub cpus: String, pub pids: u32 }

impl Settings {
    /// From the hub's config: `work.container*`, the engine falling back to the RE containers' (`re.*`).
    pub fn from_config(cfg: &Config) -> Settings {
        let w = cfg.get("work").cloned().unwrap_or(Value::Null);
        let re = cfg.get("re").cloned().unwrap_or(Value::Null);
        let text = |v: &Value| v.as_str().map(str::trim).filter(|x| !x.is_empty()).map(String::from);
        let list = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>());
        let env = |v: &Value| v.as_object().map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect::<Vec<_>>());
        Settings {
            runtime: text(&w["containerRuntime"]).or_else(|| text(&re["runtime"])).unwrap_or_else(|| "auto".into()),
            engine_args: list(&w["containerEngineArgs"]).or_else(|| list(&re["engineArgs"])).unwrap_or_default(),
            engine_env: env(&w["containerEnv"]).or_else(|| env(&re["env"])).unwrap_or_default(),
            image: text(&w["containerImage"]).unwrap_or_else(|| DEFAULT_IMAGE.into()),
            memory: text(&w["containerMemory"]).unwrap_or_else(|| "2g".into()),
            cpus: text(&w["containerCpus"]).unwrap_or_else(|| "2".into()),
            pids: w["containerPids"].as_u64().filter(|n| *n > 0 && *n <= 100_000).unwrap_or(512) as u32,
        }
    }
    /// The engine's command line with these settings.
    pub fn cli(&self) -> Cli { Cli::named(&self.runtime).with_env(self.engine_env.clone()).with_args(self.engine_args.clone()) }
}

/// May an account outside the team run Work with an AI of this kind? Only OpenRouter (Jcode PGM on this hub, through the
/// run's relay); Err = the sentence for everything else (Claude Code, Host Claude, an AI host's Claude or Jcode PGM).
pub fn provider_ok(kind: &str) -> Result<(), String> { if crate::openrouter::direct_kind(kind) { Ok(()) } else { Err(ONLY_OPENROUTER.into()) } }

/// The name of a run's container on the hub listening on `port`.
pub fn name(port: u16, run: &str) -> String { format!("{PREFIX}{port}-{run}") }

static READY: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);
/// Can this hub run a Work container now (Linux, the engine answers, the image is there)? A good answer is kept 30 s.
/// Err = the sentence the person gets. Blocking (it runs the engine): call it off the async threads.
pub fn ready(st: &Settings) -> Result<(), String> {
    if !cfg!(target_os = "linux") { return Err(NEEDS_ENGINE.into()); }
    let key = format!("{}|{}|{}", st.runtime, st.engine_args.join(" "), st.image);
    if READY.lock().unwrap_or_else(|e| e.into_inner()).get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(30)) { return Ok(()); }
    let cli = st.cli();
    if let Err(e) = cli.available() { return Err(format!("{NEEDS_ENGINE} ({e})")); }
    if !cli.image_present(&st.image) { return Err(format!("Work for accounts outside the team runs in a container, and its image {} is not on this hub yet: the hub's admin builds it once (podman build -t {} deploy/work-container). Try again then.", st.image, st.image)); }
    READY.lock().unwrap_or_else(|e| e.into_inner()).insert(key, Instant::now());
    Ok(())
}

/// A program by name or path → its file on this machine (a name is looked up on PATH). None = not found.
pub fn which(cmd: &str) -> Option<PathBuf> {
    if cmd.contains('/') || cmd.contains('\\') { let p = PathBuf::from(cmd); return std::path::absolute(&p).ok().filter(|p| p.is_file()); }
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|f| f.is_file()))
}
fn base(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into()) }

/// The run's MCP servers as the container sees them: each server's program (node) goes in read-only under /opt/vr/bin,
/// each script it names under /opt/vr/mcp, and every 127.0.0.1 in their environment becomes the host's address for
/// `flavour`. Returns the config to write into the jcode home and the mounts it needs.
pub fn mcp_inside(mcp: &Value, flavour: Flavour) -> (Value, Vec<Mount>) {
    let net = loopback_net(flavour);
    let mut out = mcp.clone(); let mut mounts: Vec<Mount> = vec![];
    let Some(servers) = out["mcpServers"].as_object_mut() else { return (out, mounts) };
    for (_, srv) in servers.iter_mut() {
        if let Some(prog) = srv["command"].as_str().and_then(which) {
            let dst = format!("{IN_BIN}/{}", base(&prog));
            mounts.push(Mount { src: prog, dst: dst.clone(), read_only: true });
            srv["command"] = json!(dst);
        }
        if let Some(args) = srv["args"].as_array_mut() {
            for a in args.iter_mut() {
                let Some(p) = a.as_str().map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) else { continue };
                let dst = format!("{IN_MCP}/{}", base(&p));
                mounts.push(Mount { src: p, dst: dst.clone(), read_only: true });
                *a = json!(dst);
            }
        }
        if let Some(env) = srv["env"].as_object_mut() { for (_, v) in env.iter_mut() { if let Some(t) = v.as_str() { *v = json!(rewrite_loopback(t, net)); } } }
    }
    (out, mounts)
}

/// One run to put in a container.
pub struct Plan<'a> {
    /// the container's name ([`name`])
    pub name: String,
    /// the harness's program on this machine (a path, or a name on PATH) and its arguments
    pub program: &'a str,
    pub args: &'a [String],
    /// how many of the first arguments are the provider's own (`jcode.args`): a file among them goes in read-only too
    pub file_args: usize,
    /// the run's whole environment (provider, relay, harness, Forgejo), host addresses as the hub sees them
    pub env: &'a [(String, String)],
    /// the session's worktree (or scratch folder): the working folder, read-write
    pub worktree: &'a Path,
    /// the project's git folder (read-write), None for a scratch folder
    pub git_dir: Option<PathBuf>,
    /// the run's private jcode home (read-write; HOME is a folder in it)
    pub home: &'a Path,
    /// the files attached to the message (read-only, at their own paths)
    pub files: &'a [PathBuf],
    /// more read-only mounts (the MCP servers': [`mcp_inside`])
    pub extra: Vec<Mount>,
    /// folders that never go in whole (the hub's data folder, the shared projects area, the profiles folder)
    pub never_whole: &'a [PathBuf],
}

/// The process to start for a run in a container: the engine's program, its arguments, the environment to give it.
#[derive(Debug)]
pub struct Built { pub program: String, pub args: Vec<String>, pub env: Vec<(String, String)>, pub name: String }

/// Builds the container run of `p` (no process is started). Err = why it cannot run (a mount that is not there or not
/// allowed, a bad name).
pub fn build(st: &Settings, cli: &Cli, host_ids: Option<(u32, u32)>, p: &Plan) -> Result<Built, String> {
    let flavour = cli.flavour();
    let net = loopback_net(flavour);
    let same = |src: &Path, ro: bool| Mount { src: src.to_path_buf(), dst: src.display().to_string().replace('\\', "/"), read_only: ro };
    let mut mounts: Vec<Mount> = vec![same(p.worktree, false)];
    if let Some(g) = &p.git_dir { mounts.push(same(g, false)); }
    let home_dir = p.home.join("home");
    std::fs::create_dir_all(&home_dir).map_err(|e| format!("Could not prepare {}: {e}", home_dir.display()))?;
    mounts.push(same(p.home, false));
    let prog = which(p.program).ok_or_else(|| format!("{} is not on this hub.", p.program))?;
    let prog_in = format!("{IN_BIN}/{}", base(&prog));
    mounts.push(Mount { src: prog, dst: prog_in.clone(), read_only: true });
    let mut args: Vec<String> = p.args.to_vec();
    for (i, a) in args.iter_mut().enumerate().take(p.file_args) {
        let f = PathBuf::from(a.as_str());
        if f.is_absolute() && f.is_file() { let dst = format!("{IN_BIN}/{i}-{}", base(&f)); mounts.push(Mount { src: f, dst: dst.clone(), read_only: true }); *a = dst; }
    }
    for f in p.files { if f.is_file() { mounts.push(same(f, true)); } }
    mounts.extend(p.extra.iter().cloned());
    // one mount per place inside (the first wins); none that holds a folder that never goes in whole
    let mut seen = std::collections::HashSet::new();
    mounts.retain(|m| seen.insert(m.dst.clone()));
    for m in &mounts { mount_allowed(&m.src, p.never_whole)?; }
    let mut env: Vec<(String, String)> = p.env.iter().filter(|(k, _)| pgm_sandbox_internal::foreground::env_name_ok(k)).map(|(k, v)| (k.clone(), rewrite_loopback(v, net))).collect();
    env.retain(|(k, _)| k != "HOME");
    env.push(("HOME".into(), home_dir.display().to_string()));
    let mut names: Vec<String> = vec![];
    for (k, _) in &env { if !names.contains(k) { names.push(k.clone()); } }
    let fg = Foreground { name: p.name.clone(), image: st.image.clone(), flavour, net, cpus: st.cpus.clone(), memory: st.memory.clone(), pids_limit: st.pids, host_ids,
        mounts, env_names: names, labels: vec![("pgm.work".into(), "1".into())], workdir: p.worktree.display().to_string().replace('\\', "/"), program: prog_in, args };
    fg.check()?;
    let mut all = cli.global_args().to_vec(); all.extend(fg.run_args());
    let mut full_env = cli.engine_env().to_vec(); full_env.extend(env);
    Ok(Built { program: cli.program().to_string(), args: all, env: full_env, name: p.name.clone() })
}

/// The owner of a folder (uid, gid): Docker runs the container as them.
pub fn ids_of(dir: &Path) -> Option<(u32, u32)> {
    #[cfg(unix)] { use std::os::unix::fs::MetadataExt; std::fs::metadata(dir).ok().map(|m| (m.uid(), m.gid())) }
    #[cfg(not(unix))] { let _ = dir; None }
}

/// The containers of runs that are going: run id → (settings, container name).
static LIVE: LazyLock<Mutex<HashMap<String, (Settings, String)>>> = LazyLock::new(Mutex::default);
/// A run's container started (so Work's stop can remove it).
pub fn register(run: &str, st: &Settings, name: &str) { LIVE.lock().unwrap_or_else(|e| e.into_inner()).insert(run.to_string(), (st.clone(), name.to_string())); }
/// Is this run in a container?
pub fn is_live(run: &str) -> bool { LIVE.lock().unwrap_or_else(|e| e.into_inner()).contains_key(run) }
/// The run's container is no longer tracked (Some = it was one: its settings and name).
pub fn forget(run: &str) -> Option<(Settings, String)> { LIVE.lock().unwrap_or_else(|e| e.into_inner()).remove(run) }
/// Work stops a run (or it ended): its container is removed (`rm -f`, in the background; nothing when it was not one).
pub fn stop(run: &str) {
    let Some((st, name)) = forget(run) else { return };
    std::thread::spawn(move || { if let Err(e) = st.cli().remove(&name) { eprintln!("[work] could not remove the container {name}: {e}"); } });
}
/// On hub start: the Work containers a previous run of THIS hub (its port) left behind are removed. Blocking; quiet when
/// there is no engine.
pub fn sweep(st: &Settings, port: u16) -> usize {
    if !cfg!(target_os = "linux") { return 0; }
    let cli = st.cli();
    if cli.available().is_err() { return 0; }
    let pre = format!("{PREFIX}{port}-");
    let found = cli.list(&pre).unwrap_or_default();
    for f in &found { let _ = cli.remove(&f.name); }
    if !found.is_empty() { eprintln!("[work] removed {} leftover Work container(s) of accounts outside the team", found.len()); }
    found.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("pgm-wc-{tag}-{}", pgm_core_internal::crypto::random_hex(4))); std::fs::create_dir_all(&d).unwrap(); d }
    fn settings() -> Settings { Settings { runtime: "podman".into(), engine_args: vec!["--root".into(), "/s".into()], engine_env: vec![], image: "localhost/vr-work:1".into(), memory: "2g".into(), cpus: "2".into(), pids: 512 } }

    #[test]
    fn the_settings_come_from_work_then_re_then_defaults() {
        let c = Config { raw: json!({ "re": { "runtime": "podman", "engineArgs": ["--root", "/r"], "env": { "HOME": "/h" } }, "work": { "containerImage": "img:2", "containerPids": 64 } }).as_object().unwrap().clone(), port: 7777 };
        let s = Settings::from_config(&c);
        assert_eq!((s.runtime.as_str(), s.engine_args.clone(), s.image.as_str(), s.pids, s.memory.as_str()), ("podman", vec!["--root".to_string(), "/r".to_string()], "img:2", 64, "2g"));
        assert_eq!(s.engine_env, [("HOME".to_string(), "/h".to_string())]);
        let d = Settings::from_config(&Config { raw: serde_json::Map::new(), port: 7777 });
        assert_eq!((d.runtime.as_str(), d.image.as_str(), d.cpus.as_str()), ("auto", DEFAULT_IMAGE, "2"));
    }

    #[test]
    fn only_openrouter_runs_for_an_account_outside_the_team() {
        assert!(provider_ok(crate::openrouter::KIND).is_ok());
        for k in ["host", "host-claude", "anthropic", "claude-cli", "host-jcode", "jcode", "openai", ""] { assert_eq!(provider_ok(k).unwrap_err(), ONLY_OPENROUTER, "{k}"); }
        assert_eq!(name(7777, "ab12"), "pgm-work-7777-ab12");
    }

    #[test]
    fn the_mcp_servers_go_in_read_only_and_reach_the_hub_through_the_hosts_loopback() {
        let d = tmp("mcp"); let js = d.join("board-mcp.js"); std::fs::write(&js, "x").unwrap();
        let node = std::env::current_exe().unwrap();
        let mcp = json!({ "mcpServers": { "board": { "command": node.display().to_string(), "args": [js.display().to_string()], "env": { "MILLS_BRIDGE": "http://127.0.0.1:7777", "MILLS_INTERNAL": "s3cret" } } } });
        let (inside, mounts) = mcp_inside(&mcp, Flavour::Podman);
        let b = &inside["mcpServers"]["board"];
        assert!(b["command"].as_str().unwrap().starts_with("/opt/vr/bin/")); assert_eq!(b["args"][0], "/opt/vr/mcp/board-mcp.js");
        assert_eq!(b["env"]["MILLS_BRIDGE"], "http://10.0.2.2:7777"); assert_eq!(b["env"]["MILLS_INTERNAL"], "s3cret");
        assert!(mounts.iter().all(|m| m.read_only) && mounts.len() == 2);
        let (docker, _) = mcp_inside(&mcp, Flavour::Docker);
        assert_eq!(docker["mcpServers"]["board"]["env"]["MILLS_BRIDGE"], "http://127.0.0.1:7777", "Docker uses the host's network");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn only_the_worktree_its_git_folder_and_the_jcode_home_go_in_and_secrets_stay_off_the_command_line() {
        let area = tmp("area"); let data = tmp("data");
        let wt = area.join("proj").join("buddy"); let git = area.join("proj").join("_repo").join(".git");
        let home = data.join("profiles").join("buddy").join("jcode-home");
        for d in [&wt, &git, &home] { std::fs::create_dir_all(d).unwrap(); }
        let other = area.join("proj").join("alice"); std::fs::create_dir_all(&other).unwrap();
        let att = data.join("files").join("a.png"); std::fs::create_dir_all(att.parent().unwrap()).unwrap(); std::fs::write(&att, "png").unwrap();
        let jarg = data.join("fake-jcode.js"); std::fs::write(&jarg, "x").unwrap();
        let prog = std::env::current_exe().unwrap();
        let args = vec![jarg.display().to_string(), "run".into(), "--ndjson".into(), "hello /etc/passwd".into()];
        let env = vec![("JCODE_OPENROUTER_API_BASE".to_string(), "http://127.0.0.1:7777/or-relay/tok".to_string()), ("FORGEJO_TOKEN".to_string(), "fj-secret".to_string()), ("bad name".to_string(), "x".to_string()), ("HOME".to_string(), "/root".to_string())];
        let never = vec![data.clone(), area.clone(), data.join("profiles")];
        let cli = Cli::podman().with_args(vec!["--root".into(), "/s".into()]);
        let plan = Plan { name: name(7777, "ab12cd34"), program: prog.to_str().unwrap(), args: &args, file_args: 1, env: &env, worktree: &wt, git_dir: Some(git.clone()), home: &home, files: std::slice::from_ref(&att), extra: vec![], never_whole: &never };
        let b = build(&settings(), &cli, None, &plan).unwrap();
        let j = b.args.join(" ");
        assert_eq!(b.program, "podman"); assert_eq!(&b.args[..3], ["--root", "/s", "run"]);
        for m in [format!("src={0},dst={0} ", wt.display()), format!("src={0},dst={0} ", git.display()), format!("src={0},dst={0} ", home.display()), format!("src={0},dst={0},ro", att.display()), "dst=/opt/vr/bin/0-fake-jcode.js,ro".to_string()] { assert!(j.contains(&m), "{m} missing in {j}"); }
        assert_eq!(j.matches("--mount").count(), 6, "worktree, git, home, the program, its file argument, the attachment: {j}");
        assert!(!j.contains(&format!("src={},", other.display())) && !j.contains(&format!("src={},", area.display())) && !j.contains(&format!("src={},", data.display())), "{j}");
        assert!(j.contains("--userns=keep-id") && j.contains("--network slirp4netns:allow_host_loopback=true") && j.contains("--memory 2g") && j.contains("--pids-limit 512") && j.contains("--cap-drop ALL"), "{j}");
        assert!(j.contains(&format!("-w {}", wt.display())) && j.contains("--entrypoint /opt/vr/bin/") && j.ends_with("localhost/vr-work:1 /opt/vr/bin/0-fake-jcode.js run --ndjson hello /etc/passwd"), "{j}");
        assert!(!j.contains("fj-secret") && !j.contains("or-relay") && j.contains("-e FORGEJO_TOKEN ") && !j.contains("bad name"), "secrets by name only: {j}");
        let get = |k: &str| b.env.iter().rev().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or_default();
        assert_eq!(get("JCODE_OPENROUTER_API_BASE"), "http://10.0.2.2:7777/or-relay/tok"); assert_eq!(get("FORGEJO_TOKEN"), "fj-secret");
        assert_eq!(get("HOME"), home.join("home").display().to_string()); assert!(home.join("home").is_dir());
        // a worktree that is the whole shared area (or the hub's data) is refused, never mounted
        let wide = Plan { worktree: &area, git_dir: None, files: &[], ..plan };
        assert!(build(&settings(), &cli, None, &wide).unwrap_err().contains("never goes into a container whole"));
        let _ = std::fs::remove_dir_all(area); let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn docker_runs_as_the_hub_user_on_the_hosts_network() {
        let d = tmp("dock"); let home = d.join("jh"); std::fs::create_dir_all(&home).unwrap();
        let prog = std::env::current_exe().unwrap();
        let env = vec![("JCODE_OPENROUTER_API_BASE".to_string(), "http://127.0.0.1:7777/or-relay/t".to_string())];
        let plan = Plan { name: name(1, "x"), program: prog.to_str().unwrap(), args: &[], file_args: 0, env: &env, worktree: &d, git_dir: None, home: &home, files: &[], extra: vec![], never_whole: &[] };
        let b = build(&settings(), &Cli::docker(), Some((1002, 1003)), &plan).unwrap();
        let j = b.args.join(" ");
        assert!(j.contains("--user 1002:1003") && j.contains("--network host") && !j.contains("keep-id"), "{j}");
        assert!(b.env.iter().any(|(k, v)| k == "JCODE_OPENROUTER_API_BASE" && v.starts_with("http://127.0.0.1:")));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_stopped_run_forgets_its_container() {
        register("run-t460", &settings(), "pgm-work-1-run-t460");
        assert!(is_live("run-t460"));
        assert_eq!(forget("run-t460").map(|x| x.1), Some("pgm-work-1-run-t460".to_string()));
        assert!(!is_live("run-t460"));
        stop("run-t460"); // no longer tracked: nothing to remove
    }
}
