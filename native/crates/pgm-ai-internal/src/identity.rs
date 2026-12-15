//! The identity of a run, a message or a session: which **family**, **model**, **persona**, **harness** and **source** it
//! is (T-489; knowledge "Our words: family, model, persona, harness"). The site used to say "Claude" for every AI,
//! because the first versions were Claude only; now the family can be claude, openai, deepseek, google, meta, mistral,
//! qwen or a local one, the model is any of that family's, and a persona (the person's Work agent, Gee's Unity, a named
//! agent role such as a code reviewer) is layered over it. Every label is built here, so `Claude` is only ever said of a
//! Claude family model, and a persona is never mistaken for a model.
use serde_json::Value;

/// One run's (or message's, or session's) identity. `persona` is a name or a role ("Sponge", "Unity", "Reviewer"),
/// `harness` is what runs the models (`claude-code`, `jcode`), `source` is what the run was for (`work`, `unity`,
/// `room`, `chat-agent`, `agent-mail`, `planner`).
#[derive(Clone, Debug, PartialEq)]
pub struct Identity { pub family: String, pub model: String, pub persona: String, pub harness: String, pub source: String }

/// The families we know by name, as they are shown. Anything else keeps its own word (the model id's prefix, else the
/// provider kind, else "other").
pub fn family_name(family: &str) -> &'static str {
    match family {
        "claude" => "Claude",
        "openai" => "OpenAI",
        "deepseek" => "DeepSeek",
        "google" => "Google",
        "meta" => "Meta",
        "mistral" => "Mistral",
        "qwen" => "Qwen",
        "local" => "Local",
        _ => "Other",
    }
}

/// The family a model id belongs to, by its own name: `deepseek-v4.1-flash-1017`, `deepseek/…` (OpenRouter),
/// `gpt-5`, `o3-mini`, `chatgpt-…`, `gemini-…`, `llama-…`, `mistral-…`, `qwen…`, `claude-…`.
pub fn family_of_model(model: &str) -> Option<&'static str> {
    let m = model.trim().to_ascii_lowercase();
    let m = m.split('/').next_back().unwrap_or(&m); // "deepseek/deepseek-v4.1-flash" → the model's own name
    let m = m.split(':').next().unwrap_or(m); // "llama3.1:8b" → "llama3.1"
    let starts = |p: &str| m.starts_with(p);
    if starts("claude") || starts("opus") || starts("sonnet") || starts("haiku") || starts("fable") { Some("claude") }
    else if starts("gpt") || starts("chatgpt") || starts("o1") || starts("o3") || starts("o4") { Some("openai") }
    else if starts("deepseek") { Some("deepseek") }
    else if starts("gemini") || starts("palm") { Some("google") }
    else if starts("llama") { Some("meta") }
    else if starts("mistral") || starts("mixtral") || starts("codestral") { Some("mistral") }
    else if starts("qwen") { Some("qwen") }
    else { None }
}

/// The family of the provider a run uses: a Claude Code login is `claude`; an OpenAI-compatible endpoint (an AI host's,
/// a key, OpenRouter) takes the family of the model it serves; a local Ollama is `local`.
pub fn family_of(prov: &Value, model: &str) -> String {
    let kind = prov["kind"].as_str().unwrap_or("");
    if matches!(kind, "claude-cli" | "anthropic" | "host-claude" | "host-jcode") { return "claude".into(); }
    if let Some(f) = family_of_model(model) { return f.into(); }
    if kind == "openai" || kind == "host-openai" {
        let base = prov["baseUrl"].as_str().or_else(|| prov["base_url"].as_str()).unwrap_or("");
        if prov["id"].as_str() == Some("ollama") || base.contains(":11434") || base.contains("127.0.0.1") && base.contains("11434") { return "local".into(); }
    }
    if kind == "jcode" && prov["provider"].as_str() == Some("ollama") { return "local".into(); }
    if model.trim().is_empty() && kind == "openai" { return "openai".into(); }
    "other".into()
}

