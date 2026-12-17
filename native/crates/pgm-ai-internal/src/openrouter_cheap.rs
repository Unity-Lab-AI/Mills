//! **vr-auto-cheap** (T-390, T-449): VibeRoller's own provider choice for any OpenRouter model, instead of OpenRouter's
//! auto routing. An entry on a key may say `route: "vr-auto-cheap"` instead of ticking providers; its requests then go to
//! the model's **green** endpoints (no prompt retention, no training: OpenRouter's ZDR tier, never a "safety" or "retains,
//! may train" one), the cheapest *for this workload* first.
//!
//! - **Cheapest for the workload, not on the label** (T-449, Sponge 2026-11-29: "not rely on discounts alone"): each green
//!   endpoint is priced by what one turn of the model's own workload costs there (`pgm_context_internal::costroute`): the
//!   prompt's share read from the cache at the endpoint's cache-read price, the rest at its input price, the answer at its
//!   output price, with the time-of-day and prompt-size tiers in force now. The workload is the model's newest answers in
//!   the cache ledger (at least 20, at most 100, over 7 days), else a coding agent's loop (100k in, 95 % cached, 300 out).
//!   The listed prices already have any deal taken off, so a deal counts exactly as much as the price it makes.
//! - **Healthy only:** an endpoint under 98 % up over 30 minutes, or dipping under 90 % in the last 5, is left out (with
//!   why, on the page). If that would leave none, they all stay, cheapest first: better slow than nothing sent.
//! - **Speed breaks near-ties:** endpoints within [`NEAR`] (5 %) of the cheapest turn are ordered fastest first
//!   (OpenRouter's `throughput_last_30m` median); then the rest by price.
//! - **A warm conversation stays** where its cache is (T-401), unless moving pays: the saving per turn, over as many turns
//!   as it has behind it, must beat paying its whole prompt in full once on the new endpoint (`costroute::switch_pays`).
//! - **Backing off locally:** an endpoint OpenRouter names in a 429 or 5xx for one of these requests goes last for 5, then
//!   15, then 60 minutes (`costroute::Breaker`); OpenRouter's global uptime cannot see that it throttles *our* key.
//! - **Every ~15 minutes** ([`REFRESH`]): a model's choice is worked out on its first use and again on the first use after
//!   it is older than that, from OpenRouter's API asked again. Only one refresh of a model runs at a time; the others keep
//!   using the last choice meanwhile, and a refresh that fails keeps it too.
//! - **Green only, twice over:** the request names only green endpoints, with `allow_fallbacks: false`, and also carries
//!   OpenRouter's own `zdr: true` and `data_collection: "deny"`. With no green endpoint (or OpenRouter's lists unreadable on
//!   a model's first use) nothing is sent: the request is refused with the reason.
//!
//! It applies wherever the hub shapes an OpenRouter request ([`crate::openrouter::shape`]): the hub's own sends, the /v1
//! gateway, Work through Jcode PGM on the server, and the routes it hands the Jcode PGM Server (jcode, Jcode PGM Desktop).
//! Claude sessions never go through OpenRouter, so it never touches them.
use pgm_context_internal::costroute::{self, Breaker, Gate, Health, Prices, Shape};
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
/// Turn costs within this share of the cheapest count as the same; speed decides among them.
pub const NEAR: f64 = 0.05;
/// How far back the cache ledger is read for a model's workload.
pub const SHAPE_DAYS: u64 = 7;

/// Whether an entry uses vr-auto-cheap.
pub fn is_auto(entry: &Value) -> bool { s(entry, "route") == ROUTE }

/// One green endpoint as the choice sees it: its prices in force, what a turn of the workload costs there (USD), and
/// that as an effective price per million tokens (`blended`: the turn's cost over its tokens, OpenRouter's "blended").
#[derive(Clone, Debug, PartialEq)]
pub struct Pick { pub route: String, pub provider: String, pub prices: Prices, pub turn_usd: f64, pub blended: f64, pub discount: Option<f64>, pub tps: Option<f64>, pub near: bool }

impl Pick {
    /// A pick with plain prices and no cache (tests, and callers that know only the two prices).
    pub fn plain(route: &str, provider: &str, in_per_m: f64, out_per_m: f64) -> Pick {
        let prices = Prices { input: in_per_m, output: out_per_m, read: None, write: None, caches: false };
        let turn_usd = costroute::turn_cost(&prices, &Shape::AGENT);
        Pick { route: route.into(), provider: provider.into(), prices, turn_usd, blended: per_m(turn_usd, &Shape::AGENT), discount: None, tps: None, near: false }
    }
}

