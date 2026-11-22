//! **vr-auto-cheap** (T-390): VibeRoller's own provider choice for any OpenRouter model, instead of OpenRouter's auto
//! routing. An entry on a key may say `route: "vr-auto-cheap"` instead of ticking providers; its requests then go to the
//! model's cheapest **green** endpoint (no prompt retention, no training: OpenRouter's ZDR tier, never a "safety" or
//! "retains, may train" one), with the next green ones behind it in order.
//!
//! - **Cheapest** is the endpoint's listed price, which already has a deal taken off (OpenRouter's `discount`), so the
//!   biggest deal wins whenever it makes the price lowest, and the lowest price wins when there is no deal. Input and output
//!   prices are blended `INPUT_WEIGHT : 1`, because a coding agent reads far more than it writes.
//! - **Speed breaks near-ties:** the endpoints within [`NEAR`] (5 %) of the cheapest are ordered by their speed (tokens per
//!   second, OpenRouter's `throughput_last_30m` median), the fastest first; then the rest by price.
//! - **Every ~15 minutes** ([`REFRESH`]): a model's choice is worked out on its first use and again on the first use after it
//!   is older than that, from OpenRouter's API asked again (never the cached hour-old answer). Only one refresh of a model
//!   runs at a time; the others keep using the last choice meanwhile, and a refresh that fails keeps it too.
//! - **Green only, twice over:** the request names only green endpoints, with `allow_fallbacks: false`, and also carries
//!   OpenRouter's own `zdr: true` and `data_collection: "deny"`. With no green endpoint (or OpenRouter's lists unreadable on
//!   a model's first use) nothing is sent: the request is refused with the reason.
//!
//! It applies wherever the hub shapes an OpenRouter request ([`crate::openrouter::shape`]): the hub's own sends, the /v1
//! gateway, Work through Jcode PGM on the server, and the routes it hands the Jcode PGM Server (jcode, Jcode PGM Desktop).
//! Claude sessions never go through OpenRouter, so it never touches them.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::hub::AiHub;
use crate::openrouter_catalog::{data_tier, EndpointInfo};
use pgm_core_internal::json::s;

/// The entry's `route` that turns it on.
pub const ROUTE: &str = "vr-auto-cheap";
/// How old a model's choice may get before its next use works it out again.
pub const REFRESH: Duration = Duration::from_secs(15 * 60);
/// Prices within this share of the cheapest count as the same; speed decides among them.
pub const NEAR: f64 = 0.05;
/// How much more an input token counts than an output token in the blended price.
pub const INPUT_WEIGHT: f64 = 3.0;

/// Whether an entry uses vr-auto-cheap.
pub fn is_auto(entry: &Value) -> bool { s(entry, "route") == ROUTE }

/// One green endpoint as the choice sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick { pub route: String, pub provider: String, pub in_per_m: f64, pub out_per_m: f64, pub blended: f64, pub discount: Option<f64>, pub tps: Option<f64>, pub near: bool }

/// The blended price of an endpoint, USD per million tokens.
pub fn blended(in_per_m: f64, out_per_m: f64) -> f64 { (INPUT_WEIGHT * in_per_m + out_per_m) / (INPUT_WEIGHT + 1.0) }

