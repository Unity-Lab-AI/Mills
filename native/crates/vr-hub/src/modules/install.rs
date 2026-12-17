//! One-command installs and updates of the team's products, with the person's VibeRoller sign-in and nothing downloaded
//! by hand (Jcode PGM before 1.9.2 could not update itself; every first install was a manual download):
//!   POST /api/install/code {product}       signed in: a single-use install code for that product, 10 minutes, kept only
//!                                          as its hash → {code, product, expiresAt, expiresIn, commands: {linux, windows}}
//!   GET  /install/<code>.sh | .ps1         no sign-in (the code is the proof): the install script (install/*.tmpl in this
//!                                          crate) with this hub's address, the code, the product and its newest version
//!   GET  /install/<code>/file?asset=       one file of that product's version (the binary, SHA256SUMS); the scripts send
//!        /install/file?asset=              the code in the X-VR-Install-Code header instead, so it is not in a logged URL
//!   POST /install/<code>/done | /install/done (header)   the script finished: the code is used up
//!   GET  /install/<code>/info?os= | /install/info?os= (header)   PGM Setup (T-454): what the code installs on that system
//!                                          (product, version, the file, SHA256SUMS) as JSON; the version is pinned to it
//!   GET  /install/<code>/setup?os=linux|windows   PGM Setup itself (native/dist/<target>/pgm-setup[.exe]) with a stamp
//!                                          appended (pgm_dist_internal::setup::trailer: this hub, the code, the product),
//!                                          so the downloaded program needs no address and no sign-in
//! A code only ever reaches its own product's files, as its person would see them (/api/releases' catalogue, the hub's
//! Forgejo token or the person's own), and only of the version its script was made for. An unknown code is 404, a used or
//! expired one 410. The code is 48 hex characters: the hub's own request log (obs::route_of) shows it as :id.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{answer, releases, Routed};
use crate::front::{Hub, Req};

/// How long a code lives
const LIFE: Duration = Duration::from_secs(600);
/// config "install": {"codeSeconds": n} makes it shorter (the test suite: to see one expire), never longer
fn life(hub: &Hub) -> Duration { hub.cfg.get("install").and_then(|v| v["codeSeconds"].as_u64()).map(|s| Duration::from_secs(s.clamp(1, LIFE.as_secs()))).unwrap_or(LIFE) }
/// How long a dead code is still known (410, not 404)
const REMEMBER: Duration = Duration::from_secs(3600);
/// At most this many live codes per person
const MAX_LIVE: usize = 20;
const SH: &str = include_str!("../../install/install.sh.tmpl");
const PS1: &str = include_str!("../../install/install.ps1.tmpl");
/// What can be installed this way: (product, label). jcode-* come from the release repos (/api/releases), ai-host is the
/// Download panel's own native AI host package.
/// vr-app (T-454: PGM Setup only, no script) is the Download panel's VibeRoller desktop app package.
const PRODUCTS: [(&str, &str); 4] = [("jcode-pgm", "Jcode PGM"), ("jcode-pgm-desktop", "Jcode PGM Desktop"), ("ai-host", "VibeRoller AI Host"), ("vr-app", "VibeRoller (desktop app)")];
const HOST: &str = "ai-host";
const APP: &str = "vr-app";
/// The products that are this hub's own packages (the Download panel's zips), not a release on Forgejo
fn packaged(product: &str) -> bool { product == HOST || product == APP }
/// A packaged product's zips, per system that has one: (file name, zip, version)
fn packages(hub: &Hub, product: &str) -> Vec<(String, std::sync::Arc<Vec<u8>>, String)> {
    ["Linux", "Windows"].iter().filter_map(|os| if product == APP { super::downloads::app_package(hub, os) } else { super::downloads::host_package(hub, os) }).collect()
}

#[derive(Clone)]
struct Code { user: String, product: String, made: Instant, life: Duration, tag: Option<String>, done: bool }
impl Code { fn alive(&self) -> bool { !self.done && self.made.elapsed() < self.life } }
#[derive(Default)]
pub struct Install { codes: Mutex<HashMap<String, Code>> }
enum Look { Alive(String, Code), Dead, Unknown }

