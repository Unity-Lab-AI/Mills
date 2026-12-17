//! The team's product releases (T-250, part of T-196): every product, every version, for signed-in accounts only (every
//! account of this hub is the team; a signed-out request is 401 before it gets here, a device token counts as its person).
//!   GET /api/releases                                  products → releases (version, date, notes, assets: name, size, platform)
//!   GET /api/releases/file?product=&tag=&asset=        one asset, fetched from Forgejo with that token and streamed
//! The token (env VR_FORGEJO_TOKEN, else forgejo.json "releaseToken", else its "token"; with none of those, the signed-in
//! person's own from Settings → My Forgejo, also asked when the hub's cannot see a repo) stays in the hub: it is only ever
//! sent to the Forgejo address, never to the page, never logged. Which repos: config "releases": [{product, repo, label}]
//! (default: the four PGM products). The list is cached for a few minutes. AI hosts keep updating through /node/update.
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{answer, Routed};
use crate::front::{Hub, Req};

const TTL: Duration = Duration::from_secs(300);
/// How long a one-time download link lives (5.82.5): long enough for the browser to open it, never a bookmark
const TICKET: Duration = Duration::from_secs(60);
/// A one-time download link: whose it is, and the one listed file it fetches
struct Ticket { user: String, product: String, tag: String, asset: String, at: Instant }
/// The catalogue as each token sees it (the hub's own, a person's, none), by a hash of the token; the download links
pub struct Releases { cache: Mutex<std::collections::HashMap<String, (Instant, Value)>>, tickets: Mutex<std::collections::HashMap<String, Ticket>> }
impl Releases { pub fn new() -> Releases { Releases { cache: Mutex::new(Default::default()), tickets: Mutex::new(Default::default()) } } }

fn forgejo_json(hub: &Hub) -> Value { std::fs::read_to_string(hub.root.join("forgejo.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null) }
fn base(hub: &Hub) -> String { forgejo_json(hub)["url"].as_str().map(String::from).or_else(|| hub.cfg.get("forgejoUrl").and_then(Value::as_str).map(String::from)).unwrap_or_else(|| "https://git.unityailab.com".into()).trim_end_matches('/').to_string() }
fn token(hub: &Hub) -> String {
    if let Ok(t) = std::env::var("VR_FORGEJO_TOKEN") { if !t.trim().is_empty() { return t.trim().to_string(); } }
    let f = forgejo_json(hub);
    f["releaseToken"].as_str().or(f["token"].as_str()).unwrap_or("").trim().to_string()
}
fn safe_repo(r: &str) -> bool { let mut p = r.split('/'); let (a, b, c) = (p.next(), p.next(), p.next()); c.is_none() && [a, b].iter().all(|x| x.map(|s| !s.is_empty() && s != "." && s != ".." && s.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))).unwrap_or(false)) }
/// [(product, repo, label)] from config "releases", else the four products.
pub(crate) fn products(hub: &Hub) -> Vec<(String, String, String)> {
    let from_cfg: Vec<(String, String, String)> = hub.cfg.get("releases").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| {
        let (p, r) = (x["product"].as_str()?, x["repo"].as_str()?);
        if p.is_empty() || !safe_repo(r) { return None; }
        Some((p.to_string(), r.to_string(), x["label"].as_str().unwrap_or(p).to_string()))
    }).collect()).unwrap_or_default();
    if !from_cfg.is_empty() { return from_cfg; }
    DEFAULT_PRODUCTS.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect()
}
/// The products the Downloads list when config "releases" names none: (product, Forgejo repo, label).
const DEFAULT_PRODUCTS: [(&str, &str, &str); 5] = [
    ("pgm-shadowchat", "UnityAILab/pgm-shadowchat", "ShaDow Chat"),
    ("pgm-hyperprodman", "UnityAILab/pgm-hyperprodman", "Hyper Prod Man"),
    ("pgm-prodsuit", "UnityAILab/pgm-prodsuit", "Prod Suit"),
    ("jcode-pgm", "UnityAILab/Jcode-PGM-releases", "Jcode PGM"),
    ("jcode-pgm-desktop", "UnityAILab/Jcode-PGM-Desktop-releases", "Jcode PGM Desktop"),
];

