//! PGM Setup's logic (board T-454): installing, updating and uninstalling the team's products on Windows and Linux, for
//! one person, without admin rights. Everything a window or a terminal shows is decided here, so the UI only calls it
//! (and Jcode PGM's own updater can share it):
//! - [`trailer`]: the stamp a hub appends to the setup program (hub, single-use install code, product)
//! - [`Product`], [`Os`], [`Env`]: what can be installed and where it goes on each system
//! - [`sums`]: SHA256SUMS; [`archive`]: reading .zip and .tar.gz safely
//! - [`record`]: what an install put where (so an uninstall removes exactly that)
//! - [`place`]: putting a verified download in place, and taking it away again
//! - [`sys`]: what touches the system beyond files (the user PATH, Start menu shortcuts, the Uninstall entry, apt)
//! - [`hub`]: the hub's install routes and its device sign-in; [`flow`]: one whole install, step by step
pub mod archive;
pub mod flow;
pub mod hub;
pub mod place;
pub mod record;
pub mod sums;
pub mod sys;
pub mod trailer;

use std::path::{Path, PathBuf};

/// What PGM Setup installs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Product { JcodePgm, JcodePgmDesktop, AiHost, VrApp }
impl Product {
    pub const ALL: [Product; 4] = [Product::JcodePgm, Product::JcodePgmDesktop, Product::AiHost, Product::VrApp];
    /// The id the hub uses (POST /api/install/code {product}).
    pub fn id(self) -> &'static str { match self { Product::JcodePgm => "jcode-pgm", Product::JcodePgmDesktop => "jcode-pgm-desktop", Product::AiHost => "ai-host", Product::VrApp => "vr-app" } }
    pub fn label(self) -> &'static str { match self { Product::JcodePgm => "Jcode PGM", Product::JcodePgmDesktop => "Jcode PGM Desktop", Product::AiHost => "VibeRoller AI Host", Product::VrApp => "VibeRoller (desktop app)" } }
    pub fn from_id(id: &str) -> Option<Product> { Product::ALL.into_iter().find(|p| p.id() == id) }
    /// A line about it, for the picker.
    pub fn about(self) -> &'static str {
        match self {
            Product::JcodePgm => "The coding agent in your terminal, signed in with your VibeRoller account.",
            Product::JcodePgmDesktop => "Jcode PGM in a desktop window of its own.",
            Product::AiHost => "Makes this computer an AI host for VibeRoller (its own Claude / ChatGPT login, local models).",
            Product::VrApp => "VibeRoller in its own window, with the Tools window and this computer's own features.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os { Linux, Windows }
impl Os {
    pub fn current() -> Os { if cfg!(windows) { Os::Windows } else { Os::Linux } }
    /// As the hub's routes take it (?os=).
    pub fn query(self) -> &'static str { match self { Os::Linux => "linux", Os::Windows => "windows" } }
    pub fn exe(self, name: &str) -> String { match self { Os::Windows => format!("{name}.exe"), Os::Linux => name.to_string() } }
    fn path_sep(self) -> char { match self { Os::Windows => ';', Os::Linux => ':' } }
}

/// The places an install uses: the real ones ([`Env::current`]) or a test's ([`Env::under`]).
#[derive(Clone, Debug)]
pub struct Env {
    pub os: Os,
    pub home: PathBuf,
    /// Windows: %LOCALAPPDATA%; Linux: ~/.local/share
    pub local: PathBuf,
    /// Windows: %APPDATA% (the Start menu is under it); Linux: unused
    pub roaming: PathBuf,
    /// The PATH as this program sees it
    pub path: String,
}
impl Env {
    pub fn current() -> Env {
        let os = Os::current();
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = if os == Os::Windows { var("USERPROFILE").or_else(|| var("HOME")) } else { var("HOME") }.unwrap_or_else(|| PathBuf::from("."));
        let (local, roaming) = match os {
            Os::Windows => (var("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local")), var("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"))),
            Os::Linux => (home.join(".local").join("share"), home.join(".config")),
        };
        Env { os, home, local, roaming, path: std::env::var("PATH").unwrap_or_default() }
    }
    /// Everything under one folder (tests).
    pub fn under(os: Os, root: &Path) -> Env {
        let home = root.to_path_buf();
        let (local, roaming) = match os { Os::Windows => (home.join("AppData").join("Local"), home.join("AppData").join("Roaming")), Os::Linux => (home.join(".local").join("share"), home.join(".config")) };
        Env { os, home, local, roaming, path: String::new() }
    }
    /// PGM Setup's own folder: the install records and its own copy (the Uninstall entry runs that one).
    pub fn state_dir(&self) -> PathBuf { self.local.join(match self.os { Os::Windows => "PGMSetup", Os::Linux => "pgm-setup" }) }
    pub fn setup_copy(&self) -> PathBuf { self.state_dir().join(self.os.exe("pgm-setup")) }
    /// Where Jcode PGM goes when there is none on the PATH to update.
    pub fn jcode_default(&self) -> PathBuf {
        match self.os { Os::Windows => self.local.join("Programs").join("JcodePGM").join("jcodepgm.exe"), Os::Linux => self.home.join(".local").join("bin").join("jcodepgm") }
    }
    /// The folder an unpacked product goes into.
    pub fn app_dir(&self, p: Product) -> PathBuf {
        match (self.os, p) {
            (Os::Windows, Product::JcodePgmDesktop) => self.local.join("Programs").join("JcodePGMDesktop"),
            (Os::Linux, Product::JcodePgmDesktop) => self.local.join("JcodePGM"),
            (Os::Windows, Product::VrApp) => self.local.join("Programs").join("VibeRoller"),
            (Os::Linux, Product::VrApp) => self.local.join("viberoller").join("app"),
            // where `vr-host install` puts the AI host (its install.rs: standard())
            (Os::Windows, Product::AiHost) => self.local.join("VibeRoller").join("AIHost"),
            (Os::Linux, Product::AiHost) => self.local.join("viberoller").join("ai-host"),
            (_, Product::JcodePgm) => self.jcode_default().parent().map(Path::to_path_buf).unwrap_or_default(),
        }
    }
    /// Linux: the menu entry of a product with a window.
    pub fn desktop_entry(&self, p: Product) -> PathBuf { self.local.join("applications").join(if p == Product::VrApp { "viberoller.desktop" } else { "jcodepgm-desktop.desktop" }) }
    /// Windows: its Start menu shortcut.
    pub fn shortcut(&self, p: Product) -> PathBuf { self.roaming.join("Microsoft").join("Windows").join("Start Menu").join("Programs").join(format!("{}.lnk", p.label().replace(" (desktop app)", ""))) }
    /// Windows: the name of its key under HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall.
    pub fn uninstall_key(p: Product) -> String { format!("PGMSetup-{}", p.id()) }
    /// The PATH's folders.
    pub fn path_dirs(&self) -> Vec<PathBuf> { self.path.split(self.os.path_sep()).filter(|s| !s.trim().is_empty()).map(|s| PathBuf::from(s.trim().trim_matches('"'))).collect() }
    pub fn on_path(&self, dir: &Path) -> bool {
        let norm = |p: &Path| { let s = p.to_string_lossy().trim_end_matches(['/', '\\']).to_string(); if self.os == Os::Windows { s.to_ascii_lowercase() } else { s } };
        self.path_dirs().iter().any(|d| norm(d) == norm(dir))
    }
    /// A program of that name on the PATH (the first one).
    pub fn find(&self, name: &str) -> Option<PathBuf> { self.path_dirs().into_iter().map(|d| d.join(self.os.exe(name))).find(|f| f.is_file()) }
    /// Where Jcode PGM goes: an existing one on the PATH this account may write is updated where it is (its link
    /// followed), else the default place.
    pub fn jcode_target(&self) -> PathBuf {
        if let Some(found) = self.find("jcodepgm") {
            let real = std::fs::canonicalize(&found).unwrap_or(found);
            if real.parent().map(writable).unwrap_or(false) && !real.to_string_lossy().contains(&*self.state_dir().to_string_lossy()) { return real; }
        }
        self.jcode_default()
    }
}

