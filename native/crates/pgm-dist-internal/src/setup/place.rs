//! Putting a verified download in place, per product and system, and taking it away again. Only bytes that already
//! passed their checks come here ([`super::flow`] checks them first): whatever fails before this point installs nothing.
//!
//! - Jcode PGM: the one program, updated where it is when one is on the PATH (and this account may write there), else
//!   ~/.local/bin (Linux) or %LOCALAPPDATA%\Programs\JcodePGM, put on the user PATH (Windows).
//! - Jcode PGM Desktop: the .deb with apt (Linux, when the person agreed), else its .tar.gz / .zip unpacked into its own
//!   folder with a menu entry (Linux) or a Start menu shortcut (Windows).
//! - The VibeRoller desktop app: its zip unpacked the same way.
//! - The AI host: its zip unpacked in a temporary folder and `vr-host install` run from there (it knows where the host
//!   goes, keeps an earlier host's settings and starts it).
use pgm_core_internal::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::archive::{self, Item, Kind};
use super::record::{make_dirs, Record};
use super::sys::Sys;
use super::{Env, Os, Product};

/// A downloaded file (already checked).
pub struct Fetched { pub name: String, pub bytes: Vec<u8> }

/// Writes a program file next to its place and moves it over the old one (a running program keeps its old file; on
/// Windows, where a running program cannot be replaced, the old one is moved aside to `<name>.old` first).
pub fn write_file(dest: &Path, bytes: &[u8], exec: bool) -> Result<()> {
    let name = dest.file_name().ok_or_else(|| Error::msg("no file name"))?.to_string_lossy().to_string();
    let tmp = dest.with_file_name(format!("{name}.pgm-new"));
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }))?; }
    let _ = exec;
    if std::fs::rename(&tmp, dest).is_ok() { return Ok(()); }
    let old = dest.with_file_name(format!("{name}.old"));
    let _ = std::fs::remove_file(&old);
    let moved = std::fs::rename(dest, &old);
    if let Err(e) = std::fs::rename(&tmp, dest) {
        if moved.is_ok() { let _ = std::fs::rename(&old, dest); }
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::msg(format!("could not write {}: {e}", dest.display())));
    }
    Ok(())
}
fn local_path(dir: &Path, rel: &str) -> PathBuf { rel.split('/').fold(dir.to_path_buf(), |p, s| p.join(s)) }

/// Unpacks package items into a folder, noting every file and folder made.
pub fn put_tree(rec: &mut Record, dir: &Path, items: &[Item]) -> Result<()> {
    make_dirs(rec, dir)?;
    for it in items {
        let target = local_path(dir, &it.path);
        match &it.kind {
            Kind::Dir => make_dirs(rec, &target)?,
            Kind::File { data, exec } => {
                if let Some(p) = target.parent() { make_dirs(rec, p)?; }
                write_file(&target, data, *exec)?;
                rec.wrote(&target);
            }
            Kind::Link(_to) => {
                #[cfg(unix)]
                {
                    if let Some(p) = target.parent() { make_dirs(rec, p)?; }
                    let _ = std::fs::remove_file(&target);
                    std::os::unix::fs::symlink(_to, &target)?;
                    rec.wrote(&target);
                }
            }
        }
    }
    Ok(())
}