/// A model's green endpoints in the order vr-auto-cheap uses them, from its `/models/{id}/endpoints` answer and OpenRouter's
/// ZDR list: the ones within [`NEAR`] of the cheapest first, fastest first, then the rest, cheapest first. Endpoints without
/// both prices are left out (the price is the whole point).
pub fn rank(raw: &Value, zdr: &Value) -> Vec<Pick> {
    let d = &raw["data"];
    let model = s(d, "id");
    let eps: Vec<EndpointInfo> = d["endpoints"].as_array().into_iter().flatten().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect();
    let mut all: Vec<Pick> = eps.iter().filter(|e| data_tier(zdr, &model, e).0 == "zdr").filter_map(|e| {
        let (i, o) = (e.pricing.in_per_m()?, e.pricing.out_per_m()?);
        Some(Pick { route: e.route_name(), provider: e.provider_name.clone(), in_per_m: i, out_per_m: o, blended: blended(i, o), discount: e.pricing.discount(), tps: e.tps_p50(), near: false })
    }).collect();
    all.sort_by(|a, b| a.blended.total_cmp(&b.blended).then(b.tps.unwrap_or(0.0).total_cmp(&a.tps.unwrap_or(0.0))));
    let Some(low) = all.first().map(|p| p.blended) else { return all };
    let (mut near, rest): (Vec<Pick>, Vec<Pick>) = all.into_iter().partition(|p| p.blended <= low * (1.0 + NEAR) + 1e-12);
    near.sort_by(|a, b| b.tps.unwrap_or(0.0).total_cmp(&a.tps.unwrap_or(0.0)).then(a.blended.total_cmp(&b.blended)));
    for p in near.iter_mut() { p.near = true; }
    near.extend(rest);
    near
}

// ---------- the choice per model, kept ~15 minutes ----------
struct Held { at: Instant, picks: Vec<Pick>, refreshing: bool }
static HELD: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
fn held() -> std::sync::MutexGuard<'static, HashMap<String, Held>> { HELD.lock().unwrap_or_else(|e| e.into_inner()) }

/// The endpoints a model's requests go to now, in order (None before its first choice).
pub fn order_for(model: &str) -> Option<Vec<String>> { held().get(model).map(|h| h.picks.iter().map(|p| p.route.clone()).collect()).filter(|o: &Vec<String>| !o.is_empty()) }

/// The `provider` object of an auto-cheap request: exactly the green endpoints, in order, and OpenRouter's own ZDR and
/// no-data-collection switches. Before a choice exists (the callers make one first) only OpenRouter's switches are there.
pub fn provider_for(model: &str) -> Value {
    match order_for(model) {
        Some(order) => json!({ "order": order, "allow_fallbacks": false, "zdr": true, "data_collection": "deny" }),
        None => json!({ "zdr": true, "data_collection": "deny", "sort": "price" }),
    }
}

/// Make sure a model has a choice no older than [`REFRESH`] before a request goes: works it out on the first use (and waits
/// for it), and again on the first use after it went stale (one refresh at a time; the rest use the last choice). Err = the
/// plain reason nothing can be sent (no green endpoint, or OpenRouter unreadable and no earlier choice).
pub async fn ensure(hub: &dyn AiHub, model: &str) -> Result<(), String> {
    let first = {
        let mut m = held();
        match m.get_mut(model) {
            None => true,
            Some(h) if h.at.elapsed() >= REFRESH && !h.refreshing => { h.refreshing = true; false }
            Some(_) => return Ok(()),
        }
    };
    let got = choose(hub, model).await;
    let mut m = held();
    match got {
        Ok(picks) if !picks.is_empty() => {
            let was = m.get(model).and_then(|h| h.picks.first()).map(|p| p.route.clone());
            if was.as_deref() != Some(picks[0].route.as_str()) { eprintln!("[vr-auto-cheap] {model}: {} (${:.4}/M blended{}){}", picks[0].route, picks[0].blended, picks[0].discount.map(|d| format!(", {:.0}% off", d * 100.0)).unwrap_or_default(), was.map(|w| format!(", was {w}")).unwrap_or_default()); }
            m.insert(model.to_string(), Held { at: Instant::now(), picks, refreshing: false });
            Ok(())
        }
        Ok(_) => {
            // no green endpoint any more: never keep sending to one that may have changed its policy
            m.remove(model);
            Err(format!("vr-auto-cheap: OpenRouter lists no zero-retention (green) provider for {model} right now, so nothing was sent. Pick other providers for it, or another model."))
        }
        Err(e) => match m.get_mut(model) {
            Some(h) if !first => { h.refreshing = false; h.at = Instant::now() - REFRESH + Duration::from_secs(60); eprintln!("[vr-auto-cheap] {model}: could not refresh ({e}); keeping {} for now", h.picks.first().map(|p| p.route.as_str()).unwrap_or("-")); Ok(()) }
            _ => Err(format!("vr-auto-cheap could not choose a provider for {model}: {e}")),
        },
    }
}
async fn choose(hub: &dyn AiHub, model: &str) -> Result<Vec<Pick>, String> {
    let (raw, zdr) = tokio::join!(crate::openrouter_catalog::endpoints_raw_within(hub, model, REFRESH), crate::openrouter_catalog::zdr_within(hub, REFRESH));
    Ok(rank(&raw?, &zdr?))
}

