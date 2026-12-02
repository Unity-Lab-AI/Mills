//! What an install changes beyond its own files, behind one trait so the install logic can be tested with a stand-in:
//! the user PATH and the Uninstall entry (Windows, HKCU: no admin), Start menu shortcuts (Windows, IShellLinkW), running
//! a program (`vr-host install`, apt through pkexec or sudo). On Linux the PATH is left alone (~/.local/bin is on it in
//! most desktops; PGM Setup says so when it is not) and there is no registry.
//! PGM_SETUP_NO_SYSTEM=1 leaves the PATH, the registry and the Start menu alone (the test suite on Windows).
use pgm_core_internal::{Error, Result};
use std::io::BufRead;
use std::path::Path;
use std::process::{Command, Stdio};

/// Windows' "Apps & features" entry of a product.
pub struct UninstallEntry<'a> { pub name: &'a str, pub version: &'a str, pub command: String, pub location: &'a Path, pub icon: Option<&'a Path> }

pub trait Sys: Send + Sync {
    /// Puts a folder on the user PATH: true when it was added (false: it was there already, or nothing is done here).
    fn add_user_path(&self, dir: &Path) -> Result<bool>;
    fn remove_user_path(&self, dir: &Path) -> Result<()>;
    /// A Start menu shortcut (a .lnk) to a program.
    fn shortcut(&self, lnk: &Path, target: &Path, workdir: &Path, description: &str) -> Result<()>;
    fn uninstall_entry(&self, key: &str, e: &UninstallEntry) -> Result<()>;
    fn remove_uninstall_entry(&self, key: &str) -> Result<()>;
    /// Runs a program, each line it prints handed to `say`; `admin`: through pkexec (a window) or sudo (a terminal).
    /// The exit code.
    fn run(&self, prog: &Path, args: &[&str], admin: bool, say: &dyn Fn(String)) -> Result<i32>;
    /// A program of that name is on the PATH.
    fn has(&self, prog: &str) -> bool;
    /// How an admin step would be asked for here ("pkexec", "sudo"), or None when it cannot be.
    fn admin_tool(&self) -> Option<&'static str>;
    /// Removes a file once this program has ended (Windows cannot remove a running program's own file).
    fn delete_later(&self, path: &Path);
}