/// The program to start in an unpacked product.
fn program_in(os: Os, p: Product, dir: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    let name = |f: &Path| f.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let runnable = |f: &Path| -> bool {
        let n = name(f);
        if n.contains(".so") { return false; }
        match os {
            Os::Windows => n.ends_with(".exe"),
            Os::Linux => {
                #[cfg(unix)]
                { use std::os::unix::fs::PermissionsExt; std::fs::symlink_metadata(f).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false) }
                #[cfg(not(unix))]
                { !n.contains('.') }
            }
        }
    };
    let cands: Vec<&PathBuf> = files.iter().filter(|f| f.strip_prefix(dir).map(|r| r.components().count() <= 2).unwrap_or(false) && runnable(f)).collect();
    let pick = |want: &dyn Fn(&str) -> bool| cands.iter().find(|f| want(&name(f))).map(|f| f.to_path_buf());
    match p {
        Product::VrApp => pick(&|n| n == "vr-desktop" || n == "vr-desktop.exe"),
        _ => pick(&|n| n.contains("desktop")).or_else(|| pick(&|n| n.contains("jcode"))),
    }
}
/// A Linux menu entry.
fn desktop_entry(name: &str, exec: &Path, icon: Option<&Path>) -> String {
    let mut s = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\"\n", exec.display());
    if let Some(i) = icon { s.push_str(&format!("Icon={}\n", i.display())); }
    s.push_str("Categories=Development;\nTerminal=false\n");
    s
}

/// What [`install`] needs to know besides the file.
pub struct Ctx<'a> { pub env: &'a Env, pub sys: &'a dyn Sys, pub say: &'a (dyn Fn(String) + Sync) }

