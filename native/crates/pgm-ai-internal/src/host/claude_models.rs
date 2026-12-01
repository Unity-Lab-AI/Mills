//! The Claude models this host's login can use, asked of Claude itself (VibeRoller 5.87.0; Sponge, 2026-11-30: "if there
//! are models accessible to gee, those should be accessible within viberoller's drop down … it can fetch the list of
//! models from claude directly").
//!
//! Until now a host offered the list written into its settings when it was downloaded, and the hub refuses any model
//! not on it, so a new model (Fable 5.2) never showed. Now, for each Claude provider (kind `claude-relay` / `claude-cli`):
//! - Anthropic's `GET /v1/models` is asked with the provider's own login (the same login file the relay reads; the token
//!   never leaves this machine), at start and every [`REFRESH_MS`] (a failure is tried again after [`RETRY_MS`]);
//! - the active models (not deprecated or retired), newest first, become the provider's models, followed by any the
//!   settings name that the list does not (a `[1m]` variant, a model kept on purpose); their display names go to the hub
//!   too (`modelNames`), so the dropdown says "Claude Fable 5.2";
//! - when the list cannot be read (no login, offline, refused), the settings' list stays, as before.
//!
//! A change is told to the hub with a fresh hello at the first moment nothing is in flight (runner.rs).
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

use crate::host::runner::H;
use crate::host::settings::Provider;
use pgm_core_internal::{now_ms, Error, Result};

/// How often the list is asked for again.
pub const REFRESH_MS: u64 = 6 * 3_600_000;
/// After a failed ask, the next try.
pub const RETRY_MS: u64 = 10 * 60_000;

/// What was learned for one provider: when, the models (id, display name) in Anthropic's order, and when it last tried.
#[derive(Clone, Debug, Default)]
pub struct Known { pub at_ms: u64, pub models: Vec<(String, String)>, pub tried_ms: u64 }

/// Whether this provider is a Claude login the list can be asked with.
pub fn is_claude(p: &Provider) -> bool { p.relay_kind() == "claude-relay" }

/// The usable models of an Anthropic `GET /v1/models` answer: those whose `lifecycle` is `active` (or not given, as in
/// older answers), in the answer's order (newest first), with their display names; ids the hub would not take are left out.
pub fn parse(v: &Value) -> Vec<(String, String)> {
    v["data"].as_array().into_iter().flatten().filter(|m| m["lifecycle"].as_str().map(|l| l == "active").unwrap_or(true))
        .filter_map(|m| {
            let id = m["id"].as_str()?.trim().to_string();
            let ok = !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || "_.:/-".contains(c));
            ok.then(|| { let name = m["display_name"].as_str().unwrap_or("").trim().chars().take(80).collect::<String>(); (id, name) })
        }).collect()
}

/// The provider's models with what was learned: the learned ones first, then the settings' own that the list lacks; and
/// their display names. Unchanged when nothing was learned.
pub fn merged(p: &Provider, k: Option<&Known>) -> (Vec<String>, BTreeMap<String, String>) {
    let Some(k) = k.filter(|k| !k.models.is_empty()) else { return (p.models.clone(), BTreeMap::new()) };
    let mut ids: Vec<String> = k.models.iter().map(|(id, _)| id.clone()).collect();
    for m in &p.models { if !ids.contains(m) { ids.push(m.clone()); } }
    ids.truncate(30); // the hub keeps 30 a provider
    let names = k.models.iter().filter(|(id, n)| !n.is_empty() && ids.contains(id)).map(|(id, n)| (id.clone(), n.clone())).collect();
    (ids, names)
}

/// The model a login refresh (`claude -p`, relay.rs) runs with: the cheapest this login can use, never one pinned in the
/// code (a pinned model is retired one day and the refresh then fails). From the list learned of Anthropic: one whose id
/// says "haiku", else the last (the list is newest first, so the oldest, usually the cheapest); when nothing was learned,
/// the same from the settings' list (a `[1m]` variant left out); None when neither has one: Claude Code picks its own.
pub fn refresh_model(learned: &[(String, String)], configured: &[String]) -> Option<String> {
    fn pick(ids: Vec<&str>) -> Option<String> {
        ids.iter().find(|id| id.to_ascii_lowercase().contains("haiku")).or_else(|| ids.last()).map(|s| s.to_string())
    }
    pick(learned.iter().map(|(id, _)| id.as_str()).filter(|id| !id.is_empty()).collect())
        .or_else(|| pick(configured.iter().map(String::as_str).filter(|id| !id.is_empty() && !id.contains('[')).collect()))
}

/// Asks Anthropic for the list with the provider's login. `base`: the provider's own base URL (a test's fake), else Anthropic.
pub async fn fetch(h: &H, p: &Provider) -> Result<Vec<(String, String)>> {
    let t = crate::host::relay::login_token(p)?;
    if t.token.is_empty() { return Err(Error::status(503, "no Claude login on this machine")); }
    let base = if p.base_url.is_empty() { "https://api.anthropic.com".to_string() } else { p.base_url.trim_end_matches('/').to_string() };
    let r = h.http.get(format!("{base}/v1/models?limit=1000"))
        .header("authorization", format!("Bearer {}", t.token)).header("anthropic-version", "2023-06-01").header("anthropic-beta", "oauth-2025-04-20")
        .timeout(Duration::from_secs(30)).send().await?;
    if !r.status().is_success() { return Err(Error::msg(format!("Anthropic answered {} for the model list", r.status().as_u16()))); }
    let v: Value = r.json().await?;
    let list = parse(&v);
    if list.is_empty() { return Err(Error::msg("Anthropic's model list had no active model")); }
    Ok(list)
}

