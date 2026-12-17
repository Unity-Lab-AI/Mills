//! One program run in the foreground inside a throw-away container (T-460): `run --rm -i`, its stdin / stdout / stderr
//! are the caller's pipes, and the container is gone when the program ends. The other half of this crate (the
//! [`crate::Manager`]) keeps copies alive for a person to `exec` into; this is for a program that a caller would
//! otherwise start on the host itself (a Work run of an account outside the team), now confined to the folders it is
//! given.
//!
//! The posture (every run): `--rm -i --pull=never`, every capability dropped, no privilege gain, resource caps, only the
//! listed bind mounts, environment passed by NAME only (`-e NAME`: the value comes from the engine process's own
//! environment, so a secret never stands on a command line other OS users can read in the process list), and the
//! host user's ids kept (Podman `--userns=keep-id`, Docker `--user uid:gid`) so what the program writes into a mounted
//! folder belongs to the same account as before.
use crate::runtime::{env_ok, Flavour, Mount};

/// How a foreground container reaches the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    /// no network at all
    None,
    /// Podman: `slirp4netns:allow_host_loopback=true`: the internet as usual, and the host's 127.0.0.1 at
    /// [`SLIRP_HOST`]. Trade-off: EVERY service listening on the host's loopback is reachable from inside (each must
    /// still authenticate the call); the host's other interfaces are reached as from any outside machine.
    HostLoopback,
    /// The host's own network stack (`--network host`): what Docker needs to reach a service on the host's 127.0.0.1.
    /// Trade-off: the container sees every host interface and port, as a host process would.
    Host,
}

/// Can this be passed as `-e NAME` (letters, digits and _, not starting with a digit)?
pub fn env_name_ok(name: &str) -> bool { env_ok(name, "") }

/// The address the host's own 127.0.0.1 has inside a [`Net::HostLoopback`] container (slirp4netns's fixed gateway).
pub const SLIRP_HOST: &str = "10.0.2.2";

/// The network a flavour uses to reach the host's loopback: Podman's slirp4netns, else the host's network.
pub fn loopback_net(flavour: Flavour) -> Net { match flavour { Flavour::Podman => Net::HostLoopback, Flavour::Docker => Net::Host } }

/// The host's loopback as the container reaches it ("127.0.0.1" unchanged for [`Net::Host`] and [`Net::None`]).
pub fn loopback_for(net: Net) -> &'static str { if net == Net::HostLoopback { SLIRP_HOST } else { "127.0.0.1" } }

/// A text (a URL, an environment value, a config file) with the host's loopback rewritten for the container:
/// `//127.0.0.1`, `//localhost` and `//[::1]` (the authority of a URL) become `//10.0.2.2` under [`Net::HostLoopback`];
/// anything else stays as it is.
pub fn rewrite_loopback(text: &str, net: Net) -> String {
    if net != Net::HostLoopback { return text.to_string(); }
    let to = format!("//{SLIRP_HOST}");
    text.replace("//127.0.0.1", &to).replace("//localhost", &to).replace("//[::1]", &to)
}

/// Everything one foreground run is started with. [`Foreground::run_args`] turns it into the arguments after the
/// engine's own global ones (`podman [--root …] <run_args>`).
#[derive(Clone, Debug)]
pub struct Foreground {
    /// the container's name (letters, digits, `.`, `_`, `-`), so it can be removed by name when the caller stops it
    pub name: String,
    pub image: String,
    pub flavour: Flavour,
    pub net: Net,
    /// `--cpus` ("" = no cap)
    pub cpus: String,
    /// `--memory` ("" = no cap)
    pub memory: String,
    /// `--pids-limit` (0 = no cap)
    pub pids_limit: u32,
    /// the host user's (uid, gid): Docker runs as them (`--user`); Podman keeps them with `--userns=keep-id` whatever this says
    pub host_ids: Option<(u32, u32)>,
    /// the only host folders and files inside, each checked by [`Mount::check`]
    pub mounts: Vec<Mount>,
    /// environment variables passed by name only (`-e NAME`); the engine process must have them set
    pub env_names: Vec<String>,
    /// `--label k=v` (how leftovers are found again)
    pub labels: Vec<(String, String)>,
    /// the working folder inside (absolute)
    pub workdir: String,
    /// the program inside (absolute, or a name on the image's PATH) and its arguments
    pub program: String,
    pub args: Vec<String>,
}