/// Puts a checked download of a product in place: the new record (not saved yet), with what the version before it put
/// there and this one did not already removed.
pub fn install(c: &Ctx, p: Product, version: &str, f: &Fetched) -> Result<Record> {
    let (env, sys, say) = (c.env, c.sys, c.say);
    let old = Record::load(env, p);
    let mut rec = Record::new(p, version);
    if let Some(o) = &old { rec.dirs = o.dirs.clone(); rec.path_dir = o.path_dir.clone(); rec.uninstall_entry = o.uninstall_entry; rec.hub = o.hub.clone(); }
    // PGM Setup's own folder (its records, its copy) counts as made by the first install, so the last uninstall takes it
    make_dirs(&mut rec, &env.state_dir())?;
    let lower = f.name.to_ascii_lowercase();
    match p {
        Product::JcodePgm => {
            // the one we installed before, else one on the PATH, else the default place
            let dest = old.as_ref().and_then(|o| o.program.clone()).filter(|x| x.is_file()).unwrap_or_else(|| env.jcode_target());
            let dir = dest.parent().map(Path::to_path_buf).unwrap_or_default();
            make_dirs(&mut rec, &dir)?;
            write_file(&dest, &f.bytes, true)?;
            rec.wrote(&dest);
            rec.program = Some(dest.clone());
            say(format!("Put {} in place.", dest.display()));
            match env.os {
                Os::Windows => { if sys.add_user_path(&dir)? { rec.path_dir = Some(dir.clone()); say(format!("Added {} to your PATH (new terminals see it).", dir.display())); } }
                Os::Linux => { if !env.on_path(&dir) { say(format!("Add {} to your PATH (e.g. in ~/.profile: export PATH=\"{}:$PATH\"), then run: jcodepgm", dir.display(), dir.display())); } }
            }
        }
        Product::JcodePgmDesktop if lower.ends_with(".deb") => {
            let apt = env.find("apt-get").ok_or_else(|| Error::msg("apt-get is not here"))?;
            let tmp = std::env::temp_dir().join(format!("pgm-setup-{}", pgm_core_internal::crypto::random_hex(6)));
            std::fs::create_dir_all(&tmp)?;
            #[cfg(unix)]
            { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)); }
            let deb = tmp.join(&f.name);
            let res = (|| -> Result<String> {
                write_file(&deb, &f.bytes, false)?;
                let name = Mutex::new(String::new());
                let dpkg = env.find("dpkg-deb").unwrap_or_else(|| PathBuf::from("dpkg-deb"));
                sys.run(&dpkg, &["--field", &deb.to_string_lossy(), "Package"], false, &|l| { let mut n = name.lock().unwrap_or_else(|e| e.into_inner()); if n.is_empty() { *n = l.trim().to_string(); } })?;
                say(format!("Installing {} with apt ({} asks for your password) ...", f.name, sys.admin_tool().unwrap_or("it")));
                let code = sys.run(&apt, &["install", "-y", &deb.to_string_lossy()], true, &|l| say(l))?;
                if code != 0 { return Err(Error::msg(format!("apt did not install it (exit {code})"))); }
                Ok(name.into_inner().unwrap_or_default())
            })();
            let _ = std::fs::remove_dir_all(&tmp);
            let pkg = res?;
            rec.deb = Some(if pkg.is_empty() { "jcode-pgm-desktop".into() } else { pkg });
            say("Installed with apt: open it from your applications menu.".into());
        }
        Product::JcodePgmDesktop | Product::VrApp => {
            let items = archive::without_top(archive::read(&f.name, &f.bytes)?);
            let dir = env.app_dir(p);
            put_tree(&mut rec, &dir, &items)?;
            let exe = program_in(env.os, p, &dir, &rec.files).ok_or_else(|| Error::msg(format!("installed to {}, but found no program in it to start", dir.display())))?;
            rec.program = Some(exe.clone());
            match env.os {
                Os::Linux => {
                    let icon = rec.files.iter().find(|f| f.extension().map(|e| e == "png").unwrap_or(false)).cloned();
                    let entry = env.desktop_entry(p);
                    if let Some(d) = entry.parent() { make_dirs(&mut rec, d)?; }
                    write_file(&entry, desktop_entry(p.label(), &exe, icon.as_deref()).as_bytes(), false)?;
                    rec.wrote(&entry);
                    say(format!("Installed to {} (start it from your applications menu, or run: {}).", dir.display(), exe.display()));
                }
                Os::Windows => {
                    let lnk = env.shortcut(p);
                    sys.shortcut(&lnk, &exe, &dir, p.label())?;
                    rec.wrote(&lnk);
                    say(format!("Installed to {} with a Start menu shortcut.", dir.display()));
                }
            }
        }
        Product::AiHost => {
            let items = archive::without_top(archive::read(&f.name, &f.bytes)?);
            let tmp = std::env::temp_dir().join(format!("pgm-setup-{}", pgm_core_internal::crypto::random_hex(6)));
            let mut scratch = Record::default();
            // the standard folder (where `vr-host install` puts a first host), made here so the record notes it and an
            // uninstall takes it when it is empty again; an earlier host elsewhere is still the one updated
            let made_before = rec.dirs.len();
            make_dirs(&mut rec, &env.app_dir(p))?;
            let res = (|| -> Result<()> {
                put_tree(&mut scratch, &tmp, &items)?;
                let exe = tmp.join(env.os.exe("vr-host"));
                if !exe.is_file() { return Err(Error::msg("the package has no vr-host")); }
                say("Running vr-host install (it installs the AI host or updates the one you have, keeping its settings) ...".into());
                let code = sys.run(&exe, &["install"], false, &|l| say(l))?;
                if code != 0 { return Err(Error::msg(format!("vr-host install failed (exit {code})"))); }
                Ok(())
            })();
            let _ = std::fs::remove_dir_all(&tmp);
            if res.is_err() { let mut made = rec.dirs.split_off(made_before); remove_empty_dirs(&mut made); }
            res?;
            let dir = env.app_dir(p);
            rec.host_dir = Some(dir.clone());
            rec.program = Some(dir.join(env.os.exe("vr-host")));
            say("A new host needs its own settings: VibeRoller → AI Admin → My AI hosts.".into());
        }
    }
    // what the version before put there and this one did not
    if let Some(o) = &old {
        for f in o.files.iter().filter(|f| !rec.files.contains(f)) { let _ = std::fs::remove_file(f); }
        if o.deb.is_some() && rec.deb.is_none() { rec.deb = o.deb.clone(); }
    }
    Ok(rec)
}

