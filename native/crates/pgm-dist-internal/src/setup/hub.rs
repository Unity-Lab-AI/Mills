//! The hub's side of PGM Setup: its install routes (the single-use install code in the X-VR-Install-Code header, never
//! in an address, so no log line ever has it) and its device sign-in for a setup that came without a code.
//!   GET  /install/info?os=linux|windows   what the code installs: product, version, the file for that system, SHA256SUMS
//!   GET  /install/file?asset=             one file of that version
//!   POST /install/done                    finished: the code is used up
//!   POST /api/device/start, /api/device/poll   the device sign-in (the person approves it on the page)
//!   POST /api/install/code                signed in: a code for a product
//!   POST /api/devices/revoke              the setup's own sign-in, given back when it is done
use pgm_core_internal::{Error, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// What an install code installs on one system.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Offer {
    pub product: String,
    pub label: String,
    pub version: String,
    pub os: String,
    /// the file to install ("" when the release has none for this system)
    pub asset: String,
    /// another way (Jcode PGM Desktop on Linux: the .tar.gz next to the .deb)
    pub alt: String,
    /// "SHA256SUMS" when the release has one
    pub sums: String,
}

/// A device sign-in in progress: the code the person approves on the page, and where.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStart { pub device_code: String, pub user_code: String, #[serde(default)] pub verification_url: String, #[serde(default)] pub interval: u64, #[serde(default)] pub expires_in: u64 }
impl std::fmt::Debug for DeviceStart { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "DeviceStart {{ user_code: {:?} }}", self.user_code) } }
pub enum Poll { Waiting, SlowDown, Approved(Token), Refused(String) }
/// A device token (only ever in memory; given back with [`Hub::revoke`]).
#[derive(Clone)]
pub struct Token { pub token: String, pub user: String, pub device_id: String }
impl std::fmt::Debug for Token { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Token {{ user: {:?} }}", self.user) } }

pub struct Hub { pub base: String, http: reqwest::Client }
const CODE_HEADER: &str = "x-vr-install-code";

/// The hub's own error text, else a plain one (never the address: an error must not carry anything secret).
async fn fail(r: reqwest::Response) -> Error {
    let status = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    let msg = serde_json::from_str::<Value>(&text).ok().and_then(|j| j["error"].as_str().map(String::from)).unwrap_or_else(|| format!("the hub answered {status}"));
    Error::status(status, msg)
}
/// A query value, percent-encoded.
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn net(e: reqwest::Error) -> Error { Error::msg(format!("could not reach the hub: {}", e.without_url())) }

impl Hub {
    pub fn new(base: &str) -> Result<Hub> {
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("https://") || base.starts_with("http://")) { return Err(Error::msg("the hub's address starts with https:// (or http://)")); }
        Ok(Hub { base, http: pgm_net_internal::client::http_client(Duration::from_secs(15))? })
    }
    fn url(&self, path: &str) -> String { format!("{}{path}", self.base) }
    /// What this code installs on `os` (the hub pins that version to the code).
    pub async fn offer(&self, code: &str, os: super::Os) -> Result<Offer> {
        let r = self.http.get(self.url(&format!("/install/info?os={}", os.query()))).header(CODE_HEADER, code).timeout(Duration::from_secs(60)).send().await.map_err(net)?;
        if !r.status().is_success() { return Err(fail(r).await); }
        r.json::<Offer>().await.map_err(net)
    }
    /// One file of that version, `progress(got, total)` as it arrives.
    pub async fn file(&self, code: &str, asset: &str, progress: &(dyn Fn(u64, u64) + Sync)) -> Result<Vec<u8>> {
        let mut r = self.http.get(self.url(&format!("/install/file?asset={}", enc(asset)))).header(CODE_HEADER, code).send().await.map_err(net)?;
        if !r.status().is_success() { return Err(fail(r).await); }
        let total = r.content_length().unwrap_or(0);
        let mut buf = Vec::with_capacity(total.min(1 << 30) as usize);
        while let Some(chunk) = r.chunk().await.map_err(net)? { buf.extend_from_slice(&chunk); progress(buf.len() as u64, total); }
        if total > 0 && buf.len() as u64 != total { return Err(Error::msg(format!("{asset} arrived incomplete ({} of {total} bytes)", buf.len()))); }
        Ok(buf)
    }
    /// The install finished: the code is used up.
    pub async fn done(&self, code: &str) -> Result<()> {
        let r = self.http.post(self.url("/install/done")).header(CODE_HEADER, code).send().await.map_err(net)?;
        if !r.status().is_success() { return Err(fail(r).await); }
        Ok(())
    }
    pub async fn device_start(&self, device: &str) -> Result<DeviceStart> {
        let r = self.http.post(self.url("/api/device/start")).json(&json!({ "client": "pgm-setup", "device": device })).send().await.map_err(net)?;
        if !r.status().is_success() { return Err(fail(r).await); }
        r.json().await.map_err(net)
    }
    pub async fn device_poll(&self, s: &DeviceStart) -> Result<Poll> {
        let r = self.http.post(self.url("/api/device/poll")).json(&json!({ "deviceCode": s.device_code })).send().await.map_err(net)?;
        let status = r.status().as_u16();
        let j: Value = r.json().await.unwrap_or(Value::Null);
        Ok(match status {
            200 => Poll::Approved(Token { token: j["token"].as_str().unwrap_or("").into(), user: j["username"].as_str().unwrap_or("").into(), device_id: j["deviceId"].as_str().unwrap_or("").into() }),
            428 => Poll::Waiting,
            429 => Poll::SlowDown,
            _ => Poll::Refused(j["error"].as_str().unwrap_or("The sign-in did not go through.").to_string()),
        })
    }
    /// Signed in: a single-use install code for a product.
    pub async fn mint(&self, t: &Token, product: &str) -> Result<String> {
        let r = self.http.post(self.url("/api/install/code")).bearer_auth(&t.token).json(&json!({ "product": product })).send().await.map_err(net)?;
        if !r.status().is_success() { return Err(fail(r).await); }
        let j: Value = r.json().await.map_err(net)?;
        j["code"].as_str().map(String::from).ok_or_else(|| Error::msg("the hub gave no install code"))
    }
    /// Gives the setup's own sign-in back (it shows in Settings → Signed-in devices until then).
    pub async fn revoke(&self, t: &Token) {
        let _ = self.http.post(self.url("/api/devices/revoke")).bearer_auth(&t.token).json(&json!({ "id": t.device_id })).send().await;
    }
}

/// Signs in with a device code: `shown(start)` once (the person opens the page and approves), then polls until the
/// person approved or refused, or the request expired.
pub async fn sign_in(hub: &Hub, device: &str, shown: &(dyn Fn(&DeviceStart) + Sync), cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Token> {
    let s = hub.device_start(device).await?;
    shown(&s);
    let mut every = s.interval.max(2);
    let until = std::time::Instant::now() + Duration::from_secs(s.expires_in.clamp(30, 900));
    loop {
        tokio::time::sleep(Duration::from_secs(every)).await;
        if cancelled() { return Err(Error::msg("sign-in cancelled")); }
        if std::time::Instant::now() > until { return Err(Error::msg("the sign-in request expired: start again")); }
        match hub.device_poll(&s).await? {
            Poll::Waiting => {}
            Poll::SlowDown => every += 5,
            Poll::Approved(t) => return Ok(t),
            Poll::Refused(e) => return Err(Error::msg(e)),
        }
    }
}