/// The real system.
pub struct Real { pub env: super::Env, pub gui: bool }
impl Real {
    pub fn new(gui: bool) -> Real { Real { env: super::Env::current(), gui } }
    fn hands_off() -> bool { std::env::var("PGM_SETUP_NO_SYSTEM").map(|v| !v.is_empty() && v != "0").unwrap_or(false) }
}
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl Sys for Real {
    fn add_user_path(&self, _dir: &Path) -> Result<bool> {
        if Self::hands_off() || !cfg!(windows) { return Ok(false); }
        #[cfg(windows)]
        { return win::add_path(_dir); }
        #[allow(unreachable_code)]
        Ok(false)
    }
    fn remove_user_path(&self, _dir: &Path) -> Result<()> {
        if Self::hands_off() { return Ok(()); }
        #[cfg(windows)]
        { return win::remove_path(_dir); }
        #[allow(unreachable_code)]
        Ok(())
    }
    fn shortcut(&self, _lnk: &Path, _target: &Path, _workdir: &Path, _description: &str) -> Result<()> {
        if Self::hands_off() { return Ok(()); }
        #[cfg(windows)]
        { return win::shortcut(_lnk, _target, _workdir, _description); }
        #[allow(unreachable_code)]
        Ok(())
    }
    fn uninstall_entry(&self, _key: &str, _e: &UninstallEntry) -> Result<()> {
        if Self::hands_off() { return Ok(()); }
        #[cfg(windows)]
        { return win::uninstall_entry(_key, _e); }
        #[allow(unreachable_code)]
        Ok(())
    }
    fn remove_uninstall_entry(&self, _key: &str) -> Result<()> {
        if Self::hands_off() { return Ok(()); }
        #[cfg(windows)]
        { return win::remove_uninstall_entry(_key); }
        #[allow(unreachable_code)]
        Ok(())
    }
    fn run(&self, prog: &Path, args: &[&str], admin: bool, say: &dyn Fn(String)) -> Result<i32> {
        let mut c = match (admin, self.admin_tool()) {
            (true, Some(tool)) => { let mut c = Command::new(tool); c.arg(prog); c }
            (true, None) => return Err(Error::msg("there is no way to ask for admin rights here (no pkexec or sudo)")),
            (false, _) => Command::new(prog),
        };
        c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        // a window has no terminal for a question; a terminal keeps its own (sudo's password, vr-host's questions)
        if self.gui { c.stdin(Stdio::null()); }
        #[cfg(windows)]
        { use std::os::windows::process::CommandExt; c.creation_flags(CREATE_NO_WINDOW); }
        let mut child = c.spawn().map_err(|e| Error::msg(format!("could not start {}: {e}", prog.display())))?;
        let err = child.stderr.take();
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let tx2 = tx.clone();
        let t = err.map(|e| std::thread::spawn(move || { for l in std::io::BufReader::new(e).lines().map_while(|l| l.ok()) { let _ = tx2.send(l); } }));
        let out = child.stdout.take();
        let t2 = out.map(|o| std::thread::spawn(move || { for l in std::io::BufReader::new(o).lines().map_while(|l| l.ok()) { let _ = tx.send(l); } }));
        for l in rx { say(l); }
        if let Some(t) = t { let _ = t.join(); }
        if let Some(t) = t2 { let _ = t.join(); }
        Ok(child.wait()?.code().unwrap_or(1))
    }
    fn has(&self, prog: &str) -> bool { self.env.find(prog).is_some() }
    fn admin_tool(&self) -> Option<&'static str> {
        if cfg!(windows) { return None; }
        // a window: pkexec asks in a window of its own; a terminal: sudo asks there
        let tools: &[&'static str] = if self.gui { &["pkexec", "sudo"] } else { &["sudo", "pkexec"] };
        tools.iter().copied().find(|t| self.has(t)).filter(|t| *t != "sudo" || !self.gui || std::env::var_os("SUDO_ASKPASS").is_some())
    }
    fn delete_later(&self, path: &Path) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let line = format!("ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"", path.display(), dir.display());
            let _ = Command::new("cmd.exe").args(["/d", "/c", &line]).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
        #[cfg(not(windows))]
        { let _ = std::fs::remove_file(path); }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    fn err(what: &str, code: windows::Win32::Foundation::WIN32_ERROR) -> Error { Error::msg(format!("{what} (Windows error {})", code.0)) }
    struct Key(HKEY);
    impl Drop for Key { fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.0); } } }
    fn create(sub: &str) -> Result<Key> {
        let mut k = HKEY::default();
        let r = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(sub), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut k, None) };
        if r != ERROR_SUCCESS { return Err(err(&format!("could not open HKCU\\{sub}"), r)); }
        Ok(Key(k))
    }
    fn wide(s: &str) -> Vec<u8> { s.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect() }
    fn set_str(k: &Key, name: &str, v: &str, ty: REG_VALUE_TYPE) -> Result<()> {
        let r = unsafe { RegSetValueExW(k.0, &HSTRING::from(name), None, ty, Some(&wide(v))) };
        if r != ERROR_SUCCESS { return Err(err(&format!("could not write {name}"), r)); }
        Ok(())
    }
    fn set_dword(k: &Key, name: &str, v: u32) -> Result<()> {
        let r = unsafe { RegSetValueExW(k.0, &HSTRING::from(name), None, REG_DWORD, Some(&v.to_le_bytes())) };
        if r != ERROR_SUCCESS { return Err(err(&format!("could not write {name}"), r)); }
        Ok(())
    }
    /// A string value and its type (None when there is none).
    fn get_str(k: &Key, name: &str) -> Option<(String, REG_VALUE_TYPE)> {
        let n = HSTRING::from(name);
        let (mut ty, mut len) = (REG_VALUE_TYPE::default(), 0u32);
        if unsafe { RegQueryValueExW(k.0, &n, None, Some(&mut ty), None, Some(&mut len)) } != ERROR_SUCCESS { return None; }
        let mut buf = vec![0u8; len as usize + 2];
        if unsafe { RegQueryValueExW(k.0, &n, None, Some(&mut ty), Some(buf.as_mut_ptr()), Some(&mut len)) } != ERROR_SUCCESS { return None; }
        let u: Vec<u16> = buf[..len as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((String::from_utf16_lossy(&u).trim_end_matches('\0').to_string(), ty))
    }
    fn norm(s: &str) -> String { s.trim().trim_matches('"').trim_end_matches('\\').to_ascii_lowercase() }
    fn broadcast() {
        let env = HSTRING::from("Environment");
        unsafe { let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(env.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None); }
    }
    pub fn add_path(dir: &Path) -> Result<bool> {
        let k = create("Environment")?;
        let (cur, ty) = get_str(&k, "Path").unwrap_or((String::new(), REG_EXPAND_SZ));
        let d = dir.display().to_string();
        if cur.split(';').any(|p| norm(p) == norm(&d)) { return Ok(false); }
        let new = if cur.trim().is_empty() { d } else { format!("{};{d}", cur.trim_end_matches(';')) };
        set_str(&k, "Path", &new, if ty == REG_SZ { REG_SZ } else { REG_EXPAND_SZ })?;
        broadcast();
        Ok(true)
    }
    pub fn remove_path(dir: &Path) -> Result<()> {
        let k = create("Environment")?;
        let Some((cur, ty)) = get_str(&k, "Path") else { return Ok(()) };
        let d = norm(&dir.display().to_string());
        let kept: Vec<&str> = cur.split(';').filter(|p| !p.trim().is_empty() && norm(p) != d).collect();
        let new = kept.join(";");
        if new != cur { set_str(&k, "Path", &new, ty)?; broadcast(); }
        Ok(())
    }
    pub fn uninstall_entry(key: &str, e: &UninstallEntry) -> Result<()> {
        let k = create(&format!("{UNINSTALL}\\{key}"))?;
        set_str(&k, "DisplayName", e.name, REG_SZ)?;
        set_str(&k, "DisplayVersion", e.version.trim_start_matches('v'), REG_SZ)?;
        set_str(&k, "Publisher", "PsyGraphMedia", REG_SZ)?;
        set_str(&k, "UninstallString", &e.command, REG_SZ)?;
        set_str(&k, "QuietUninstallString", &format!("{} --quiet", e.command), REG_SZ)?;
        set_str(&k, "InstallLocation", &e.location.display().to_string(), REG_SZ)?;
        if let Some(i) = e.icon { set_str(&k, "DisplayIcon", &i.display().to_string(), REG_SZ)?; }
        set_dword(&k, "NoModify", 1)?;
        set_dword(&k, "NoRepair", 1)?;
        Ok(())
    }
    pub fn remove_uninstall_entry(key: &str) -> Result<()> {
        let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!("{UNINSTALL}\\{key}"))) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND { return Err(err("could not remove the Uninstall entry", r)); }
        Ok(())
    }
    pub fn shortcut(lnk: &Path, target: &Path, workdir: &Path, description: &str) -> Result<()> {
        if let Some(d) = lnk.parent() { std::fs::create_dir_all(d)?; }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| Error::msg(format!("could not make a shortcut: {e}")))?;
            link.SetPath(&HSTRING::from(target.as_os_str())).map_err(|e| Error::msg(format!("could not make a shortcut: {e}")))?;
            let _ = link.SetWorkingDirectory(&HSTRING::from(workdir.as_os_str()));
            let _ = link.SetDescription(&HSTRING::from(description));
            let _ = link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0);
            let file: IPersistFile = link.cast().map_err(|e| Error::msg(format!("could not save the shortcut: {e}")))?;
            file.Save(&HSTRING::from(lnk.as_os_str()), true).map_err(|e| Error::msg(format!("could not save the shortcut {}: {e}", lnk.display())))?;
        }
        Ok(())
    }
}