impl Install {
    fn mint(&self, user: &str, product: &str, life: Duration) -> Result<String, String> {
        let mut m = self.codes.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, c| c.made.elapsed() < LIFE + REMEMBER);
        if m.values().filter(|c| c.user == user && c.alive()).count() >= MAX_LIVE { return Err("Too many install codes at once: wait a few minutes.".into()); }
        let code = vr_core::crypto::random_hex(24);
        m.insert(vr_core::crypto::sha256_hex(code.as_bytes()), Code { user: user.into(), product: product.into(), made: Instant::now(), life, tag: None, done: false });
        Ok(code)
    }
    fn look(&self, code: &str) -> Look {
        if code.len() != 48 || !code.bytes().all(|b| b.is_ascii_hexdigit()) { return Look::Unknown; }
        let k = vr_core::crypto::sha256_hex(code.to_ascii_lowercase().as_bytes());
        let mut m = self.codes.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, c| c.made.elapsed() < LIFE + REMEMBER);
        match m.get(&k) { Some(c) if c.alive() => Look::Alive(k, c.clone()), Some(_) => Look::Dead, None => Look::Unknown }
    }
    fn pin(&self, key: &str, tag: &str) { if let Some(c) = self.codes.lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) { c.tag = Some(tag.to_string()); } }
    fn finish(&self, key: &str) { if let Some(c) = self.codes.lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) { c.done = true; } }
}

fn label(product: &str) -> Option<&'static str> { PRODUCTS.iter().find(|p| p.0 == product).map(|p| p.1) }
/// a file name or a version that may go into a script and a URL as it is
fn safe(s: &str, extra: &str) -> bool { !s.is_empty() && s.len() <= 200 && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || extra.contains(c)) }
fn safe_origin(s: &str) -> bool { (s.starts_with("https://") || s.starts_with("http://")) && s.chars().all(|c| c.is_ascii_alphanumeric() || ".:/-_[]".contains(c)) }

/// Which files the script for `os` ("Linux" / "Windows") fetches from a release: (main, alternative, SHA256SUMS or "")
fn pick(product: &str, os: &str, names: &[String]) -> (String, String, String) {
    let find = |f: &dyn Fn(&str) -> bool| names.iter().find(|n| f(&n.to_ascii_lowercase())).cloned().unwrap_or_default();
    // one SHA256SUMS for every system, else this system's own (Jcode PGM Desktop: SHA256SUMS-linux, SHA256SUMS-windows)
    let own = format!("sha256sums-{}", os.to_ascii_lowercase());
    let sums = Some(find(&|n| n == "sha256sums")).filter(|s| !s.is_empty()).unwrap_or_else(|| find(&|n| n == own));
    let (a, b) = match (product, os) {
        ("jcode-pgm", "Windows") => (find(&|n| n.ends_with("windows-x86_64.exe")), String::new()),
        ("jcode-pgm", _) => (find(&|n| n.ends_with("linux-x86_64")), String::new()),
        ("jcode-pgm-desktop", "Windows") => (find(&|n| n.contains("windows") && n.ends_with(".zip")), String::new()),
        // the .deb (installed with apt when there is one), and the tar.gz for everyone else
        ("jcode-pgm-desktop", _) => (find(&|n| n.ends_with("amd64.deb") || n.ends_with("x86_64.deb")), find(&|n| n.contains("linux") && n.ends_with(".tar.gz"))),
        (HOST | APP, "Windows") => (find(&|n| n.contains("windows") && n.ends_with(".zip")), String::new()),
        (HOST | APP, _) => (find(&|n| n.contains("linux") && n.ends_with(".zip")), String::new()),
        _ => (String::new(), String::new()),
    };
    (a, b, sums)
}

/// The version a code's product installs and the names of its files, as its person sees them
async fn version(hub: &Hub, c: &Code) -> Result<(String, Vec<String>), (u16, String)> {
    if packaged(&c.product) {
        let pk = packages(hub, &c.product);
        let Some(first) = pk.first() else { return Err((404, format!("{} is not built on this hub yet.", label(&c.product).unwrap_or("It")))) };
        let mut names: Vec<String> = pk.iter().map(|p| p.0.clone()).collect();
        names.push("SHA256SUMS".into());
        return Ok((first.2.clone(), names));
    }
    let cat = releases::catalogue(hub, &releases::who(hub, &c.user)).await;
    let Some(p) = cat["products"].as_array().and_then(|a| a.iter().find(|x| x["product"] == json!(c.product))).cloned() else { return Err((404, "No such product here.".into())) };
    if let Some(e) = p["error"].as_str() { return Err((502, e.to_string())); }
    let Some(rel) = releases::newest(&p) else { return Err((404, "No release of it yet.".into())) };
    let names = rel["assets"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect()).unwrap_or_default();
    Ok((rel["version"].as_str().unwrap_or("").to_string(), names))
}

