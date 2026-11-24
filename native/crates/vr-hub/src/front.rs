//! The front: one HTTP/1.1 server; each request goes to a native module when one claims it, else to the JavaScript hub.
//! The server kit (requests, answers, CORS, hardening, the reverse proxy) is pgm-net-internal's (PGM_Net_Internal)
//! since 5.0.0; what is the hub's (its modules, its origins, who answers) is here.
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::modules::{self, Config};
pub use pgm_net_internal::http::{full, json, url_params, Body, Req};
use pgm_net_internal::http::{self as kit, Backend};

pub struct Hub {
    pub root: PathBuf,
    pub cfg: Config,
    /// the JavaScript hub behind this one (it trusts this front by the shared secret); None = this hub alone (FR6:
    /// `vr-hub --alone`, no JavaScript hub at all: what it does not answer is 404, never waited for)
    backend: Option<Backend>,
    pub mods: modules::Modules,
    /// the hub itself, for library work that outlives a call (the chat calling an agent)
    me: std::sync::Weak<Hub>,
}
impl Hub {
    pub fn new(root: PathBuf, cfg: Config, back: Option<SocketAddr>) -> Result<Arc<Hub>, String> {
        // T-331 § 4: the hub's structured log (bridge/logs/hub-YYYY-MM-DD.jsonl, 14 days) and its metrics
        pgm_core_internal::obs::init(&root.join("logs"), "hub");
        // T-271: the security log (bridge/security/audit.jsonl), and what changed since the last start
        modules::audit::started(&root, &cfg, back.is_none());
        let mods = modules::Modules::new(&root, &cfg)?;
        let backend = back.map(|b| Backend::new(b, "x-vr-front-secret", mods.front_secret.as_str()));
        Ok(Arc::new_cyclic(|me| Hub { root, cfg, backend, mods, me: me.clone() }))
    }
    /// Is this hub alone (no JavaScript hub behind it)?
    pub fn alone(&self) -> bool { self.backend.is_none() }
    /// May this background job run on this hub? (T-327: always on live; on the dev hub only what config devAllow names)
    pub fn allows(&self, job: &str) -> bool { self.mods.instance.allows(job) }
    /// Is this the dev hub (config `"instance": "dev"`)?
    pub fn is_dev(&self) -> bool { self.mods.instance.is_dev() }
    pub fn me(&self) -> Option<Arc<dyn pgm_ai_internal::hub::AiHub>> { self.me.upgrade().map(|h| h as Arc<dyn pgm_ai_internal::hub::AiHub>) }
    /// This hub itself, shared (for work it hands to a task of its own).
    pub fn me_hub(&self) -> Option<Arc<Hub>> { self.me.upgrade() }
}

pub async fn serve(hub: Arc<Hub>, addr: SocketAddr) -> i32 {
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => { eprintln!("[vr-hub] port {} is taken: another hub runs here", addr.port()); return 2; }
        Err(e) => { eprintln!("[vr-hub] cannot listen on {addr}: {e}"); return 1; }
    };
    match &hub.backend { Some(b) => println!("[vr-hub] {} in front of the JavaScript hub: http://{addr} → http://{}", crate::VERSION, b.addr), None => println!("[vr-hub] {} alone on http://{addr} (no JavaScript hub)", crate::VERSION) }
    // the accounts, as the JavaScript hub listed them at start (an operator's first look at the log)
    println!("[vr-hub] accounts: {}", hub.mods.auth.accounts().iter().map(|a| format!("{}{}", a.username, if a.admin { " (admin)" } else { "" })).collect::<Vec<_>>().join(", "));
    modules::start_background(&hub);
    let stop = kit::shutdown_signal();
    tokio::pin!(stop);
    let restart = modules::site::restart_when_asked(hub.clone());
    tokio::pin!(restart);
    loop {
        tokio::select! {
            _ = &mut stop => { println!("[vr-hub] stopping"); return 0; }
            _ = &mut restart => { return 75; } // run.js starts both hubs again on the new code

            a = listener.accept() => {
                let Ok((stream, peer)) = a else { continue };
                let hub = hub.clone();
                tokio::spawn(async move {
                    let svc = hyper::service::service_fn(move |req| { let hub = hub.clone(); async move { Ok::<_, std::convert::Infallible>(guarded(hub, req, peer).await) } });
                    let _ = hyper::server::conn::http1::Builder::new().keep_alive(true).serve_connection(TokioIo::new(stream), svc).await;
                });
            }
        }
    }
}

const MAX_BODY: usize = 32 << 20; // the hub takes files up to 24 MB (+ encryption); anything bigger is refused here

