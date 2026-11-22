//! The OpenAI-chat wire (OpenRouter and the providers like it): where a request's cache markers go, and the sticky
//! key that keeps a conversation on the provider whose cache is warm (VibeRoller T-401, plans/pgm-cache-proxy.md § 1).
//! The hub's OpenRouter shaping and Jcode PGM's OpenRouter provider both use this, so the two never disagree.
use crate::assembly::{plan, Caps, Class, Segment};
use crate::tokens::Estimator;
use serde_json::{json, Value};

/// Anthropic-style providers read at most this many `cache_control` markers in one request; a fifth is refused.
pub const MAX_BREAKPOINTS: usize = 4;

/// How many `cache_control` markers a request (or a part of one) carries.
pub fn markers(value: &Value) -> usize {
    match value {
        Value::Object(map) => usize::from(map.contains_key("cache_control")) + map.values().map(markers).sum::<usize>(),
        Value::Array(items) => items.iter().map(markers).sum(),
        _ => 0,
    }
}

/// The line that ends a cache epoch inside a system prompt (T-408): what comes before it is the same for more people
/// (the team laws, then a project's rules) than what comes after (the person, the session). [`mark_system`] cuts the
/// prompt there into blocks, each with its own breakpoint, so teammates on one model read the shared blocks from the
/// cache; the line itself never reaches the model. A prompt without it is one block, as before.
pub const EPOCH: &str = "\n<!-- pgm:cache-epoch -->\n";

/// Cache breakpoints in the system prompt: a string system message becomes text blocks with `cache_control`, one per
/// epoch ([`EPOCH`]; none: one block). The tools come before the system prompt in the cached prefix, so the first marker
/// covers them too, and they are read back even when the conversation after them is new. With fewer markers left than
/// epochs, the first epochs (the most shared) and the last keep theirs. Nothing changes when the system message is
/// missing, empty or already in blocks (it may carry its own markers), or when the messages are at the limit.
pub fn mark_system(messages: &mut [Value]) -> bool {
    let left = MAX_BREAKPOINTS.saturating_sub(messages.iter().map(markers).sum::<usize>());
    if left == 0 { return false; }
    let Some(system) = messages.iter_mut().find(|m| m["role"] == "system") else { return false };
    let Some(text) = system["content"].as_str().filter(|t| !t.is_empty()).map(str::to_string) else { return false };
    let parts: Vec<&str> = text.split(EPOCH).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() { return false; }
    let n = parts.len();
    let blocks: Vec<Value> = parts.iter().enumerate().map(|(i, p)| {
        let marked = n <= left || i + 1 < left || i + 1 == n;
        let mut b = json!({ "type": "text", "text": if i + 1 < n { format!("{p}\n") } else { p.to_string() } });
        if marked { b["cache_control"] = json!({ "type": "ephemeral" }); }
        b
    }).collect();
    system["content"] = Value::Array(blocks);
    true
}

/// A system prompt with no epoch lines (for a path that cannot cut it into blocks: the text as the model should read it).
pub fn without_epochs(text: &str) -> String { text.replace(EPOCH, "\n") }

/// Whether a request for `model` should carry the system breakpoint, as the assembly planner decides it: the tools and
/// the system prompt are the stable block, and it gets a breakpoint when the model's cache takes explicit markers and
/// the block is big enough to be cached at all. A caller that knows better (a catalog saying the model caches) may
/// skip this and call [`mark_system`] itself.
pub fn wants_system_mark(model: &str, body: &Value) -> bool {
    let system = body["messages"].as_array().and_then(|m| m.iter().find(|m| m["role"] == "system")).map(|m| match &m["content"] { Value::String(s) => s.clone(), other => other.to_string() }).unwrap_or_default();
    if system.is_empty() { return false; }
    let tools = if body["tools"].is_null() { String::new() } else { body["tools"].to_string() };
    let segs = [Segment::new("1-tools", Class::Static, tools), Segment::new("2-system", Class::Static, system)];
    plan(&segs, Caps::for_model(model), &Estimator::generic()).breakpoints().iter().any(|b| b == "2-system")
}

/// The request's system breakpoint when the planner wants one ([`wants_system_mark`] then [`mark_system`]).
pub fn mark_request(model: &str, body: &mut Value) -> bool {
    if !wants_system_mark(model, body) { return false; }
    body["messages"].as_array_mut().map(|m| mark_system(m)).unwrap_or(false)
}

/// The provider a session was served by, as the client pins it (`provider.order` = [that one]): its cache is warm
/// there.
pub fn pinned(body: &Value) -> Option<String> {
    body["provider"]["order"].as_array().filter(|o| o.len() == 1).and_then(|o| o[0].as_str()).filter(|s| !s.is_empty()).map(String::from)
}