/// A stand-in that only notes what it was asked (tests; never in a build).
#[cfg(test)]
#[derive(Default)]
pub struct Fake { pub calls: std::sync::Mutex<Vec<String>>, pub programs: Vec<String>, pub path_added: bool }
#[cfg(test)]
impl Fake {
    fn note(&self, s: String) { self.calls.lock().unwrap_or_else(|e| e.into_inner()).push(s); }
    pub fn calls(&self) -> Vec<String> { self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}
#[cfg(test)]
impl Sys for Fake {
    fn add_user_path(&self, dir: &Path) -> Result<bool> { self.note(format!("path+ {}", dir.display())); Ok(self.path_added) }
    fn remove_user_path(&self, dir: &Path) -> Result<()> { self.note(format!("path- {}", dir.display())); Ok(()) }
    fn shortcut(&self, lnk: &Path, target: &Path, _w: &Path, _d: &str) -> Result<()> { self.note(format!("lnk {} -> {}", lnk.display(), target.display())); std::fs::create_dir_all(lnk.parent().unwrap_or(Path::new(".")))?; std::fs::write(lnk, b"lnk")?; Ok(()) }
    fn uninstall_entry(&self, key: &str, e: &UninstallEntry) -> Result<()> { self.note(format!("entry+ {key} {}", e.command)); Ok(()) }
    fn remove_uninstall_entry(&self, key: &str) -> Result<()> { self.note(format!("entry- {key}")); Ok(()) }
    fn run(&self, prog: &Path, args: &[&str], admin: bool, _say: &dyn Fn(String)) -> Result<i32> { self.note(format!("run{} {} {}", if admin { "(admin)" } else { "" }, prog.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), args.join(" "))); Ok(0) }
    fn has(&self, prog: &str) -> bool { self.programs.iter().any(|p| p == prog) }
    fn admin_tool(&self) -> Option<&'static str> { self.has("pkexec").then_some("pkexec") }
    fn delete_later(&self, path: &Path) { self.note(format!("delete-later {}", path.display())); let _ = std::fs::remove_file(path); }
}
