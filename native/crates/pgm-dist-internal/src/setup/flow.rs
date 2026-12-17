//! One whole install (or update) with an install code: which file, download, check, put in place, remember, tell the hub.
//! The window and the terminal both run exactly this and only show what it reports.
use pgm_core_internal::{Error, Result};

use super::hub::{Hub, Offer};
use super::place::{self, Ctx, Fetched};
use super::record::Record;
use super::sys::UninstallEntry;
use super::{sums, Env, Os, Product};

/// What the person decided before the install starts.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    /// Jcode PGM Desktop on Linux: the .deb with apt (admin rights asked for), rather than the .tar.gz in the home folder
    pub use_apt: bool,
}
/// What an install reports as it goes.
pub enum Event { Say(String), Progress { name: String, got: u64, total: u64 } }

/// The installed version and the one on offer, for "Install" / "Update" / "Up to date".
pub fn installed(env: &Env, p: Product) -> Option<String> {
    if let Some(r) = Record::load(env, p) { return Some(r.version); }
    // an AI host installed another way says its version in its folder
    if p == Product::AiHost { return std::fs::read_to_string(env.app_dir(p).join("VERSION.txt")).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()); }
    None
}
/// "install" (nothing there), "update" (an older one there), "current" (the same release: nothing to do) or "newer"
/// (the installed one is newer than the offer: never replaced by an older one). `--reinstall` repairs a current one.
pub fn action(installed: Option<&str>, offered: &str) -> &'static str {
    let Some(have) = installed else { return "install" };
    match (release(have), release(offered)) {
        (Some(a), Some(b)) if a == b => "current",
        (Some(a), Some(b)) if a > b => "newer",
        (Some(_), Some(_)) => "update",
        // a version that is not x.y.z: only the same text counts as the same release
        _ if have.trim_start_matches('v') == offered.trim_start_matches('v') => "current",
        _ => "update",
    }
}
/// The release a version names, x.y.z (a leading v and a -pgm.N or other suffix left out).
fn release(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut n = core.split('.').map(|x| x.parse::<u64>().ok());
    Some((n.next()??, n.next()??, n.next().unwrap_or(Some(0))?))
}
/// Can the .deb way be offered here? (Linux, a .deb in the release, apt and a way to ask for admin rights)
pub fn apt_possible(env: &Env, sys: &dyn super::sys::Sys, offer: &Offer) -> bool {
    env.os == Os::Linux && offer.product == Product::JcodePgmDesktop.id() && offer.asset.to_ascii_lowercase().ends_with(".deb") && env.find("apt-get").is_some() && sys.admin_tool().is_some()
}

/// Downloads a file and checks it against SHA256SUMS (when the release has one).
async fn fetch_checked(hub: &Hub, code: &str, name: &str, sums_text: Option<&str>, report: &(dyn Fn(Event) + Sync)) -> Result<Fetched> {
    report(Event::Say(format!("Downloading {name} ...")));
    let bytes = hub.file(code, name, &|got, total| report(Event::Progress { name: name.to_string(), got, total })).await?;
    match sums_text {
        Some(s) => { let h = sums::check(s, name, &bytes)?; report(Event::Say(format!("sha256 checked: {h}"))); }
        None => report(Event::Say(format!("(this release has no SHA256SUMS: {name} came straight from your hub, not checked further)"))),
    }
    Ok(Fetched { name: name.to_string(), bytes })
}

