//! PGM Setup in the terminal: the same steps as the window (pgm_dist_internal::setup::flow), as lines. Questions only
//! when there is a terminal to answer them (and none with --yes); the install code and any token are never printed.
use std::io::{BufRead, IsTerminal, Write};

use pgm_core_internal::{Error, Result};
use pgm_dist_internal::setup::flow::{self, Choices, Event};
use pgm_dist_internal::setup::hub::{self, Hub, Offer, Token};
use pgm_dist_internal::setup::sys::Real;
use pgm_dist_internal::setup::trailer::Stamp;
use pgm_dist_internal::setup::{Env, Os, Product};

use crate::Args;

struct Term { tty: bool, yes: bool }
impl Term {
    fn line(&self, q: &str) -> String {
        if !self.tty { return String::new(); }
        print!("{q} "); let _ = std::io::stdout().flush();
        let mut s = String::new(); let _ = std::io::stdin().lock().read_line(&mut s); s.trim().to_string()
    }
    /// yes / no; --yes says yes, no terminal says the default
    fn ask(&self, q: &str, default: bool) -> bool {
        if self.yes { return true; }
        if !self.tty { return default; }
        let a = self.line(&format!("{q} [{}]", if default { "Y/n" } else { "y/N" })).to_ascii_lowercase();
        if a.is_empty() { default } else { a.starts_with('y') || a.starts_with('j') }
    }
}

fn report(e: Event) {
    match e {
        Event::Say(s) => println!("{s}"),
        Event::Progress { name, got, total } => {
            if !std::io::stderr().is_terminal() || total == 0 { return; }
            eprint!("\r  {name}: {} % ({:.1} of {:.1} MB)   ", got * 100 / total, got as f64 / 1048576.0, total as f64 / 1048576.0);
            if got >= total { eprintln!(); }
        }
    }
}

pub fn run(args: Args, stamp: Option<Stamp>) -> i32 {
    let env = Env::current();
    let sys = Real::new(false);
    let t = Term { tty: std::io::stdin().is_terminal() && std::io::stdout().is_terminal(), yes: args.yes };
    if args.list {
        for p in Product::ALL { println!("{:<20} {}", p.id(), flow::installed(&env, p).unwrap_or_else(|| "not installed".into())); }
        return 0;
    }
    if let Some(p) = args.uninstall {
        let v = flow::installed(&env, p).unwrap_or_default();
        if !t.ask(&format!("Uninstall {} {v}?", p.label()), true) { println!("Nothing was changed."); return 1; }
        return match flow::uninstall(&env, &sys, p, &report) { Ok(()) => 0, Err(e) => { eprintln!("PGM Setup: {e}"); 1 } };
    }
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() { Ok(r) => r, Err(e) => { eprintln!("PGM Setup: {e}"); return 1; } };
    let mut token: Option<(Hub, Token)> = None;
    let code = rt.block_on(install(&args, stamp, &env, &sys, &t, &mut token));
    if let Some((h, tk)) = &token { rt.block_on(h.revoke(tk)); }
    code
}

fn same_hub(a: &str, b: &str) -> bool { a.trim().trim_end_matches('/').eq_ignore_ascii_case(b.trim().trim_end_matches('/')) }

/// Signs in on the hub (device code) and makes an install code: (product, code, offer).
async fn signed(hub: &Hub, args: &Args, stamp_product: Option<Product>, t: &Term, keep: &mut Option<(Hub, Token)>) -> Result<(Product, String, Offer)> {
    // a sign-in needs someone to approve it on the page: a terminal, or a run told where (--hub) and to go on (--yes)
    if !t.tty && !(t.yes && args.hub.is_some()) { return Err(Error::msg("this needs a sign-in on the page: run PGM Setup in a terminal (or with --hub <address> --yes), or download it again from the Download panel")); }
    let tk = hub::sign_in(hub, &crate::device_name(), &|s| {
        let url = if s.verification_url.is_empty() { format!("{}/?device={}", hub.base, s.user_code) } else { s.verification_url.clone() };
        println!("Sign in: open {url} (signed in to VibeRoller) and approve the code {}.", s.user_code);
        if t.tty { crate::open_url(&url); }
    }, &|| false).await?;
    println!("Signed in as {}.", tk.user);
    *keep = Some((Hub::new(&hub.base)?, tk.clone()));
    let p = match args.product.or(stamp_product) {
        Some(p) => p,
        None => {
            for (i, p) in Product::ALL.iter().enumerate() { println!("  {}. {} — {}", i + 1, p.label(), p.about()); }
            let a = t.line("Which one? (1-4)");
            a.parse::<usize>().ok().and_then(|n| Product::ALL.get(n.wrapping_sub(1)).copied()).ok_or_else(|| Error::msg("no product chosen (--product <id> chooses one)"))?
        }
    };
    let code = hub.mint(&tk, p.id()).await?;
    let offer = hub.offer(&code, Os::current()).await?;
    Ok((p, code, offer))
}