impl Identity {
    /// The identity of one run: its provider record, the model, the persona it acts as, the harness and the source.
    pub fn of(prov: &Value, model: &str, persona: &str, harness: &str, source: &str) -> Identity {
        Identity { family: family_of(prov, model), model: model.trim().to_string(), persona: persona.trim().to_string(), harness: harness.to_string(), source: source.to_string() }
    }
    /// "Sponge · Fable 5.2", "Unity · Sonnet 5.5", or just the model when there is no persona. The family is said only
    /// where it adds something (a model id that does not name it): see [`Identity::full_label`].
    pub fn label(&self) -> String {
        let m = if self.model.is_empty() { family_name(&self.family).to_string() } else { self.model.clone() };
        if self.persona.is_empty() { m } else { format!("{} · {m}", self.persona) }
    }
    /// The label with the family named: "Sponge · DeepSeek v4.1-flash-1017" (when the model id already starts with the
    /// family it is not repeated).
    pub fn full_label(&self) -> String {
        let fam = family_name(&self.family);
        let known = family_of_model(&self.model).is_some();
        let m = if self.model.is_empty() { fam.to_string() } else if known { self.model.clone() } else { format!("{fam} {}", self.model) };
        if self.persona.is_empty() { m } else { format!("{} · {m}", self.persona) }
    }
    /// The name the hub records a change under (a board note, a team note, a rule, a chat message): the person then the
    /// family, kept short because it sits in a list next to the record: "Sponge · Claude", "Sponge · DeepSeek". A
    /// model of an unknown family says its own name instead of a word we made up (T-511: the hub used to write
    /// "· Claude" for every AI).
    pub fn actor_label(&self) -> String {
        // a run we cannot place says the model by name, and one with no model at all says just "AI": it is an AI that
        // wrote this, and the hub never guesses a family for it (nor says the person alone, which would hide the AI)
        let who = if self.family != "other" { family_name(&self.family).to_string() } else if !self.model.is_empty() { self.model.clone() } else { "AI".to_string() };
        if self.persona.is_empty() { who } else { format!("{} · {who}", self.persona) }
    }
    /// What a sentence says about it: "Claude Code running Fable 5.2", "Jcode PGM running DeepSeek v4.1-flash-1017".
    pub fn sentence(&self) -> String {
        let harness = match self.harness.as_str() { "claude-code" => "Claude Code", "jcode" => "Jcode PGM", other => other };
        let model = if self.model.is_empty() { family_name(&self.family).to_string() } else { self.model.clone() };
        format!("{harness} running {model}")
    }
    /// The identity as the page and the tools read it (additive: older pages ignore it).
    pub fn json(&self) -> Value {
        serde_json::json!({ "family": self.family, "familyName": family_name(&self.family), "model": self.model,
            "persona": self.persona, "harness": self.harness, "source": self.source,
            "label": self.label(), "full": self.full_label() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claude_code_run_is_the_claude_family_and_says_so() {
        let prov = serde_json::json!({ "kind": "claude-cli", "label": "My Claude" });
        let i = Identity::of(&prov, "claude-fable-5-2", "Sponge", "claude-code", "work");
        assert_eq!((i.family.as_str(), i.label().as_str()), ("claude", "Sponge · claude-fable-5-2"));
        assert_eq!(i.full_label(), "Sponge · claude-fable-5-2");
        assert_eq!(i.sentence(), "Claude Code running claude-fable-5-2");
    }

    #[test]
    fn the_model_decides_the_family_for_every_other_provider() {
        let orc = serde_json::json!({ "kind": "openai", "baseUrl": "https://openrouter.ai/api/v1" });
        let i = Identity::of(&orc, "deepseek/deepseek-v4.1-flash-1017", "Sponge", "jcode", "work");
        assert_eq!(i.family, "deepseek");
        assert_eq!(i.full_label(), "Sponge · deepseek/deepseek-v4.1-flash-1017");
        assert_eq!(i.sentence(), "Jcode PGM running deepseek/deepseek-v4.1-flash-1017");
        let gpt = Identity::of(&orc, "gpt-5.2", "Reviewer", "jcode", "agent-mail");
        assert_eq!(gpt.family, "openai"); assert_eq!(gpt.label(), "Reviewer · gpt-5.2");
    }

    #[test]
    fn a_local_ollama_is_its_own_family_and_an_unknown_model_is_not_called_claude() {
        let local = serde_json::json!({ "kind": "openai", "id": "ollama", "baseUrl": "http://127.0.0.1:11434/v1" });
        assert_eq!(Identity::of(&local, "unity-brain", "Unity", "jcode", "unity").family, "local");
        let odd = serde_json::json!({ "kind": "openai", "baseUrl": "https://example.test/v1" });
        let i = Identity::of(&odd, "some-model", "", "jcode", "work");
        assert_eq!(i.family, "other");
        assert_eq!(i.full_label(), "Other some-model", "a model we cannot place never says Claude");
        assert!(!i.full_label().contains("Claude") && !i.sentence().contains("Claude"));
    }

    #[test]
    fn a_change_is_recorded_under_the_runs_own_name_and_claude_keeps_the_way_it_was() {
        let claude = Identity::of(&serde_json::json!({ "kind": "claude-cli" }), "claude-fable-5-2", "Sponge", "claude-code", "work");
        assert_eq!(claude.actor_label(), "Sponge · Claude", "the records that already say this keep saying it");
        let d = Identity::of(&serde_json::json!({ "kind": "openai" }), "deepseek/deepseek-v4.1-flash-1017", "Sponge", "jcode", "work");
        assert_eq!(d.actor_label(), "Sponge · DeepSeek");
        let odd = Identity::of(&serde_json::json!({}), "some-model", "Ann", "jcode", "work");
        assert_eq!(odd.actor_label(), "Ann · some-model", "an unknown family says the model, not a word we made up");
        let bare = Identity::of(&serde_json::json!({}), "", "Ann", "jcode", "work");
        assert_eq!(bare.actor_label(), "Ann · AI", "no model and no family: an AI wrote it, and it is not called Claude");
        let none = Identity::of(&serde_json::json!({ "kind": "claude-cli" }), "", "", "claude-code", "work");
        assert_eq!(none.actor_label(), "Claude");
    }

    #[test]
    fn the_family_is_never_said_twice_and_an_empty_model_falls_back_to_it() {
        for (m, fam) in [("claude-opus-5-5", "claude"), ("gemini-3-pro", "google"), ("o3-mini", "openai"), ("qwen3-coder", "qwen")] {
            let i = Identity::of(&serde_json::json!({}), m, "", "claude-code", "work");
            assert_eq!(i.family, fam);
            assert!(!i.full_label().to_lowercase().starts_with(&format!("{} {}", family_name(fam).to_lowercase(), family_name(fam).to_lowercase())));
        }
        let none = Identity::of(&serde_json::json!({ "kind": "claude-cli" }), "", "Sponge", "claude-code", "work");
        assert_eq!(none.label(), "Sponge · Claude");
        assert_eq!(none.json()["familyName"], "Claude");
        assert_eq!(none.json()["persona"], "Sponge");
    }
}
