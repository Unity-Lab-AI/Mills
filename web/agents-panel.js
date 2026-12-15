// VibeRoller Work: the "My agents" panel (T-490 / T-514). A Work run can have several agents at once (Claude Code's
// subagents and its background shell / MCP tasks, and the hub's `agent` records for them, T-513), and the main chat's
// one context bar cannot show them. This panel draws one card per agent (name/role, model, status, the tool it is on,
// tokens), folds the run's agent events into the list, and gives the main chat a compact strip ("3 agents · 2 running").
// A card left open ends on its own task_notification; the cross-team "Agents" talk is web/agents.js and is not this.
// Loaded before the main page script. The pure helpers at the top (no DOM) and mount() with a plain element API are
// what the suite runs in node (R917: a vm, no page).
(function () {
  'use strict';
  const W = typeof window !== 'undefined' ? window : globalThis;
  const STATUS = { running: 'Running', waiting: 'Waiting', done: 'Done', failed: 'Failed' };
  const OPEN = { running: 1, waiting: 1 };

  // ── pure helpers ──
  // an agent record as the panel shows it: the raw fields, a status word and a display name; unknown status is blank
  function card(a) {
    const x = a || {};
    const status = STATUS[x.status] ? x.status : '';
    return {
      id: String(x.id == null ? '' : x.id),
      name: String(x.name || x.role || 'Agent'),
      role: String(x.role || ''),
      model: String(x.model || ''),
      status, statusText: STATUS[status] || '',
      tool: String(x.tool || ''),
      tokens: typeof x.tokens === 'number' ? x.tokens : null,
      startedAt: x.startedAt == null ? null : x.startedAt,
      endedAt: x.endedAt == null ? null : x.endedAt,
      open: !!OPEN[status],
    };
  }

  // a record onto an existing card: an empty field (or an absent one) changes nothing the card shows, so a progress
  // line never wipes the name a start line gave; a status closes the card
  function merge(c, a) {
    const out = Object.assign({}, c);
    ['name', 'role', 'model', 'tool'].forEach((k) => { if (typeof a[k] === 'string' && a[k]) out[k] = a[k]; });
    if (typeof a.status === 'string' && a.status) out.status = a.status;
    if (typeof a.tokens === 'number') out.tokens = a.tokens;
    if (a.startedAt != null) out.startedAt = a.startedAt;
    if (a.endedAt != null) out.endedAt = a.endedAt;
    return card(out);
  }

  // fold one hub event into the card list, without touching it: an `agent` event updates or adds one card (by id);
  // an `agents` event is the live background set, so each of its tasks is running now and any card it does not name is
  // left as it is (the hub's task_notification closes it). Anything else gives the list unchanged.
  function applyAgentEvent(cards, ev) {
    const list = (cards || []).map(card);
    const e = ev || {};
    if (e.type === 'agent' && e.agent && e.agent.id) {
      const i = list.findIndex((c) => c.id === String(e.agent.id));
      if (i >= 0) list[i] = merge(list[i], e.agent); else list.push(card(e.agent));
      return list;
    }
    if (e.type === 'agents' && Array.isArray(e.agents)) {
      e.agents.forEach((a) => {
        if (!a || !a.id) return;
        const rec = Object.assign({}, a, { status: a.status || 'running' });
        const i = list.findIndex((c) => c.id === String(a.id));
        if (i >= 0) list[i] = merge(list[i], rec); else list.push(card(rec));
      });
    }
    return list;
  }

  // the main chat's one line: "3 agents · 2 running", "1 agent · running", "3 agents · 2 running · done"
  function stripText(cards) {
    const list = (cards || []).map(card), n = list.length;
    if (!n) return '';
    const count = (s) => list.filter((c) => c.status === s).length;
    const parts = [];
    const run = count('running'), wait = count('waiting'), failed = count('failed'), done = count('done');
    if (run) parts.push(n === 1 ? 'running' : run + ' running');
    if (wait) parts.push(n === 1 && !run ? 'waiting' : wait + ' waiting');
    if (failed) parts.push(n === 1 && !run && !wait ? 'failed' : failed + ' failed');
    if (done) parts.push(done === 1 ? 'done' : done + ' done');
    if (!parts.length) parts.push('finished');
    return n + (n === 1 ? ' agent · ' : ' agents · ') + parts.join(' · ');
  }

  // 18422 → "18.4k", 999 → "999", 120000 → "120k"
  function fmtTokens(n) {
    if (typeof n !== 'number' || !isFinite(n)) return '';
    if (n < 1000) return String(n);
    if (n < 100000) return (n / 1000).toFixed(1) + 'k';
    return Math.round(n / 1000) + 'k';
  }

  const thatLabel = (c) => (c.role && c.model ? c.role + ' · ' + c.model : c.role || c.model || '');

  // one agent's own view (T-490 / T-514): every field the record carries, as [label, value] rows for the panel, in a
  // fixed order, and nothing for the fields the harness does not send (Claude Code's task events carry no start time).
  // The transcript of an agent is the run's own journal (its `output_file` on a task_notification), which the page asks
  // the hub for; that is a hub route, not this module.
  function detailRows(c) {
    const x = card(c), rows = [];
    const when = (v) => {
      if (v == null || v === '') return '';
      if (typeof v === 'number') { const d = new Date(v < 1e12 ? v * 1000 : v); return isNaN(d.getTime()) ? String(v) : d.toISOString().replace('T', ' ').slice(0, 16); }
      return String(v);
    };
    if (x.role) rows.push(['Role', x.role]);
    if (x.model) rows.push(['Model', x.model]);
    rows.push(['Status', x.statusText || 'Unknown']);
    if (x.tool) rows.push(['On', x.tool]);
    if (x.tokens != null) rows.push(['Tokens', fmtTokens(x.tokens)]);
    if (when(x.startedAt)) rows.push(['Started', when(x.startedAt)]);
    if (when(x.endedAt)) rows.push(['Ended', when(x.endedAt)]);
    if (x.id) rows.push(['Id', x.id]);
    return rows;
  }

  // ── the panel ──
  // mount(el, opts): opts = { cards, empty, onOpen(card), document, store, button, strip }. Renders into el with theme
  // classes only (agCard, agHead, agName, agStatus, agStatus-running …, no colours, no emoji); button is the toggle
  // (its aria-expanded follows) and strip is the one-line text for the main chat. store keeps open / closed under
  // vr.agentsPanel, the way the queue keeps vr.queuePanel. Returns { render(cards), apply(ev), setOpen(v), isOpen(),
  // cards() }; apply() folds one event and redraws at once.
  function mount(el, opts) {
    const o = opts || {};
    const doc = o.document || (el && el.ownerDocument) || W.document;
    const el_ = (tag, cls, text) => { const e = doc.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; };
    // a vm test may mount without the page's store: only a real get / set pair is used, never assumed
    const store = o.store && typeof o.store.get === 'function' && typeof o.store.set === 'function' ? o.store : null;
    const P = { open: !!(store && store.get('vr.agentsPanel') === '1') };
    let list = (o.cards || []).map(card);
    let sel = ''; // the one agent open in the panel (a click on its card), '' for none

    // the main chat's one line, on the button
    function paintStrip() {
      const t = stripText(list);
      if (o.strip) { o.strip.textContent = t; o.strip.hidden = !t; }
      if (o.button) o.button.title = t ? 'My agents: ' + t : 'My agents: none yet';
    }

    function render(cards) {
      if (cards) list = (cards || []).map(card);
      paintStrip();
      el.textContent = '';
      el.hidden = !P.open;
      if (!P.open) return;
      const head = el_('div', 'agPHead');
      const close = el_('button', 'ghost agPClose'); close.type = 'button'; close.setAttribute('aria-label', 'Hide the agents panel');
      close.title = 'Hide the agents panel';
      if (typeof W.ic === 'function') close.append(W.ic('close')); else close.textContent = '×';
      close.onclick = () => setOpen(false);
      head.append(el_('b', '', 'My agents'), el_('span', 'agPSum', stripText(list)), close);
      el.append(head);
      if (!list.length) { el.append(el_('div', 'agNote', o.empty || 'No agents yet. Agents this AI starts will appear here.')); return; }
      list.forEach((c) => {
        const box = el_('article', 'agCard agStatus-' + (c.status || 'unknown'));
        box.dataset.id = c.id; box.dataset.status = c.status;
        const head = el_('div', 'agHead');
        head.append(el_('span', 'agName', c.name));
        const st = el_('span', 'agStatus', c.statusText || 'Unknown'); st.title = 'Status'; head.append(st);
        const meta = thatLabel(c);
        if (meta) head.append(el_('span', 'agRole', meta));
        box.append(head);
        const foot = el_('div', 'agFoot');
        let shown = false;
        if (c.tool) { foot.append(el_('span', 'agTool', 'On ' + c.tool)); shown = true; }
        if (c.tokens != null) { foot.append(el_('span', 'agTokens', fmtTokens(c.tokens) + ' tokens')); shown = true; }
        if (shown) box.append(foot);
        // one agent at a time (T-514): a click opens that agent's own view under its card, a second click closes it
        const mine = c.id === sel;
        box.className += mine ? ' sel' : '';
        box.onclick = () => {
          if (typeof o.onOpen === 'function') return o.onOpen(c);
          sel = mine ? '' : c.id; render();
        };
        box.tabIndex = 0; box.title = mine ? 'Close this agent' : 'Open this agent';
        box.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); box.onclick(); } };
        el.append(box);
        if (!mine) return;
        const det = el_('section', 'agDetail'); det.dataset.id = c.id;
        det.setAttribute('aria-label', 'Agent ' + c.name);
        detailRows(c).forEach(([k, v]) => {
          const row = el_('div', 'agRow'); row.append(el_('span', 'agKey', k), el_('span', 'agVal', v)); det.append(row);
        });
        det.append(el_('div', 'agNote', 'Its transcript is the part of this run that belongs to it; the hub keeps it with the run.'));
        el.append(det);
      });
    }

    const setOpen = (v) => {
      P.open = !!v;
      if (store) store.set('vr.agentsPanel', P.open ? '1' : '0');
      if (o.button) o.button.setAttribute('aria-expanded', String(P.open));
      render();
    };
    if (o.button) { o.button.setAttribute('aria-expanded', String(P.open)); o.button.onclick = () => setOpen(!P.open); }
    render();
    return {
      render,
      cards: () => list.slice(),
      setOpen, isOpen: () => P.open,
      select(id) { sel = id ? String(id) : ''; render(); return sel; }, selected: () => sel,
      apply(ev) { list = applyAgentEvent(list, ev); render(); return list.slice(); },
    };
  }

  W.VR_AGENTS_PANEL = { STATUS, card, applyAgentEvent, stripText, fmtTokens, detailRows, mount };
})();
