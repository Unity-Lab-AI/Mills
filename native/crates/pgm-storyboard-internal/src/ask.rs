//! The AI's "ask" on a selection: the library writes the prompt (what a storyboard is, the kinds and link kinds,
//! the command JSON, the board's outline, the selection, the person's message, and the answer shape
//! `{ "text": "...", "commands": [...] }`) and reads the answer back, forgiving fenced JSON and prose around it. The
//! model call itself is the host's (the hub: the person's AI; jcode: the model it runs).
use crate::model::{Doc, KINDS, LINK_KINDS};
use crate::ops::COMMANDS;
use serde_json::Value;

/// How many earlier turns of the board's chat a prompt carries, and how much of each.
pub const HISTORY_TURNS: usize = 24;
const TURN_CHARS: usize = 1500;

/// The system and the user text, separately (hosts that take a system prompt), with no earlier turns.
pub fn prompt_parts(doc: &Doc, selection: &[String], message: &str) -> (String, String) { prompt_parts_with(doc, selection, &[], message) }

/// The same with the board's chat so far (5.93.0): `history` is `(who, text)` pairs, oldest first, `who` "me" (the person)
/// or "ai"; the last [`HISTORY_TURNS`] go into the user text before the new message, each cut to a bounded length, so the
/// AI on a board is one continuing conversation whichever model answers it (the turns are plain text, never a second
/// system prompt). The board itself is always given as it is now, never as it was.
pub fn prompt_parts_with(doc: &Doc, selection: &[String], history: &[(String, String)], message: &str) -> (String, String) {
    let mut sys = String::from("You work on a storyboard with a person: one canvas of cards (ideas, often a file in the folder), images, frames (areas that hold items), threads of replies about an item, stickies and outlines, with typed links between them. You answer with JSON only.\n\nItem kinds and their props:\n");
    for k in KINDS {
        let props: Vec<String> = (k.schema)().get("properties").and_then(Value::as_object).map(|p| p.keys().cloned().collect()).unwrap_or_default();
        sys.push_str(&format!("- {} (id prefix {}, default {}x{}{}): {}\n", k.id, k.prefix, k.size.0, k.size.1, if k.container { ", holds other items" } else { "" }, props.join(", ")));
    }
    sys.push_str("Card status: idea, doing, decided, dropped. A card's `file` is a path relative to the folder; `text` is markdown.\nLink kinds (props.kind): ");
    sys.push_str(&LINK_KINDS.iter().map(|(k, m)| format!("{k} = {m}")).collect::<Vec<_>>().join("; "));
    sys.push_str(".\n\nCommands (each a JSON object with a `type`; a list is applied all or nothing):\n");
    sys.push_str(&format!("{}\n", COMMANDS.join(", ")));
    sys.push_str(concat!(
        "- add {kind, x, y, w?, h?, parent?, props?, id?}: a new item (x, y relative to the parent; give an `id` of your own, letters and digits, to refer to it in a later command)\n",
        "- move {ids, dx, dy} · place {positions: {id: [x, y]}} · resize {id, x?, y?, w?, h?} · delete {ids}\n",
        "- connect {from: \"<id>\", to: \"<id>\", props?: {kind, label?}} · disconnect {id} · setLinkProp {ids, props}\n",
        "- group {ids, props?} (a frame around them) · ungroup {ids} · attach {id, parent} (into or out of a frame / thread, null = top level)\n",
        "- setProp {ids, props} or {ids, key, value} (an empty value removes the prop) · reorder {id, order} (a reply's place)\n",
        "A reply is added with parent = a thread (kind thread, props.about = the item it is about).\n",
        "Your changes are proposals the person accepts or rejects; keep them focused on what was asked. Use the ids as the outline shows them.\n\n",
        "Answer with exactly one JSON object: { \"text\": \"<what you say to the person, markdown>\", \"commands\": [ ... ] }. `commands` may be empty when you only answer in words."));
    let mut user = String::new();
    user.push_str("The board now:\n");
    user.push_str(&crate::outline::outline(doc, None));
    if !selection.is_empty() {
        user.push_str(&format!("\nSelected: {}\n", selection.join(", ")));
        let part = crate::outline::outline(doc, Some(selection));
        user.push_str(&part.lines().skip(1).map(|l| format!("{l}\n")).collect::<String>());
    }
    let turns = &history[history.len().saturating_sub(HISTORY_TURNS)..];
    if !turns.is_empty() {
        user.push_str("\nEarlier in this conversation (oldest first; what you proposed then is on the board above only if the person accepted it):\n");
        for (who, text) in turns {
            let t: String = text.trim().chars().take(TURN_CHARS).collect();
            user.push_str(&format!("{}: {}{}\n", if who == "ai" { "AI" } else { "Person" }, t.replace('\n', " "), if text.trim().chars().count() > TURN_CHARS { " …" } else { "" }));
        }
    }
    user.push_str(&format!("\nThe person says:\n{}\n", message.trim()));
    (sys, user)
}

/// System and user text as one prompt (hosts that take a single text).
pub fn prompt(doc: &Doc, selection: &[String], message: &str) -> String {
    let (s, u) = prompt_parts(doc, selection, message);
    format!("{s}\n\n{u}")
}