#[cfg(test)]
mod default_products_tests {
    use super::{safe_repo, DEFAULT_PRODUCTS};
    #[test]
    fn the_downloads_offer_jcode_pgm_and_its_desktop_app_by_default() {
        let repos: Vec<&str> = DEFAULT_PRODUCTS.iter().map(|p| p.1).collect();
        assert!(repos.contains(&"UnityAILab/Jcode-PGM-releases") && repos.contains(&"UnityAILab/Jcode-PGM-Desktop-releases"));
        assert!(DEFAULT_PRODUCTS.iter().all(|p| safe_repo(p.1) && !p.0.is_empty() && !p.2.is_empty()));
    }
}
/// "Windows", "Linux", "macOS" or "" from a file's name (darwin first: it contains "win").
pub fn platform(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.contains("darwin") || n.contains("macos") || n.contains("apple") || n.ends_with(".dmg") || n.contains("osx") { "macOS" }
    else if n.contains("windows") || n.contains("win64") || n.contains("win32") || n.contains("-win") || n.contains("_win") || n.ends_with(".exe") || n.ends_with(".msi") { "Windows" }
    else if n.contains("linux") || n.ends_with(".deb") || n.ends_with(".rpm") || n.to_ascii_lowercase().ends_with(".appimage") { "Linux" }
    else { "" }
}
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
/// Whose tokens read the release repos (they are private), in order: the hub's own when it has one, then the signed-in
/// person's from Settings → My Forgejo (bridge/forgejo-users.json). A repo the first cannot see is asked again with the
/// next: live and dev had no hub token (2026-11-23), and a hub token may not reach every repo (R680)
#[derive(Clone)]
pub(crate) struct Who { hub: String, person: Option<(String, String)> }
pub(crate) fn who(hub: &Hub, user: &str) -> Who {
    let rec = std::fs::read_to_string(hub.root.join("forgejo-users.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v["users"][user].clone()).unwrap_or(Value::Null);
    let person = rec["token"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| (t.to_string(), rec["login"].as_str().unwrap_or(user).to_string()));
    Who { hub: token(hub), person }
}
impl Who {
    /// the tokens to try, in order ("" = no token at all)
    fn tokens(&self) -> Vec<&str> {
        let mut v: Vec<&str> = vec![];
        if !self.hub.is_empty() { v.push(&self.hub); }
        if let Some((t, _)) = &self.person { v.push(t); }
        if v.is_empty() { v.push(""); }
        v
    }
    fn key(&self) -> String { vr_core::crypto::sha256_hex(format!("{}|{}", self.hub, self.person.as_ref().map(|p| p.0.as_str()).unwrap_or("")).as_bytes()) }
    /// what a refusal from Forgejo means for this caller (after every token was tried)
    fn why(&self, status: u16, repo: &str) -> String {
        if !matches!(status, 401 | 403 | 404) { return format!("Forgejo answered {status}."); }
        match &self.person {
            None => format!("Forgejo answered {status}: {repo} is private. Connect your Forgejo account (Settings → My Forgejo) to see it."),
            Some((_, login)) => format!("Forgejo answered {status}: your Forgejo account ({login}) cannot see {repo}. Ask for access to it."),
        }
    }
    /// GET `url` with each token in turn until one is let in: the answer, or the last status (0 = no answer)
    async fn get(&self, http: &reqwest::Client, url: &str, wait: Duration) -> Result<reqwest::Response, u16> {
        let mut last = 0;
        for t in self.tokens() {
            let mut rb = http.get(url).header("accept", "application/json");
            if !t.is_empty() { rb = rb.header("authorization", format!("token {t}")); }
            match tokio::time::timeout(wait, rb.send()).await {
                Ok(Ok(r)) if r.status().is_success() => return Ok(r),
                Ok(Ok(r)) => { last = r.status().as_u16(); if !matches!(last, 401 | 403 | 404) { return Err(last); } }
                _ => return Err(0),
            }
        }
        Err(last)
    }
}

async fn fetch_one(w: &Who, http: &reqwest::Client, base: &str, product: &str, repo: &str, label: &str) -> Value {
    let url = format!("{base}/api/v1/repos/{repo}/releases?limit=50");
    let list = match w.get(http, &url, Duration::from_secs(15)).await {
        Ok(r) => r.json::<Value>().await.ok(),
        Err(0) => return json!({ "product": product, "label": label, "repo": repo, "releases": [], "error": "Forgejo did not answer." }),
        Err(s) => return json!({ "product": product, "label": label, "repo": repo, "releases": [], "error": w.why(s, repo) }),
    };
    let releases: Vec<Value> = list.as_ref().and_then(Value::as_array).map(|a| a.iter().filter(|r| r["draft"] != json!(true)).map(|r| {
        let assets: Vec<Value> = r["assets"].as_array().map(|a| a.iter().filter_map(|x| { let n = x["name"].as_str()?; Some(json!({ "name": n, "size": x["size"].as_u64().unwrap_or(0), "platform": platform(n) })) }).collect()).unwrap_or_default();
        json!({ "version": r["tag_name"].as_str().unwrap_or(""), "name": r["name"].as_str().unwrap_or(""), "date": r["published_at"].as_str().or(r["created_at"].as_str()).unwrap_or(""), "prerelease": r["prerelease"] == json!(true), "notes": r["body"].as_str().unwrap_or("").chars().take(4000).collect::<String>(), "assets": assets })
    }).collect()).unwrap_or_default();
    json!({ "product": product, "label": label, "repo": repo, "releases": releases })
}
pub(crate) async fn catalogue(hub: &Hub, w: &Who) -> Value {
    let key = w.key();
    if let Some((at, v)) = hub.mods.releases.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) { if at.elapsed() < TTL { return v.clone(); } }
    let http = vr_core::hub::http_client(Duration::from_secs(10)).expect("http");
    let b = base(hub);
    let mut out = vec![];
    for (p, r, l) in products(hub) { out.push(fetch_one(w, &http, &b, &p, &r, &l).await); }
    let v = json!({ "products": out, "at": super::auth::iso_now() });
    // a catalogue where every product failed is not kept (the next look asks again)
    if out.iter().any(|p| p["error"].is_null()) {
        let mut c = hub.mods.releases.cache.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|_, (at, _)| at.elapsed() < TTL);
        c.insert(key, (Instant::now(), v.clone()));
    }
    v
}