/// A turn's cost as USD per million of its tokens.
fn per_m(turn_usd: f64, s: &Shape) -> f64 { let t = s.input + s.output; if t <= 0.0 { 0.0 } else { turn_usd / t * 1e6 } }

/// What the ranking did: the order, the endpoints left out (route, provider, why).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranked { pub picks: Vec<Pick>, pub left_out: Vec<(String, String, String)> }

/// A model's green endpoints in the order vr-auto-cheap uses them, for workload `shape` at `now_ms`, from its
/// `/models/{id}/endpoints` answer and OpenRouter's ZDR list: the healthy ones (by `gate`) within [`NEAR`] of the cheapest
/// turn first, fastest first, then the rest by turn cost. Endpoints without both an input and an output price are left
/// out (the price is the whole point).
pub fn rank(raw: &Value, zdr: &Value, shape: &Shape, gate: &Gate, now_ms: u64) -> Ranked {
    let d = &raw["data"];
    let model = s(d, "id");
    let mut out = Ranked::default();
    let mut ok: Vec<Pick> = vec![];
    let mut sick: Vec<Pick> = vec![];
    for e in d["endpoints"].as_array().into_iter().flatten() {
        let Ok(ep) = serde_json::from_value::<EndpointInfo>(e.clone()) else { continue };
        if data_tier(zdr, &model, &ep).0 != "zdr" { continue; }
        let Some(prices) = Prices::openrouter(&e["pricing"], ep.supports_implicit_caching, shape.input, now_ms) else { continue };
        let turn_usd = costroute::turn_cost(&prices, shape);
        let p = Pick { route: ep.route_name(), provider: ep.provider_name.clone(), prices, turn_usd, blended: per_m(turn_usd, shape), discount: ep.pricing.discount(), tps: ep.tps_p50(), near: false };
        match costroute::healthy(&Health { up_30m: ep.uptime_last_30m, up_5m: ep.uptime_last_5m, tps: p.tps, context: ep.context_length }, gate) {
            Ok(()) => ok.push(p),
            Err(why) => { out.left_out.push((p.route.clone(), p.provider.clone(), why)); sick.push(p); }
        }
    }
    // none healthy: send to them anyway, cheapest first, rather than send nothing
    if ok.is_empty() { ok = sick; out.left_out.clear(); }
    ok.sort_by(|a, b| a.turn_usd.total_cmp(&b.turn_usd).then(b.tps.unwrap_or(0.0).total_cmp(&a.tps.unwrap_or(0.0))));
    let Some(low) = ok.first().map(|p| p.turn_usd) else { return out };
    let (mut near, rest): (Vec<Pick>, Vec<Pick>) = ok.into_iter().partition(|p| p.turn_usd <= low * (1.0 + NEAR) + 1e-15);
    near.sort_by(|a, b| b.tps.unwrap_or(0.0).total_cmp(&a.tps.unwrap_or(0.0)).then(a.turn_usd.total_cmp(&b.turn_usd)));
    for p in near.iter_mut() { p.near = true; }
    near.extend(rest);
    out.picks = near;
    out
}

/// A model's workload from the cache ledger's OpenRouter answers for it, and where it came from ("ledger" or "default"),
/// with how many answers made it.
pub fn shape_of(hub: &dyn AiHub, model: &str) -> (Shape, &'static str, usize) {
    let since = pgm_core_internal::now_ms().saturating_sub(SHAPE_DAYS * 86_400_000);
    let rows: Vec<_> = hub.ai().usage.cache_rows(since, None).into_iter().filter(|r| r.engine == crate::openrouter::KIND && r.model == model).collect();
    match Shape::from_rows(&rows) { Some(sh) => (sh, "ledger", rows.len().min(Shape::WINDOW)), None => (Shape::AGENT, "default", rows.len()) }
}

/// The gate from the hub's settings (`openrouter.autoCheap`: `minUptime30m`, `minUptime5m`, `minTps`), else the
/// library's defaults (98 %, 90 %, no speed floor).
pub fn gate_of(hub: &dyn AiHub) -> Gate {
    let c = hub.cfg().get("openrouter").map(|o| o["autoCheap"].clone()).unwrap_or(Value::Null);
    let d = Gate::default();
    let pct = |k: &str, def: f64| c[k].as_f64().filter(|x| (0.0..=100.0).contains(x)).unwrap_or(def);
    Gate { min_up_30m: pct("minUptime30m", d.min_up_30m), min_up_5m: pct("minUptime5m", d.min_up_5m), min_tps: c["minTps"].as_f64().filter(|x| *x > 0.0), min_context: None }
}