/// A route (OpenRouter's `provider` object) that keeps a session's pinned provider: first in the route's order when the
/// route allows it, never one the route leaves out. A route with no order (any provider allowed) gets the pin as its
/// order, and may still fall back (a pin is about the cache, not a hard requirement). Without a pin nothing changes.
pub fn keep_pin(route: &mut Value, pin: Option<&str>) {
    let Some(pin) = pin.filter(|p| !p.is_empty()) else { return };
    if !route.is_object() { *route = json!({}); }
    match route["order"].as_array_mut() {
        Some(order) if !order.is_empty() => {
            if let Some(i) = order.iter().position(|x| x == pin) { let x = order.remove(i); order.insert(0, x); }
        }
        _ => { route["order"] = json!([pin]); route["allow_fallbacks"] = json!(true); }
    }
}

/// What every chat request needs to keep its cache, whoever built it: the conversation's sticky `session_id` when the
/// caller sent none, and the system breakpoint where the planner wants one. A caller's own key and markers are kept.
pub fn cache_ready(body: &mut Value) {
    let model = body["model"].as_str().unwrap_or_default().to_string();
    if body.get("session_id").is_none() {
        if let Some(k) = body["messages"].as_array().and_then(|m| sticky_key(&model, m)) { body["session_id"] = json!(k); }
    }
    mark_request(&model, body);
}