impl Foreground {
    /// Is it safe to start as given? Err = why not (a bad name, a mount that is not there or not allowed, a bad variable name).
    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || self.name.len() > 120 || !self.name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) { return Err(format!("\"{}\" is not a container name.", self.name)); }
        if self.image.trim().is_empty() || self.image.starts_with('-') { return Err("No container image is set.".into()); }
        if !self.workdir.starts_with('/') { return Err(format!("{} is not an absolute folder.", self.workdir)); }
        if self.program.is_empty() || self.program.starts_with('-') { return Err("No program to run.".into()); }
        for m in &self.mounts { m.check()?; }
        for n in &self.env_names { if !env_ok(n, "") { return Err(format!("{n} is not an environment variable name.")); } }
        for (k, v) in &self.labels { if !env_ok(&k.replace('.', "_"), v) || v.contains(',') { return Err(format!("{k} is not a label.")); } }
        Ok(())
    }

    /// The arguments after the engine's global ones: `run --rm -i … --entrypoint <program> <image> <args…>`.
    pub fn run_args(&self) -> Vec<String> {
        let mut a: Vec<String> = ["run", "--rm", "-i", "--pull=never", "--name"].iter().map(|s| s.to_string()).collect();
        a.push(self.name.clone());
        for (k, v) in &self.labels { a.push("--label".into()); a.push(format!("{k}={v}")); }
        match self.net {
            Net::None => { a.push("--network".into()); a.push("none".into()); }
            Net::HostLoopback => { a.push("--network".into()); a.push("slirp4netns:allow_host_loopback=true".into()); }
            Net::Host => { a.push("--network".into()); a.push("host".into()); }
        }
        match (self.flavour, self.host_ids) {
            (Flavour::Podman, _) => a.push("--userns=keep-id".into()),
            (Flavour::Docker, Some((u, g))) => { a.push("--user".into()); a.push(format!("{u}:{g}")); }
            (Flavour::Docker, None) => {}
        }
        if !self.cpus.is_empty() { a.push("--cpus".into()); a.push(self.cpus.clone()); }
        if !self.memory.is_empty() { a.push("--memory".into()); a.push(self.memory.clone()); }
        if self.pids_limit > 0 { a.push("--pids-limit".into()); a.push(self.pids_limit.to_string()); }
        a.push("--cap-drop".into()); a.push("ALL".into());
        a.push("--security-opt".into()); a.push("no-new-privileges".into());
        // --mount (not -v): a path with a colon in it stays one path
        for m in &self.mounts { a.push("--mount".into()); a.push(format!("type=bind,src={},dst={}{}", m.src.display(), m.dst, if m.read_only { ",ro" } else { "" })); }
        for n in &self.env_names { a.push("-e".into()); a.push(n.clone()); }
        a.push("-w".into()); a.push(self.workdir.clone());
        a.push("--entrypoint".into()); a.push(self.program.clone());
        a.push(self.image.clone());
        a.extend(self.args.iter().cloned());
        a
    }
}

