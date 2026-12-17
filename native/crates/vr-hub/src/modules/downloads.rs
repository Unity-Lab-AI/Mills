//! The Download panel: the native programs (pre-built in native/dist) and nothing else, for people with an account
//! only. Each zip carries this hub's address and VERSION.txt (the hub's version + a fingerprint of its contents).
//!   GET /api/downloads, /api/downloads/<id>.zip[?host=<id>]   (?host= puts that person's own host config in)
//!   GET /api/native?app=vr-desktop&target=, /api/native/file?…&name=   the desktop app's signed release (it updates
//!       itself with the session its page hands it); AI hosts update through their own link (/node/update/bin)
//!   /api/pub/*   gone since 4.0.0 (they were public): 410 with what to do instead
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::downloads_text as t;
use super::{answer, Routed};
use crate::front::{Hub, Req};

// the zip writer: pgm-dist-internal (PGM_Dist_Internal) since 5.0.0
pub use pgm_dist_internal::zip::{crlf, e, zip, Entry};
const TARGETS: [(&str, &str); 2] = [("Windows", "x86_64-pc-windows-gnu"), ("Linux", "x86_64-unknown-linux-gnu")];
const IDS: [&str; 4] = ["app-windows", "app-linux", "host-windows", "host-linux"];

pub struct Downloads { dist: PathBuf, cache: Mutex<HashMap<String, (String, String, Arc<Vec<u8>>, String)>> } // id → (hub, stamp, zip, version)
struct Pkg { group: &'static str, os: &'static str, title: &'static str, file: &'static str }
fn pkg(id: &str) -> Option<Pkg> {
    Some(match id {
        "app-windows" => Pkg { group: "native", os: "Windows", title: "VibeRoller (native app)", file: "VibeRoller-windows.zip" },
        "app-linux" => Pkg { group: "native", os: "Linux", title: "VibeRoller (native app)", file: "VibeRoller-linux.zip" },
        "host-windows" => Pkg { group: "native-host", os: "Windows", title: "VibeRoller AI Host (native)", file: "VibeRollerAIHost-native-windows.zip" },
        "host-linux" => Pkg { group: "native-host", os: "Linux", title: "VibeRoller AI Host (native)", file: "VibeRollerAIHost-native-linux.zip" },
        _ => return None,
    })
}
impl Downloads {
    pub fn new(root: &std::path::Path) -> Downloads { Downloads { dist: root.join("..").join("native").join("dist"), cache: Mutex::default() } }
    fn target(os: &str) -> &'static str { TARGETS.iter().find(|x| x.0 == os).map(|x| x.1).unwrap_or("") }
    fn bin(&self, os: &str, n: &str) -> PathBuf { self.dist.join(Self::target(os)).join(if os == "Windows" { format!("{n}.exe") } else { n.to_string() }) }
    fn available(&self, id: &str) -> bool { match pkg(id) { Some(p) => self.bin(p.os, if p.group == "native" { "vr-desktop" } else { "vr-host" }).exists(), None => false } }
    fn bins(&self, folder: &str, os: &str, names: &[&str]) -> Vec<Entry> { names.iter().filter_map(|n| { let f = self.bin(os, n); std::fs::read(&f).ok().map(|data| Entry { name: format!("{folder}/{}", f.file_name().unwrap().to_string_lossy()), data, exec: os != "Windows", binary: true }) }).collect() }
    fn stamp(&self) -> String { TARGETS.iter().map(|(_, t)| std::fs::metadata(self.dist.join(t).join("BUILD.json")).and_then(|m| m.modified()).map(|m| format!("{m:?}")).unwrap_or_default()).collect::<Vec<_>>().join(",") }
    fn build(&self, id: &str, hub: &str, cfg: Option<&Value>) -> Vec<Entry> {
        let cfg_e = |folder: &str| -> Vec<Entry> { cfg.map(|c| e(format!("{folder}/ai-node.json"), serde_json::to_string_pretty(c).unwrap_or_default() + "\n")).into_iter().collect() };
        let nick = cfg.and_then(|c| c["nickname"].as_str());
        match id {
            "app-windows" => { let mut v = self.bins("VibeRoller", "Windows", &["vr-desktop", "vr-host", "vr-hostw"]); let dll = self.dist.join(Self::target("Windows")).join("WebView2Loader.dll"); if let Ok(d) = std::fs::read(dll) { v.push(Entry { name: "VibeRoller/WebView2Loader.dll".into(), data: d, exec: false, binary: true }); } v.push(e("VibeRoller/README.txt".into(), crlf(&t::app_readme(true, hub)))); v }
            "app-linux" => { let mut v = self.bins("VibeRoller", "Linux", &["vr-desktop", "vr-host", "vr-hostw"]); v.push(e("VibeRoller/README.txt".into(), t::app_readme(false, hub))); v }
            "host-windows" => { let mut v = self.bins("VibeRollerAIHost", "Windows", &["vr-host", "vr-hostw"]); v.extend(cfg_e("VibeRollerAIHost")); v.push(e("VibeRollerAIHost/README.txt".into(), crlf(&t::host_readme(true, hub, nick)))); v }
            _ => { let mut v = self.bins("VibeRollerAIHost", "Linux", &["vr-host", "vr-hostw"]); v.extend(cfg_e("VibeRollerAIHost")); v.push(e("VibeRollerAIHost/README.txt".into(), t::host_readme(false, hub, nick))); v } // host-linux
        }
    }
    /// The package as a zip and its version (hub version + a fingerprint of all but a personal ai-node.json).
    fn built(&self, hub_v: &str, id: &str, hub: &str, cfg: Option<&Value>) -> (Arc<Vec<u8>>, String) {
        let stamp = self.stamp();
        if cfg.is_none() { if let Some((h, s, z, v)) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(id) { if h == hub && *s == stamp { return (z.clone(), v.clone()); } } }
        let mut entries = self.build(id, hub, cfg);
        let mut all = vec![];
        for en in &entries { if !en.name.ends_with("/ai-node.json") { all.extend(en.name.as_bytes()); all.push(0u8); all.extend(&en.data); } }
        let version = format!("{hub_v}+{}", &vr_core::crypto::sha256_hex(&all)[..8]);
        let folder = entries.first().map(|x| x.name.split('/').next().unwrap_or("").to_string()).unwrap_or_default();
        entries.push(e(format!("{folder}/VERSION.txt"), format!("{version}\n")));
        let z = Arc::new(zip(&entries));
        if cfg.is_none() { self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(id.into(), (hub.into(), stamp, z.clone(), version.clone())); }
        (z, version)
    }
}
/// The native AI host's package for "Linux" or "Windows" (the Download panel's, with no personal config inside) for the
/// one-command install: (file name, the zip, its version), or None when it is not built on this hub
pub(crate) fn host_package(hub: &Hub, os: &str) -> Option<(String, Arc<Vec<u8>>, String)> { package(hub, if os == "Windows" { "host-windows" } else { "host-linux" }) }
/// The same for the VibeRoller desktop app (PGM Setup's product vr-app)
pub(crate) fn app_package(hub: &Hub, os: &str) -> Option<(String, Arc<Vec<u8>>, String)> { package(hub, if os == "Windows" { "app-windows" } else { "app-linux" }) }
/// PGM Setup itself for "Linux" or "Windows" (native/dist/<target>/pgm-setup[.exe]), as built: the install routes stamp it
pub(crate) fn setup_program(hub: &Hub, os: &str) -> Option<Vec<u8>> { std::fs::read(hub.mods.downloads.bin(os, "pgm-setup")).ok().filter(|b| !b.is_empty()) }
fn package(hub: &Hub, id: &str) -> Option<(String, Arc<Vec<u8>>, String)> {
    let d = &hub.mods.downloads;
    if !d.available(id) { return None; }
    let (z, v) = d.built(&hub_version(hub), id, &hub_url(hub), None);
    Some((pkg(id)?.file.to_string(), z, v))
}
fn hub_version(hub: &Hub) -> String { super::ai_hosts::release_now(&hub.root).0 }
fn hub_url(hub: &Hub) -> String { hub.mods.public_url(&hub.cfg) }
fn zip_answer(z: &[u8], file: &str) -> Routed { Routed::Answer(hyper::Response::builder().status(200).header("content-type", "application/zip").header("content-length", z.len()).header("content-disposition", format!("attachment; filename=\"{file}\"")).header("cache-control", "no-store").body(crate::front::full(z.to_vec())).expect("response")) }
/// The platform a User-Agent names: windows, linux, mac, android, or "" when it says nothing useful.
pub fn platform_of(ua: &str) -> &'static str {
    let u = ua.to_ascii_lowercase();
    if u.contains("android") { "android" } else if u.contains("windows") { "windows" } else if u.contains("iphone") || u.contains("ipad") || u.contains("mac os") || u.contains("macintosh") { "mac" } else if u.contains("linux") || u.contains("x11") { "linux" } else { "" }
}
/// /api/pub/*: these were public until 4.0.0; now everything here needs an account (whoever asks, signed in or not).
pub fn gone(r: &Req) -> Option<Routed> {
    if !r.path.starts_with("/api/pub/") { return None; }
    Some(answer(410, json!({ "error": "Downloads and updates need a VibeRoller account now: sign in and use the Download panel (an installed app updates itself while you are signed in)." })))
}
/// Signed in.
pub fn route(hub: &Arc<Hub>, r: &Req, user: &str) -> Option<Routed> {
    let p = r.path.as_str();
    if r.method != hyper::Method::GET { return None; }
    match p {
        "/api/native" => { let (app, target) = (r.param("app").unwrap_or_default(), r.param("target").unwrap_or_default()); return Some(match hub.mods.native.signed(&app, &target, None, &hub.mods.ai.release()) { Some(s) => answer(200, s), None => answer(404, json!({ "error": "Nothing built for that app and target." })) }); }
        "/api/native/file" => {
            let name = r.param("name").unwrap_or_default();
            return Some(match hub.mods.native.file(&r.param("app").unwrap_or_default(), &r.param("target").unwrap_or_default(), &name) {
                Some(buf) => Routed::Answer(hyper::Response::builder().status(200).header("content-type", "application/octet-stream").header("content-length", buf.len()).header("content-disposition", format!("attachment; filename=\"{name}\"")).header("cache-control", "no-store").header("x-content-type-options", "nosniff").body(crate::front::full(buf)).expect("response")),
                None => answer(404, json!({ "error": "Not a file of that release." })),
            });
        }
        _ => {}
    }
    if !(p == "/api/downloads" || p.starts_with("/api/downloads/")) { return None; }
    let d = &hub.mods.downloads; let (hv, url) = (hub_version(hub), hub_url(hub));
    if p == "/api/downloads" {
        let items: Vec<Value> = IDS.iter().filter(|id| d.available(id)).map(|id| { let pk = pkg(id).unwrap(); let (z, v) = d.built(&hv, id, &url, None); json!({ "id": id, "group": pk.group, "os": pk.os, "title": pk.title, "file": pk.file, "bytes": z.len(), "version": v, "native": true }) }).collect();
        // T-251: `platform` = what the asker's User-Agent says it runs on (windows / linux / mac / android / ""); a hint, the page's own detection wins
        // T-454: the systems PGM Setup is built for here (the page offers "Download installer" for those)
        let setup: Vec<&str> = ["Windows", "Linux"].into_iter().filter(|os| d.bin(os, "pgm-setup").exists()).collect();
        return Some(answer(200, json!({ "items": items, "setup": setup, "version": hv, "platform": platform_of(r.header("user-agent").unwrap_or("")), "native": hub.mods.native.list(&hub.mods.ai.release()) })));
    }
    let id = p.strip_prefix("/api/downloads/").and_then(|x| x.strip_suffix(".zip")).unwrap_or("");
    let Some(pk) = pkg(id) else { return Some(answer(404, json!({ "error": "No such download." }))) };
    if !d.available(id) { return Some(answer(404, json!({ "error": "Could not build the package: Not built on this hub yet (sh native/build.sh)." }))); }
    let host = r.param("host").filter(|h| !h.is_empty() && pk.group == "native-host");
    let cfg = match host { Some(h) => { let models: Vec<String> = hub.cfg.get("models").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default(); match hub.mods.ai.config_for(user, &h, &url, models) { Ok(c) => Some(c), Err(e) => return Some(answer(500, json!({ "error": format!("Could not build the package: {e}") }))) } } None => None };
    let (z, _) = d.built(&hv, id, &url, cfg.as_ref());
    let file = match &cfg { Some(c) => pk.file.replace(".zip", &format!("-{}.zip", c["nickname"].as_str().unwrap_or(""))), None => pk.file.to_string() };
    Some(zip_answer(&z, &file))
}