// ---------- the choice per model, kept ~15 minutes; the local backoff per endpoint ----------
struct Held { at: Instant, picks: Vec<Pick>, left_out: Vec<(String, String, String)>, shape: Shape, from: &'static str, answers: usize, refreshing: bool }
static HELD: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
fn held() -> std::sync::MutexGuard<'static, HashMap<String, Held>> { HELD.lock().unwrap_or_else(|e| e.into_inner()) }
static BREAKER: LazyLock<Mutex<Breaker>> = LazyLock::new(|| Mutex::new(Breaker::default()));
fn breaker() -> std::sync::MutexGuard<'static, Breaker> { BREAKER.lock().unwrap_or_else(|e| e.into_inner()) }

/// The endpoints a model's requests go to now, in order: the choice, with the ones backing off moved last (None before
/// its first choice).
pub fn order_for(model: &str) -> Option<Vec<String>> {
    let order: Vec<String> = held().get(model).map(|h| h.picks.iter().map(|p| p.route.clone()).collect())?;
    if order.is_empty() { return None; }
    Some(breaker().reorder(&order, pgm_core_internal::now_ms()))
}

/// The `provider` object of an auto-cheap request: exactly the green endpoints, in order, and OpenRouter's own ZDR and
/// no-data-collection switches. Before a choice exists (the callers make one first) only OpenRouter's switches are there.
pub fn provider_for(model: &str) -> Value {
    match order_for(model) {
        Some(order) => json!({ "order": order, "allow_fallbacks": false, "zdr": true, "data_collection": "deny" }),
        None => json!({ "zdr": true, "data_collection": "deny", "sort": "price" }),
    }
}

/// Whether a conversation pinned to `pin` (the endpoint its cache is warm on) should stay there for this request
/// (`body`: its prompt size and how many turns it has behind it), rather than go to the model's first endpoint now. It
/// stays when the pin is not first anyway, unless the pin is backing off, or moving pays for the cold start.
pub fn keep_session(model: &str, pin: &str, body: &Value) -> bool {
    if breaker().cooling(pin, pgm_core_internal::now_ms()) { return false; }
    let Some(order) = order_for(model) else { return true };
    if order.first().map(|f| f == pin).unwrap_or(true) { return true; }
    let h = held();
    let Some(h) = h.get(model) else { return true };
    let (Some(here), Some(first)) = (h.picks.iter().find(|p| p.route == pin), h.picks.iter().find(|p| Some(&p.route) == order.first())) else { return true };
    let msgs = &body["messages"];
    let tokens = (serde_json::to_string(msgs).map(|t| t.len()).unwrap_or(0) as f64 / 4.0).max(1.0);
    let behind = msgs.as_array().map(|m| m.iter().filter(|x| s(x, "role") == "assistant").count()).unwrap_or(0) as f64;
    // the turns ahead look like the model's workload; what moving costs once is this conversation's prompt, warm here now
    let pen = costroute::cold_penalty(tokens, &first.prices, &here.prices);
    !costroute::switch_pays(costroute::turn_cost(&here.prices, &h.shape), costroute::turn_cost(&first.prices, &h.shape), pen, behind)
}

/// OpenRouter's answer to an auto-cheap request of `model` failed with `status` and this body: a 429 or 5xx that names a
/// provider (`error.metadata.provider_name`) makes that provider's endpoints back off. Returns the routes struck.
pub fn note_failure(model: &str, status: u16, body: &[u8]) -> Vec<String> {
    let Some(name) = costroute::failed_provider(status, &String::from_utf8_lossy(body)) else { return vec![] };
    let key = costroute::provider_key(&name);
    let routes: Vec<String> = held().get(model).map(|h| h.picks.iter().filter(|p| costroute::provider_key(&p.provider) == key).map(|p| p.route.clone()).collect()).unwrap_or_default();
    let now = pgm_core_internal::now_ms();
    let mut b = breaker();
    for r in &routes { let until = b.strike(r, now); eprintln!("[vr-auto-cheap] {model}: {r} answered {status}; it goes last for {} min", until.saturating_sub(now) / 60_000); }
    routes
}

/// An auto-cheap answer of `model` came: `first` is the endpoint the request named first (its `provider.order[0]` as
/// sent), `served` the provider OpenRouter says answered it (`provider` in the answer). Served by the first one: it
/// answered (its skips are forgotten). Served by another: the first was skipped (OpenRouter passed over it: throttled
/// or down for us), and three skips within 10 minutes back it off like a failure (`costroute::Breaker::skipped`, as
/// the Jcode PGM Server's backoff.rs does). Returns until when the first one backs off when this made it a strike.
pub fn note_served(model: &str, first: &str, served: &str) -> Option<u64> {
    let served_key = costroute::provider_key(served);
    if first.is_empty() || served_key.is_empty() { return None; }
    let picks: Vec<(String, String)> = held().get(model).map(|h| h.picks.iter().map(|p| (p.route.clone(), costroute::provider_key(&p.provider))).collect()).unwrap_or_default();
    // the first endpoint's provider: as chosen (its display name), else its route's own first part
    let first_key = picks.iter().find(|(r, _)| r == first).map(|(_, k)| k.clone()).unwrap_or_else(|| costroute::provider_key(first));
    let now = pgm_core_internal::now_ms();
    let mut b = breaker();
    for (r, _) in picks.iter().filter(|(_, k)| *k == served_key) { b.answered(r); }
    if first_key == served_key { b.answered(first); return None; }
    let until = b.skipped(first, now);
    if let Some(u) = until { eprintln!("[vr-auto-cheap] {model}: {first} was passed over 3 times in 10 min ({served} answered); it goes last for {} min", u.saturating_sub(now) / 60_000); }
    until
}

/// The watch on one auto-cheap answer (T-449): the answer's bytes go through [`Served::push`] as they are read (a
/// `chat.completion` or its stream's chunks, each of which names the `provider`), and the first provider named is noted
/// once ([`note_served`]). A whole JSON answer is read at the end ([`Served::finish`], or when the watch is dropped).
pub struct Served { model: String, first: String, sse: crate::xlate::SseData, whole: Vec<u8>, done: bool }
impl Served {
    pub fn new(model: &str, first: &str) -> Served { Served { model: model.into(), first: first.into(), sse: Default::default(), whole: Vec::new(), done: false } }
    /// The endpoint the request named first.
    pub fn first(&self) -> &str { &self.first }
    pub fn push(&mut self, c: &[u8]) {
        if self.done { return; }
        for d in self.sse.push(c) { if let Ok(j) = serde_json::from_str::<Value>(&d) { if self.take(&j) { return; } } }
        if self.whole.len() + c.len() <= 4 << 20 { self.whole.extend_from_slice(c); } else { self.whole.clear(); }
    }
    pub fn finish(&mut self) {
        if self.done { return; }
        if let Ok(j) = serde_json::from_slice::<Value>(&self.whole) { self.take(&j); }
        self.done = true; self.whole = Vec::new();
    }
    fn take(&mut self, j: &Value) -> bool {
        let Some(p) = j["provider"].as_str().filter(|p| !p.trim().is_empty()) else { return false };
        note_served(&self.model, &self.first, p);
        self.done = true; self.whole = Vec::new();
        true
    }
}
impl Drop for Served { fn drop(&mut self) { self.finish(); } }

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
    let (shape, from, answers) = shape_of(hub, model);
    let got = choose(hub, model, &shape).await;
    let mut m = held();
    match got {
        Ok(r) if !r.picks.is_empty() => {
            let was = m.get(model).and_then(|h| h.picks.first()).map(|p| p.route.clone());
            let p0 = &r.picks[0];
            if was.as_deref() != Some(p0.route.as_str()) { eprintln!("[vr-auto-cheap] {model}: {} (${:.6} a turn, ${:.4}/M blended for {:.0}k in, {:.0}% cached{}){}", p0.route, p0.turn_usd, p0.blended, shape.input / 1000.0, shape.hit * 100.0, p0.discount.map(|d| format!(", {:.0}% off", d * 100.0)).unwrap_or_default(), was.map(|w| format!(", was {w}")).unwrap_or_default()); }
            m.insert(model.to_string(), Held { at: Instant::now(), picks: r.picks, left_out: r.left_out, shape, from, answers, refreshing: false });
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
async fn choose(hub: &dyn AiHub, model: &str, shape: &Shape) -> Result<Ranked, String> {
    let (raw, zdr) = tokio::join!(crate::openrouter_catalog::endpoints_raw_within(hub, model, REFRESH), crate::openrouter_catalog::zdr_within(hub, REFRESH));
    Ok(rank(&raw?, &zdr?, shape, &gate_of(hub), pgm_core_internal::now_ms()))
}

/// What the page shows of a model's choice: the endpoints in the order they are used now with their prices and what a
/// turn costs there, the ones left out and why, the ones backing off, how old the choice is, and the rule with the
/// workload it priced (`GET /api/openrouter/catalog/cheap?model=`). Works the choice out when it is missing or stale.
pub async fn view(hub: &dyn AiHub, model: &str) -> Result<Value, String> {
    ensure(hub, model).await?;
    let order = order_for(model).unwrap_or_default();
    let now = pgm_core_internal::now_ms();
    let gate = gate_of(hub);
    let m = held();
    let Some(h) = m.get(model) else { return Err(format!("vr-auto-cheap has no choice for {model}.")) };
    let one = |p: &Pick| json!({ "route": p.route, "provider": p.provider, "inPerM": p.prices.input, "outPerM": p.prices.output, "readPerM": p.prices.read, "writePerM": p.prices.write, "caches": p.prices.caches,
        "turnUsd": p.turn_usd, "blendedPerM": p.blended, "discount": p.discount, "tpsP50": p.tps, "near": p.near });
    let picks: Vec<Value> = order.iter().filter_map(|r| h.picks.iter().find(|p| &p.route == r)).map(one).collect();
    let b = breaker();
    let cooling: Vec<Value> = h.picks.iter().filter_map(|p| b.until(&p.route, now).map(|u| json!({ "route": p.route, "provider": p.provider, "untilMs": u }))).collect();
    Ok(json!({ "model": model, "route": ROUTE, "chosen": picks.first().cloned(), "picks": picks, "ageSec": h.at.elapsed().as_secs(),
        "leftOut": h.left_out.iter().map(|(r, p, w)| json!({ "route": r, "provider": p, "why": w })).collect::<Vec<_>>(), "cooling": cooling,
        "rule": { "refreshMin": REFRESH.as_secs() / 60, "nearPercent": NEAR * 100.0, "greenOnly": true,
            "shape": { "input": h.shape.input.round(), "hit": (h.shape.hit * 1000.0).round() / 1000.0, "write": (h.shape.write * 1000.0).round() / 1000.0, "output": h.shape.output.round(), "from": h.from, "answers": h.answers },
            "gate": { "minUptime30m": gate.min_up_30m, "minUptime5m": gate.min_up_5m, "minTps": gate.min_tps },
            "backoffMin": Breaker::STEPS_MS.iter().map(|x| x / 60_000).collect::<Vec<_>>() } }))
}

#[cfg(test)]
pub(crate) fn hold_for_test(model: &str, picks: Vec<Pick>, age: Duration) { held().insert(model.into(), Held { at: Instant::now() - age, picks, left_out: vec![], shape: Shape::AGENT, from: "default", answers: 0, refreshing: false }); }

#[cfg(test)]
mod tests {
    use super::*;
    fn ep(tag: &str, inp: f64, read: Option<f64>, out: f64, tps: Option<f64>, discount: f64) -> Value {
        let mut pr = json!({ "prompt": format!("{}", inp / 1e6), "completion": format!("{}", out / 1e6), "discount": discount });
        if let Some(r) = read { pr["input_cache_read"] = json!(format!("{}", r / 1e6)); }
        json!({ "provider_name": tag.split('/').next().unwrap(), "tag": tag, "pricing": pr, "throughput_last_30m": tps.map(|t| json!({ "p50": t })) })
    }
    fn raw(eps: Vec<Value>) -> Value { json!({ "data": { "id": "m/x", "endpoints": eps } }) }
    fn zdr(tags: &[(&str, bool)]) -> Value { json!(tags.iter().map(|(t, safety)| json!({ "model_id": "m/x", "tag": t, "provider_name": t.split('/').next().unwrap(), "safety_retention": safety })).collect::<Vec<_>>()) }
    fn routes(r: &Ranked) -> Vec<&str> { r.picks.iter().map(|p| p.route.as_str()).collect() }
    const COLD: Shape = Shape { input: 1000.0, hit: 0.0, write: 0.0, output: 1000.0 };

    #[test]
    fn only_green_endpoints_are_ever_chosen_cheapest_first() {
        let r = raw(vec![ep("red/a", 0.01, None, 0.01, Some(500.0), 0.0), ep("yellow/b", 0.02, None, 0.02, Some(500.0), 0.0), ep("green/c", 1.0, None, 2.0, Some(10.0), 0.0), ep("green/d", 0.5, None, 1.0, Some(10.0), 0.0)]);
        let z = zdr(&[("yellow/b", true), ("green/c", false), ("green/d", false)]);
        assert_eq!(routes(&rank(&r, &z, &COLD, &Gate::default(), 0)), vec!["green/d", "green/c"], "the red and yellow ones are never in it, however cheap");
    }

    #[test]
    fn a_deal_counts_as_the_price_it_makes_and_within_five_percent_the_fastest_wins() {
        // listed prices already have the deal taken off: 50% off 2.0 → 1.0
        let r = raw(vec![ep("full/a", 2.0, None, 2.0, Some(90.0), 0.0), ep("deal/b", 1.0, None, 1.0, Some(20.0), 0.5), ep("near/c", 1.04, None, 1.04, Some(80.0), 0.0), ep("far/d", 1.2, None, 1.2, Some(300.0), 0.0)]);
        let z = zdr(&[("full/a", false), ("deal/b", false), ("near/c", false), ("far/d", false)]);
        let p = rank(&r, &z, &COLD, &Gate::default(), 0);
        assert_eq!(routes(&p), vec!["near/c", "deal/b", "far/d", "full/a"], "c is within 5% of the cheapest and faster; d is 20% dearer, so price decides after the near ones");
        assert!(p.picks[0].near && p.picks[1].near && !p.picks[2].near);
        assert_eq!(p.picks[1].discount, Some(0.5));
    }

    #[test]
    fn a_warm_workload_is_priced_by_the_cache_read_and_a_cold_one_by_the_input() {
        // OpenRouter's DeepSeek V4.1 Flash 1017, 2026-11-29: Sail is cheapest on input, Tenstorrent on cache reads
        let r = raw(vec![ep("sail/fp4", 0.040, Some(0.0070), 0.100, None, 0.0), ep("tenstorrent/fp8", 0.054, Some(0.0024), 0.300, None, 0.0)]);
        let z = zdr(&[("sail/fp4", false), ("tenstorrent/fp8", false)]);
        let warm = Shape { input: 200_000.0, hit: 0.982, write: 0.0, output: 270.0 };
        assert_eq!(routes(&rank(&r, &z, &warm, &Gate::default(), 0))[0], "tenstorrent/fp8");
        assert_eq!(routes(&rank(&r, &z, &Shape { hit: 0.0, ..warm }, &Gate::default(), 0))[0], "sail/fp4");
    }

    #[test]
    fn an_unhealthy_endpoint_is_left_out_with_why_unless_none_is_healthy() {
        let mut down = ep("down/a", 0.01, None, 0.01, None, 0.0); down["uptime_last_30m"] = json!(90.0);
        let r = raw(vec![down.clone(), ep("up/b", 1.0, None, 1.0, None, 0.0)]);
        let z = zdr(&[("down/a", false), ("up/b", false)]);
        let got = rank(&r, &z, &COLD, &Gate::default(), 0);
        assert_eq!(routes(&got), vec!["up/b"]);
        assert!(got.left_out[0].0 == "down/a" && got.left_out[0].2.contains("30 minutes"));
        let only = rank(&raw(vec![down]), &zdr(&[("down/a", false)]), &COLD, &Gate::default(), 0);
        assert_eq!(routes(&only), vec!["down/a"], "better slow than nothing sent");
        assert!(only.left_out.is_empty());
    }

    #[test]
    fn the_request_names_only_the_green_endpoints_and_openrouters_own_switches() {
        hold_for_test("m/held", vec![Pick::plain("g/1", "g", 1.0, 1.0), Pick::plain("g/2", "g", 2.0, 2.0)], Duration::ZERO);
        assert_eq!(provider_for("m/held"), json!({ "order": ["g/1", "g/2"], "allow_fallbacks": false, "zdr": true, "data_collection": "deny" }));
        assert_eq!(provider_for("m/never-chosen"), json!({ "zdr": true, "data_collection": "deny", "sort": "price" }));
    }

    /// T-401: a re-pick reorders the green endpoints (prices move), but a session already served by one of them stays
    /// there (its cache is warm) while moving does not pay; a pin outside the green list never gets in.
    #[test]
    fn a_live_session_keeps_its_green_endpoint_while_moving_does_not_pay() {
        let mut was = Pick::plain("g/was-cheapest", "g", 1.1, 1.1);
        was.prices = Prices { input: 1.1, output: 1.1, read: Some(0.1), write: None, caches: true };
        hold_for_test("m/reordered", vec![Pick { prices: Prices { input: 1.0, output: 1.0, read: Some(0.09), write: None, caches: true }, ..Pick::plain("g/now-cheapest", "g", 1.0, 1.0) }, was, Pick::plain("g/third", "w", 2.0, 2.0)], Duration::ZERO);
        let p = json!({ "kind": "openrouter", "pairs": [{ "id": "or/auto", "model": "m/reordered", "route": "vr-auto-cheap" }] });
        let long = json!([{ "role": "user", "content": "x".repeat(400_000) }, { "role": "assistant", "content": "ok" }, { "role": "user", "content": "go on" }]);
        let shaped = |pin: Option<&str>, msgs: &Value| { let mut b = json!({ "model": "or/auto", "messages": msgs }); if let Some(pin) = pin { b["provider"] = json!({ "order": [pin] }); } crate::openrouter::shape(&p, &mut b); b["provider"]["order"].clone() };
        assert_eq!(shaped(None, &long), json!(["g/now-cheapest", "g/was-cheapest", "g/third"]), "a new session takes the cheapest");
        assert_eq!(shaped(Some("g/was-cheapest"), &long), json!(["g/was-cheapest", "g/now-cheapest", "g/third"]), "a long warm session stays where its cache is");
        assert_eq!(shaped(Some("g/was-cheapest"), &json!([{ "role": "user", "content": "hi" }])), json!(["g/now-cheapest", "g/was-cheapest", "g/third"]), "a short one moves: its cold start costs next to nothing");
        assert_eq!(shaped(Some("not/green"), &long), json!(["g/now-cheapest", "g/was-cheapest", "g/third"]), "a pin never brings in a non-green endpoint");
    }

    #[test]
    fn a_provider_named_in_a_429_goes_last_and_a_session_on_it_moves() {
        hold_for_test("m/throttle", vec![Pick::plain("t/a", "Tenstorrent", 1.0, 1.0), Pick::plain("p/b", "Pearl", 1.1, 1.1)], Duration::ZERO);
        assert_eq!(note_failure("m/throttle", 400, br#"{"error":{"metadata":{"provider_name":"Tenstorrent"}}}"#), Vec::<String>::new(), "a bad request is not the endpoint's fault");
        assert_eq!(note_failure("m/throttle", 429, br#"{"error":{"message":"rate limited"}}"#), Vec::<String>::new(), "a 429 naming nobody is the key's own limit");
        assert_eq!(note_failure("m/throttle", 429, br#"{"error":{"code":429,"metadata":{"provider_name":"tenstorrent"}}}"#), vec!["t/a".to_string()]);
        assert_eq!(order_for("m/throttle").unwrap(), vec!["p/b", "t/a"]);
        assert!(!keep_session("m/throttle", "t/a", &json!({ "messages": [] })), "a session on a throttling endpoint does not stay");
    }

    /// T-449: an answer that came from another provider than the one the request named first is a skip of that one;
    /// three within 10 minutes and it goes last, as a failure would make it. Served by the first one: nothing changes,
    /// and its earlier skips are forgotten.
    #[test]
    fn an_endpoint_passed_over_three_times_goes_last() {
        hold_for_test("m/skip", vec![Pick::plain("sk-a/fp8", "Skip A", 1.0, 1.0), Pick::plain("sk-b/fp4", "Skip B", 1.1, 1.1), Pick::plain("sk-c", "Skip C", 1.2, 1.2)], Duration::ZERO);
        assert_eq!(note_served("m/skip", "sk-a/fp8", "Skip A"), None, "served by the first: an answer");
        assert_eq!(note_served("m/skip", "sk-a/fp8", "Skip B"), None);
        assert_eq!(note_served("m/skip", "sk-a/fp8", "skip-b"), None, "two skips are not a strike");
        assert_eq!(order_for("m/skip").unwrap(), vec!["sk-a/fp8", "sk-b/fp4", "sk-c"]);
        assert!(note_served("m/skip", "sk-a/fp8", "Skip C").is_some(), "the third within 10 minutes is");
        assert_eq!(order_for("m/skip").unwrap(), vec!["sk-b/fp4", "sk-c", "sk-a/fp8"]);
        // an answer forgets the skips: two more and one answer, then two more, never three in a row
        for _ in 0..2 { assert_eq!(note_served("m/skip", "sk-b/fp4", "Skip C"), None); }
        assert_eq!(note_served("m/skip", "sk-b/fp4", "Skip B"), None);
        for _ in 0..2 { assert_eq!(note_served("m/skip", "sk-b/fp4", "Skip C"), None); }
        assert_eq!(order_for("m/skip").unwrap()[0], "sk-b/fp4");
        assert_eq!(note_served("m/skip", "", "Skip C"), None, "no first known: nothing counted");
        assert_eq!(note_served("m/skip", "sk-b/fp4", ""), None, "no provider named: nothing counted");
    }

    /// The watch reads who served an answer from a stream's chunks (however they are cut) or a whole chat.completion
    /// (when it ends or is dropped), and counts it once.
    #[test]
    fn the_watch_reads_the_provider_from_a_stream_or_a_whole_answer() {
        hold_for_test("m/watch", vec![Pick::plain("wa-a/fp8", "Watch A", 1.0, 1.0), Pick::plain("wa-b", "Watch B", 1.1, 1.1)], Duration::ZERO);
        let chunk = |p: &str| format!("data: {}\n\n", json!({ "id": "gen-1", "provider": p, "model": "m/watch", "choices": [{ "delta": { "content": "hi" } }] }));
        for _ in 0..3 {
            let mut w = Served::new("m/watch", "wa-a/fp8");
            let s = format!(": OPENROUTER PROCESSING\n\n{}{}data: [DONE]\n\n", chunk("Watch B"), chunk("Watch A"));
            let (x, y) = s.as_bytes().split_at(40);
            w.push(x); w.push(y); w.finish();
        }
        assert_eq!(order_for("m/watch").unwrap(), vec!["wa-b", "wa-a/fp8"], "three streams served by B: A, first each time, goes last (each counted once, by its first chunk)");
        hold_for_test("m/watch2", vec![Pick::plain("wb-a", "WB A", 1.0, 1.0), Pick::plain("wb-b", "WB B", 1.1, 1.1)], Duration::ZERO);
        let whole = serde_json::to_vec(&json!({ "id": "gen-2", "provider": "WB B", "object": "chat.completion", "choices": [{ "message": { "content": "ok" } }] })).unwrap();
        for _ in 0..3 { let mut w = Served::new("m/watch2", "wb-a"); let (x, y) = whole.split_at(10); w.push(x); w.push(y); drop(w); }
        assert_eq!(order_for("m/watch2").unwrap(), vec!["wb-b", "wb-a"], "a whole answer is read when the watch is dropped");
    }

    /// The watch is only for an auto-cheap request whose order sent has a first endpoint, and that is the order really
    /// sent: a session pinned to another green endpoint names that one first.
    #[test]
    fn the_watch_uses_the_order_actually_sent() {
        let mut was = Pick::plain("ws-was", "WS Was", 1.1, 1.1);
        was.prices = Prices { input: 1.1, output: 1.1, read: Some(0.1), write: None, caches: true };
        hold_for_test("m/sent", vec![Pick { prices: Prices { input: 1.0, output: 1.0, read: Some(0.09), write: None, caches: true }, ..Pick::plain("ws-now", "WS Now", 1.0, 1.0) }, was], Duration::ZERO);
        let p = json!({ "kind": "openrouter", "pairs": [{ "id": "or/auto", "model": "m/sent", "route": "vr-auto-cheap" }] });
        let long = json!([{ "role": "user", "content": "x".repeat(400_000) }, { "role": "assistant", "content": "ok" }, { "role": "user", "content": "go on" }]);
        let pinned = crate::openrouter::shaped(&p, &serde_json::to_vec(&json!({ "model": "or/auto", "messages": long, "provider": { "order": ["ws-was"] } })).unwrap());
        assert_eq!(crate::openrouter::served_watch(Some("m/sent"), &pinned).map(|w| w.first().to_string()), Some("ws-was".into()), "the session's pin went first");
        let fresh = crate::openrouter::shaped(&p, &serde_json::to_vec(&json!({ "model": "or/auto", "messages": [{ "role": "user", "content": "hi" }] })).unwrap());
        assert_eq!(crate::openrouter::served_watch(Some("m/sent"), &fresh).map(|w| w.first().to_string()), Some("ws-now".into()));
        assert!(crate::openrouter::served_watch(None, &fresh).is_none(), "not an auto-cheap entry");
        assert!(crate::openrouter::served_watch(Some("m/sent"), &json!({ "provider": { "zdr": true, "sort": "price" } })).is_none(), "no order sent: nothing guessed");
    }
}