/// May this host path be mounted, given folders that must never be inside a container whole (a program's data folder,
/// a shared area)? A source that IS one of them, or holds one of them, is refused; a file or folder inside one is
/// allowed (a person's own folder in the data, one project's worktree in the shared area).
pub fn mount_allowed(src: &std::path::Path, never_whole: &[std::path::PathBuf]) -> Result<(), String> {
    // the real path when it exists (a symlink does not get around it), else the lexical one with every `..` resolved
    let norm = |p: &std::path::Path| -> std::path::PathBuf {
        if let Ok(c) = std::fs::canonicalize(p) { return c; }
        let mut out = std::path::PathBuf::new();
        for c in std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).components() {
            match c { std::path::Component::ParentDir => { out.pop(); } std::path::Component::CurDir => {} c => out.push(c) }
        }
        out
    };
    let s = norm(src);
    for f in never_whole {
        let f = norm(f);
        if f.starts_with(&s) { return Err(format!("{} holds {}, which never goes into a container whole.", s.display(), f.display())); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn spec(dir: &std::path::Path) -> Foreground {
        Foreground { name: "pgm-work-7777-ab12cd34".into(), image: "localhost/vr-work:1".into(), flavour: Flavour::Podman, net: Net::HostLoopback, cpus: "2".into(), memory: "2g".into(), pids_limit: 512, host_ids: Some((1002, 1002)),
            mounts: vec![Mount { src: dir.to_path_buf(), dst: dir.display().to_string(), read_only: false }], env_names: vec!["FORGEJO_TOKEN".into()], labels: vec![("pgm.work".into(), "7777".into())],
            workdir: dir.display().to_string(), program: "/opt/vr/bin/jcodepgm".into(), args: vec!["run".into(), "--ndjson".into(), "hello there".into()] }
    }
    #[test]
    fn a_foreground_run_is_locked_down_and_passes_secrets_by_name_only() {
        let d = std::env::temp_dir();
        let s = spec(&d);
        s.check().unwrap();
        let a = s.run_args();
        assert_eq!(&a[..4], ["run", "--rm", "-i", "--pull=never"]);
        let j = a.join(" ");
        for must in ["--name pgm-work-7777-ab12cd34", "--label pgm.work=7777", "--network slirp4netns:allow_host_loopback=true", "--userns=keep-id", "--cpus 2", "--memory 2g", "--pids-limit 512", "--cap-drop ALL", "--security-opt no-new-privileges", "-e FORGEJO_TOKEN ", "--entrypoint /opt/vr/bin/jcodepgm localhost/vr-work:1 run --ndjson"] { assert!(j.contains(must), "{must} missing in {j}"); }
        assert!(!j.contains("--privileged") && !j.contains("FORGEJO_TOKEN="), "{j}");
        assert_eq!(a.last().unwrap(), "hello there", "the message stays one argument");
        let mut docker = s.clone(); docker.flavour = Flavour::Docker; docker.net = loopback_net(Flavour::Docker);
        let dj = docker.run_args().join(" ");
        assert!(dj.contains("--user 1002:1002") && dj.contains("--network host") && !dj.contains("keep-id"), "{dj}");
        let mut none = s.clone(); none.net = Net::None; assert!(none.run_args().join(" ").contains("--network none"));
    }
    #[test]
    fn bad_names_mounts_and_variables_are_refused() {
        let d = std::env::temp_dir();
        let mut s = spec(&d); s.name = "a b".into(); assert!(s.check().is_err());
        let mut s = spec(&d); s.env_names = vec!["A=B".into()]; assert!(s.check().is_err());
        let mut s = spec(&d); s.mounts.push(Mount { src: d.join("not-there-pgm-fg"), dst: "/x".into(), read_only: true }); assert!(s.check().is_err());
        let mut s = spec(&d); s.workdir = "rel".into(); assert!(s.check().is_err());
        let mut s = spec(&d); s.image = String::new(); assert!(s.check().is_err());
    }
    #[test]
    fn the_hosts_loopback_is_rewritten_only_for_slirp() {
        assert_eq!(rewrite_loopback("http://127.0.0.1:7777/or-relay/x", Net::HostLoopback), "http://10.0.2.2:7777/or-relay/x");
        assert_eq!(rewrite_loopback("http://localhost:9/a", Net::HostLoopback), "http://10.0.2.2:9/a");
        assert_eq!(rewrite_loopback("http.http://127.0.0.1:5/.extraHeader", Net::HostLoopback), "http.http://10.0.2.2:5/.extraHeader");
        assert_eq!(rewrite_loopback("https://git.example/x", Net::HostLoopback), "https://git.example/x");
        assert_eq!(rewrite_loopback("http://127.0.0.1:7777", Net::Host), "http://127.0.0.1:7777");
        assert_eq!(loopback_for(Net::HostLoopback), SLIRP_HOST); assert_eq!(loopback_for(Net::Host), "127.0.0.1");
    }
    #[test]
    fn a_data_folder_or_a_shared_area_never_goes_in_whole() {
        let never = vec![PathBuf::from("/srv/hub/bridge"), PathBuf::from("/srv/shared")];
        assert!(mount_allowed(std::path::Path::new("/srv/hub/bridge"), &never).is_err());
        assert!(mount_allowed(std::path::Path::new("/srv/hub"), &never).is_err(), "a parent holds it");
        assert!(mount_allowed(std::path::Path::new("/srv/shared"), &never).is_err());
        assert!(mount_allowed(std::path::Path::new("/srv/shared/proj/alice"), &never).is_ok(), "one worktree inside is fine");
        assert!(mount_allowed(std::path::Path::new("/srv/hub/bridge/profiles/alice/jcode-home"), &never).is_ok());
        assert!(mount_allowed(std::path::Path::new("/srv/hub/bridge/../bridge"), &never).is_err(), "no way around it with ..");
    }
}