/// The folders noted that are gone or empty now come off the list (deepest first), the empty ones removed.
fn remove_empty_dirs(dirs: &mut Vec<PathBuf>) {
    let mut sorted = dirs.clone();
    sorted.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in &sorted { if d.is_dir() && std::fs::read_dir(d).map(|mut r| r.next().is_none()).unwrap_or(false) { let _ = std::fs::remove_dir(d); } }
    dirs.retain(|d| d.is_dir());
}

/// What a host that ran leaves in its folder besides its settings and log: its lock files (pgm-ai-internal host::folder)
const HOST_LOCKS: [&str; 2] = ["ai-node.instance", "ai-node.lock"];

/// Takes a product away: exactly what its record says was put there.
pub fn uninstall(c: &Ctx, p: Product) -> Result<()> {
    let (env, sys, say) = (c.env, c.sys, c.say);
    let Some(mut rec) = Record::load(env, p) else { return Err(Error::msg(format!("{} was not installed with PGM Setup here: nothing to uninstall.", p.label()))) };
    if p == Product::AiHost {
        let dir = rec.host_dir.clone().unwrap_or_else(|| env.app_dir(p));
        let exe = dir.join(env.os.exe("vr-host"));
        if exe.is_file() {
            say("Stopping the AI host and its start at boot ...".into());
            let _ = sys.run(&exe, &["stop", "--now"], false, &|l| say(l));
            let _ = sys.run(&exe, &["boot", "off"], false, &|l| say(l));
        }
        for n in ["vr-host", "vr-hostw"] { for f in [env.os.exe(n), format!("{}.old", env.os.exe(n))] { let _ = std::fs::remove_file(dir.join(f)); } }
        for n in ["README.txt", "VERSION.txt"].into_iter().chain(HOST_LOCKS) { let _ = std::fs::remove_file(dir.join(n)); }
        match env.os {
            Os::Linux => { let link = env.home.join(".local").join("bin").join("vr-host"); if std::fs::read_link(&link).map(|t| t == exe).unwrap_or(false) { let _ = std::fs::remove_file(&link); } }
            Os::Windows => { let _ = sys.remove_user_path(&dir); }
        }
        say(format!("The AI host's settings and logs stay in {} (ai-node.json): delete that folder to remove them too.", dir.display()));
    }
    // the app carries vr-host: a host that ran from its folder (and has ended: its files are going) left its lock there
    if p == Product::VrApp { if let Some(dir) = rec.program.as_ref().and_then(|x| x.parent()) { for n in HOST_LOCKS { let _ = std::fs::remove_file(dir.join(n)); } } }
    if let Some(pkg) = &rec.deb {
        let apt = env.find("apt-get").unwrap_or_else(|| PathBuf::from("apt-get"));
        say(format!("Removing the package {pkg} with apt ..."));
        let code = sys.run(&apt, &["remove", "-y", pkg], true, &|l| say(l))?;
        if code != 0 { return Err(Error::msg(format!("apt did not remove {pkg} (exit {code}): nothing else was changed."))); }
    }
    let mut left = vec![];
    for f in &rec.files {
        for x in [f.clone(), f.with_file_name(format!("{}.old", f.file_name().unwrap_or_default().to_string_lossy())), f.with_file_name(format!("{}.pgm-new", f.file_name().unwrap_or_default().to_string_lossy()))] {
            if x.symlink_metadata().is_ok() && std::fs::remove_file(&x).is_err() && x == *f { left.push(f.clone()); }
        }
    }
    if let Some(d) = &rec.path_dir { let _ = sys.remove_user_path(d); }
    if rec.uninstall_entry { let _ = sys.remove_uninstall_entry(&Env::uninstall_key(p)); }
    Record::remove(env, p);
    if !left.is_empty() { say(format!("Could not remove {} file(s) (in use?): {}", left.len(), left.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", "))); }
    // the last product gone: PGM Setup's own copy and folder go too
    if Record::all(env).is_empty() {
        let copy = env.setup_copy();
        if copy.exists() { sys.delete_later(&copy); }
    }
    remove_empty_dirs(&mut rec.dirs);
    say(format!("{} is uninstalled.", p.label()));
    Ok(())
}