fn text(status: u16, body: String) -> Routed {
    Routed::Answer(hyper::Response::builder().status(status).header("content-type", "text/plain; charset=utf-8").header("content-length", body.len()).header("cache-control", "no-store").header("x-content-type-options", "nosniff").body(crate::front::full(body.into_bytes())).expect("response"))
}
fn dead() -> Routed { answer(410, json!({ "error": "That install code was used or has expired: copy a new install command from the Download panel." })) }
fn unknown() -> Routed { answer(404, json!({ "error": "No such install code: copy the install command from the Download panel." })) }

/// The commands a person copies (the Linux one for sh, the Windows one works in cmd and PowerShell)
fn commands(origin: &str, code: &str) -> Value {
    json!({
        "linux": format!("curl -fsSL '{origin}/install/{code}.sh' | sh"),
        "windows": format!("powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm '{origin}/install/{code}.ps1' | iex\""),
    })
}

/// POST /api/install/code (signed in as `user`)
pub async fn route(hub: &Hub, r: &Req, user: &str) -> Option<Routed> {
    if r.path != "/api/install/code" { return None; }
    if r.method != hyper::Method::POST { return Some(answer(405, json!({ "error": "POST only." }))); }
    let b = r.json();
    let product = b["product"].as_str().unwrap_or("");
    let Some(_) = label(product) else { return Some(answer(404, json!({ "error": "That product cannot be installed this way." }))) };
    let offered = if packaged(product) { !packages(hub, product).is_empty() } else { releases::products(hub).iter().any(|p| p.0 == product) };
    if !offered { return Some(answer(404, json!({ "error": "That product is not offered on this hub." }))); }
    let origin = releases::origin(hub, r);
    if !safe_origin(&origin) { return Some(answer(400, json!({ "error": "This hub's address cannot go into a script." }))); }
    let code = match hub.mods.install.mint(user, product, life(hub)) { Ok(c) => c, Err(e) => return Some(answer(429, json!({ "error": e }))) };
    println!("[vr-hub] {user} made an install code for {product}.");
    Some(answer(200, json!({ "code": code, "product": product, "expiresIn": life(hub).as_secs(), "expiresAt": pgm_core_internal::now_ms() + life(hub).as_millis() as u64, "commands": commands(&origin, &code) })))
}

/// /install/<rest>: the scripts, the files and the end of a run, with the code as the only proof
pub async fn public(hub: &Hub, r: &Req, rest: &str) -> Routed {
    let header_code = r.header("x-vr-install-code").unwrap_or("").trim().to_string();
    let (code, what) = match rest {
        "file" | "done" | "info" => (header_code, rest.to_string()),
        _ => match rest.split_once('/') {
            Some((c, w)) if matches!(w, "file" | "done" | "info" | "setup") => (c.to_string(), w.to_string()),
            Some(_) => return unknown(),
            None => match rest.rsplit_once('.') { Some((c, ext)) if ext == "sh" || ext == "ps1" => (c.to_string(), ext.to_string()), _ => return unknown() },
        },
    };
    let post = what == "done";
    if (r.method == hyper::Method::POST) != post { return answer(405, json!({ "error": if post { "POST only." } else { "GET only." } })); }
    let (key, c) = match hub.mods.install.look(&code) { Look::Alive(k, c) => (k, c), Look::Dead => return dead(), Look::Unknown => return unknown() };
    match what.as_str() {
        "done" => { hub.mods.install.finish(&key); answer(200, json!({ "ok": true })) }
        "file" => file(hub, &key, &c, &r.param("asset").unwrap_or_default()).await,
        "info" => info(hub, &key, &c, &r.param("os").unwrap_or_default()).await,
        "setup" => setup(hub, r, &c, &code, &r.param("os").unwrap_or_default()),
        ext => script(hub, r, &key, &c, &code, ext == "ps1").await,
    }
}

/// "linux" / "windows" (?os=) as the release names it
fn os_of(q: &str) -> Option<&'static str> { match q.to_ascii_lowercase().as_str() { "linux" => Some("Linux"), "windows" => Some("Windows"), _ => None } }

/// GET /install/info?os=: what PGM Setup installs with this code on that system (the version pinned to the code)
async fn info(hub: &Hub, key: &str, c: &Code, os_q: &str) -> Routed {
    let Some(os) = os_of(os_q) else { return answer(400, json!({ "error": "os is linux or windows." })) };
    let (tag, names) = match version(hub, c).await { Ok(x) => x, Err((s, e)) => return answer(s, json!({ "error": e })) };
    let (a, b, sums) = pick(&c.product, os, &names);
    if a.is_empty() && b.is_empty() { return answer(404, json!({ "error": format!("{} {tag} has no {os} build.", label(&c.product).unwrap_or("")) })); }
    hub.mods.install.pin(key, &tag);
    answer(200, json!({ "product": c.product, "label": label(&c.product).unwrap_or(""), "version": tag, "os": os_q.to_ascii_lowercase(), "asset": a, "alt": b, "sums": sums }))
}