/// One request's failure is that request's alone (FR1, plans/full-rust-hub.md): a panic inside `handle` answers that
/// request 500 and is logged with its method and path; the hub, its other connections and its locks (every lock
/// recovers from a poisoning) go on. Before 5.4.0 the release build aborted the whole hub on any panic.
async fn guarded(hub: Arc<Hub>, req: Request<Incoming>, peer: SocketAddr) -> Response<Body> {
    use futures_util::FutureExt;
    let (m, p) = (req.method().clone(), req.uri().path().to_string());
    let dev = hub.is_dev();
    // T-331 § 4: every request has an id (in its answer's x-request-id and in every log line about it), a count and a time
    let (t0, rid) = (std::time::Instant::now(), pgm_core_internal::crypto::random_hex(8));
    let mut out = match std::panic::AssertUnwindSafe(handle(hub, req, peer)).catch_unwind().await {
        Ok(r) => r,
        Err(e) => {
            let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into());
            pgm_core_internal::obs::error("http", "request failed inside the hub", serde_json::json!({ "request": rid, "method": m.as_str(), "route": pgm_core_internal::obs::route_of(&p), "why": why }));
            eprintln!("[vr-hub] a request failed inside the hub: {m} {p}: {why} (answered 500; the hub goes on)");
            let mut r = json(500, &serde_json::json!({ "error": "That request failed inside the hub; it was logged." }));
            r.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("rust"));
            with_front(r)
        }
    };
    // the dev hub (T-327) is never indexed by a search engine, whatever answered
    if dev { out.headers_mut().insert("x-robots-tag", hyper::header::HeaderValue::from_static("noindex, nofollow")); }
    if let Ok(v) = hyper::header::HeaderValue::from_str(&rid) { out.headers_mut().insert("x-request-id", v); }
    let (ms, status) = (t0.elapsed().as_secs_f64() * 1000.0, out.status().as_u16());
    let route = if p.starts_with("/api/") || p.starts_with("/llm") || p.starts_with("/v1/") || p.starts_with("/node/") || p.starts_with("/__sync/") || p.starts_with("/__pgm/") || p.starts_with("/pgm/") || p == "/metrics" { pgm_core_internal::obs::route_of(&p) } else { "(page)".into() };
    let class = format!("{}xx", status / 100);
    pgm_core_internal::obs::count("vr_http_requests", &[("route", &route), ("status", &class)]);
    pgm_core_internal::obs::observe_ms("vr_http", &[("route", &route)], ms);
    // a failure, and a slow answer (streams are timed to their first byte), are logged with the request's id
    if status >= 500 || ms > 3000.0 { pgm_core_internal::obs::log(if status >= 500 { "error" } else { "warn" }, "http", if status >= 500 { "request failed" } else { "slow request" }, serde_json::json!({ "request": rid, "method": m.as_str(), "route": route, "status": status, "took_ms": ms.round() })); }
    out
}