/// What the page shows of a model's choice: the endpoints in order with why, the one in use, how old the choice is, and the
/// rule (`GET /api/openrouter/catalog/cheap?model=`). Works the choice out when it is missing or stale.
pub async fn view(hub: &dyn AiHub, model: &str) -> Result<Value, String> {
    ensure(hub, model).await?;
    let m = held();
    let Some(h) = m.get(model) else { return Err(format!("vr-auto-cheap has no choice for {model}.")) };
    let picks: Vec<Value> = h.picks.iter().map(|p| json!({ "route": p.route, "provider": p.provider, "inPerM": p.in_per_m, "outPerM": p.out_per_m, "blendedPerM": p.blended, "discount": p.discount, "tpsP50": p.tps, "near": p.near })).collect();
    Ok(json!({ "model": model, "route": ROUTE, "chosen": picks.first().cloned(), "picks": picks, "ageSec": h.at.elapsed().as_secs(),
        "rule": { "refreshMin": REFRESH.as_secs() / 60, "nearPercent": NEAR * 100.0, "inputWeight": INPUT_WEIGHT, "greenOnly": true } }))
}

#[cfg(test)]
pub(crate) fn hold_for_test(model: &str, picks: Vec<Pick>, age: Duration) { held().insert(model.into(), Held { at: Instant::now() - age, picks, refreshing: false }); }

#[cfg(test)]
mod tests {
    use super::*;
    fn ep(tag: &str, inp: f64, out: f64, tps: Option<f64>, discount: f64) -> Value {
        json!({ "provider_name": tag.split('/').next().unwrap(), "tag": tag, "pricing": { "prompt": format!("{}", inp / 1e6), "completion": format!("{}", out / 1e6), "discount": discount },
            "throughput_last_30m": tps.map(|t| json!({ "p50": t })) })
    }
    fn raw(eps: Vec<Value>) -> Value { json!({ "data": { "id": "m/x", "endpoints": eps } }) }
    fn zdr(tags: &[(&str, bool)]) -> Value { json!(tags.iter().map(|(t, safety)| json!({ "model_id": "m/x", "tag": t, "provider_name": t.split('/').next().unwrap(), "safety_retention": safety })).collect::<Vec<_>>()) }

    #[test]
    fn only_green_endpoints_are_ever_chosen_cheapest_first() {
        let r = raw(vec![ep("red/a", 0.01, 0.01, Some(500.0), 0.0), ep("yellow/b", 0.02, 0.02, Some(500.0), 0.0), ep("green/c", 1.0, 2.0, Some(10.0), 0.0), ep("green/d", 0.5, 1.0, Some(10.0), 0.0)]);
        let z = zdr(&[("yellow/b", true), ("green/c", false), ("green/d", false)]);
        let order: Vec<String> = rank(&r, &z).into_iter().map(|p| p.route).collect();
        assert_eq!(order, vec!["green/d", "green/c"], "the red and yellow ones are never in it, however cheap");
    }