/// Signed in (the caller has checked) as `user`: the catalogue and the files.
pub async fn route(hub: &Hub, r: &Req, user: &str) -> Option<Routed> {
    let p = |k: &str| r.param(k).unwrap_or_default();
    match (r.method.clone(), r.path.as_str()) {
        (hyper::Method::GET, "/api/releases") => Some(answer(200, catalogue(hub, &who(hub, user)).await)),
        (hyper::Method::GET, "/api/releases/file") => Some(file(hub, &who(hub, user), &p("product"), &p("tag"), &p("asset")).await),
        // a product's own updater (T-417: Jcode PGM signed in with `jcodepgm hub login`, no Forgejo token of its own):
        // its newest release in the releases API's shape, the files fetched through /api/releases/file with the same sign-in
        (hyper::Method::GET, "/api/releases/latest") => Some(latest(hub, r, &who(hub, user), &p("product")).await),
        // a one-time link for the browser's own download (its download bar and progress; it cannot send the sign-in header)
        (hyper::Method::POST, "/api/releases/ticket") => {
            let b = r.json();
            let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
            let w = who(hub, user);
            if listed(hub, &w, &s("product"), &s("tag"), &s("asset")).await.is_none() { return Some(answer(404, json!({ "error": "No such file in that release." }))); }
            let id = vr_core::crypto::random_hex(24);
            let mut t = hub.mods.releases.tickets.lock().unwrap_or_else(|e| e.into_inner());
            t.retain(|_, x| x.at.elapsed() < TICKET);
            t.insert(id.clone(), Ticket { user: user.to_string(), product: s("product"), tag: s("tag"), asset: s("asset"), at: Instant::now() });
            Some(answer(200, json!({ "url": format!("/api/releases/file?ticket={id}"), "expiresIn": TICKET.as_secs() })))
        }
        _ => None,
    }
}
/// The newest release of `product` that is not a pre-release (the newest of all when every one is), as Forgejo's (and
/// GitHub's) `…/releases/latest` gives it, each file's address on this hub. The address is the one the caller used
/// (a hub reached as 127.0.0.1 or through its public name answers with that), so the updater's sign-in goes with it.
async fn latest(hub: &Hub, r: &Req, w: &Who, product: &str) -> Routed {
    let cat = catalogue(hub, w).await;
    let Some(p) = cat["products"].as_array().and_then(|a| a.iter().find(|x| x["product"] == json!(product))).cloned() else { return answer(404, json!({ "error": "No such product." })) };
    if let Some(e) = p["error"].as_str() { return answer(502, json!({ "error": e })); }
    let Some(rel) = newest(&p) else { return answer(404, json!({ "error": "No releases yet." })) };
    let origin = origin(hub, r);
    let tag = rel["version"].as_str().unwrap_or("").to_string();
    let assets: Vec<Value> = rel["assets"].as_array().map(|a| a.iter().map(|x| { let n = x["name"].as_str().unwrap_or(""); json!({ "name": n, "size": x["size"], "browser_download_url": format!("{origin}/api/releases/file?product={}&tag={}&asset={}", enc(product), enc(&tag), enc(n)) }) }).collect()).unwrap_or_default();
    answer(200, json!({ "tag_name": tag, "name": rel["name"], "html_url": "", "published_at": rel["date"], "target_commitish": "", "prerelease": rel["prerelease"], "body": rel["notes"], "assets": assets }))
}
/// A product's newest release that is not a pre-release (the newest of all when every one is), from its catalogue entry
pub(crate) fn newest(p: &Value) -> Option<Value> {
    let rels = p["releases"].as_array()?;
    rels.iter().find(|x| x["prerelease"] != json!(true)).or(rels.first()).cloned()
}
/// This hub's address as the caller reached it: the public one, or (a hub reached as 127.0.0.1 or by another name)
/// http://<the Host it named>, so a sign-in or an install code goes back to the same hub
pub(crate) fn origin(hub: &Hub, r: &Req) -> String {
    let public = hub.mods.public_url(&hub.cfg).trim_end_matches('/').to_string();
    let host = r.header("host").unwrap_or("").to_string();
    let public_host = public.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    if host.is_empty() || host.eq_ignore_ascii_case(public_host) { public } else { format!("http://{host}") }
}
/// GET /api/releases/file?ticket=: the browser's download, with no sign-in of its own; the link is used up by it
pub async fn by_ticket(hub: &Hub, id: &str) -> Routed {
    let t = hub.mods.releases.tickets.lock().unwrap_or_else(|e| e.into_inner()).remove(id).filter(|t| t.at.elapsed() < TICKET);
    let Some(t) = t else { return answer(404, json!({ "error": "That download link was used or has expired: start the download again from the Download panel." })) };
    file(hub, &who(hub, &t.user), &t.product, &t.tag, &t.asset).await
}
/// The release repo when the catalogue (as `w` sees it) lists that file, so the path sent to Forgejo is never the
/// caller's own invention
async fn listed(hub: &Hub, w: &Who, product: &str, tag: &str, asset: &str) -> Option<String> {
    let cat = catalogue(hub, w).await;
    let found = cat["products"].as_array().and_then(|a| a.iter().find(|p| p["product"] == json!(product)))
        .and_then(|p| p["releases"].as_array().and_then(|rs| rs.iter().find(|x| x["version"] == json!(tag))).map(|rel| (p["repo"].as_str().unwrap_or("").to_string(), rel["assets"].as_array().map(|a| a.iter().any(|x| x["name"] == json!(asset))).unwrap_or(false))));
    match found { Some((repo, true)) => Some(repo), _ => None }
}
pub(crate) async fn file(hub: &Hub, w: &Who, product: &str, tag: &str, asset: &str) -> Routed {
    let Some(repo) = listed(hub, w, product, tag, asset).await else { return answer(404, json!({ "error": "No such file in that release." })) };
    let (tag, asset) = (tag.to_string(), asset.to_string());
    let url = format!("{}/{repo}/releases/download/{}/{}", base(hub), enc(&tag), enc(&asset));
    let http = vr_core::hub::http_client(Duration::from_secs(10)).expect("http");
    let resp = match w.get(&http, &url, Duration::from_secs(30)).await {
        Ok(x) => x,
        Err(0) => return answer(502, json!({ "error": "Forgejo did not answer." })),
        Err(s) => return answer(502, json!({ "error": format!("Forgejo answered {s}.") })),
    };
    let len = resp.content_length();
    let name: String = asset.chars().filter(|c| !c.is_control() && !"\"\\/;".contains(*c)).collect();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<hyper::body::Frame<bytes::Bytes>, Box<dyn std::error::Error + Send + Sync>>>(4);
    tokio::spawn(async move {
        let mut resp = resp;
        loop {
            match resp.chunk().await {
                Ok(Some(c)) => { if tx.send(Ok(hyper::body::Frame::data(c))).await.is_err() { return; } }
                Ok(None) => return,
                Err(e) => { let _ = tx.send(Err(Box::new(e))).await; return; }
            }
        }
    });
    use http_body_util::BodyExt;
    let body = http_body_util::StreamBody::new(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|x| (x, rx)) })).boxed();
    let mut b = hyper::Response::builder().status(200).header("content-type", "application/octet-stream").header("content-disposition", format!("attachment; filename=\"{name}\"")).header("cache-control", "no-store").header("x-content-type-options", "nosniff");
    if let Some(l) = len { b = b.header("content-length", l); }
    Routed::Answer(b.body(body).expect("response"))
}