async fn handle(hub: Arc<Hub>, req: Request<Incoming>, peer: SocketAddr) -> Response<Body> {
    // the Jcode PGM Server (T-376): streamed both ways, so before the body is read
    if req.uri().path() == "/pgm" || req.uri().path().starts_with("/pgm/") {
        let mut r = modules::pgm::forward(&hub, req, peer).await;
        r.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("rust"));
        return with_front(r);
    }
    let (r, parts) = match kit::read(req, peer, MAX_BODY).await { Ok(x) => x, Err(too_big) => return with_front(too_big) };
    // the page's own origins only (bridge/server.js does the same for what it answers): another site's page gets 403;
    // the APIs with their own keys (/v1, /node, /llm) and the internal ones are not for pages
    // (MCP connectors, T-412: their endpoint, OAuth and metadata carry their own secrets, never a cookie, and answer any origin)
    let mcp = ["/mcp/", "/mcp-oauth/", "/mcp-link/", "/.well-known/"].iter().any(|x| r.path.starts_with(x)) || modules::connectors::is_connector_host(&hub, &r);
    let cors = if mcp || ["/internal/", "/node/", "/v1", "/llm/", "/llm-relay/", "/or-relay/", "/__front/"].iter().any(|x| r.path.starts_with(x)) { None } else { r.header("origin").map(String::from) };
    if let Some(o) = &cors {
        if !hub.allowed_origin(o) { return with_front(json(403, &serde_json::json!({ "error": "Origin not allowed" }))); }
        if r.method == hyper::Method::OPTIONS { return with_front(kit::preflight(o)); }
    }
    // a native module answers, or lets the request through (possibly with headers of its own, e.g. who is signed in)
    let mut extra: Vec<(String, String)> = vec![];
    // T-271: who asks, looked up before the request runs (a sign-out or a password change may end the session)
    let audit_who = modules::audit::watched(&r).then(|| modules::audit::actor(&hub, &r));
    match modules::route(&hub, &r).await {
        modules::Routed::Answer(mut resp) => {
            if let Some(w) = &audit_who { modules::audit::note(&hub, &r, w, resp.status().as_u16()); }
            if let Some(o) = &cors { kit::add_cors(&mut resp, o); }
            resp.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("rust")); // who answered (FR6's meter: R179)
            // signed-in pages notice a new build on their next call (and every 5 minutes) and update themselves. Not on an
            // answer the browser may keep (Unity's pictures): a kept copy would name the build it came from long after (R199)
            if r.path.starts_with("/api/") && !resp.headers().contains_key("x-vr-version") && !kit::cacheable(&resp) { if let Ok(v) = hyper::header::HeaderValue::from_str(&hub.mods.build.get(&hub).0) { resp.headers_mut().insert("x-vr-version", v); } }
            return with_front(resp);
        }
        modules::Routed::Pass(h) => extra = h,
        modules::Routed::SignedIn { token, user, client, ip } => {
            // Unity learns where they are and greets them; the page gets its token
            crate::modules::unity_routes::signed_in(&hub, &user, client, ip);
            let mut resp = json(200, &serde_json::json!({ "token": token, "username": user }));
            if let Some(o) = &cors { kit::add_cors(&mut resp, o); }
            resp.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("rust"));
            return with_front(resp);
        }
        modules::Routed::No => {}
    }
    // alone (FR6): nothing behind this hub. The login gate stays what it was: an /api/ path without a sign-in is 401
    // (the JavaScript hub answered that before looking at the path); signed in, what this hub did not answer is 404.
    let Some(backend) = &hub.backend else {
        let signed_in = extra.iter().any(|(k, _)| k == "x-vr-user");
        let mut r404 = if r.path.starts_with("/api/") && !signed_in { json(401, &serde_json::json!({ "error": "Not signed in." })) } else { json(404, &serde_json::json!({ "error": "Not found" })) };
        r404.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("rust"));
        return with_front(r404);
    };
    // who is signed in is the front's word only: a caller's own x-vr-user / x-vr-front-* never reach the JavaScript hub
    let mut resp = backend.proxy(&parts, r.body.clone(), |k| !k.starts_with("x-vr-front-") && k != "x-vr-user", &extra).await;
    if let Some(w) = &audit_who { modules::audit::note(&hub, &r, w, resp.status().as_u16()); }
    resp.headers_mut().insert("x-vr-by", hyper::header::HeaderValue::from_static("node")); // the JavaScript hub answered (what FR6 still has to move: R179)
    // One build per hub: the page compares X-VR-Version with the build /api/check named (this hub's), so an answer of
    // the JavaScript hub behind it must name the same one. Its own (read when IT started) could differ when the two
    // started apart (one restarted alone after a crash, or an older one kept running), and then every page offered an
    // update to that other build, again and again (Sponge saw "VibeRoller 4.1.0 is ready" on 5.x). The page and its
    // files come from here, so this hub's build is the one that counts; a different one is logged once.
    if r.path.starts_with("/api/") {
        let mine = hub.mods.build.get(&hub).0;
        if let Some(theirs) = resp.headers().get("x-vr-version").and_then(|v| v.to_str().ok()).filter(|t| *t != mine) { hub.mods.build.note_back(theirs, &mine); }
        if let Ok(v) = hyper::header::HeaderValue::from_str(&mine) { resp.headers_mut().insert("x-vr-version", v); }
    }
    if !modules::wants_after(&r) { return with_front(resp); }
    // a module's part of this answer: the whole answer is read, maybe changed, and handed on
    let (mut p, b) = resp.into_parts();
    let bytes = b.collect().await.map(|c| c.to_bytes()).unwrap_or_default();
    let out = modules::after(&hub, &r, p.status.as_u16(), Some(&bytes)).map(Bytes::from).unwrap_or(bytes);
    p.headers.remove("content-length");
    with_front(Response::from_parts(p, full(out)))
}
/// A word to the JavaScript hub from the front (its internal API, with the front's secret).
pub async fn internal(hub: &Hub, path: &str, body: String) -> Option<(u16, Bytes)> { hub.backend.as_ref()?.internal(path, body).await }
/// Every answer: who answered, and the hardening the JavaScript hub puts on its own (no sniffing, no referrer, never framed).
fn with_front(r: Response<Body>) -> Response<Body> { kit::harden(r, ("x-vr-front", crate::VERSION)) }
impl Hub {
    /// config allowedOrigins, this machine's own addresses, and config publicUrl (bridge/server.js). None configured:
    /// only those (the GitHub Pages copy of the page is gone, 5.83.0: Forgejo only).
    pub fn allowed_origin(&self, o: &str) -> bool {
        let list = self.cfg.get("allowedOrigins").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
        kit::origin_allowed(o, &list, self.cfg.port, self.cfg.get("publicUrl").and_then(|v| v.as_str()).unwrap_or(""))
    }
}

#[allow(dead_code)]
pub fn status(code: u16) -> StatusCode { StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR) }