/// Asks again for every Claude provider whose list is due. Returns whether any list changed.
pub async fn refresh(h: &H) -> bool {
    let mut changed = false;
    for p in h.cfg.providers().into_iter().filter(|p| p.enabled && is_claude(p)) {
        let now = now_ms();
        let due = { let m = h.claude_models.lock().unwrap_or_else(|e| e.into_inner()); m.get(&p.id).map(|k| (k.models.is_empty() || now.saturating_sub(k.at_ms) >= REFRESH_MS) && now.saturating_sub(k.tried_ms) >= RETRY_MS).unwrap_or(true) };
        if !due { continue; }
        h.claude_models.lock().unwrap_or_else(|e| e.into_inner()).entry(p.id.clone()).or_default().tried_ms = now;
        match fetch(h, &p).await {
            Ok(list) => {
                let mut m = h.claude_models.lock().unwrap_or_else(|e| e.into_inner());
                let k = m.entry(p.id.clone()).or_default();
                if k.models != list { crate::host::folder::log(format!("Claude's models for \"{}\": {}", p.id, list.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>().join(", "))); changed = true; }
                k.models = list; k.at_ms = now;
            }
            Err(e) => crate::host::folder::log(format!("could not ask Claude for its models (\"{}\"): {e}; the settings' list stays", p.id)),
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_active_models_come_newest_first_with_their_names() {
        let v = json!({ "data": [
            { "id": "claude-fable-5-2", "display_name": "Claude Fable 5.2", "lifecycle": "active" },
            { "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "lifecycle": "active" },
            { "id": "claude-fable-5-1", "display_name": "Claude Fable 5.1", "lifecycle": "deprecated" },
            { "id": "claude-old-4", "display_name": "Old", "lifecycle": "retired" },
            { "id": "claude-no-lifecycle", "display_name": "Older answer" },
            { "id": "bad id with spaces", "display_name": "x", "lifecycle": "active" } ] });
        assert_eq!(parse(&v).iter().map(|(i, _)| i.as_str()).collect::<Vec<_>>(), vec!["claude-fable-5-2", "claude-opus-5-5", "claude-no-lifecycle"]);
        assert_eq!(parse(&v)[0].1, "Claude Fable 5.2");
        assert!(parse(&json!({ "error": "x" })).is_empty());
    }

    #[test]
    fn a_login_refresh_uses_the_cheapest_model_known_never_a_pinned_one() {
        let l = |v: &[&str]| v.iter().map(|s| (s.to_string(), String::new())).collect::<Vec<_>>();
        let c = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(refresh_model(&l(&["claude-fable-5-2", "claude-haiku-6-0", "claude-opus-5-5"]), &c(&["claude-haiku-5-5"])).as_deref(), Some("claude-haiku-6-0"), "a learned haiku first");
        assert_eq!(refresh_model(&l(&["claude-fable-5-2", "claude-opus-5-5"]), &c(&["claude-haiku-5-5"])).as_deref(), Some("claude-opus-5-5"), "no learned haiku: the last of the learned list");
        assert_eq!(refresh_model(&[], &c(&["claude-opus-5-5[1m]", "claude-Haiku-5-5", "claude-opus-5-5"])).as_deref(), Some("claude-Haiku-5-5"), "nothing learned: the settings' haiku");
        assert_eq!(refresh_model(&[], &c(&["claude-opus-5-5", "claude-opus-5-5[1m]"])).as_deref(), Some("claude-opus-5-5"), "no haiku: the settings' last, a [1m] variant left out");
        assert_eq!(refresh_model(&[], &c(&["claude-opus-5-5[1m]"])), None);
        assert_eq!(refresh_model(&[], &[]), None, "nothing known: no --model, Claude Code picks");
    }

    #[test]
    fn the_learned_list_comes_first_and_the_settings_extras_stay() {
        let p = Provider { id: "claude".into(), kind: "claude-relay".into(), models: vec!["claude-fable-5-1".into(), "claude-opus-5-5[1m]".into(), "claude-opus-5-5".into()], enabled: true, ..Default::default() };
        let k = Known { at_ms: 1, models: vec![("claude-fable-5-2".into(), "Claude Fable 5.2".into()), ("claude-opus-5-5".into(), "Claude Opus 5.5".into())], tried_ms: 1 };
        let (ids, names) = merged(&p, Some(&k));
        assert_eq!(ids, vec!["claude-fable-5-2", "claude-opus-5-5", "claude-fable-5-1", "claude-opus-5-5[1m]"]);
        assert_eq!(names.get("claude-fable-5-2").map(String::as_str), Some("Claude Fable 5.2"));
        assert_eq!(merged(&p, None).0, p.models, "nothing learned: the settings' list as it is");
        assert!(merged(&p, Some(&Known::default())).1.is_empty());
    }
}