/// GET /install/<code>/setup?os=: PGM Setup for that system, stamped with this hub, the code and its product
fn setup(hub: &Hub, r: &Req, c: &Code, code: &str, os_q: &str) -> Routed {
    let Some(os) = os_of(os_q) else { return answer(400, json!({ "error": "os is linux or windows." })) };
    let Some(prog) = super::downloads::setup_program(hub, os) else { return answer(404, json!({ "error": format!("PGM Setup is not built for {os} on this hub yet (sh native/build.sh).") })) };
    let origin = releases::origin(hub, r);
    if !safe_origin(&origin) { return answer(400, json!({ "error": "This hub's address cannot go into the installer." })); }
    let st = pgm_dist_internal::setup::trailer::Stamp { hub: origin, code: code.to_ascii_lowercase(), product: c.product.clone() };
    let body = pgm_dist_internal::setup::trailer::stamp(&prog, &st);
    let file = format!("PGM-Setup-{}{}", label(&c.product).unwrap_or("").replace(" (desktop app)", "").replace(' ', ""), if os == "Windows" { ".exe" } else { "" });
    Routed::Answer(hyper::Response::builder().status(200).header("content-type", "application/octet-stream").header("content-length", body.len()).header("content-disposition", format!("attachment; filename=\"{file}\"")).header("cache-control", "no-store").header("x-content-type-options", "nosniff").header("referrer-policy", "no-referrer").body(crate::front::full(body)).expect("response"))
}

async fn script(hub: &Hub, r: &Req, key: &str, c: &Code, code: &str, windows: bool) -> Routed {
    if c.product == APP { return answer(404, json!({ "error": "The VibeRoller app installs with PGM Setup: Download installer, in the Download panel." })); }
    let (tag, names) = match version(hub, c).await { Ok(x) => x, Err((s, e)) => return answer(s, json!({ "error": e })) };
    let os = if windows { "Windows" } else { "Linux" };
    let (a, b, sums) = pick(&c.product, os, &names);
    if a.is_empty() && b.is_empty() { return answer(404, json!({ "error": format!("{} {tag} has no {os} build.", label(&c.product).unwrap_or("")) })); }
    let origin = releases::origin(hub, r);
    if !safe(&tag, "+") || ![&a, &b, &sums].iter().all(|n| n.is_empty() || safe(n, "")) || !safe_origin(&origin) { return answer(502, json!({ "error": "That release has a name that cannot go into a script." })); }
    hub.mods.install.pin(key, &tag);
    let body = (if windows { PS1 } else { SH })
        .replace("__VR_HUB__", &origin).replace("__VR_CODE__", code).replace("__VR_PRODUCT__", &c.product).replace("__VR_LABEL__", label(&c.product).unwrap_or(""))
        .replace("__VR_TAG__", &tag).replace("__VR_ASSET2__", &b).replace("__VR_ASSET__", &a).replace("__VR_SUMS__", &sums);
    text(200, body)
}