/// Installs or updates what the code is for. `setup_program`: PGM Setup's own bytes, kept for the Uninstall entry.
/// Nothing is put in place unless every file passed its check; the code is used up only when it all worked.
pub async fn install(env: &Env, sys: &dyn super::sys::Sys, hub: &Hub, code: &str, offer: &Offer, choices: &Choices, setup_program: Option<&[u8]>, report: &(dyn Fn(Event) + Sync)) -> Result<Record> {
    let p = Product::from_id(&offer.product).ok_or_else(|| Error::msg(format!("this setup does not know the product {}", offer.product)))?;
    let say = |s: String| report(Event::Say(s));
    let deb = apt_possible(env, sys, offer) && choices.use_apt;
    // the file: the .deb only when asked for, else the other one when there is one
    let first = if p == Product::JcodePgmDesktop && env.os == Os::Linux && !deb && offer.asset.to_ascii_lowercase().ends_with(".deb") { offer.alt.clone() } else { offer.asset.clone() };
    if first.is_empty() { return Err(Error::msg(format!("{} {} has no {} build to install{}.", p.label(), offer.version, if env.os == Os::Windows { "Windows" } else { "Linux" }, if deb || offer.alt.is_empty() { "" } else { " without apt" }))); }
    say(format!("{} {} from {}", p.label(), offer.version, hub.base));
    let sums_text = if offer.sums.is_empty() { None } else {
        let b = hub.file(code, &offer.sums, &|_, _| {}).await?;
        Some(String::from_utf8(b).map_err(|_| Error::msg("SHA256SUMS is not text"))?)
    };
    let file = fetch_checked(hub, code, &first, sums_text.as_deref(), report).await?;
    let ctx = Ctx { env, sys, say: &say };
    let mut rec = match place::install(&ctx, p, &offer.version, &file) {
        Ok(r) => r,
        // apt did not take the .deb: the home-folder way instead, as the person would otherwise have to do by hand
        Err(e) if deb && !offer.alt.is_empty() => {
            say(format!("{e}: putting it in your home folder instead."));
            let alt = fetch_checked(hub, code, &offer.alt, sums_text.as_deref(), report).await?;
            place::install(&ctx, p, &offer.version, &alt)?
        }
        Err(e) => return Err(e),
    };
    rec.hub = hub.base.clone();
    // PGM Setup's own copy, and (Windows) the Uninstall entry that runs it
    if let Some(prog) = setup_program {
        match place::keep_setup(env, prog) {
            Ok(copy) => {
                if env.os == Os::Windows {
                    let location = rec.program.as_ref().and_then(|x| x.parent().map(|d| d.to_path_buf())).or_else(|| rec.host_dir.clone()).unwrap_or_else(|| env.app_dir(p));
                    let e = UninstallEntry { name: p.label(), version: &offer.version, command: format!("\"{}\" --uninstall {}", copy.display(), p.id()), location: &location, icon: rec.program.as_deref() };
                    match sys.uninstall_entry(&Env::uninstall_key(p), &e) { Ok(()) => rec.uninstall_entry = true, Err(e) => say(format!("(no entry in Apps & features: {e})")) }
                } else {
                    say(format!("To uninstall it later: {} --uninstall {}", copy.display(), p.id()));
                }
            }
            Err(e) => say(format!("(could not keep a copy of PGM Setup for uninstalling: {e})")),
        }
    }
    rec.save(env)?;
    if let Err(e) = hub.done(code).await { say(format!("(installed, but the hub did not hear it finished: {e})")); }
    say(format!("{} {} is installed.", p.label(), offer.version));
    Ok(rec)
}

/// Uninstalls a product (no hub needed).
pub fn uninstall(env: &Env, sys: &dyn super::sys::Sys, p: Product, report: &(dyn Fn(Event) + Sync)) -> Result<()> {
    let say = |s: String| report(Event::Say(s));
    place::uninstall(&Ctx { env, sys, say: &say }, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_same_version_is_up_to_date_and_a_newer_one_is_never_replaced_by_an_older() {
        assert_eq!(action(None, "v1.9.3"), "install");
        assert_eq!(action(Some("v1.9.2"), "v1.9.3"), "update");
        assert_eq!(action(Some("v1.9.10"), "v1.10.0-pgm.1"), "update");
        // Sponge, 2026-12-03: "IF it is up to date, it shouldent re-update"
        assert_eq!(action(Some("1.9.3"), "v1.9.3"), "current");
        assert_eq!(action(Some("1.11.1-pgm.1"), "v1.11.1-pgm.1"), "current");
        assert_eq!(action(Some("1.11.1"), "v1.11.1-pgm.1"), "current", "the -pgm.N suffix names the same release");
        assert_eq!(action(Some("1.12.0"), "v1.11.1-pgm.1"), "newer");
    }
}
