// VibeRoller MCP connectors (T-412), page side (hub side: native/crates/vr-hub/src/modules/connectors.rs). Loaded after
// the page script; uses its helpers at call time ($, json, me, label). The MCP screen: your connectors and your teams',
// the form to make one (a name, where it runs, whose it is), each one's addresses with the secrets shown once, its
// switches (secret URL, OAuth sign-in, network), new secrets, delete; a team admin's requests; and the approve dialog an
// AI site's OAuth sign-in opens (/#mcp-authorize=<id>).
const MCP = (() => {
  // shown: the secrets the hub gave this page (made, regenerated), by connector id: kept only while the page is open
  const S = { d: null, timer: null, shown: {}, open: {}, wired: false };
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const btn = (text, cls, icon) => { const b = el('button', cls === 'primary' ? '' : cls || 'ghost'); b.type = 'button'; if (icon) label(b, icon, text); else b.textContent = text; return b; };
  const msg = (t, bad) => { const m = $('mcpMsg'); if (!m) return; m.textContent = t || ''; m.className = 'status' + (bad ? '' : ' on'); if (t) setTimeout(() => { if (m.textContent === t) m.textContent = ''; }, 6000); };
  const post = (path, body) => json(path, { method: 'POST', body: JSON.stringify(body) });
  const ago = (ms) => { if (!ms) return 'never'; const s = Math.round((Date.now() - ms) / 1000); return s < 60 ? 'just now' : s < 3600 ? Math.round(s / 60) + ' min ago' : s < 86400 ? Math.round(s / 3600) + ' h ago' : Math.round(s / 86400) + ' d ago'; };
  const copy = (text, b) => { navigator.clipboard.writeText(text).then(() => { const t = b.textContent; b.textContent = 'Copied'; setTimeout(() => { b.textContent = t; }, 1500); }, () => msg('Could not copy: select it and copy it by hand.', true)); };
  // one address line: what it is, the text (selectable), Copy
  const addr = (what, text, note) => {
    const row = el('div', 'mcpAddr'), code = el('code', '', text), c = btn('Copy');
    c.onclick = () => copy(text, c);
    row.append(el('span', 'mcpWhat', what), code, c);
    if (note) row.append(el('div', 'mcpNote', note));
    return row;
  };
  const toggle = (text, on, title, change) => {
    const l = el('label', 'mcpSwitch'), i = el('input'); i.type = 'checkbox'; i.checked = !!on; l.title = title || '';
    i.onchange = () => change(i.checked, i);
    l.append(i, document.createTextNode(text)); return l;
  };

  async function refresh() {
    try { S.d = await json('/api/mcp/connectors'); } catch (e) { msg(e.message, true); return; }
    render();
  }
  async function act(path, body, ok) {
    try {
      const r = await post('/api/mcp/' + path, body);
      if (r.connector && r.secrets && Object.keys(r.secrets).length) S.shown[r.connector.id] = { ...(S.shown[r.connector.id] || {}), ...r.secrets };
      await refresh(); if (ok) msg(ok);
      return r;
    } catch (e) { msg(e.message, true); return null; }
  }

  // ── the screen ──
  function render() {
    const box = $('mcpList'), form = $('mcpForm'); if (!box || !S.d) return; box.textContent = '';
    const d = S.d;
    // the form is made again only when the teams changed: a refresh never takes what someone is typing
    const teams = JSON.stringify(d.teams || []);
    if (form && form.dataset.teams !== teams) { form.textContent = ''; form.append(newForm()); form.dataset.teams = teams; }
    if (d.serverReady) box.append(el('div', 'mcpWarn', 'Server connectors cannot start containers right now: ' + d.serverReady + ' Connectors to your own computer still work.'));
    if ((d.requests || []).length) {
      box.append(el('div', 'ruHead', 'Requests waiting for you (' + d.requests.length + ')'));
      for (const c of d.requests) box.append(card(c, true));
    }
    box.append(el('div', 'ruHead', 'Mine (' + (d.mine || []).length + ' of ' + d.limits.perPerson + ')'));
    if (!(d.mine || []).length) box.append(el('div', 'mcpNote', 'No connectors yet. Make one above: you give it a name, the server gives you its address.'));
    for (const c of d.mine || []) box.append(card(c));
    if ((d.team || []).length) {
      box.append(el('div', 'ruHead', 'My teams\''));
      for (const c of d.team) box.append(card(c));
    }
    box.append(help());
  }
  function newForm() {
    const f = el('div', 'mcpCard mcpNew');
    const name = el('input'); name.placeholder = 'A name you will know it by (e.g. "Gemini at home")'; name.maxLength = 60; name.spellcheck = false;
    const kind = el('select'); for (const [v, t] of [['server', 'On the team\'s server (a container of its own)'], ['pc', 'This computer of mine (through Jcode PGM)']]) { const o = el('option', '', t); o.value = v; kind.append(o); }
    const whose = el('select'); const p = el('option', '', 'Personal (only me)'); p.value = ''; whose.append(p);
    for (const t of S.d.teams || []) { const o = el('option', '', 'Team · ' + t.name + (t.admin ? '' : ' (asks an admin)')); o.value = t.id; whose.append(o); }
    const net = el('input'); net.type = 'checkbox'; const netL = el('label', 'mcpSwitch'); netL.append(net, document.createTextNode('Network (web fetch and search)'));
    const sync = () => { netL.hidden = kind.value !== 'server'; if (whose.value) { kind.value = 'server'; kind.disabled = true; } else kind.disabled = false; };
    kind.onchange = sync; whose.onchange = sync; sync();
    const make = btn('Make it', 'primary', 'plus');
    make.onclick = async () => {
      if (!name.value.trim()) { msg('Give it a name first.', true); name.focus(); return; }
      make.disabled = true;
      const team = whose.value;
      const r = await act('connectors', { name: name.value.trim(), kind: kind.value, scope: team ? 'team' : 'personal', team, network: kind.value === 'server' && net.checked });
      make.disabled = false;
      if (r) { name.value = ''; msg(r.connector.state === 'requested' ? 'Asked: an admin of the team decides. You will see it here.' : 'Made: its addresses are below. The secret URL and the link code are shown once.'); }
    };
    name.onkeydown = (e) => { if (e.key === 'Enter') make.click(); };
    const row = el('div', 'mcpRow'); row.append(name, kind, whose, netL, make);
    f.append(el('b', '', 'A new connector'), row);
    return f;
  }
  function card(c, request) {
    const box = el('div', 'mcpCard'), top = el('div', 'mcpTop');
    const tags = [c.kind === 'pc' ? 'This computer' : 'On the server', c.scope === 'team' ? 'Team · ' + (c.teamName || c.team) : 'Personal'];
    if (c.state === 'requested') tags.push(request ? 'asked by ' + (c.requestedBy || '?') : 'waiting for an admin');
    if (c.kind === 'pc' && c.manage) tags.push(c.linked ? (c.online ? 'online' : 'offline') + ' · ' + (c.linkDevice || 'linked') : 'not linked yet');
    if (c.kind === 'server' && c.manage && c.state === 'active') tags.push(c.running ? 'running' : 'asleep (starts on the next call)');
    top.append(el('b', 'mcpName', c.name), el('span', 'mcpTags', tags.join(' · ')));
    box.append(top);
    const shown = S.shown[c.id] || {};
    if (request) {
      const yes = btn('Approve', 'primary'), no = btn('Refuse');
      yes.onclick = () => act('requests/decide', { id: c.id, approve: true }, 'Approved: its secret URL is shown below, once.');
      no.onclick = () => act('requests/decide', { id: c.id, approve: false }, 'Refused.');
      const r = el('div', 'mcpRow'); r.append(yes, no); box.append(r);
      return box;
    }
    if (c.state === 'requested') {
      const w = btn('Withdraw the request'); w.onclick = () => act('connectors/delete', { id: c.id }, 'Withdrawn.');
      box.append(el('div', 'mcpNote', 'An admin of the team decides. Once approved, its addresses show here.'), w);
      return box;
    }
    // the addresses an AI site takes
    if (c.oauth) {
      box.append(addr('Address (sign in with OAuth)', c.oauthUrl, 'Paste this into the AI site\'s "custom connector" box: it sends you here to approve it.'));
      if (c.hostUrl) box.append(addr('Its own host name', c.hostUrl));
    }
    if (shown.url) box.append(addr('Secret URL (shown once)', shown.url, 'For an AI site without OAuth: whoever has this URL can use the connector. Keep it like a password.'));
    else if (c.url && c.manage) box.append(el('div', 'mcpNote', 'The secret URL is on; it was shown once when it was made. Make a new one to see one again (the old one stops at once).'));
    if (shown.linkCommand) box.append(addr('Link this computer (shown once, 10 minutes)', shown.linkCommand, 'Run it once on your computer, then start "jcodepgm mcp run" in the folder the tools should work in and keep it running (or "jcodepgm mcp install" to have it run by itself). Nothing needs a port forwarded.'));
    if (!c.manage) { box.append(el('div', 'mcpNote', 'Managed by the team\'s admins.')); return box; }
    // the switches and the rest
    const sw = el('div', 'mcpRow');
    sw.append(
      toggle('Secret URL', c.url, 'A URL with the secret in it, for AI sites without OAuth', (on) => act('connectors/update', { id: c.id, url: on }, on ? 'Secret URL on: shown below, once.' : 'Secret URL off: it stops working now.')),
      toggle('OAuth sign-in', c.oauth, 'AI sites sign in with your VibeRoller account (Claude, ChatGPT …)', (on) => act('connectors/update', { id: c.id, oauth: on }, on ? 'OAuth sign-in on.' : 'OAuth sign-in off: every AI site that was let in is signed out.')));
    if (c.kind === 'server') sw.append(toggle('Network', c.network, 'Web fetch and search from inside its container (off: no network at all)', (on) => act('connectors/update', { id: c.id, network: on }, 'Network ' + (on ? 'on' : 'off') + ': its container starts again with it on the next call.')));
    box.append(sw);
    const more = el('div', 'mcpRow');
    const nUrl = btn('New secret URL', 'ghost', 'refresh'); nUrl.hidden = !c.url;
    nUrl.onclick = () => { if (confirm('Make a new secret URL? The old one stops working at once (AI sites using it need the new one).')) act('connectors/regenerate', { id: c.id, what: 'url' }, 'A new secret URL: shown below, once.'); };
    more.append(nUrl);
    if (c.kind === 'pc') { const nl = btn(c.linked ? 'Link again (new code)' : 'New link code', 'ghost', 'link'); nl.onclick = () => { if (!c.linked || confirm('Make a new link code? The computer linked now is unlinked.')) act('connectors/regenerate', { id: c.id, what: 'link' }, 'A new link code: shown below, for 10 minutes.'); }; more.append(nl); }
    if (c.oauth && c.grants) { const so = btn('Sign out every AI site (' + c.grants + ')', 'ghost'); so.onclick = () => act('connectors/regenerate', { id: c.id, what: 'oauth' }, 'Every AI site is signed out: they sign in again to use it.'); more.append(so); }
    const name = btn('Rename'); name.onclick = () => { const n = prompt('A new name', c.name); if (n && n.trim() && n.trim() !== c.name) act('connectors/update', { id: c.id, name: n.trim() }, 'Renamed.'); };
    const del = btn('Delete', 'ghost danger', 'trash');
    del.onclick = () => { if (confirm('Delete "' + c.name + '"? Its addresses stop working' + (c.kind === 'server' ? ', and its container and workspace are deleted' : '') + '.')) { delete S.shown[c.id]; act('connectors/delete', { id: c.id }, 'Deleted.'); } };
    more.append(name, del);
    box.append(more, el('div', 'mcpNote', 'Used ' + ago(c.lastUsed) + ' · ' + (c.calls || 0) + ' calls' + (c.decidedBy ? ' · approved by ' + c.decidedBy : '')
      + (c.folder ? ' · works in ' + c.folder : '') + (c.jcodeVersion ? ' · Jcode PGM ' + c.jcodeVersion : '')));
    if (c.timing) box.append(el('div', 'mcpNote', timingText(c.timing)));
    box.append(toolSwitches(c));
    return box;
  }
  // where a call's time went (T-419): the last one, and the middle value of the last 50
  const ms = (n) => (n == null ? '?' : n >= 1000 ? (n / 1000).toFixed(1) + ' s' : n + ' ms');
  const kb = (n) => (n >= 1024 ? Math.round(n / 1024) + ' KB' : n + ' B');
  function timingText(t) {
    const part = (x) => [x.pc != null ? 'Jcode ' + ms(x.pc) : '', x.trip != null ? 'there and back ' + ms(x.trip) : '', x.wait ? 'waiting for the computer ' + ms(x.wait) : '', 'hub ' + ms(x.hub)].filter(Boolean).join(', ');
    const l = t.last || {}, m = t.median || {};
    return 'Last call' + (l.tool ? ' (' + l.tool + ')' : '') + ': ' + ms(l.total) + ' (' + part(l) + '; ' + kb(l.bytesIn || 0) + ' in, ' + kb(l.bytesOut || 0) + ' out)'
      + (t.n > 1 ? ' · typical of the last ' + t.n + ': ' + ms(m.total) + ' (' + part(m) + ')' : '');
  }
  // which of Jcode's tools the AI site may use: all of them unless switched off here (T-420)
  function toolSwitches(c) {
    const d = el('details', 'mcpTools'), off = new Set(c.toolsOff || []), tools = c.tools || [];
    // stays open across the page's refresh
    d.open = !!S.open[c.id]; d.ontoggle = () => { S.open[c.id] = d.open; };
    d.append(el('summary', '', 'Tools: ' + (tools.length ? (tools.length - tools.filter((t) => off.has(t.name)).length) + ' of ' + tools.length + ' on' : 'all of Jcode\'s') + (off.size ? ' · ' + off.size + ' switched off' : '')));
    if (!tools.length) { d.append(el('div', 'mcpNote', 'Its tools show here once an AI site has listed them. Every tool is on until you switch it off here.')); return d; }
    const grid = el('div', 'mcpToolGrid');
    for (const t of tools) {
      grid.append(toggle(t.name + (t.readOnly ? ' (read only)' : ''), !off.has(t.name), t.title || t.name, (on, i) => {
        const next = new Set(off); if (on) next.delete(t.name); else next.add(t.name);
        i.disabled = true;
        act('connectors/update', { id: c.id, toolsOff: [...next] }, t.name + (on ? ' is on.' : ' is off: the AI site no longer sees it.')).then(() => { i.disabled = false; });
      }));
    }
    d.append(grid);
    return d;
  }
  function help() {
    const h = el('div', 'mcpCard mcpHelp');
    h.append(el('b', '', 'Adding it to an AI site'));
    for (const t of [
      'Claude: Settings → Connectors → Add custom connector, paste the address, then approve it here when it asks.',
      'ChatGPT: Settings → Connectors (developer mode) → Create, paste the address, sign in.',
      'Gemini, Grok and others: wherever they let you add an MCP server by URL. One without OAuth takes the secret URL.',
      'On the server: Jcode PGM\'s tools (files, search, shell; web with Network on) in a container of its own, 2 CPUs and 4 GB, with a workspace that is kept. It sleeps after ' + ((S.d && S.d.limits.idleMinutes) || 30) + ' idle minutes and wakes on the next call.',
      'This computer: all of Jcode PGM\'s tools (files, search, shell, web, its memory and sessions, its own MCP servers …) in the folder you start "jcodepgm mcp run" in, with Jcode\'s own safety (a destructive command is refused). Keep it running, or run "jcodepgm mcp install" once so it starts with your computer. Switch off any tool under Tools.',
      'Both bring the team\'s rules as prompts.',
    ]) h.append(el('div', 'mcpNote', t));
    return h;
  }
  function wire() {
    if (S.wired) return; S.wired = true;
    const r = $('mcpRefresh'); if (r) r.onclick = () => refresh();
  }

  // ── an AI site's OAuth sign-in: the person says yes or no here ──
  async function authorize(id) {
    let p; try { p = await json('/api/mcp/oauth/pending?id=' + encodeURIComponent(id)); } catch (e) { alert(e.message); return; }
    const back = el('div', 'modal'), box = el('div', 'box'), bar = el('div', 'bar'), body = el('div', 'setBody');
    bar.append(el('span', '', 'Let an AI app use a connector?'));
    body.append(el('p', '', '"' + (p.client || 'An AI app') + '" asks to use ' + (p.connector ? 'this connector' : 'one of your connectors') + ' as ' + (me ? me.username : 'you') + '. It goes back to ' + (p.redirectHost || 'the app') + ' afterwards.'));
    const pick = el('select');
    for (const c of p.usable || []) { const o = el('option', '', c.name + ' · ' + (c.kind === 'pc' ? 'this computer' : 'on the server') + (c.scope === 'team' ? ' · team ' + (c.teamName || '') : '')); o.value = c.id; pick.append(o); }
    if (!(p.usable || []).length) body.append(el('div', 'mcpWarn', p.connector ? 'You may not use that connector (it is someone else\'s, or its OAuth sign-in is off).' : 'You have no connector with OAuth sign-in on. Make one on the MCP screen first.'));
    else body.append(pick);
    const row = el('div', 'row'), yes = btn('Allow', 'primary'), no = btn('Deny');
    yes.disabled = !(p.usable || []).length;
    const decide = async (approve) => {
      yes.disabled = no.disabled = true;
      try { const r = await post('/api/mcp/oauth/decide', { id, approve, connector: pick.value }); location.href = r.redirect; }
      catch (e) { alert(e.message); yes.disabled = no.disabled = false; }
    };
    yes.onclick = () => decide(true); no.onclick = () => decide(false);
    row.append(yes, no); body.append(row);
    box.append(bar, body); back.append(box); document.body.append(back);
  }
  // the page opened at /#mcp-authorize=<id> (after the sign-in, if it asked for one)
  function fromHash() {
    const m = /^#mcp-authorize=([0-9a-f]{16,64})$/.exec(location.hash); if (!m) return false;
    history.replaceState(history.state, '', location.pathname + location.search);
    authorize(m[1]);
    return true;
  }

  return {
    show() { wire(); refresh(); clearInterval(S.timer); S.timer = setInterval(() => { if ($('mcp').hidden) { clearInterval(S.timer); S.timer = null; return; } refresh(); }, 20000); },
    stop() { clearInterval(S.timer); S.timer = null; S.d = null; S.shown = {}; const f = $('mcpForm'); if (f) { f.textContent = ''; delete f.dataset.teams; } },
    authorize, fromHash, state: S,
  };
})();