async fn install(args: &Args, stamp: Option<Stamp>, env: &Env, sys: &Real, t: &Term, keep: &mut Option<(Hub, Token)>) -> i32 {
    match install_inner(args, stamp, env, sys, t, keep).await { Ok(c) => c, Err(e) => { eprintln!("PGM Setup: {e}"); 1 } }
}
async fn install_inner(args: &Args, stamp: Option<Stamp>, env: &Env, sys: &Real, t: &Term, keep: &mut Option<(Hub, Token)>) -> Result<i32> {
    // the stamp counts unless another hub or product was asked for
    let st = stamp.filter(|s| args.hub.as_deref().map(|h| same_hub(h, &s.hub)).unwrap_or(true) && args.product.map(|p| p.id() == s.product).unwrap_or(true));
    let addr = match (&args.hub, &st) {
        (Some(h), _) => h.clone(),
        (None, Some(s)) => s.hub.clone(),
        (None, None) => {
            let a = t.line("Your VibeRoller address (https://...):");
            if a.is_empty() { return Err(Error::msg("no hub to install from: run it with --hub <address>, or download PGM Setup from the Download panel")); }
            if a.contains("://") { a } else { format!("https://{a}") }
        }
    };
    let hub = Hub::new(&addr)?;
    let stamp_product = st.as_ref().and_then(|s| Product::from_id(&s.product));
    let (p, code, offer) = match &st {
        Some(s) => match hub.offer(&s.code, Os::current()).await {
            Ok(o) => (stamp_product.unwrap_or(Product::JcodePgm), s.code.clone(), o),
            Err(e) if matches!(e.code(), 404 | 410) => {
                println!("This download's install code cannot be used any more ({}). Sign in instead:", e.to_string().trim_end_matches('.'));
                signed(&hub, args, stamp_product, t, keep).await?
            }
            Err(e) => return Err(e),
        },
        None => signed(&hub, args, stamp_product, t, keep).await?,
    };
    let had = flow::installed(env, p);
    let act = flow::action(had.as_deref(), &offer.version);
    println!("{}: installed {}, available {} from {}.", p.label(), had.as_deref().unwrap_or("nothing"), offer.version, hub.base);
    // the same release (or a newer one) is already there: nothing to download (--reinstall repairs a broken install)
    if act == "current" && !args.reinstall { println!("{} {} is up to date; nothing to do (pgm-setup --reinstall puts it in again).", p.label(), had.as_deref().unwrap_or("")); return Ok(0); }
    if act == "newer" && !args.reinstall { println!("{} {} is newer than {} on offer; it stays.", p.label(), had.as_deref().unwrap_or(""), offer.version); return Ok(0); }
    let verb = match act { "update" => "Update", "install" => "Install", _ => "Reinstall" };
    if !t.ask(&format!("{verb} {} {}?", p.label(), offer.version), true) { println!("Nothing was changed."); return Ok(1); }
    let use_apt = flow::apt_possible(env, sys, &offer) && args.apt.unwrap_or_else(|| !t.yes && t.tty && t.ask(&format!("Install it with apt ({} asks for your password)? Otherwise it goes into your home folder.", pgm_dist_internal::setup::sys::Sys::admin_tool(sys).unwrap_or("sudo")), false));
    let prog = crate::own_program();
    flow::install(env, sys, &hub, &code, &offer, &Choices { use_apt }, prog.as_deref(), &report).await?;
    Ok(0)
}
