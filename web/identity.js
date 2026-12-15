// VibeRoller: what an AI is, in one place (T-489, T-510). The **family** (claude, openai, deepseek, google, meta,
// mistral, qwen, local), the **model**, the **persona** (the person's Work agent, Gee's Unity, a named role such as a
// code reviewer), the **harness** (Claude Code, Jcode PGM) and the **source** (Work, Unity, a room, agent mail). Every
// label the page shows for an AI is built here, so a DeepSeek or a ChatGPT model is never called Claude, and a persona is
// never mistaken for a model. Mirrors native/crates/pgm-ai-internal/src/identity.rs: the same words, the same rules.
// Loaded before the page script and before sessions.js; the pure helpers are what the suite runs in node (R916).
(function () {
  'use strict';
  const W = typeof window !== 'undefined' ? window : globalThis;
  const NAMES = { claude: 'Claude', openai: 'OpenAI', deepseek: 'DeepSeek', google: 'Google', meta: 'Meta', mistral: 'Mistral', qwen: 'Qwen', local: 'Local' };
  const HARNESS = { 'claude-code': 'Claude Code', jcode: 'Jcode PGM' };

  // the family's own word; anything we cannot place says "Other", never "Claude"
  function familyName(family) { return NAMES[family] || 'Other'; }

  // the family a model id belongs to, by its own name (an OpenRouter id's last part, a tag after ':' dropped)
  function familyOfModel(model) {
    const m = String(model || '').trim().toLowerCase().split('/').pop().split(':')[0];
    if (!m) return '';
    if (/^(claude|opus|sonnet|haiku|fable)/.test(m)) return 'claude';
    if (/^(gpt|chatgpt|o1|o3|o4)/.test(m)) return 'openai';
    if (/^deepseek/.test(m)) return 'deepseek';
    if (/^(gemini|palm)/.test(m)) return 'google';
    if (/^llama/.test(m)) return 'meta';
    if (/^(mistral|mixtral|codestral)/.test(m)) return 'mistral';
    if (/^qwen/.test(m)) return 'qwen';
    return '';
  }

  // the family of the provider a run uses: a Claude Code login is claude; any other endpoint takes the family of the model
  // it serves; a local Ollama is local
  function familyOf(provider, model) {
    const p = provider || {}, kind = p.kind || '';
    if (['claude-cli', 'anthropic', 'host-claude', 'host-jcode'].indexOf(kind) >= 0) return 'claude';
    const f = familyOfModel(model); if (f) return f;
    if (kind === 'openai' || kind === 'host-openai') {
      const base = p.baseUrl || p.base_url || '';
      if (p.id === 'ollama' || /:11434/.test(base)) return 'local';
    }
    if (kind === 'jcode' && p.provider === 'ollama') return 'local';
    if (!String(model || '').trim() && kind === 'openai') return 'openai';
    return 'other';
  }

  // "Sponge · deepseek-v4.1-flash-1017", "Unity · Sonnet 5.5", or just the model when there is no persona
  function label(o) { const x = o || {}, m = x.model || familyName(x.family); return x.persona ? x.persona + ' · ' + m : m; }
  // the same with the family named, unless the model id already names it
  function full(o) {
    const x = o || {}, fam = familyName(x.family), m = !x.model ? fam : familyOfModel(x.model) ? x.model : fam + ' ' + x.model;
    return x.persona ? x.persona + ' · ' + m : m;
  }
  // what a sentence says: "Claude Code running claude-opus-5-5", "Jcode PGM running deepseek/..."
  function sentence(o) {
    const x = o || {}, h = HARNESS[x.harness] || x.harness || 'The AI', m = x.model || familyName(x.family);
    return h + ' running ' + m;
  }

  // the AI a session, a run or a message is on: its provider record's own label, else the family and model it serves; the
  // hub's Claude provider (nothing picked) is "Claude"
  function providerLabel(id, providers) {
    if (!id || id === 'host' || id === 'host-claude') return 'Claude';
    const rec = (providers || []).filter((p) => p && (p.id === id || p.key === id))[0];
    if (!rec) return String(id);
    if (rec.label) return rec.label;
    const model = rec.model || (rec.models && rec.models[0]) || '';
    return full({ family: familyOf(rec, model), model });
  }

  W.IDENTITY = { NAMES, familyName, familyOfModel, familyOf, label, full, sentence, providerLabel };
})();
