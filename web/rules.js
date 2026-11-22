// VibeRoller rules and knowledge (T-396), page side (hub side: native/crates/vr-hub/src/modules/rules.rs). Loaded after
// the page script; uses its helpers at call time ($, json, me, ic, label, MD, store, log, qMk, qAlert, scroll, SESSIONS…).
// The Rules screen: left the list (filters, proposals waiting, rules grouped by kind and scope), right the rule (its text,
// edit, remove, history with "Bring back") or a proposal (approve / reject, with its scope switchable). Editors change team
// and project rules directly; anyone else proposes. And the approve pop-up in Work: a card when Claude proposes a rule.
const RULES = (() => {
  const R = { rules: [], proposals: [], ver: 0, editor: false, me: '', view: null, dirty: false, timer: null, qTimer: null, f: { kind: '', scope: '', project: '', q: '', deleted: false } };
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const btn = (text, cls, icon) => { const b = el('button', cls || 'ghost'); b.type = 'button'; if (icon) label(b, icon, text); else b.textContent = text; return b; };
  const msg = (t, bad) => { const m = $('ruMsg'); if (!m) return; m.textContent = t || ''; m.className = 'status' + (bad ? '' : ' on'); if (t) setTimeout(() => { if (m.textContent === t) m.textContent = ''; }, 5000); };
  const post = (path, body) => json(path, { method: 'POST', body: JSON.stringify(body) });
  const ago = (ms) => { const s = Math.round((Date.now() - ms) / 1000); return s < 60 ? 'just now' : s < 3600 ? Math.round(s / 60) + ' min ago' : s < 86400 ? Math.round(s / 3600) + ' h ago' : Math.round(s / 86400) + ' d ago'; };
  // plain words for what the hub stores
  const SCOPE = { team: 'Team', project: 'Project', person: 'Personal (only you)' };
  const KIND = { rule: 'Rule', knowledge: 'Knowledge' };
  const ACTION = { add: 'Add', change: 'Change', remove: 'Remove' };
  const STATE = { open: 'waiting', endorsed: 'agreed, an editor still decides', approved: 'approved', rejected: 'turned down' };
  const where = (x) => (x.scope === 'project' ? 'Project · ' + (x.project || '?') : SCOPE[x.scope] || x.scope);
  const heading = (kind, scope, project) => kind === 'knowledge'
    ? (scope === 'team' ? 'Team knowledge' : scope === 'project' ? 'Project knowledge · ' + project : 'My personal knowledge')
    : (scope === 'team' ? 'Team laws' : scope === 'project' ? 'Project rules · ' + project : 'My personal rules');
  // what a decision came to, in words (the page and the Work card)
  const outcome = (p, mine) => p.state === 'approved' ? 'Approved' + (p.decidedBy && !mine ? ' by ' + p.decidedBy : '') + ': it applies now' + (p.result ? ' (' + p.result + ')' : '')
    : p.state === 'endorsed' ? (mine ? 'You agreed; an editor still has to approve it' : 'Agreed by ' + (p.endorsedBy || 'someone') + '; an editor still has to approve it')
    : p.state === 'rejected' ? 'Turned down' + (p.decidedBy && !mine ? ' by ' + p.decidedBy : '') : 'Still waiting for a decision';
  // may I change this rule directly? (personal rules are always the viewer's own: others' are never sent)
  const canEdit = (r) => (r.scope === 'person' ? r.owner === R.me || !r.owner : R.editor);
  const sel = (opts, value) => { const s = el('select'); for (const [v, t] of Object.entries(opts)) { const o = el('option', '', t); o.value = v; s.append(o); } s.value = value || Object.keys(opts)[0]; return s; };
  const field = (text, input) => { const l = el('label', 'ruField'); l.append(el('span', '', text), input); return l; };
  const inp = (value, ph) => { const i = el('input'); i.value = value || ''; if (ph) i.placeholder = ph; i.spellcheck = false; return i; };
  // kind + scope + project, the project box only for a project rule
  function scopeControls(x) {
    const kind = sel(KIND, x.kind || 'rule'), scope = sel(SCOPE, x.scope || 'team'), project = inp(x.project || (me && me.project) || '', 'Project name');
    const pl = field('Project', project), sync = () => { pl.hidden = scope.value !== 'project'; };
    scope.addEventListener('change', sync); sync();
    return { kind, scope, project, row: [field('Kind', kind), field('Who it is for', scope), pl], get: () => ({ kind: kind.value, scope: scope.value, project: scope.value === 'project' ? project.value.trim() : '' }) };
  }

  // ── the list ──
  async function refresh(force) {
    if (!me) return;
    const f = R.f, qs = new URLSearchParams({ kind: f.kind, scope: f.scope, project: f.project, q: f.q }); if (f.deleted) qs.set('deleted', '1');
    let d; try { d = await json('/api/rules?' + qs); } catch (e) { msg(e.message, true); return; }
    const changed = d.ver !== R.ver;
    R.rules = d.rules || []; R.proposals = d.proposals || []; R.editor = !!d.editor; R.me = d.me || (me && me.username) || ''; R.ver = d.ver;
    $('ruImport').hidden = !(R.editor && me && me.admin);
    if (!changed && !force) return; // the 15 s look found nothing new
    renderList();
    if (force || !R.view || R.dirty) return;
    // someone changed something: the rule on screen follows; a proposal decided meanwhile shows how it was decided
    if (R.view.type === 'rule' && !R.view.editing) openRule(R.view.id, true);
    const pid = R.view.type === 'prop' && !R.proposals.some((p) => p.id === R.view.id) ? R.view.id : '';
    if (pid) json('/api/rules/proposals?all=1').then((x) => { const p = (x.proposals || []).find((y) => y.id === pid); if (p && R.view && R.view.id === pid) openProposal(p); }, () => {});
  }
  function renderList() {
    const box = $('ruList'); if (!box) return; box.textContent = '';
    if (R.proposals.length) {
      box.append(el('div', 'ruHead', 'Proposals (' + R.proposals.length + ')'));
      for (const p of R.proposals) {
        const row = el('div', 'ntRow ruRow' + (R.view && R.view.type === 'prop' && R.view.id === p.id ? ' on' : ''));
        row.append(ic('flag', 'lead'), el('span', 'ntName', p.title || '(no title)'), el('small', '', STATE[p.state] || p.state));
        row.append(el('div', 'ntSnip', (ACTION[p.action] || p.action) + ' · ' + where(p) + ' · by ' + (p.by || p.user) + (p.ai ? ' (AI)' : '') + ' · ' + ago(p.at)));
        row.onclick = () => openProposal(p); box.append(row);
      }
    }
    const order = { rule: 0, knowledge: 1 }, sorder = { team: 0, project: 1, person: 2 };
    const groups = new Map();
    for (const r of R.rules) { const k = r.kind + '|' + r.scope + '|' + (r.scope === 'project' ? r.project : ''); if (!groups.has(k)) groups.set(k, []); groups.get(k).push(r); }
    const keys = [...groups.keys()].sort((a, b) => { const [ka, sa, pa] = a.split('|'), [kb, sb, pb] = b.split('|'); return (order[ka] - order[kb]) || (sorder[sa] - sorder[sb]) || pa.localeCompare(pb); });
    for (const k of keys) {
      const [kind, scope, project] = k.split('|'); box.append(el('div', 'ruHead', heading(kind, scope, project)));
      for (const r of groups.get(k).sort((a, b) => (a.order || 0) - (b.order || 0))) {
        const row = el('div', 'ntRow ruRow' + (r.deleted ? ' gone' : '') + (R.view && R.view.type === 'rule' && R.view.id === r.id ? ' on' : ''));
        row.append(ic(kind === 'knowledge' ? 'file' : 'check', 'lead'), el('span', 'ntName', r.title || '(no title)'), el('small', '', r.deleted ? 'removed' : 'rev ' + r.rev));
        row.append(el('div', 'ntSnip', where(r) + ' · ' + (r.by ? r.by + ' · ' : '') + ago(r.at)));
        row.onclick = () => openRule(r.id); box.append(row);
      }
    }
    if (!R.rules.length && !R.proposals.length) box.append(el('div', 'bdNone', 'Nothing here yet. Make the first one with New.'));
  }
  const leave = () => !R.dirty || window.confirm('Leave without saving what you typed?');
  // the right side: one view at a time
  function doc(title) {
    const d = $('ruDoc'); d.textContent = ''; d.hidden = false; $('ruEmpty').hidden = true; R.dirty = false;
    const bar = el('div', 'bar'), t = el('span', 'ruTitle', title); bar.append(t);
    const body = el('div', 'ruBody'); d.append(bar, body);
    return { bar, body };
  }
  function empty() { R.view = null; R.dirty = false; $('ruDoc').hidden = true; $('ruEmpty').hidden = false; renderList(); }

  // ── a rule ──
  async function openRule(id, quiet) {
    if (!quiet && !leave()) return;
    let r; try { r = await json('/api/rules/read?id=' + encodeURIComponent(id)); } catch (e) { msg(e.message, true); return; }
    R.view = { type: 'rule', id: r.id }; renderList();
    const { bar, body } = doc(r.title || '(no title)');
    const meta = el('div', 'ruMeta', [KIND[r.kind] || r.kind, where(r), r.scope === 'person' ? 'only you' : '', 'rev ' + r.rev, r.by ? 'by ' + r.by : '', r.at ? new Date(r.at).toLocaleString() : '', r.deleted ? 'REMOVED' : ''].filter(Boolean).join(' · '));
    body.append(meta);
    if (r.why) body.append(el('div', 'ruWhy', 'Why (last change): ' + r.why));
    const text = el('div', 'md ruText'); MD.render(text, r.text || '_Empty._'); body.append(text);
    const hist = el('div', 'ruHist'); hist.hidden = true;
    if (canEdit(r)) {
      if (r.deleted) {
        const back = (r.history || []).find((h) => !h.deleted && h.rev < r.rev);
        if (back) { const b = btn('Bring back', '', 'refresh'); b.onclick = () => revert(r, back.rev); bar.append(b); }
      } else {
        const e = btn('Edit', '', 'edit'); e.onclick = () => editForm(r, 'save');
        const x = btn('Remove', 'ghost', 'trash'); x.onclick = () => {
          if (x.dataset.armed !== '1') { x.dataset.armed = '1'; label(x, 'trash', 'Click again to remove'); setTimeout(() => { x.dataset.armed = ''; label(x, 'trash', 'Remove'); }, 3000); return; }
          const why = window.prompt('Why remove it? (kept in its history)', ''); if (why === null) return;
          post('/api/rules/remove', { id: r.id, why }).then(() => { msg('Removed. History can bring it back.'); refresh(true); openRule(r.id, true); }, (er) => msg(er.message, true));
        };
        bar.append(e, x);
      }
    } else if (!r.deleted) {
      const pc = btn('Propose a change', '', 'edit'); pc.onclick = () => editForm(r, 'propose');
      const pr = btn('Propose removal', 'ghost', 'trash'); pr.onclick = () => {
        const why = window.prompt('Why should it go? (an editor decides)', ''); if (why === null) return;
        post('/api/rules/propose', { action: 'remove', id: r.id, kind: r.kind, scope: r.scope, project: r.project, title: r.title, text: r.text, why }).then((p) => { msg('Proposed. An editor decides.'); refresh(true); openProposal(p); }, (er) => msg(er.message, true));
      };
      bar.append(pc, pr);
    }
    const h = btn('History', 'ghost', 'clock'); h.onclick = () => { hist.hidden = !hist.hidden; if (!hist.hidden) drawHistory(r, hist); }; bar.append(h);
    body.append(hist);
  }
  function drawHistory(r, box) {
    box.textContent = ''; box.append(el('div', 'ruHead', 'Earlier versions'));
    const list = r.history || []; if (!list.length) { box.append(el('div', 'bdNone', 'No earlier versions.')); return; }
    for (const v of list) {
      const row = el('div', 'ruVer'), top = el('div', 'ruVerTop');
      top.append(el('b', '', 'rev ' + v.rev), el('span', 'ruGrow', (v.deleted ? 'removed · ' : '') + (v.title || '') + ' · ' + (v.by || '') + ' · ' + new Date(v.at).toLocaleString()));
      const show = btn('Show'), text = el('div', 'md ruText'); text.hidden = true;
      show.onclick = () => { text.hidden = !text.hidden; show.textContent = text.hidden ? 'Show' : 'Hide'; if (!text.hidden) MD.render(text, v.text || '_Empty._'); };
      top.append(show);
      if (canEdit(r) && v.rev !== r.rev && !v.deleted) { const b = btn('Bring back'); b.onclick = () => revert(r, v.rev); top.append(b); }
      row.append(top); if (v.why) row.append(el('div', 'ruWhy', 'Why: ' + v.why)); row.append(text); box.append(row);
    }
  }
  async function revert(r, rev) {
    const why = window.prompt('Bring back version ' + rev + '. Why? (kept in its history)', ''); if (why === null) return;
    try { await post('/api/rules/revert', { id: r.id, rev, why }); msg('Version ' + rev + ' is back.'); refresh(true); openRule(r.id, true); } catch (e) { msg(e.message, true); }
  }

  // ── the form: a new rule, an edit, or a proposal (mode 'save' | 'propose') ──
  function editForm(r, mode) {
    if (!leave()) return;
    R.view = r ? { type: 'rule', id: r.id, editing: true } : { type: 'new' }; renderList();
    const { bar, body } = doc(r ? (mode === 'propose' ? 'Propose a change: ' : 'Edit: ') + (r.title || '') : 'New');
    const title = inp(r ? r.title : '', 'Title'), sc = scopeControls(r || { scope: R.editor ? 'team' : 'person' });
    const text = el('textarea', 'ruEditor'); text.value = r ? r.text || '' : ''; text.placeholder = 'The rule or the knowledge, in markdown…'; text.rows = 14;
    const pv = el('div', 'md ruText'); pv.hidden = true;
    const why = inp('', r ? 'Why this change?' : 'Why this rule? (optional)');
    const toggle = btn('Preview', 'ghost', 'eye'), save = btn('Save', 'primary'), cancel = btn('Cancel', 'ghost');
    // who decides: a personal rule (or an editor) saves directly, anyone else's team / project rule is a proposal
    const direct = () => mode !== 'propose' && (sc.scope.value === 'person' || R.editor);
    const sync = () => { save.textContent = direct() ? 'Save' : 'Propose'; save.title = direct() ? 'It applies at once' : 'An editor of the rules decides'; };
    sc.scope.addEventListener('change', sync); sync();
    for (const x of [title, text, why, sc.project]) x.addEventListener('input', () => { R.dirty = true; });
    toggle.onclick = () => { pv.hidden = !pv.hidden; text.hidden = !pv.hidden; label(toggle, pv.hidden ? 'eye' : 'edit', pv.hidden ? 'Preview' : 'Edit'); if (!pv.hidden) MD.render(pv, text.value || '_Empty._'); };
    text.addEventListener('keydown', (e) => { if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); save.click(); } });
    cancel.onclick = () => { R.dirty = false; if (r) openRule(r.id, true); else empty(); };
    save.onclick = async () => {
      const x = { ...sc.get(), title: title.value.trim(), text: text.value, why: why.value.trim() };
      if (!x.title) { msg('Give it a title.', true); title.focus(); return; }
      if (x.scope === 'project' && !x.project) { msg('Name the project.', true); sc.project.focus(); return; }
      save.disabled = true;
      try {
        if (direct()) { const out = await post('/api/rules/save', { id: r ? r.id : '', ...x, ...(r ? { baseRev: r.rev } : {}) }); R.dirty = false; msg('Saved.'); await refresh(true); openRule(out.id, true); }
        else { const p = await post('/api/rules/propose', { action: r ? 'change' : 'add', id: r ? r.id : '', ...x }); R.dirty = false; msg('Proposed. An editor decides.'); await refresh(true); openProposal(p); }
      } catch (e) { save.disabled = false; msg(e.message, true); }
    };
    bar.append(toggle, save, cancel);
    const grid = el('div', 'ruGrid'); grid.append(field('Title', title), ...sc.row);
    body.append(grid, text, pv, field('Why', why));
    title.focus();
  }

  // ── a proposal ──
  async function openProposal(p) {
    if (!leave()) return;
    R.view = { type: 'prop', id: p.id }; renderList();
    const { bar, body } = doc('Proposal: ' + (p.title || '(no title)'));
    body.append(el('div', 'ruMeta', [(ACTION[p.action] || p.action) + (p.rule ? ' ' + p.rule : ''), KIND[p.kind] || p.kind, where(p), 'by ' + (p.by || p.user) + (p.ai ? ' (AI)' : ''), p.at ? new Date(p.at).toLocaleString() : '', STATE[p.state] || p.state].filter(Boolean).join(' · ')));
    if (p.why) body.append(el('div', 'ruWhy', 'Why: ' + p.why));
    if (p.endorsedBy && p.state === 'endorsed') body.append(el('div', 'ruWhy', 'Agreed by ' + p.endorsedBy + '.'));
    if (p.action !== 'remove') { body.append(el('div', 'ruHead', p.action === 'change' ? 'The new text' : 'The text')); const t = el('div', 'md ruText'); MD.render(t, p.text || '_Empty._'); body.append(t); }
    if (p.rule) {
      const now = el('div', 'md ruText ruNow'); body.append(el('div', 'ruHead', 'What it says now'), now);
      json('/api/rules/read?id=' + encodeURIComponent(p.rule)).then((r) => MD.render(now, '**' + (r.title || '') + '**\n\n' + (r.text || '_Empty._')), () => { now.textContent = 'That rule is not there any more.'; });
    }
    const res = el('div', 'ruWhy');
    if (p.state !== 'open' && p.state !== 'endorsed') { res.textContent = outcome(p); body.append(res); return; }
    // deciding: the approver may switch kind and scope (team / project / personal) and fix the title and the text
    body.append(el('div', 'ruHead', 'Decide'));
    const sc = scopeControls(p), title = inp(p.title, 'Title'), text = el('textarea', 'ruEditor'); text.value = p.text || ''; text.rows = 8;
    const note = inp('', 'A note for the proposer (optional)');
    const grid = el('div', 'ruGrid'); grid.append(...sc.row); if (p.action !== 'remove') grid.append(field('Title', title));
    body.append(grid); if (p.action !== 'remove') body.append(text); body.append(field('Note', note), res);
    const ok = btn('Approve', 'primary', 'check'), no = btn('Reject', '', 'close');
    const decide = async (approve) => {
      ok.disabled = no.disabled = true;
      try {
        const out = await post('/api/rules/decide', { id: p.id, approve, ...sc.get(), title: p.action === 'remove' ? '' : title.value.trim(), text: p.action === 'remove' ? '' : text.value, note: note.value.trim() });
        res.textContent = outcome(out, true); msg(outcome(out, true) + '.');
        await refresh(true);
        if (out.state === 'approved' && out.result && p.action !== 'remove') openRule(out.result, true); else openProposalQuiet(out);
      } catch (e) { ok.disabled = no.disabled = false; msg(e.message, true); }
    };
    ok.onclick = () => decide(true); no.onclick = () => decide(false);
    bar.append(ok); if (R.editor || p.user === R.me) bar.append(no);
  }
  const openProposalQuiet = (p) => { R.dirty = false; openProposal(p); };

  // ── header actions ──
  async function exportLaws() {
    try {
      const d = await json('/api/rules/export');
      const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([d.markdown || ''], { type: 'text/markdown' })); a.download = 'LAWS.md';
      document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 5000);
    } catch (e) { msg(e.message, true); }
  }
  async function importMemory() {
    const dir = window.prompt('The folder of Claude\'s memory notes on the hub\'s machine:', '/srv/apps/VibeRoller/home/.claude/projects/-srv-apps-VibeRoller-app/memory'); if (!dir || !dir.trim()) return;
    const project = window.prompt('Which project are they about?', 'VibeRoller'); if (project === null) return;
    try { const d = await post('/api/rules/import-memory', { dir: dir.trim(), project: project.trim() }); msg((d.proposals || []).length + ' proposals to review.'); refresh(true); } catch (e) { msg(e.message, true); }
  }
  // ── the knowledge lookup (T-398): what an AI is handed for a question (the team's knowledge, the vault, the team notes) ──
  const SOURCE = { knowledge: 'Team knowledge', rules: 'Rule', vault: 'Vault', notes: 'Team note' };
  function lookUp(q) {
    if (!leave()) return;
    R.view = { id: '#lookup' };
    const { body } = doc('Look up');
    body.append(el('div', 'ruMeta', 'What an AI is handed for a question: the best matches of the team\'s knowledge, the PsyGraphMedia-Vault and the team notes, by keywords (typos forgiven), by meaning and through the vault\'s links. Every Work message gets the best of these with it.'));
    const box = inp(q || '', 'Ask a question or type a few words…'); box.type = 'search';
    const out = el('div', 'ruLook');
    body.append(field('Question', box), out);
    const run = async () => {
      const text = box.value.trim(); out.textContent = '';
      if (!text) return;
      try {
        const d = await json('/api/knowledge/search?limit=10&q=' + encodeURIComponent(text));
        if (!(d.hits || []).length) { out.append(el('div', 'bdNone', 'Nothing relevant enough (an AI would be handed nothing for this).')); return; }
        for (const h of d.hits) {
          const row = el('div', 'ruVer'), top = el('div', 'ruVerTop');
          top.append(el('b', '', h.title), el('small', '', (SOURCE[h.source] || h.source) + (h.via ? ' · through a link' : '') + ' · ' + (h.matched || []).join(', ')));
          const open = btn('Open'); open.onclick = () => openDoc(h.id, text);
          top.append(el('span', 'ruGrow'), open);
          row.append(top, el('div', 'ruMeta', h.snippet || ''));
          out.append(row);
        }
        out.append(el('div', 'ruMeta', (d.indexed || 0) + ' documents are looked through.'));
      } catch (e) { out.append(el('div', 'bdNone', e.message)); }
    };
    let t = null; box.oninput = () => { clearTimeout(t); t = setTimeout(run, 300); };
    box.focus(); if (q) run();
  }
  async function openDoc(id, q) {
    try {
      const d = await json('/api/knowledge/read?id=' + encodeURIComponent(id));
      R.view = { id };
      const { bar, body } = doc(d.title || id);
      const back = btn('Back to the lookup'); back.onclick = () => lookUp(q); bar.append(back);
      body.append(el('div', 'ruMeta', (SOURCE[d.source] || d.source) + ' · ' + (d.path || id)));
      const text = el('div', 'ruText md'); MD.render(text, d.text || ''); body.append(text);
    } catch (e) { msg(e.message, true); }
  }
  function wire() {
    if (wire.done) return; wire.done = true;
    $('ruNew').onclick = () => editForm(null, 'save');
    $('ruExport').onclick = exportLaws; $('ruImport').onclick = importMemory;
    if ($('ruLookup')) $('ruLookup').onclick = () => lookUp('');
    const f = R.f, again = () => { clearTimeout(R.qTimer); R.qTimer = setTimeout(() => refresh(true), 300); };
    $('ruKind').onchange = () => { f.kind = $('ruKind').value; refresh(true); };
    $('ruScope').onchange = () => { f.scope = $('ruScope').value; refresh(true); };
    $('ruRemoved').onchange = () => { f.deleted = $('ruRemoved').checked; refresh(true); };
    $('ruProject').oninput = () => { f.project = $('ruProject').value.trim(); again(); };
    $('ruSearch').oninput = () => { f.q = $('ruSearch').value.trim(); again(); };
    window.addEventListener('beforeunload', (e) => { if (R.dirty && !$('rules').hidden) { e.preventDefault(); e.returnValue = ''; } });
  }

  // ── the approve pop-up in Work: a card in the conversation when Claude proposes (bridge_rule), per session ──
  const cards = new Map(); // proposal id → { card, p }
  const later = {
    has: (id) => { try { return sessionStorage.getItem(NS + 'vr.rule.later.' + id) === '1'; } catch { return false; } },
    set: (id) => { try { sessionStorage.setItem(NS + 'vr.rule.later.' + id, '1'); } catch {} },
  };
  function card(ev, quiet) {
    const p = ev.proposal || {}; if (!ev.id || cards.has(ev.id) || later.has(ev.id) || typeof log === 'undefined') return;
    const what = p.action === 'change' ? 'a change to a rule' : p.action === 'remove' ? 'removing a rule' : p.kind === 'knowledge' ? 'knowledge' : 'a rule';
    const c = qMk('div', 'qcard ruCard'); c.dataset.rule = ev.id; c.tabIndex = -1; c.setAttribute('role', 'group'); c.setAttribute('aria-label', 'Claude proposes ' + what);
    const head = qMk('div', 'qhead'); head.append(qMk('div', 'qtitle', 'Claude proposes ' + what + ': ' + (p.title || '(no title)')), qMk('div', 'qstep', ev.id));
    c.append(head);
    if (p.action !== 'remove') { const t = qMk('div', 'md'); MD.render(t, p.text || '_Empty._'); c.append(t); }
    else if (p.rule) c.append(qMk('div', 'qhint', 'It would remove ' + p.rule + ' (' + (p.title || '') + ').'));
    if (p.why) c.append(qMk('div', 'qhint', 'Why: ' + p.why));
    const sc = scopeControls(p), grid = qMk('div', 'ruGrid'); grid.append(...sc.row); c.append(grid);
    const errEl = qMk('div', 'qerr'), foot = qMk('div', 'qfoot'), ok = qMk('button', 'primary', 'Approve'), not = qMk('button', 'ghost', 'Not now'), no = qMk('button', '', 'Reject');
    ok.type = not.type = no.type = 'button'; not.title = 'It stays open: decide it later on the Rules page';
    foot.append(ok, qMk('span', 'qgrow'), not, no); c.append(foot, errEl);
    const decide = (approve) => {
      ok.disabled = no.disabled = not.disabled = true; errEl.textContent = '';
      post('/api/rules/decide', { id: ev.id, approve, ...sc.get(), note: '' })
        .then((out) => closeCard(ev.id, outcome(out, true)))
        .catch((e) => { ok.disabled = no.disabled = not.disabled = false; errEl.textContent = 'Could not send it: ' + e.message; });
    };
    ok.onclick = () => decide(true); no.onclick = () => decide(false);
    not.onclick = () => { later.set(ev.id); closeCard(ev.id, 'Not now: it waits on the Rules page'); };
    log.appendChild(c); cards.set(ev.id, { card: c, p, open: true });
    if (!quiet) qAlert({ id: ev.id, at: ev.at, title: 'Claude proposes ' + what + ': ' + (p.title || '') });
  }
  function closeCard(id, words) {
    const o = cards.get(id); if (!o) return;
    const c = o.card, p = o.p; o.open = false; c.textContent = ''; c.className = 'qcard ruCard closed';
    c.append(qMk('div', 'qtitle', 'Claude\'s proposal: ' + (p.title || id) + ' · ' + words));
  }
  // someone decided it (here, on the Rules page, another device): the card says so
  function decided(ev) {
    if (!cards.has(ev.id)) return;
    const by = ev.by ? ' by ' + ev.by : '';
    closeCard(ev.id, ev.state === 'approved' ? 'approved' + by + (ev.rule ? ' (' + ev.rule + ')' : '') : ev.state === 'endorsed' ? 'agreed' + by + '; an editor still decides' : ev.state === 'rejected' ? 'turned down' + by : ev.state || 'closed');
  }
  // a page that was away (reload, a tab switch, another session opened): the open proposals of the session on screen come back
  async function restoreCards() {
    const sid = typeof SESSIONS !== 'undefined' && SESSIONS.onScreen ? SESSIONS.onScreen() : ''; if (!sid) return;
    let d; try { d = await json('/api/rules/proposals?session=' + encodeURIComponent(sid)); } catch { return; }
    const all = d.proposals || [], open = all.filter((p) => p.state === 'open');
    for (const p of open) card({ type: 'bridge_rule', id: p.id, session: sid, proposal: p, at: p.at }, true);
    for (const [id, o] of cards) if (o.open && !open.some((p) => p.id === id)) { const p = all.find((x) => x.id === id); closeCard(id, p ? outcome(p) : 'decided elsewhere'); }
  }

  return {
    show() { wire(); refresh(true); clearInterval(R.timer); R.timer = setInterval(() => { if ($('rules').hidden) { clearInterval(R.timer); R.timer = null; return; } refresh(); }, 15000); },
    stop() { clearInterval(R.timer); R.timer = null; R.view = null; R.dirty = false; R.rules = []; R.proposals = []; R.ver = 0; cards.clear(); },
    dirty: () => !!R.dirty, // an unsaved rule holds back the page's self-update
    card, decided, restoreCards,
    clearCards: () => cards.clear(), // another Work session came on screen (its log was emptied)
    state: R,
  };
})();