async fn file(hub: &Hub, key: &str, c: &Code, asset: &str) -> Routed {
    let refuse = || answer(404, json!({ "error": "Not a file of the version this install code is for." }));
    if asset.is_empty() { return refuse(); }
    if packaged(&c.product) {
        let pk = packages(hub, &c.product);
        if asset == "SHA256SUMS" { return text(200, pk.iter().map(|p| format!("{}  {}\n", vr_core::crypto::sha256_hex(&p.1), p.0)).collect()); }
        let Some(p) = pk.iter().find(|p| p.0 == asset) else { return refuse() };
        return Routed::Answer(hyper::Response::builder().status(200).header("content-type", "application/zip").header("content-length", p.1.len()).header("content-disposition", format!("attachment; filename=\"{}\"", p.0)).header("cache-control", "no-store").body(crate::front::full(p.1.to_vec())).expect("response"));
    }
    // the version its script was made for; a file fetched before any script asks for the newest
    let tag = match &c.tag { Some(t) => t.clone(), None => match version(hub, c).await { Ok((t, _)) => { hub.mods.install.pin(key, &t); t } Err((s, e)) => return answer(s, json!({ "error": e })) } };
    // (only a file that release lists: anything else, another product's file included, is 404 before Forgejo is asked)
    releases::file(hub, &releases::who(hub, &c.user), &c.product, &tag, asset).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_code_is_single_use_kept_hashed_and_dies_with_time() {
        let i = Install::default();
        let code = i.mint("ann", "jcode-pgm", LIFE).unwrap();
        assert_eq!(code.len(), 48);
        assert!(!i.codes.lock().unwrap().contains_key(&code), "never kept as it is");
        let Look::Alive(k, c) = i.look(&code) else { panic!("alive") };
        assert_eq!((c.user.as_str(), c.product.as_str()), ("ann", "jcode-pgm"));
        assert!(matches!(i.look(&"0".repeat(48)), Look::Unknown) && matches!(i.look("../x"), Look::Unknown));
        i.finish(&k);
        assert!(matches!(i.look(&code), Look::Dead), "used up after done");
        let code2 = i.mint("ann", "jcode-pgm", LIFE).unwrap();
        i.codes.lock().unwrap().values_mut().for_each(|c| c.made -= LIFE + Duration::from_secs(1));
        assert!(matches!(i.look(&code2), Look::Dead), "expired after ten minutes");
        for _ in 0..MAX_LIVE { i.mint("bob", "ai-host", LIFE).unwrap(); }
        assert!(i.mint("bob", "ai-host", LIFE).is_err() && i.mint("cy", "ai-host", LIFE).is_ok());
    }
    #[test]
    fn each_platform_gets_its_own_files_and_nothing_unsafe_goes_into_a_script() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let j = n(&["jcodepgm-linux-x86_64", "jcodepgm-windows-x86_64.exe", "SHA256SUMS"]);
        assert_eq!(pick("jcode-pgm", "Linux", &j), ("jcodepgm-linux-x86_64".into(), "".into(), "SHA256SUMS".into()));
        assert_eq!(pick("jcode-pgm", "Windows", &j).0, "jcodepgm-windows-x86_64.exe");
        let d = n(&["JcodePGM-1.2.0-linux-x86_64.tar.gz", "JcodePGM-1.2.0-linux-amd64.deb", "JcodePGM-1.2.0-windows-x86_64.zip"]);
        assert_eq!(pick("jcode-pgm-desktop", "Linux", &d), ("JcodePGM-1.2.0-linux-amd64.deb".into(), "JcodePGM-1.2.0-linux-x86_64.tar.gz".into(), "".into()));
        assert_eq!(pick("jcode-pgm-desktop", "Windows", &d).0, "JcodePGM-1.2.0-windows-x86_64.zip");
        // Jcode PGM Desktop 0.10.2 (the real release, proving ground 2026-12-02) has one SHA256SUMS per system: each
        // system checks against its own, never "no SHA256SUMS, not checked"
        let d2 = n(&["JcodePGM-0.10.2-linux-amd64.deb", "JcodePGM-0.10.2-linux-x86_64.tar.gz", "JcodePGM-0.10.2-windows-x86_64.zip", "SHA256SUMS-linux", "SHA256SUMS-windows"]);
        assert_eq!(pick("jcode-pgm-desktop", "Linux", &d2).2, "SHA256SUMS-linux");
        assert_eq!(pick("jcode-pgm-desktop", "Windows", &d2).2, "SHA256SUMS-windows");
        assert_eq!(pick("jcode-pgm", "Linux", &n(&["jcodepgm-linux-x86_64", "SHA256SUMS", "SHA256SUMS-linux"])).2, "SHA256SUMS", "one for every system first");
        let a = n(&["VibeRoller-windows.zip", "VibeRoller-linux.zip", "SHA256SUMS"]);
        assert_eq!(pick("vr-app", "Windows", &a), ("VibeRoller-windows.zip".into(), "".into(), "SHA256SUMS".into()));
        assert_eq!(pick("vr-app", "Linux", &a).0, "VibeRoller-linux.zip");
        assert_eq!((os_of("Linux"), os_of("windows"), os_of("mac")), (Some("Linux"), Some("Windows"), None));
        assert!(packaged("vr-app") && packaged("ai-host") && !packaged("jcode-pgm") && label("vr-app").is_some());
        assert!(safe("jcodepgm-linux-x86_64", "") && safe("v5.87.0+abc", "+") && !safe("a'b", "") && !safe("a b", "") && !safe("../x", "") && !safe("$(x)", "") && !safe("", ""));
        assert!(safe_origin("https://hub.example") && safe_origin("http://127.0.0.1:8080") && !safe_origin("http://x'; rm -rf ~") && !safe_origin("ftp://x"));
        assert!(SH.contains("__VR_CODE__") && PS1.contains("__VR_CODE__") && SH.starts_with("#!/bin/sh"));
    }
}
