//! vr-hostw: starts vr-host (next to it) with the same arguments and no window at all: what "start at sign-in" runs on
//! Windows, so no console flashes up. vr-host itself is a console program on purpose: run from a terminal it uses that
//! terminal, double-clicked it opens one for its dashboard.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    let me = std::env::current_exe().unwrap_or_default();
    let host = me.with_file_name(if cfg!(windows) { "vr-host.exe" } else { "vr-host" });
    recover(&host);
    let mut c = std::process::Command::new(host);
    c.args(std::env::args_os().skip(1)).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */); }
    // waits, so whoever started it (the sign-in) sees one process for as long as the host runs
    std::process::exit(c.status().ok().and_then(|s| s.code()).unwrap_or(1));
}

/// VibeRoller 5.87.0: an update swaps the program in two renames (vr-host.exe → .old, .new → vr-host.exe); a power-off
/// between them left no vr-host.exe, so nothing started at sign-in until the program was put back by hand. When it is
/// missing, the downloaded one (.new) goes in its place, else the previous one (.old).
fn recover(host: &std::path::Path) {
    if host.exists() { return; }
    let name = host.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    for side in ["new", "old"] {
        let f = host.with_file_name(format!("{name}.{side}"));
        if f.exists() && std::fs::rename(&f, host).is_ok() { return; }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_missing_after_a_cut_off_update_is_put_back() {
        let d = std::env::temp_dir().join(format!("vr-hostw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let host = d.join("vr-host.exe");
        std::fs::write(d.join("vr-host.exe.new"), "new").unwrap(); std::fs::write(d.join("vr-host.exe.old"), "old").unwrap();
        super::recover(&host);
        assert_eq!(std::fs::read_to_string(&host).unwrap(), "new", "the downloaded one first");
        std::fs::remove_file(&host).unwrap();
        super::recover(&host);
        assert_eq!(std::fs::read_to_string(&host).unwrap(), "old", "else the previous one");
        std::fs::write(&host, "current").unwrap(); std::fs::write(d.join("vr-host.exe.old"), "x").unwrap();
        super::recover(&host);
        assert_eq!(std::fs::read_to_string(&host).unwrap(), "current", "a program that is there is never touched");
        let _ = std::fs::remove_dir_all(&d);
    }
}
