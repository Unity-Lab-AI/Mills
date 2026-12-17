//! PGM Setup (board T-454): installs, updates and uninstalls Jcode PGM, Jcode PGM Desktop, the VibeRoller AI host and the
//! VibeRoller desktop app, for one person, without admin rights, in a window (egui) or, with no display or `--text`, in
//! the terminal. A copy downloaded from the hub's Download panel carries the hub, a single-use install code and the
//! product at its end (pgm_dist_internal::setup::trailer), so a double-click just works; without one it asks for the
//! hub's address and signs in with a device code the person approves on the page.
//!
//! Everything it does is pgm_dist_internal::setup; this program only shows it.
//!
//!   pgm-setup                        the window (the terminal when there is no display)
//!   pgm-setup --text [--yes]         the terminal; --yes answers yes to every question (no questions without a terminal)
//!   pgm-setup --hub <url> [--product <id>]   another hub / product than the stamp's (signs in)
//!   pgm-setup --apt | --no-apt       Jcode PGM Desktop on Linux: the .deb with apt, or the .tar.gz in the home folder
//!   pgm-setup --uninstall <id> [--quiet]   uninstall (Windows' Apps & features runs this)
//!   pgm-setup --list                 what is installed
//! Products: jcode-pgm, jcode-pgm-desktop, ai-host, vr-app.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod gui;
mod text;

use pgm_dist_internal::setup::Product;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD: &str = match option_env!("VR_VERSION") { Some(v) => v, None => "" };

#[derive(Clone, Debug, Default)]
pub struct Args { pub text: bool, pub yes: bool, pub quiet: bool, pub list: bool, pub hub: Option<String>, pub product: Option<Product>, pub uninstall: Option<Product>, pub apt: Option<bool>, pub reinstall: bool }

fn usage() -> String {
    "PGM Setup: installs, updates and uninstalls the team's programs.\n\n  pgm-setup                     the window (the terminal when there is no display)\n  pgm-setup --text [--yes]      in the terminal; --yes answers every question with yes\n  pgm-setup --hub <url> [--product <id>]   sign in to a hub and install a product\n  pgm-setup --apt | --no-apt    Jcode PGM Desktop on Linux: with apt, or in your home folder\n  pgm-setup --reinstall          put the same version in again (a repair; an up-to-date one is otherwise left alone)\n  pgm-setup --uninstall <id> [--quiet]\n  pgm-setup --list              what is installed\n\nProducts: jcode-pgm, jcode-pgm-desktop, ai-host, vr-app".into()
}
fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = argv.iter();
    let product = |v: Option<&String>| -> Result<Product, String> { let v = v.ok_or("a product is missing")?; Product::from_id(v).ok_or_else(|| format!("unknown product {v} (jcode-pgm, jcode-pgm-desktop, ai-host, vr-app)")) };
    while let Some(x) = it.next() {
        match x.as_str() {
            "--text" | "-t" => a.text = true,
            "--yes" | "-y" => a.yes = true,
            "--quiet" | "--silent" => { a.quiet = true; a.yes = true; a.text = true; }
            "--list" => { a.list = true; a.text = true; }
            "--apt" => a.apt = Some(true),
            "--no-apt" => a.apt = Some(false),
            "--reinstall" => a.reinstall = true,
            "--hub" => a.hub = Some(it.next().ok_or("--hub needs the hub's address")?.clone()),
            "--product" => a.product = Some(product(it.next())?),
            "--uninstall" => a.uninstall = Some(product(it.next())?),
            s if s.starts_with("--hub=") => a.hub = Some(s[6..].to_string()),
            s if s.starts_with("--product=") => a.product = Some(product(Some(&s[10..].to_string()))?),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

/// Windows: a program of the windows subsystem has no console; the terminal it was started from is used when there is
/// one, else (the window could not open) a console of its own.
#[cfg(windows)]
fn console(own: bool) {
    use windows_sys::Win32::System::Console::{AllocConsole, AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe { if AttachConsole(ATTACH_PARENT_PROCESS) == 0 && own { AllocConsole(); } }
}
#[cfg(not(windows))]
fn console(_own: bool) {}

/// A name for this computer (the device sign-in shows it on the page).
pub fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok().filter(|h| !h.trim().is_empty())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()))
        .unwrap_or_else(|| "this computer".into());
    let clean: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || " -_.".contains(*c)).take(40).collect();
    format!("PGM Setup on {clean}")
}

/// Opens an address in the person's browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        let w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let open: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL); }
    }
    #[cfg(not(windows))]
    { let _ = std::process::Command::new("xdg-open").arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn(); }
}

/// This program's own bytes (kept, without its stamp, for uninstalling later).
pub fn own_program() -> Option<Vec<u8>> { std::fs::read(std::env::current_exe().ok()?).ok() }

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.iter().any(|a| a == "--version" || a == "-V") { console(false); println!("pgm-setup {VERSION}{}", if BUILD.is_empty() { String::new() } else { format!(" (VibeRoller {BUILD})") }); return; }
    if argv.iter().any(|a| a == "--help" || a == "-h" || a == "/?") { console(false); println!("{}", usage()); return; }
    let args = match parse(&argv) { Ok(a) => a, Err(e) => { console(false); eprintln!("pgm-setup: {e}\n\n{}", usage()); std::process::exit(2); } };
    let stamp = pgm_dist_internal::setup::trailer::read_self();
    if !args.text && gui::display_available() {
        match gui::run(args.clone(), stamp.clone()) {
            Ok(code) => std::process::exit(code),
            Err(e) => { console(true); eprintln!("(PGM Setup could not open its window ({}): going on here.)", e.trim_end_matches('.')); }
        }
    } else { console(false); }
    std::process::exit(text::run(args, stamp));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments() {
        let v = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let a = parse(&v("--text --yes --hub https://h --product jcode-pgm-desktop --no-apt")).unwrap();
        assert!(a.text && a.yes && a.hub.as_deref() == Some("https://h") && a.product == Some(Product::JcodePgmDesktop) && a.apt == Some(false));
        let u = parse(&v("--uninstall ai-host --quiet")).unwrap();
        assert!(u.uninstall == Some(Product::AiHost) && u.quiet && u.text && u.yes);
        assert!(parse(&v("--product nope")).is_err() && parse(&v("--frobnicate")).is_err() && parse(&v("--hub")).is_err());
        assert!(device_name().starts_with("PGM Setup on "));
    }
}
