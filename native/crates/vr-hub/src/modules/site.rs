//! The page itself (moved from bridge/server.js): web/ as files, index.html with this hub's values filled in, every
//! script and stylesheet asked for under this build's name (no browser keeps an older copy), and no inline script
//! running but the page's own (its CSP's 'unsafe-inline' for scripts replaced by the sha256 of each inline script).
//! Also what a page learns at start (/api/check) and the build every signed-in answer names (X-VR-Version).
use serde_json::{json, Value};
use std::sync::Arc;

use super::auth::Account;
use super::Routed;
use crate::front::Hub;

/// version + "+" + the commit's first 7, read once at start (a restart picks up a new one, as the pages expect):
/// pgm-dist-internal's version stamp (PGM_Dist_Internal) since 5.0.0, of the checkout above bridge/.
#[derive(Default)]
pub struct Build(pgm_dist_internal::version::Build, std::sync::Mutex<String>);
impl Build {
    pub fn get(&self, hub: &Hub) -> (String, Value) { self.0.get(&hub.root.join("..")) }
    /// The JavaScript hub behind named another build than this one: said once per build it names (the answer gets this
    /// hub's build either way; a graceful restart brings the two together again).
    pub fn note_back(&self, theirs: &str, mine: &str) {
        let mut last = self.1.lock().unwrap_or_else(|e| e.into_inner());
        if *last != theirs { *last = theirs.to_string(); println!("[vr-hub] The JavaScript hub behind runs {theirs}, this hub {mine}: pages are told {mine}. A restart (Admin → Restart, or node bridge/restart.js) brings them together."); }
    }
    /// The commit this hub started from (the auto-deploy's health check compares it with what it deployed).
    pub fn commit(&self, hub: &Hub) -> String { self.0.commit(&hub.root.join("..")) }
}
/// Is anyone's AI busy here (Work, the API, Unity, Unity in the chat)? A restart waits for nobody being busy.
pub fn busy(hub: &Hub) -> bool { hub.mods.work.any_busy() || hub.mods.api.busy() || hub.mods.unity.busy() || super::unity_routes::room_busy(hub) }
/// /api/status: from outside (the tunnel, or nginx in server mode) only that a hub is here; from this machine also
/// its process, whether run.js supervises it, whether anyone is busy, and its version + commit.
pub fn status(hub: &Hub, r: &crate::front::Req) -> Value {
    let behind = hub.cfg.get("behindProxy") == Some(&json!(true));
    let outside = r.header("cf-connecting-ip").is_some() || (behind && (r.header("x-forwarded-for").is_some() || r.header("x-real-ip").is_some()));
    // `instance` (T-327, add-only): always there, "live" or "dev"
    let inst = &hub.mods.instance;
    if outside { return json!({ "ok": true, "hub": true, "instance": inst.name() }); }
    let (build, _) = hub.mods.build.get(hub);
    let mut v = json!({ "ok": true, "hub": true, "instance": inst.name(), "pid": std::process::id(), "supervised": std::env::var("MILLS_SUPERVISED").is_ok(), "serving": std::env::var("VR_SERVING").unwrap_or_else(|_| "rust".into()), "busy": busy(hub), "version": build.split('+').next().unwrap_or(""), "commit": hub.mods.build.commit(hub) });
    // on the dev hub, from this machine: the background jobs that are off here (plans/dev-hub.md 2b)
    if inst.is_dev() { v["devOff"] = json!(inst.off()); }
    // the data bridge to the other hub (T-324), when there is one: peer up?, last exchanges, what waits (add-only)
    if let Some(b) = hub.mods.sync.get() { v["sync"] = b.summary(); }
    // the dev hub borrowing live's AI hosts (T-335, add-only): lending or not, why not, when it last asked, how many hosts
    if let Some(p) = hub.mods.ai.peer.get() { v["aiPeer"] = p.summary(); }
    // a restart asked for and not done yet (add-only): since when, and what it waits for
    if let Some(p) = restart_pending(hub) { v["restartPending"] = p; }
    v
}
/// A graceful restart asked for (bridge/.restart) that waits for replies in progress: `since` (ISO, from the flag's
/// time) and `sinceMs`, `waitingFor` (how many things are busy: each Work run, plus the API, Unity and the Unity room
/// when busy), `runs` (Work runs), `oldestRunSince` (ms, null when none), `others` (the busy parts that are not Work
/// runs). None when no restart is asked for.
///
/// Why it waits and is never forced (a deploy waited 38 minutes for one long run, 2026-12-01): a Work run's Claude Code process and the page's
/// stream belong to this process. Cutting a run "between turns" and resuming it with `--resume` after the restart was
/// looked at and not done: the hub sees a turn end on the stream, but not whether a tool the model just called (a build,
/// a git push, a file write on a linked machine) has run its side effects, a resumed run would be a new run started by
/// nobody with no page attached, and runs on AI hosts and Unity rooms have no such boundary at all. Going live never
/// cuts anyone off (team law), so the restart still waits; this says how long and for what, and the auto-deploy log
/// repeats it every 10 minutes.
pub fn restart_pending(hub: &Hub) -> Option<Value> {
    let flag = hub.root.join(".restart");
    let since = std::fs::metadata(&flag).ok()?.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
    let (runs, oldest) = hub.mods.work.runs_summary();
    let mut others = vec![];
    if hub.mods.api.busy() { others.push("api"); }
    if hub.mods.unity.busy() { others.push("unity"); }
    if super::unity_routes::room_busy(hub) { others.push("unityRoom"); }
    let iso = chrono::DateTime::from_timestamp_millis(since as i64).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default();
    Some(json!({ "since": iso, "sinceMs": since, "waitingFor": runs + others.len(), "runs": runs, "oldestRunSince": oldest, "others": others }))
}
/// The DEV band (T-327): on the dev hub every page says so at its top (in the page's flow, so it covers no control) and
/// its title starts with "DEV · "; the page script keeps that prefix on every title it sets (it looks for #devBand, so
/// a page without the band, the live hub's or a product's copy of web/, is unchanged). None on the live hub.
fn dev_band(hub: &Hub) -> Option<String> {
    if !hub.mods.instance.is_dev() { return None; }
    let commit = hub.mods.build.commit(hub);
    let short: String = commit.chars().take(7).filter(|c| c.is_ascii_alphanumeric()).collect();
    let sync = if hub.cfg.get("sync").map(|s| s.is_object()).unwrap_or(false) { "data syncs with live" } else { "its data is its own copy (no sync with live set up)" };
    Some(format!("<div id=\"devBand\" role=\"note\" data-instance=\"dev\">DEV — develop build {}; {sync}</div>", if short.is_empty() { "(unknown)".to_string() } else { short }))
}
/// `node bridge/restart.js` (or the admin's restart) drops bridge/.restart. As soon as nobody is busy this hub ends
/// with 75, and run.js starts it and the JavaScript hub behind it again on the new code (meanwhile no new run starts:
/// those answer 503 and the page retries). Without run.js it says to restart it by hand.
pub async fn restart_when_asked(hub: Arc<Hub>) {
    let flag = hub.root.join(".restart");
    let mut said = 0u64; // (every 10 minutes of waiting, the hub's log says what for)
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if !flag.exists() { said = 0; continue; }
        if busy(&hub) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            if let Some(p) = restart_pending(&hub) {
                let since = p["sinceMs"].as_u64().unwrap_or(now);
                if now.saturating_sub(since) >= 600_000 && now.saturating_sub(said) >= 600_000 {
                    said = now;
                    println!("[vr-hub] Restart pending since {} ({} min): waiting for {} run(s) in progress{}.", p["since"].as_str().unwrap_or(""), now.saturating_sub(since) / 60_000, p["waitingFor"], if p["others"].as_array().map(|a| a.is_empty()).unwrap_or(true) { String::new() } else { format!(" (busy too: {})", p["others"]) });
                }
            }
            continue;
        }
        let _ = std::fs::remove_file(&flag);
        if std::env::var("MILLS_SUPERVISED").is_err() { println!("[vr-hub] Restart requested, but this hub was started without run.js (start.bat / start.sh): restart it by hand."); continue; }
        println!("[vr-hub] Restart requested: picking up the new code / config now.");
        return;
    }
}
fn mime(ext: &str) -> &'static str { match ext { "html" => "text/html", "js" => "text/javascript", "css" => "text/css", "svg" => "image/svg+xml", "png" => "image/png", "webmanifest" => "application/manifest+json", "json" => "application/json", _ => "application/octet-stream" } }
/// GET of anything that is not /api/: web/<path> (index.html for /).
pub fn page(hub: &Arc<Hub>, path: &str) -> Routed {
    let web = hub.root.join("..").join("web");
    // /app-signin (T-371): the browser sign-in page for Jcode PGM, one small file of its own (never cached, never a referrer)
    let rel = if path == "/" { "index.html".to_string() } else if path == "/app-signin" { "appsignin.html".to_string() } else { path.trim_start_matches('/').to_string() };
    let nf = || Routed::Answer(crate::front::json(404, &json!({ "error": "Not found" })));
    // inside web/ only: no "..", no empty part, no drive letter or stream name (on Windows "C:…" would be a path of its own)
    if rel.contains(':') || rel.split(['/', '\\']).any(|c| c == ".." || c.is_empty()) { return nf(); }
    let f = web.join(&rel);
    if !f.is_file() { return nf(); }
    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if name == "index.html" {
        let Ok(mut html) = std::fs::read_to_string(&f) else { return nf() };
        html = html.replace("__MILLS_SERVED__", "hub");
        if let Some(band) = dev_band(hub) {
            html = html.replacen("<title>", "<title>DEV · ", 1).replacen("<head>", "<head>\n<meta name=\"robots\" content=\"noindex, nofollow\">", 1);
            // the body tag at the start of a line (the stylesheet's comments mention "<body>" too)
            if let Some(at) = html.find("\n<body").and_then(|i| html[i..].find('>').map(|j| i + j + 1)) { html.insert_str(at, &format!("\n{band}")); }
        }
        let build = vr_core::hub::urlencode(&hub.mods.build.get(hub).0);
        html = regex::Regex::new(r#"(<script src|<link rel="stylesheet" href)="([\w./-]+\.(?:js|css))""#).unwrap().replace_all(&html, |c: &regex::Captures| format!("{}=\"{}?v={build}\"", &c[1], &c[2])).to_string();
        // the page's own inline scripts only
        use base64::Engine;
        let hashes: Vec<String> = regex::Regex::new(r"(?s)<script>(.*?)</script>").unwrap().captures_iter(&html).map(|c| format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(vr_core::crypto::sha256(c[1].as_bytes())))).collect();
        html = regex::Regex::new(r#"(<meta http-equiv="Content-Security-Policy" content="[^"]*?script-src 'self') 'unsafe-inline';"#).unwrap().replacen(&html, 1, |c: &regex::Captures| format!("{} {}; worker-src blob:;", &c[1], hashes.join(" "))).to_string();
        return Routed::Answer(hyper::Response::builder().status(200).header("content-type", "text/html").header("cache-control", "no-cache, no-store, must-revalidate").body(crate::front::full(html)).expect("response"));
    }
    let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let cache = if name == "appsignin.html" { "no-store" } else { "no-cache" };
    match std::fs::read(&f) { Ok(b) => Routed::Answer(hyper::Response::builder().status(200).header("content-type", mime(&ext)).header("cache-control", cache).header("referrer-policy", "no-referrer").body(crate::front::full(b)).expect("response")), Err(_) => nf() }
}
/// /api/check: who this is, their choices, what there is.
pub fn check(hub: &Arc<Hub>, a: &Account) -> Value {
    let (w, ai) = (&hub.mods.work, &hub.mods.ai);
    let st = w.state(a); let prefs = std::fs::read_to_string(a.dir.join("state.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).map(|v| v["prefs"].clone()).filter(Value::is_object).unwrap_or(json!({}));
    let (build, mods) = hub.mods.build.get(hub);
    let s = |k: &str| st[k].as_str().unwrap_or("").to_string();
    let mut v = json!({ "ok": true, "username": a.username, "display": a.display, "admin": a.admin, "models": ai.claude_models() /* the configured ones and those an AI host discovered */, "model": s("model"), "defaultModel": w.default_model_of(a),
        "project": w.project_of(a), "projects": w.project_list_for(a) /* T-460 */, "prefs": prefs, "share": w.share_of(&a.username),
        "provider": if s("provider").is_empty() { "host".to_string() } else { s("provider") }, "effectiveProvider": w.effective(ai, &a.username, &s("provider")).map(|p| p["id"].clone()).unwrap_or(json!("")),
        "defaultProvider": w.default_for(ai, &a.username).map(|p| p["id"].clone()).unwrap_or(json!("")), "hubClaude": hub.cfg.get("hubClaude") != Some(&json!(false)),
        "providers": super::work::providers_list(&**hub, &a.username), "version": build.split('+').next().unwrap_or(""), "build": build, "versions": mods,
        "instance": hub.mods.instance.name(), "aiHost": !hub.root.join("ai-host.off").exists(), "aiNodes": ai.status(), "pcHost": ai.pc_host_for(&a.username) });
    // T-376: where the Jcode PGM Server is and the key its hello is signed with (absent when there is none)
    if let Some(p) = super::pgm::check_field(hub) { v["pgmServer"] = p; }
    // T-379: the person's site role and permissions, the message of the day, the default theme (add-only)
    v["site"] = super::siteadmin::check_field(hub, a);
    // T-460 (add-only): whether this account is in the team. One outside it is never shown the team's AI: not the host's
    // Claude, not the AI hosts' state (its providers list already leaves them out)
    let team = hub.mods.auth.in_team(&a.username);
    v["team"] = json!(team);
    if !team { v["hubClaude"] = json!(false); v["aiNodes"] = json!([]); }
    v
}