/// Keeps PGM Setup itself (without its stamp: the install code never stays on disk) where the Uninstall entry finds it.
pub fn keep_setup(env: &Env, program: &[u8]) -> Result<PathBuf> {
    let body = super::trailer::strip(program);
    let dest = env.setup_copy();
    std::fs::create_dir_all(env.state_dir())?;
    if std::fs::read(&dest).map(|b| b == body).unwrap_or(false) { return Ok(dest); }
    write_file(&dest, body, true)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::sys::Fake;
    use crate::zip::{zip, Entry};
    fn root(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("pgm-place-{tag}-{}", pgm_core_internal::crypto::random_hex(4))); std::fs::create_dir_all(&d).unwrap(); d }
    fn quiet() -> &'static (dyn Fn(String) + Sync) { &|_| {} }
    fn tree(d: &Path) -> Vec<String> {
        fn walk(d: &Path, base: &Path, out: &mut Vec<String>) { if let Ok(r) = std::fs::read_dir(d) { for e in r.flatten() { let p = e.path(); out.push(p.strip_prefix(base).unwrap().display().to_string()); if p.is_dir() { walk(&p, base, out); } } } }
        let mut v = vec![]; walk(d, d, &mut v); v.sort(); v
    }
    #[test]
    fn jcode_installs_updates_and_uninstalls_to_exactly_what_was_there() {
        let r = root("jcode");
        std::fs::create_dir_all(r.join("Documents")).unwrap(); std::fs::write(r.join("Documents/mine.txt"), b"keep").unwrap();
        let before = tree(&r);
        let env = Env::under(Os::Linux, &r); let sys = Fake::default();
        let c = Ctx { env: &env, sys: &sys, say: quiet() };
        let rec = install(&c, Product::JcodePgm, "v1.9.2", &Fetched { name: "jcodepgm-linux-x86_64".into(), bytes: b"#!/bin/sh\necho 1.9.2\n".to_vec() }).unwrap();
        rec.save(&env).unwrap();
        let bin = r.join(".local/bin/jcodepgm");
        assert_eq!(std::fs::read(&bin).unwrap(), b"#!/bin/sh\necho 1.9.2\n");
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o755); }
        assert_eq!(rec.files, vec![bin.clone()]);
        assert_eq!(rec.dirs, vec![r.join(".local"), r.join(".local/share"), r.join(".local/share/pgm-setup"), r.join(".local/bin")]);
        // an update: the same place, the new bytes, the record's version
        let rec2 = install(&c, Product::JcodePgm, "v1.9.3", &Fetched { name: "jcodepgm-linux-x86_64".into(), bytes: b"new".to_vec() }).unwrap();
        rec2.save(&env).unwrap();
        assert_eq!(std::fs::read(&bin).unwrap(), b"new");
        assert_eq!(Record::load(&env, Product::JcodePgm).unwrap().version, "v1.9.3");
        std::fs::write(env.setup_copy(), b"setup").unwrap();
        uninstall(&c, Product::JcodePgm).unwrap();
        assert_eq!(tree(&r), before, "everything it made is gone, the person's own files stay");
        assert!(sys.calls().iter().any(|x| x.starts_with("delete-later")), "the last product gone: the setup copy goes too");
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn windows_jcode_goes_on_the_user_path_and_comes_off_it() {
        let r = root("win");
        let env = Env::under(Os::Windows, &r); let sys = Fake { path_added: true, ..Default::default() };
        let c = Ctx { env: &env, sys: &sys, say: quiet() };
        let mut rec = install(&c, Product::JcodePgm, "v1.9.3", &Fetched { name: "jcodepgm-windows-x86_64.exe".into(), bytes: b"MZ".to_vec() }).unwrap();
        let dir = r.join("AppData/Local/Programs/JcodePGM");
        assert!(dir.join("jcodepgm.exe").is_file());
        assert_eq!(rec.path_dir.as_deref(), Some(dir.as_path()));
        rec.uninstall_entry = true; rec.save(&env).unwrap();
        uninstall(&c, Product::JcodePgm).unwrap();
        assert!(!dir.exists() && !r.join("AppData/Local/Programs").exists());
        let calls = sys.calls();
        assert!(calls.contains(&format!("path+ {}", dir.display())) && calls.contains(&format!("path- {}", dir.display())) && calls.contains(&"entry- PGMSetup-jcode-pgm".to_string()), "{calls:?}");
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn a_desktop_package_unpacks_with_its_entry_and_an_update_drops_old_files() {
        let r = root("desk");
        let env = Env::under(Os::Linux, &r); let sys = Fake::default();
        let c = Ctx { env: &env, sys: &sys, say: quiet() };
        let pkg = |files: &[(&str, bool)]| zip(&files.iter().map(|(n, x)| Entry { name: format!("JcodePGM/{n}"), data: n.as_bytes().to_vec(), exec: *x, binary: true }).collect::<Vec<_>>());
        let rec = install(&c, Product::JcodePgmDesktop, "v1.0.0", &Fetched { name: "JcodePGM-1.0.0-linux.zip".into(), bytes: pkg(&[("jcodepgm-desktop", true), ("lib/old.so", false), ("icon.png", false)]) }).unwrap();
        rec.save(&env).unwrap();
        let dir = r.join(".local/share/JcodePGM");
        assert_eq!(rec.program, Some(dir.join("jcodepgm-desktop")));
        let entry = std::fs::read_to_string(env.desktop_entry(Product::JcodePgmDesktop)).unwrap();
        assert!(entry.contains(&format!("Exec=\"{}\"", dir.join("jcodepgm-desktop").display())) && entry.contains("Icon="), "{entry}");
        let rec2 = install(&c, Product::JcodePgmDesktop, "v1.1.0", &Fetched { name: "JcodePGM-1.1.0-linux.zip".into(), bytes: pkg(&[("jcodepgm-desktop", true), ("lib/new.so", false)]) }).unwrap();
        rec2.save(&env).unwrap();
        assert!(!dir.join("lib/old.so").exists() && dir.join("lib/new.so").exists() && !dir.join("icon.png").exists());
        std::fs::write(dir.join("user-settings.json"), b"{}").unwrap();
        uninstall(&c, Product::JcodePgmDesktop).unwrap();
        assert_eq!(tree(&r), vec![".local", ".local/share", ".local/share/JcodePGM", ".local/share/JcodePGM/user-settings.json"], "only what it did not put there stays");
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn the_desktop_deb_goes_through_apt_and_the_host_through_vr_host_install() {
        let r = root("deb");
        let mut env = Env::under(Os::Linux, &r);
        let bin = r.join("usr-bin"); std::fs::create_dir_all(&bin).unwrap(); std::fs::write(bin.join("apt-get"), b"").unwrap();
        env.path = bin.display().to_string();
        let sys = Fake { programs: vec!["pkexec".into()], ..Default::default() };
        let c = Ctx { env: &env, sys: &sys, say: quiet() };
        let rec = install(&c, Product::JcodePgmDesktop, "v1.0.0", &Fetched { name: "JcodePGM-1.0.0-linux-amd64.deb".into(), bytes: b"!<arch>\n".to_vec() }).unwrap();
        rec.save(&env).unwrap();
        assert!(rec.deb.is_some() && rec.files.is_empty());
        assert!(sys.calls().iter().any(|x| x.starts_with("run(admin) apt-get install -y ") && x.ends_with("JcodePGM-1.0.0-linux-amd64.deb")), "{:?}", sys.calls());
        uninstall(&c, Product::JcodePgmDesktop).unwrap();
        assert!(sys.calls().iter().any(|x| x.starts_with("run(admin) apt-get remove -y ")));
        let host = zip(&[Entry { name: "VibeRollerAIHost/vr-host".into(), data: b"ELF".to_vec(), exec: true, binary: true }]);
        let rec = install(&c, Product::AiHost, "5.88.0+abc", &Fetched { name: "VibeRollerAIHost-native-linux.zip".into(), bytes: host }).unwrap();
        assert!(sys.calls().iter().any(|x| x == "run vr-host install"));
        assert_eq!(rec.host_dir, Some(r.join(".local/share/viberoller/ai-host")));
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn an_ai_host_and_the_app_uninstall_to_nothing_once_their_host_has_run() {
        // proving ground 2026-12-02: the AI host's folder (made by `vr-host install`, not noted) and the lock file a host
        // leaves (ai-node.instance, ai-node.lock) stayed behind after an uninstall of a host that never had settings
        let r = root("host-gone");
        let before = tree(&r);
        let env = Env::under(Os::Linux, &r); let sys = Fake::default();
        let c = Ctx { env: &env, sys: &sys, say: quiet() };
        let host = zip(&[Entry { name: "VibeRollerAIHost/vr-host".into(), data: b"ELF".to_vec(), exec: true, binary: true }]);
        let rec = install(&c, Product::AiHost, "5.90.1+abc", &Fetched { name: "VibeRollerAIHost-native-linux.zip".into(), bytes: host }).unwrap();
        rec.save(&env).unwrap();
        // what `vr-host install` (the stand-in does not run it) puts there, and what a host that ran and ended leaves
        let dir = env.app_dir(Product::AiHost);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["vr-host", "vr-hostw", "README.txt", "VERSION.txt", "ai-node.instance", "ai-node.lock"] { std::fs::write(dir.join(f), b"x").unwrap(); }
        uninstall(&c, Product::AiHost).unwrap();
        assert_eq!(tree(&r), before, "nothing of the AI host is left");
        // the desktop app carries vr-host too: a host that ran from its folder leaves its lock file there
        let app = zip(&[Entry { name: "VibeRoller/vr-desktop".into(), data: b"ELF".to_vec(), exec: true, binary: true }, Entry { name: "VibeRoller/vr-host".into(), data: b"ELF".to_vec(), exec: true, binary: true }]);
        install(&c, Product::VrApp, "5.90.1+abc", &Fetched { name: "VibeRoller-linux.zip".into(), bytes: app }).unwrap().save(&env).unwrap();
        std::fs::write(env.app_dir(Product::VrApp).join("ai-node.instance"), b"").unwrap();
        uninstall(&c, Product::VrApp).unwrap();
        assert_eq!(tree(&r), before, "nothing of the app is left");
        // settings stay, and so does their folder
        let host = zip(&[Entry { name: "VibeRollerAIHost/vr-host".into(), data: b"ELF".to_vec(), exec: true, binary: true }]);
        install(&c, Product::AiHost, "5.90.1+abc", &Fetched { name: "VibeRollerAIHost-native-linux.zip".into(), bytes: host }).unwrap().save(&env).unwrap();
        std::fs::create_dir_all(&dir).unwrap(); std::fs::write(dir.join("ai-node.json"), b"{}").unwrap(); std::fs::write(dir.join("vr-host"), b"x").unwrap();
        uninstall(&c, Product::AiHost).unwrap();
        assert!(dir.join("ai-node.json").is_file() && !dir.join("vr-host").exists());
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn the_kept_setup_has_no_stamp() {
        let r = root("keep");
        let env = Env::under(Os::Windows, &r);
        let stamped = crate::setup::trailer::stamp(b"MZ setup", &crate::setup::trailer::Stamp { hub: "https://h".into(), code: "a".repeat(48), product: "jcode-pgm".into() });
        let at = keep_setup(&env, &stamped).unwrap();
        assert_eq!(std::fs::read(at).unwrap(), b"MZ setup");
        let _ = std::fs::remove_dir_all(&r);
    }
}