/// Can this account write in that folder? (tried, not guessed from the mode)
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".pgm-setup-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"") { Ok(()) => { let _ = std::fs::remove_file(&probe); true } Err(_) => false }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_system_gets_its_own_places() {
        let w = Env::under(Os::Windows, Path::new("/t/w"));
        assert_eq!(w.jcode_default(), Path::new("/t/w/AppData/Local/Programs/JcodePGM/jcodepgm.exe"));
        assert_eq!(w.app_dir(Product::JcodePgmDesktop), Path::new("/t/w/AppData/Local/Programs/JcodePGMDesktop"));
        assert_eq!(w.app_dir(Product::VrApp), Path::new("/t/w/AppData/Local/Programs/VibeRoller"));
        assert_eq!(w.app_dir(Product::AiHost), Path::new("/t/w/AppData/Local/VibeRoller/AIHost"));
        assert_eq!(w.shortcut(Product::JcodePgmDesktop), Path::new("/t/w/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Jcode PGM Desktop.lnk"));
        assert_eq!(w.shortcut(Product::VrApp).file_name().unwrap(), "VibeRoller.lnk");
        assert_eq!(w.setup_copy(), Path::new("/t/w/AppData/Local/PGMSetup/pgm-setup.exe"));
        assert_eq!(Env::uninstall_key(Product::JcodePgm), "PGMSetup-jcode-pgm");
        let l = Env::under(Os::Linux, Path::new("/t/l"));
        assert_eq!(l.jcode_default(), Path::new("/t/l/.local/bin/jcodepgm"));
        assert_eq!(l.app_dir(Product::JcodePgmDesktop), Path::new("/t/l/.local/share/JcodePGM"));
        assert_eq!(l.app_dir(Product::VrApp), Path::new("/t/l/.local/share/viberoller/app"));
        assert_eq!(l.app_dir(Product::AiHost), Path::new("/t/l/.local/share/viberoller/ai-host"));
        assert_eq!(l.desktop_entry(Product::JcodePgmDesktop), Path::new("/t/l/.local/share/applications/jcodepgm-desktop.desktop"));
        assert_eq!(l.setup_copy(), Path::new("/t/l/.local/share/pgm-setup/pgm-setup"));
        for p in Product::ALL { assert_eq!(Product::from_id(p.id()), Some(p)); }
        assert_eq!(Product::from_id("nope"), None);
    }
    #[test]
    fn the_path_is_read_per_system_and_an_existing_jcode_is_updated_where_it_is() {
        let mut w = Env::under(Os::Windows, Path::new("/x"));
        w.path = r#"C:\Windows;"C:\Users\Ann\AppData\Local\Programs\JcodePGM\";;"#.into();
        assert!(w.on_path(Path::new(r"c:\users\ann\appdata\local\programs\jcodepgm")));
        assert!(!w.on_path(Path::new(r"C:\Other")));
        let root = std::env::temp_dir().join(format!("pgm-env-{}", pgm_core_internal::crypto::random_hex(4)));
        let mut l = Env::under(Os::Linux, &root);
        assert_eq!(l.jcode_target(), root.join(".local/bin/jcodepgm"), "nothing on the PATH: the default");
        let own = root.join("opt/bin"); std::fs::create_dir_all(&own).unwrap(); std::fs::write(own.join("jcodepgm"), b"x").unwrap();
        l.path = format!("/nonexistent:{}", own.display());
        assert_eq!(l.jcode_target(), own.join("jcodepgm"), "one on the PATH it may write: updated in place");
        let _ = std::fs::remove_dir_all(&root);
    }
}