    #[test]
    fn a_deal_that_makes_it_cheapest_wins_and_within_five_percent_the_fastest_does() {
        // listed prices already have the deal taken off: 50% off 2.0 → 1.0
        let r = raw(vec![ep("full/a", 2.0, 2.0, Some(90.0), 0.0), ep("deal/b", 1.0, 1.0, Some(20.0), 0.5), ep("near/c", 1.04, 1.04, Some(80.0), 0.0), ep("far/d", 1.2, 1.2, Some(300.0), 0.0)]);
        let z = zdr(&[("full/a", false), ("deal/b", false), ("near/c", false), ("far/d", false)]);
        let p = rank(&r, &z);
        let order: Vec<&str> = p.iter().map(|x| x.route.as_str()).collect();
        assert_eq!(order, vec!["near/c", "deal/b", "far/d", "full/a"], "c is within 5% of the cheapest and faster; d is 20% dearer, so price decides after the near ones");
        assert!(p[0].near && p[1].near && !p[2].near);
        assert_eq!(p[1].discount, Some(0.5));
    }

    #[test]
    fn input_counts_three_times_output_in_the_price() {
        assert!((blended(1.0, 5.0) - 2.0).abs() < 1e-9);
        let r = raw(vec![ep("cheap-out/a", 1.0, 0.1, None, 0.0), ep("cheap-in/b", 0.5, 2.0, None, 0.0)]);
        let z = zdr(&[("cheap-out/a", false), ("cheap-in/b", false)]);
        assert_eq!(rank(&r, &z)[0].route, "cheap-out/a", "0.775 blended beats 0.875");
    }

    #[test]
    fn the_request_names_only_the_green_endpoints_and_openrouters_own_switches() {
        hold_for_test("m/held", vec![Pick { route: "g/1".into(), provider: "g".into(), in_per_m: 1.0, out_per_m: 1.0, blended: 1.0, discount: None, tps: None, near: true }, Pick { route: "g/2".into(), provider: "g".into(), in_per_m: 2.0, out_per_m: 2.0, blended: 2.0, discount: None, tps: None, near: false }], Duration::ZERO);
        assert_eq!(provider_for("m/held"), json!({ "order": ["g/1", "g/2"], "allow_fallbacks": false, "zdr": true, "data_collection": "deny" }));
        assert_eq!(provider_for("m/never-chosen"), json!({ "zdr": true, "data_collection": "deny", "sort": "price" }));
    }
    /// T-401: a re-pick reorders the green endpoints (prices move), but a session already served by one of them stays
    /// there (its cache is warm); a pin outside the green list never gets in.
    #[test]
    fn a_live_session_keeps_its_green_endpoint_when_a_new_choice_reorders_them() {
        let pick = |r: &str, price: f64| Pick { route: r.into(), provider: "g".into(), in_per_m: price, out_per_m: price, blended: price, discount: None, tps: None, near: false };
        hold_for_test("m/reordered", vec![pick("g/now-cheapest", 1.0), pick("g/was-cheapest", 1.1), pick("g/third", 2.0)], Duration::ZERO);
        let p = json!({ "kind": "openrouter", "pairs": [{ "id": "or/auto", "model": "m/reordered", "route": "vr-auto-cheap" }] });
        let shaped = |pin: Option<&str>| { let mut b = json!({ "model": "or/auto" }); if let Some(pin) = pin { b["provider"] = json!({ "order": [pin] }); } crate::openrouter::shape(&p, &mut b); b["provider"]["order"].clone() };
        assert_eq!(shaped(None), json!(["g/now-cheapest", "g/was-cheapest", "g/third"]), "a new session takes the cheapest");
        assert_eq!(shaped(Some("g/was-cheapest")), json!(["g/was-cheapest", "g/now-cheapest", "g/third"]), "a live session stays where its cache is");
        assert_eq!(shaped(Some("not/green")), json!(["g/now-cheapest", "g/was-cheapest", "g/third"]), "a pin never brings in a non-green endpoint");
    }
}