/// The model's answer as `(text, commands)`. Forgives a ```json fence, prose before or after the object, and a bare
/// list of commands; an answer with no JSON at all is text with no commands. Err: there is JSON but not the shape asked
/// for (a plain sentence).
pub fn parse(answer: &str) -> Result<(String, Vec<Value>), String> {
    let t = answer.trim();
    let body = fenced(t).unwrap_or(t);
    // an answer that is (or fences) JSON must parse; prose with no JSON in it is an answer in words
    let looks_like_json = fenced(t).is_some() || body.starts_with(['{', '[']);
    let not_json = |why: String| Err(format!("the answer is not the JSON {{ \"text\", \"commands\" }} that was asked for: {why}"));
    let candidate = match (body.find(['{', '[']), body.rfind(['}', ']'])) {
        (Some(a), Some(b)) if b > a => &body[a..=b],
        _ if looks_like_json => return not_json("it is cut off".into()),
        _ => return Ok((t.to_string(), vec![])),
    };
    let v: Value = match serde_json::from_str(candidate) {
        Ok(v) => v,
        Err(e) if looks_like_json => return not_json(e.to_string()),
        Err(_) => return Ok((t.to_string(), vec![])),
    };
    let (text, cmds) = match v {
        Value::Array(a) => (String::new(), a),
        Value::Object(mut o) => {
            let text = match o.remove("text") { Some(Value::String(s)) => s, Some(Value::Null) | None => String::new(), Some(other) => other.to_string() };
            let cmds = match o.remove("commands") { Some(Value::Array(a)) => a, Some(Value::Null) | None => vec![], Some(_) => return Err("`commands` must be a list of commands".into()) };
            (text, cmds)
        }
        _ => return Err("the answer is not the JSON { \"text\", \"commands\" } that was asked for".into()),
    };
    for (i, c) in cmds.iter().enumerate() {
        if !c.get("type").map(Value::is_string).unwrap_or(false) { return Err(format!("command {} is not an object with a `type`", i + 1)); }
    }
    Ok((text, cmds))
}

/// The inside of the first ``` fence (any language tag), when there is one.
fn fenced(t: &str) -> Option<&str> {
    let start = t.find("```")?;
    let after = &t[start + 3..];
    let nl = after.find('\n')?;
    let inner = &after[nl + 1..];
    let end = inner.find("```")?;
    Some(inner[..end].trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_forgives_fences_and_prose() {
        let (t, c) = parse("Sure!\n```json\n{ \"text\": \"Two parts\", \"commands\": [{ \"type\": \"add\", \"kind\": \"card\", \"x\": 0, \"y\": 0 }] }\n```\nDone.").unwrap();
        assert_eq!((t.as_str(), c.len()), ("Two parts", 1));
        let (t, c) = parse("{\"text\":\"ok\"}").unwrap();
        assert_eq!((t.as_str(), c.len()), ("ok", 0));
        let (t, c) = parse("I would not change anything.").unwrap();
        assert_eq!((t.as_str(), c.len()), ("I would not change anything.", 0));
        let (_, c) = parse("[{\"type\":\"delete\",\"ids\":[\"c1\"]}]").unwrap();
        assert_eq!(c.len(), 1);
        assert!(parse("```json\n{ \"text\": 1, \"commands\": [{ \"kind\": \"card\" }] }\n```").unwrap_err().contains("command 1"));
        assert!(parse("{ broken").unwrap_err().contains("not the JSON"));
    }

    #[test]
    fn the_prompt_names_kinds_commands_outline_and_selection() {
        let d = crate::model::normalize(&json!({ "items": { "c1": { "kind": "card", "x": 0, "y": 0, "props": { "title": "Idea" } } } })).unwrap();
        let (s, u) = prompt_parts(&d, &["c1".into()], "break this down");
        assert!(s.contains("- card (id prefix c") && s.contains("setLinkProp") && s.contains("\"commands\""));
        assert!(u.contains("- c1 card \"Idea\"") && u.contains("Selected: c1") && u.ends_with("break this down\n"), "{u}");
        assert!(prompt(&d, &[], "x").contains("The person says:"));
    }

    #[test]
    fn the_prompt_carries_the_chat_so_far_bounded() {
        let d = crate::model::normalize(&json!({ "items": {} })).unwrap();
        let long = "x".repeat(2000);
        let mut hist: Vec<(String, String)> = (0..30).map(|i| (if i % 2 == 0 { "me" } else { "ai" }.to_string(), format!("turn {i}"))).collect();
        hist.push(("me".into(), long.clone()));
        let (_, u) = prompt_parts_with(&d, &[], &hist, "and now?");
        assert!(u.contains("Earlier in this conversation"), "{u}");
        assert!(!u.contains("Person: turn 0\n") && u.contains("AI: turn 29\n"), "only the last turns: {u}");
        assert!(!u.contains(&long) && u.contains(&format!("{} …", "x".repeat(1500))), "a long turn is cut");
        assert!(u.ends_with("The person says:\nand now?\n"));
        let (_, u0) = prompt_parts(&d, &[], "fresh");
        assert!(!u0.contains("Earlier in this conversation"));
    }
}