/// The conversation's sticky key (OpenRouter's `session_id`). By default OpenRouter keys stickiness on the first
/// system and the first other message, so a system prompt that changes between turns sends the next turn to a cold
/// provider. This key is the model and the conversation's first non-system message only, read without its cache
/// markers (on the first turn that message is the latest one and carries a marker, as a block; later it is plain):
/// the same on every turn, and in every process or hub that continues the conversation.
pub fn sticky_key(model: &str, messages: &[Value]) -> Option<String> {
    fn unmarked(value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(map.iter().filter(|(k, _)| k.as_str() != "cache_control").map(|(k, v)| (k.clone(), unmarked(v))).collect()),
            Value::Array(items) => match items.as_slice() {
                [only] if only["type"] == "text" && only["text"].is_string() => only["text"].clone(),
                _ => Value::Array(items.iter().map(unmarked).collect()),
            },
            other => other.clone(),
        }
    }
    let first = messages.iter().find(|m| m["role"] != "system")?;
    if first["content"].is_null() { return None; }
    Some(format!("pgm-{}", crate::short_hash(&format!("{model}\n{}", unmarked(&first["content"])))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_prompt_with_epochs_becomes_one_marked_block_per_epoch() {
        let text = format!("team laws{EPOCH}project rules{EPOCH}Sponge, this session");
        let mut msgs = vec![json!({"role": "system", "content": text}), json!({"role": "user", "content": "hi"})];
        assert!(mark_system(&mut msgs));
        let b = msgs[0]["content"].as_array().unwrap();
        assert_eq!(b.iter().map(|x| x["text"].as_str().unwrap()).collect::<String>(), without_epochs(&format!("team laws{EPOCH}project rules{EPOCH}Sponge, this session")), "the same words, without the epoch lines");
        assert_eq!(b.iter().map(|x| x["text"].as_str().unwrap()).collect::<Vec<_>>(), ["team laws\n", "project rules\n", "Sponge, this session"]);
        assert!(b.iter().all(|x| x["cache_control"] == json!({"type": "ephemeral"})));
        assert!(!msgs[0].to_string().contains("pgm:cache-epoch"), "the line never reaches the model");
        // two markers left (two already elsewhere): the first epoch (the most shared) and the last keep theirs
        let marked = json!({"role": "user", "content": [{"type": "text", "text": "x", "cache_control": {"type": "ephemeral"}}]});
        let mut few = vec![json!({"role": "system", "content": text}), marked.clone(), marked];
        assert!(mark_system(&mut few));
        assert_eq!(few[0]["content"].as_array().unwrap().iter().map(|x| x.get("cache_control").is_some()).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(few.iter().map(markers).sum::<usize>(), 4);
    }

    #[test]
    fn the_system_prompt_ends_with_a_cache_breakpoint_once() {
        let mut msgs = vec![json!({"role": "system", "content": "team laws"}), json!({"role": "user", "content": "hi"})];
        assert!(mark_system(&mut msgs));
        assert_eq!(msgs[0]["content"], json!([{"type": "text", "text": "team laws", "cache_control": {"type": "ephemeral"}}]));
        assert_eq!(msgs[1], json!({"role": "user", "content": "hi"}), "the conversation is untouched");
        assert!(!mark_system(&mut msgs), "already in blocks: nothing added");
        assert_eq!(msgs.iter().map(markers).sum::<usize>(), 1);
    }

    #[test]
    fn no_breakpoint_past_the_providers_limit_or_without_a_system_prompt() {
        let marked = json!({"role": "user", "content": [{"type": "text", "text": "x", "cache_control": {"type": "ephemeral"}}]});
        let mut full = vec![json!({"role": "system", "content": "laws"}), marked.clone(), marked.clone(), marked.clone(), marked];
        assert!(!mark_system(&mut full), "four markers already: a fifth would be refused");
        assert_eq!(full[0]["content"], json!("laws"));
        assert!(!mark_system(&mut [json!({"role": "user", "content": "hi"})]));
        assert!(!mark_system(&mut [json!({"role": "system", "content": ""})]));
    }

    #[test]
    fn the_planner_marks_a_big_enough_prompt_for_a_model_with_explicit_markers_only() {
        let body = |system: String| json!({"messages": [{"role": "system", "content": system}, {"role": "user", "content": "hi"}], "tools": [{"type": "function", "function": {"name": "read"}}]});
        let big = "Test what the code does. ".repeat(400);
        let mut b = body(big.clone());
        assert!(mark_request("anthropic/claude-sonnet-4.5", &mut b));
        assert_eq!(b["messages"][0]["content"][0]["cache_control"], json!({"type": "ephemeral"}));
        assert!(!mark_request("anthropic/claude-sonnet-4.5", &mut body("Be brief.".into())), "too small to be cached: no marker");
        assert!(!mark_request("openai/gpt-5", &mut body(big.clone())), "caches by itself: no marker");
        let middle = "Test what the code does. ".repeat(240); // ≈ 1500 tokens: over Sonnet's 1024, under Haiku's 2048
        assert!(mark_request("anthropic/claude-sonnet-4.5", &mut body(middle.clone())));
        assert!(!mark_request("anthropic/claude-haiku-4.5", &mut body(middle)));
    }

    #[test]
    fn a_pinned_provider_stays_first_but_only_where_the_route_allows_it() {
        let body = json!({"provider": {"order": ["amazon-bedrock"], "allow_fallbacks": false}});
        let pin = pinned(&body);
        assert_eq!(pin.as_deref(), Some("amazon-bedrock"));
        let mut r = json!({"order": ["anthropic", "amazon-bedrock"], "allow_fallbacks": false});
        keep_pin(&mut r, pin.as_deref());
        assert_eq!(r, json!({"order": ["amazon-bedrock", "anthropic"], "allow_fallbacks": false}));
        let mut r = json!({"order": ["anthropic"], "allow_fallbacks": false});
        keep_pin(&mut r, Some("some-other-host"));
        assert_eq!(r, json!({"order": ["anthropic"], "allow_fallbacks": false}), "a provider the route leaves out is never reached");
        let mut any = json!({"allow_fallbacks": false});
        keep_pin(&mut any, Some("deepinfra"));
        assert_eq!(any, json!({"order": ["deepinfra"], "allow_fallbacks": true}), "any provider allowed: the pin first, may fall back");
        let mut none = json!(null);
        keep_pin(&mut none, Some("deepinfra"));
        assert_eq!(none, json!({"order": ["deepinfra"], "allow_fallbacks": true}));
        let mut untouched = json!({"order": ["a", "b"]});
        keep_pin(&mut untouched, None);
        assert_eq!(untouched, json!({"order": ["a", "b"]}));
        assert_eq!(pinned(&json!({"provider": {"order": ["a", "b"]}})), None, "an order of several is a route, not a pin");
    }

    #[test]
    fn a_request_is_made_cache_ready_once_and_a_callers_own_key_is_kept() {
        let laws = "Test what the code does. ".repeat(400);
        let mut b = json!({"model": "anthropic/claude-sonnet-4.5", "messages": [{"role": "system", "content": laws}, {"role": "user", "content": "hi"}]});
        cache_ready(&mut b);
        assert!(b["session_id"].as_str().is_some_and(|k| k.starts_with("pgm-")));
        assert_eq!(b["messages"][0]["content"][0]["cache_control"], json!({"type": "ephemeral"}));
        let once = b.clone();
        cache_ready(&mut b);
        assert_eq!(b, once, "twice is the same as once");
        let mut own = json!({"model": "m", "session_id": "mine", "messages": [{"role": "user", "content": "hi"}]});
        cache_ready(&mut own);
        assert_eq!(own["session_id"], json!("mine"));
    }

    #[test]
    fn a_conversation_keeps_its_sticky_key_when_the_system_prompt_or_later_turns_change() {
        let turn1 = vec![json!({"role": "system", "content": "laws, 10:00"}), json!({"role": "user", "content": [{"type": "text", "text": "build it", "cache_control": {"type": "ephemeral"}}]})];
        let turn2 = vec![json!({"role": "system", "content": "laws, 10:05"}), json!({"role": "user", "content": "build it"}), json!({"role": "assistant", "content": "ok"}), json!({"role": "user", "content": "now test"})];
        let k = sticky_key("anthropic/claude-sonnet-4.5", &turn1).unwrap();
        assert!(k.starts_with("pgm-") && k.len() == 16, "{k}");
        assert_eq!(Some(k.clone()), sticky_key("anthropic/claude-sonnet-4.5", &turn2), "the marker on turn 1 does not change the key");
        assert_ne!(Some(k.clone()), sticky_key("qwen/qwen3-coder", &turn1), "another model, another key");
        assert_ne!(Some(k), sticky_key("anthropic/claude-sonnet-4.5", &[json!({"role": "user", "content": "fix the bug"})]), "another conversation, another key");
        assert_eq!(sticky_key("m", &[json!({"role": "system", "content": "only"})]), None);
    }
}
