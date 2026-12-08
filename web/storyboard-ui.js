// The Storyboard screen (T-461): core.js + view.js + the storyboard plugin (kinds-storyboard.js) over the storyboard
// service (plans/storyboard-contract.md § 4). The same file runs in VibeRoller Work (the #story pane, service at
// /api/storyboard/, the page's api()) and standalone (web/storyboard.html, service at /api/, a Bearer token or nothing).
//   window.STORYBOARD = { mount(host, { base, token, api, ask, by, files, saveDelay, icon, aiChoices, toTask }), open(name), destroy(), client }
// The screen: a top bar (board picker + new board, a search with live hits that pan to the item, an Add split button with
// Break down, undo / redo, fit, the side panel toggle, help, a `by` chip), the canvas, a side panel (Properties / Files /
// Activity / AI). Every exec becomes commands for `board/apply` (debounced, batched into one patch, with `by`); a 409 reloads
// the board and says so softly; `board/watch` keeps it live (others' and the AI's edits appear with a brief highlight);
// an image dropped from the OS is written under .storyboard/assets/ and becomes an image item; double-click edits inline;
// Ctrl+K is the command palette; ? the keyboard help. All text goes in through textContent; nothing is assigned as HTML.
// The AI panel (5.93.0) is one continuing conversation per board: the service keeps it (`chat`, next to the board file) and
// `ask` gets the earlier turns; `aiChoices()` gives the picker's options ([{ value: 'provider|model' | '', label }], the
// same choices Work offers) and the choice is saved with the board's chat, so everyone on the board sees which AI it uses.
// `toTask({ title, body, board, id })` (when given) makes a board task of a card and answers { id }: the card keeps it.
// Who is here (5.94.0): the page tells the service what it has selected (`board/presence`, with its own `client` id) and
// the watch answers the others' selections, drawn as rings on their items and as avatars in the top bar.

(function (root) {
  'use strict';
  const core = () => root.VrEditorCore, View = () => root.VrEditorView, SB = () => root.VrKindsStoryboard;
  const h = (tag, attrs, kids) => { const e = document.createElement(tag); for (const k of Object.keys(attrs || {})) { const v = attrs[k]; if (k === 'text') e.textContent = v; else if (k === 'class') e.className = v; else if (k === 'html') throw new Error('no html'); else if (k === 'on') { for (const ev of Object.keys(v)) e.addEventListener(ev, v[ev]); } else if (k === 'nodrag') e.dataset.nodrag = ''; else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v); } for (const c of kids || []) if (c !== null && c !== undefined && c !== false) e.append(c); return e; };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const enc = encodeURIComponent;

  // ---- the client over the service (contract § 4). request(method, path, body) through the page's api() when given
  // (it signs out on 401 and waits out a hub restart), else fetch with a Bearer token. Errors are sentences with .status.
  function client(o) {
    o = o || {}; const base = String(o.base || '/api/').replace(/\/?$/, '/'), f = o.fetch || root.fetch;
    const raw = async (method, path, body) => {
      const init = { method, body: body === undefined ? undefined : JSON.stringify(body) };
      if (o.api) return o.api(base + path, init);
      init.headers = Object.assign({ 'Content-Type': 'application/json' }, o.token ? { Authorization: 'Bearer ' + o.token } : {});
      return f(base + path, init);
    };
    const request = async (method, path, body) => {
      const res = await raw(method, path, body), text = await res.text(); let data = null; try { data = text ? JSON.parse(text) : null; } catch { data = null; }
      if (res.status >= 200 && res.status < 300) return data || {};
      const e = new Error((data && (data.error || data.message)) || 'The storyboard service answered ' + res.status + '.'); e.status = res.status; e.data = data || {}; throw e;
    };
    return {
      base, request, raw,
      boards: () => request('GET', 'boards'),
      newBoard: (name, title) => request('POST', 'boards/new', { name, title }),
      deleteBoard: (name) => request('POST', 'boards/delete', { name }),
      renameBoard: (name, to) => request('POST', 'boards/rename', { name, to }),
      board: (name) => request('GET', 'board?name=' + enc(name)),
      apply: (name, etag, commands, by) => request('POST', 'board/apply', { name, etag, commands, by }),
      propose: (name, etag, commands, by) => request('POST', 'board/propose', { name, etag, commands, by }),
      accept: (name, etag, ids) => request('POST', 'board/accept', { name, etag, ids }),
      reject: (name, etag, ids) => request('POST', 'board/reject', { name, etag, ids }),
      watch: (name, etag, pv, client) => request('GET', 'board/watch?name=' + enc(name) + '&etag=' + enc(etag || '') + (pv !== undefined && pv !== null ? '&pv=' + enc(pv) : '') + (client ? '&client=' + enc(client) : '')),
      presence: (name, client, ids, gone) => request('POST', 'board/presence', Object.assign({ name, client, ids: ids || [] }, gone ? { gone: true } : {})),
      file: (path) => raw('GET', 'file?path=' + enc(path)),
      putFile: (path, text) => request('POST', 'file', { path, text }),
      putBinary: (path, base64) => request('POST', 'file', { path, base64 }),
      files: (q, limit) => request('GET', 'files?q=' + enc(q || '') + '&limit=' + (limit || 300)),
      breakdown: (name, etag, id, parts, by) => request('POST', 'breakdown', { name, etag, id, parts, by }),
      search: (name, q) => request('GET', 'search?name=' + enc(name) + '&q=' + enc(q)),
      outline: (name, ids) => request('GET', 'outline?name=' + enc(name) + (ids && ids.length ? '&ids=' + enc(ids.join(',')) : '')),
      exportWorkflow: (name, ids) => request('POST', 'export/workflow', { name, ids }),
      exportMarkdown: (name, id) => request('POST', 'export/markdown', { name, id }),
      chat: (name) => request('GET', 'chat?name=' + enc(name)),
      chatPost: (name, body) => request('POST', 'chat', Object.assign({ name }, body || {})),
    };
  }

  // ---- the commands that turn `before` into `after`: what the service gets for an undo, a redo, a paste or a merged
  // drag as much as for a plain edit (ids are ours, so both documents end the same; by / at are the service's to stamp)
  const same = (a, b) => core().canon(a) === core().canon(b);
  function commandsFor(before, after) {
    const C = core(), d = C.diffDocs(before, after), out = [];
    const bi = before.items || {}, ai = after.items || {}, bl = before.links || {}, al = after.links || {};
    const gone = new Set(d.items.removed), goneDeep = new Set(gone);
    for (const id of d.items.removed) { let p = bi[id].parent; while (p) { if (gone.has(p)) { goneDeep.delete(id); break; } p = bi[p] && bi[p].parent; } } // a child goes with its container
    for (const id of d.links.removed) { const l = bl[id]; if (!gone.has(l.from.item) && !gone.has(l.to.item)) out.push({ type: 'disconnect', id }); }
    if (goneDeep.size) out.push({ type: 'delete', ids: [...goneDeep] });
    const depth = (id) => { let n = 0, p = ai[id] && ai[id].parent; while (p && ai[p]) { n++; p = ai[p].parent; } return n; };
    for (const id of d.items.added.slice().sort((a, b) => depth(a) - depth(b))) {
      const it = ai[id], c = { type: 'add', kind: it.kind, id, x: it.x, y: it.y, w: it.w, h: it.h, snap: false };
      if (it.parent) c.parent = it.parent; if (it.props && Object.keys(it.props).length) c.props = C.clone(it.props);
      out.push(c); if (it.ghost) out.push({ type: 'setGhost', ids: [id], ghost: C.clone(it.ghost) });
    }
    for (const id of d.items.changed) {
      const a = bi[id], b = ai[id];
      if ((a.parent || null) !== (b.parent || null)) out.push({ type: 'attach', id, parent: b.parent || null });
      if (a.x !== b.x || a.y !== b.y || a.w !== b.w || a.h !== b.h || (a.parent || null) !== (b.parent || null)) out.push({ type: 'resize', id, x: b.x, y: b.y, w: b.w, h: b.h });
      const props = {}; let n = 0; const ap = a.props || {}, bp = b.props || {};
      for (const k of new Set([...Object.keys(ap), ...Object.keys(bp)])) if (!same(ap[k], bp[k])) { props[k] = bp[k] === undefined ? null : C.clone(bp[k]); n++; }
      if (n) out.push({ type: 'setProp', ids: [id], props });
      if (!same(a.ghost, b.ghost)) out.push(b.ghost ? { type: 'setGhost', ids: [id], ghost: C.clone(b.ghost) } : { type: 'accept', ids: [id] });
    }
    for (const id of d.links.added) { const l = al[id], c = { type: 'connect', id, from: l.from, to: l.to }; if (l.props && Object.keys(l.props).length) c.props = C.clone(l.props); out.push(c); if (l.ghost) out.push({ type: 'setGhost', ids: [id], ghost: C.clone(l.ghost) }); }
    for (const id of d.links.changed) {
      const a = bl[id], b = al[id], props = {}; let n = 0; const ap = a.props || {}, bp = b.props || {};
      for (const k of new Set([...Object.keys(ap), ...Object.keys(bp)])) if (!same(ap[k], bp[k])) { props[k] = bp[k] === undefined ? null : C.clone(bp[k]); n++; }
      if (n) out.push({ type: 'setLinkProp', ids: [id], props });
      if (!same(a.ghost, b.ghost)) out.push(b.ghost ? { type: 'setGhost', ids: [id], ghost: C.clone(b.ghost) } : { type: 'accept', ids: [id] });
    }
    return out;
  }

  // ---- the screen
  const KEYS = [['Double-click / Enter', 'edit the item'], ['Drag', 'move (into or out of a frame)'], ['Shift + click', 'select more'], ['Drag the blue dot', 'link to another item'], ['Right-click', 'the item\'s menu'],
    ['Wheel / Ctrl + wheel', 'pan / zoom'], ['Ctrl + K', 'command palette'], ['Ctrl + Z / Y', 'undo / redo'], ['Ctrl + C / V / D', 'copy / paste / duplicate'], ['Delete', 'remove'], ['N / S / F / O', 'new card / sticky / frame / outline'], ['T', 'a thread on the selected item'], ['/', 'search'], ['?', 'this help']];
  const KIND_ICON = { card: 'file', image: 'image', frame: 'board', thread: 'chat', reply: 'reply', sticky: 'edit', outline: 'tasks' };

  function mount(host, opts) {
    opts = opts || {};
    const C = core(), K = SB(), cl = client(opts), by = opts.by || 'you', saveDelay = opts.saveDelay === undefined ? 400 : opts.saveDelay;
    const icon = (name) => { if (opts.icon) return opts.icon(name); const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), u = document.createElementNS('http://www.w3.org/2000/svg', 'use'); s.setAttribute('class', 'ic'); s.setAttribute('aria-hidden', 'true'); u.setAttribute('href', '#i-' + name); s.appendChild(u); return s; };
    const S = { name: null, etag: null, synced: null, saving: null, again: false, dirty: false, timer: null, watchGen: 0, files: {}, cache: {}, urls: [], boards: [], chat: [], ai: {}, chatKept: null, pv: null, client: opts.client || ('p' + Math.random().toString(36).slice(2, 10)), others: [], presenceOn: true, busy: false, ask: opts.ask || null, now: opts.now || (() => Date.now()) };
    const reg = C.createRegistry(); K.install(reg);
    const ed = C.createEditor({ registry: reg, grid: 8, idPrefix: 'i', linkPrefix: 'l', rootLabel: 'Board', by, now: S.now });

    // -- the DOM
    const btn = (text, title, fn, cls, iconName) => { const b = h('button', { type: 'button', class: 'sb-btn' + (cls ? ' ' + cls : ''), title: title || text }); if (iconName) b.append(icon(iconName)); if (text) b.append(text); b.onclick = (e) => { e.stopPropagation(); fn(e); }; return b; };
    const boardSel = h('select', { class: 'sb-boards', 'aria-label': 'Board' }), searchIn = h('input', { type: 'search', placeholder: 'Search this board', 'aria-label': 'Search this board', autocomplete: 'off', spellcheck: 'false' }), hits = h('div', { class: 'sb-hits', role: 'listbox' }); hits.hidden = true;
    const hereEl = h('span', { class: 'sb-here', role: 'status', 'aria-label': 'Who else is on this board' }), stateEl = h('span', { class: 'sb-state', role: 'status' }), whoEl = h('span', { class: 'sb-who', title: 'Your changes are signed ' + by }, [avatar(by), K.who(by)]);
    const bUndo = btn('', 'Undo (Ctrl+Z)', () => ed.undo(), 'icon', 'back'), bRedo = btn('', 'Redo (Ctrl+Y)', () => ed.redo(), 'icon', 'refresh');
    const addMain = btn('Add card', 'Add a card at the middle of the screen (N)', () => addKind('card', true), 'primary', 'plus'), addMore = btn('▾', 'Add something else', (e) => kindMenu(e), 'primary');
    const breakBtn = btn('Break down', 'Break the selected card into parts (child cards linked by splits)', () => breakDown(), '', 'flow');
    const sideBtn = btn('', 'Show / hide the side panel', () => { side.hidden = !side.hidden; sideBtn.classList.toggle('on', !side.hidden); }, 'icon on', 'menu');
    const top = h('div', { class: 'sb-top' }, [
      h('span', { class: 'sb-brand' }, [icon('board'), 'Storyboard']), boardSel, btn('', 'New board', () => newBoard(), 'icon', 'plus'),
      h('div', { class: 'sb-search' }, [icon('search'), searchIn, hits]), h('span', { class: 'grow' }),
      h('span', { class: 'sb-split' }, [addMain, addMore]), breakBtn, bUndo, bRedo, btn('Fit', 'Show everything', () => view.fit()), sideBtn, btn('?', 'Keyboard help', () => help(), 'icon'), hereEl, stateEl, whoEl,
    ]);
    const canvasHost = h('div', { class: 'sb-canvas' }), empty = h('div', { class: 'sb-empty-state' }, [icon('board'), h('h3', { text: 'Start with a card or drop a file' }), h('p', { text: 'Cards hold ideas, files and links. Frames group them, threads discuss them, arrows connect them. Everything you and the AI do here is saved to the board\'s folder.' }),
      h('div', { class: 'sb-row' }, [btn('Add a card', '', () => addKind('card', true), 'primary', 'plus'), btn('Add a sticky', '', () => addKind('sticky', true), '', 'edit'), btn('Add a frame', '', () => addKind('frame', true), '', 'board')])]);
    const toast = h('div', { class: 'sb-toast', role: 'status' }); toast.hidden = true;
    const tabs = h('div', { class: 'sb-tabs', role: 'tablist' }), side = h('aside', { class: 'sb-side' }, [tabs]), panes = {};
    const main = h('div', { class: 'sb-main' }, [canvasHost, side]);
    const rootEl = h('div', { class: 'sb', tabindex: '-1' }, [top, main, toast]);
    host.appendChild(rootEl);
    function pane(id, title) { const p = h('div', { class: 'sb-pane', 'data-pane': id, role: 'tabpanel' }); p.hidden = true; panes[id] = p; side.appendChild(p); const b = h('button', { type: 'button', text: title, 'data-tab': id, role: 'tab' }); b.onclick = () => showPane(id); tabs.appendChild(b); return p; }
    function showPane(id) { for (const k of Object.keys(panes)) panes[k].hidden = k !== id; for (const b of tabs.children) b.classList.toggle('on', b.dataset.tab === id); if (id === 'files') drawFiles(); if (id === 'activity') drawActivity(); if (id === 'ai') drawChat(); if (id === 'props') drawProps(); }
    const propsPane = pane('props', 'Properties'), filesPane = pane('files', 'Files'), actPane = pane('activity', 'Activity'), aiPane = S.ask ? pane('ai', 'AI') : null;
    let view = null; // the canvas, mounted below
    function avatar(who) { const a = h('span', { class: 'sb-avatar', text: K.initials(who) }); a.setAttribute('style', '--sb-hue:' + K.hue(K.who(who))); return a; }
    const say = (text, bad) => { toast.textContent = text || ''; toast.className = 'sb-toast' + (bad ? ' bad' : ''); toast.hidden = !text; clearTimeout(say.t); if (text) say.t = setTimeout(() => { toast.hidden = true; }, bad ? 6000 : 3500); };
    const paintState = (t, cls) => { stateEl.textContent = t || ''; stateEl.className = 'sb-state' + (cls ? ' ' + cls : ''); };
    const run = (cmd, o) => { const r = ed.exec(cmd, o); if (!r.ok) say(r.error, true); return r; };

    // -- files: text and blob urls, cached; the kinds ask for them while they draw and get the answer on the next draw
    const fileEntry = (path, want) => {
      let c = S.cache[path]; if (c && (c.state !== 'ok' || c.want === want)) return c; if (c && c.want !== want) return c;
      c = S.cache[path] = { state: 'loading', want };
      (async () => {
        try { const res = await cl.file(path); if (!(res.status >= 200 && res.status < 300)) throw new Error('status ' + res.status); c.kind = res.headers && res.headers.get ? res.headers.get('x-sb-kind') : null;
          if (want === 'url') { const blob = await res.blob(); c.url = typeof URL !== 'undefined' && URL.createObjectURL ? URL.createObjectURL(blob) : null; if (c.url) S.urls.push(c.url); } else c.text = await res.text();
          c.state = 'ok'; } catch { c.state = 'bad'; }
        redraw();
      })();
      return c;
    };
    const fileText = (path) => { const c = fileEntry(path, 'text'); return c.state === 'ok' ? (c.text === undefined ? null : c.text) : c.state === 'bad' ? null : undefined; };
    const fileUrl = (path) => { const c = fileEntry(path, 'url'); return c.state === 'ok' ? c.url || null : null; };
    const forget = (path) => { delete S.cache[path]; };
    const md = root.MD && typeof root.MD.render === 'function' ? (el, text) => root.MD.render(el, text) : null;

    // -- the view
    const renderCtx = { by, now: S.now, md, fileText, fileUrl, icon, reply: (thread, text) => reply(thread, text), open: (it) => openItem(it), prompt: typeof root.prompt === 'function' ? (q, d) => root.prompt(q, d) : null };
    view = View().mount(canvasHost, { editor: ed, bar: false, palette: false, side: false, wheelPans: true, renderCtx, say: (t) => say(t, true),
      onEdit: (it) => editItem(it), contextMenu: (info) => menuFor(info), onAccept: (ids) => settle(ids, true), onReject: (ids) => settle(ids, false), onDragEnd: (ids) => dropIntoFrame(ids) });
    canvasHost.appendChild(empty);
    const redraw = () => { try { view.redraw(); } catch { /* while unmounting */ } };

    // -- saving: every change becomes commands, debounced into one apply; 409 reloads (and keeps the change on top when it fits)
    const schedule = () => { S.dirty = true; clearTimeout(S.timer); S.timer = setTimeout(flush, saveDelay); paintState('editing', 'busy'); };
    async function flush() {
      if (!S.name || !S.synced) return; if (S.saving) { S.again = true; return; }
      const after = ed.toJSON(), cmds = commandsFor(S.synced, after);
      if (!cmds.length) { S.dirty = false; paintState('saved'); return; }
      S.saving = (async () => {
        try {
          const r = await cl.apply(S.name, S.etag, cmds, by); S.etag = r.etag || S.etag; S.synced = after; S.dirty = false; paintState('saved');
          if (r.problems && r.problems.length) say(r.problems.map((p) => p.message || p).join('; '), true);
        } catch (e) {
          if (e.status === 409 && e.data && e.data.doc) { await takeServerDoc(e.data.doc, e.data.etag, cmds); say('Someone else changed the board; it was reloaded' + (S.kept ? ' and your change put on top.' : '.')); }
          else if (e.status === 400) { say('The board refused a change: ' + e.message, true); await reload(false); }
          else if (e.status === 404) { paintState('not saved', 'bad'); say('This hub has no storyboard service yet; your edits stay on screen only.', true); }
          else { paintState('not saved', 'bad'); say(e.message, true); }
        } finally { S.saving = null; if (S.again) { S.again = false; schedule(); } }
      })();
      return S.saving;
    }
    async function takeServerDoc(doc, etag, keep) {
      const selected = ed.selection(), before = ed.toJSON(); ed.load(doc); S.synced = C.clone(doc); if (etag) S.etag = etag; ed.select(selected); S.kept = false; S.dirty = false;
      if (keep && keep.length) { const r = ed.applyPatch(keep); S.kept = r.ok; if (r.ok) schedule(); else paintState('saved'); }
      const d = C.diffDocs(before, doc); view.highlight([...d.items.added, ...d.items.changed]); drawAll();
    }
    async function reload(highlight) {
      if (!S.name) return; try { const r = await cl.board(S.name); S.files = r.files || S.files; const before = ed.toJSON(); const selected = ed.selection(); ed.load(r.doc); S.synced = C.clone(r.doc); S.etag = r.etag; S.dirty = false; ed.select(selected); if (highlight) { const d = C.diffDocs(before, r.doc); view.highlight([...d.items.added, ...d.items.changed]); } drawAll(); paintState('saved'); } catch (e) { say(e.message, true); }
    }
    async function watchLoop() {
      const gen = ++S.watchGen;
      while (S.name && gen === S.watchGen) {
        try {
          const r = await cl.watch(S.name, S.etag, S.presenceOn ? S.pv : undefined, S.client); if (gen !== S.watchGen) return;
          if (r && Array.isArray(r.presence)) takePresence(r.presence, r.pv);
          if (r && r.changed && r.etag && r.etag !== S.etag) { while (S.saving || S.dirty) { await sleep(150); if (gen !== S.watchGen) return; } await reload(true); }
        }
        catch (e) { if (e.status === 404) return; await sleep(3000); }
      }
    }

    // -- boards
    async function listBoards() {
      try { const r = await cl.boards(); S.boards = r.boards || []; S.folder = r.folder || ''; } catch (e) { S.boards = []; if (e.status === 404) say('This hub has no storyboard service yet.', true); }
      boardSel.textContent = ''; for (const b of S.boards) boardSel.append(h('option', { value: b.name, text: (b.title || b.name) + (b.items !== undefined ? ' · ' + b.items : '') }));
      if (!S.boards.length) boardSel.append(h('option', { value: '', text: 'No boards yet' }));
      if (S.name) boardSel.value = S.name;
    }
    boardSel.onchange = () => { if (boardSel.value) open(boardSel.value); };
    async function newBoard() {
      const title = await askText('New board', 'A title for the board', 'Ideas'); if (title === null) return;
      const name = String(title).toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40) || 'board';
      try { const r = await cl.newBoard(name, title); await listBoards(); await open(r.name || name); say('Board "' + title + '" made.'); } catch (e) { say(e.message, true); }
    }
    async function open(name) {
      S.watchGen++; if (S.name && S.presenceOn) { const old = S.name; cl.presence(old, S.client, [], true).catch(() => {}); } S.name = null; S.others = []; S.pv = null; drawHere();
      let r; try { r = await cl.board(name); } catch (e) { say(e.message, true); paintState('not open', 'bad'); return false; }
      S.name = name; S.etag = r.etag; S.files = r.files || {}; ed.load(r.doc); S.synced = C.clone(r.doc); S.dirty = false; boardSel.value = name;
      const meta = ed.meta('storyboard') || {}; if (meta.view && typeof meta.view.zoom === 'number') ed.setView({ zoom: meta.view.zoom, pan: { x: meta.view.x || 0, y: meta.view.y || 0 } }); else view.fit();
      S.chat = []; S.ai = {}; S.chatKept = null;
      drawAll(); paintState('saved'); watchLoop(); loadChat(name); sayPresence(); return true;
    }
    // -- who is here (5.94.0): this page says what it has selected (debounced; an older service has no route: then never
    // again), the watch brings the others' selections, drawn as rings on the canvas and as chips in the top bar
    function sayPresence() {
      if (!S.name || !S.presenceOn) return; const name = S.name;
      clearTimeout(sayPresence.t); sayPresence.t = setTimeout(async () => {
        if (S.name !== name) return;
        try { const r = await cl.presence(name, S.client, ed.selection()); if (S.name === name && r && Array.isArray(r.presence)) takePresence(r.presence, r.pv); }
        catch (e) { if (e.status === 404) S.presenceOn = false; }
      }, 250);
    }
    function takePresence(list, pv) {
      if (pv !== undefined && pv !== null) S.pv = pv;
      S.others = list.filter((p) => p && p.by);
      view.setPresence(S.others.map((p) => ({ by: p.by, ids: p.ids || [] })));
      drawHere();
    }
    function drawHere() {
      hereEl.textContent = ''; const seen = new Map();
      for (const p of S.others) { const k = K.who(p.by); const e = seen.get(k) || { by: p.by, n: 0, ids: [] }; e.n++; e.ids.push(...(p.ids || [])); seen.set(k, e); }
      for (const e of seen.values()) { const a = avatar(e.by); const names = e.ids.map((id) => ed.item(id)).filter(Boolean).map((it) => K.titleOf(it) || it.kind).slice(0, 3); a.setAttribute('title', K.who(e.by) + ' is here' + (e.n > 1 ? ' (' + e.n + ' pages)' : '') + (names.length ? ', looking at ' + names.join(', ') : '')); hereEl.append(a); }
      hereEl.hidden = !seen.size;
    }
    // the board's conversation with the AI so far (the service keeps it next to the board; an older service has none: 404,
    // the chat then lives on screen only)
    async function loadChat(name) {
      try { const r = await cl.chat(name); if (S.name !== name) return; S.chat = Array.isArray(r.messages) ? r.messages.slice() : []; S.ai = r.ai && typeof r.ai === 'object' ? r.ai : {}; S.chatKept = true; }
      catch (e) { if (S.name !== name) return; S.chatKept = false; }
      drawChat();
    }

    // -- adding, linking, threads, frames, proposals
    const centre = () => { const r = view.svg.getBoundingClientRect(), v = ed.viewState(); return { x: Math.round(((r.width || 800) / 2 - v.pan.x) / v.zoom), y: Math.round(((r.height || 600) / 2 - v.pan.y) / v.zoom) }; };
    function addKind(kind, edit, at, props) {
      const k = reg.kind(kind); if (!k) return null; const size = typeof k.size === 'function' ? k.size(props || {}) : k.size, p = at || centre();
      const r = run({ type: 'add', kind, x: p.x - (at ? 0 : size[0] / 2), y: p.y - (at ? 0 : size[1] / 2), props: props || {} }); if (!r.ok) return null;
      ed.select([r.id]); if (edit && kind !== 'frame' && kind !== 'image') editItem(ed.item(r.id)); return r.id;
    }
    function kindMenu(e) {
      const info = { x: e.clientX, y: e.clientY };
      palette([...K.KINDS.filter((k) => k.palette !== false).map((k) => ({ label: 'Add ' + k.title.toLowerCase(), icon: KIND_ICON[k.id], action: () => addKind(k.id, true) }))], 'Add');
    }
    function reply(thread, text) {
      const n = K.repliesOf(ed, thread.id).length;
      const r = ed.applyPatch([{ type: 'add', kind: 'reply', parent: thread.id, x: 0, y: 0, props: { text, order: n + 1 } }, { type: 'resize', id: thread.id, h: Math.max(thread.h, K.threadHeight(n + 1)) }]);
      if (!r.ok) say(r.error, true);
    }
    function startThread(id) { const it = ed.item(id); if (!it) return; const a = ed.abs(it); const r = run({ type: 'add', kind: 'thread', x: a.x + it.w + 48, y: a.y, parent: ed.levelOf(it), props: { about: id, title: 'About ' + (K.titleOf(it) || it.kind) } }); if (r.ok) ed.select([r.id]); }
    function dropIntoFrame(ids) { // after a drag: an item whose centre now lies in a frame joins it; one outside its frame leaves it
      const patch = [];
      for (const id of ids) {
        const it = ed.item(id); if (!it) continue; const a = ed.abs(it), cx = a.x + it.w / 2, cy = a.y + it.h / 2;
        const frames = ed.shown().filter((f) => f.kind === 'frame' && f.id !== id && !ed.descendants(id).includes(f.id) && !ids.includes(f.id)).map((f) => Object.assign({ f }, ed.abs(f))).filter((o) => cx >= o.x && cy >= o.y && cx <= o.x + o.f.w && cy <= o.y + o.f.h);
        const target = frames.length ? frames[frames.length - 1].f.id : null;
        if (it.kind === 'reply') continue; if ((it.parent || null) !== target && (target || (it.parent && ed.item(it.parent) && ed.item(it.parent).kind === 'frame'))) patch.push({ type: 'attach', id, parent: target });
      }
      if (patch.length) { const r = ed.applyPatch(patch); if (!r.ok) say(r.error, true); }
    }
    const ghostIds = () => [...Object.values(ed.doc.items).filter((i) => i.ghost).map((i) => i.id), ...Object.values(ed.doc.links).filter((l) => l.ghost).map((l) => l.id)];
    // accept keeps a proposal (the marks go); reject puts a changed item back to what it was and deletes a proposed addition
    function settle(ids, accept) {
      ids = (ids || []).filter((id) => { const o = ed.item(id) || ed.link(id); return o && o.ghost; }); if (!ids.length) return;
      const r = run({ type: accept ? 'accept' : 'reject', ids }); if (r.ok) say(ids.length === 1 ? (accept ? 'Accepted.' : 'Rejected.') : ids.length + (accept ? ' proposals accepted.' : ' proposals rejected.'));
      drawChat();
    }
    // the AI's answer lands as proposals, one undo step: what it adds is a ghost; what it changes is a ghost that remembers
    // how the item was (ghost.was), so a reject puts it back
    function proposeLocal(cmds, who) {
      const before = ed.toJSON(), trial = ed.proposePatch(cmds); if (!trial.ok) return trial; trial.reject();
      const d = C.diffDocs(before, trial.preview), at = S.now(), marks = [];
      const added = [...d.items.added, ...d.links.added]; if (added.length) marks.push({ type: 'setGhost', ids: added, ghost: { by: who, at } });
      for (const id of d.items.changed) marks.push({ type: 'setGhost', ids: [id], ghost: { by: who, at, was: before.items[id] } });
      for (const id of d.links.changed) marks.push({ type: 'setGhost', ids: [id], ghost: { by: who, at, was: before.links[id] } });
      const r = ed.applyPatch(cmds.concat(marks)); if (r.ok) view.highlight(d.items.changed);
      return r;
    }
    async function breakDown() {
      const ids = ed.selection().filter((id) => ed.item(id) && ed.item(id).kind === 'card'); if (ids.length !== 1) return say('Select one card to break down.', true);
      const text = await askText('Break down "' + (K.titleOf(ed.item(ids[0])) || 'this card') + '"', 'One part per line (a title, then optional text after a colon)', '', true); if (text === null) return;
      const parts = String(text).split('\n').map((l) => l.trim()).filter(Boolean).map((l) => { const i = l.indexOf(':'); return i > 0 ? { title: l.slice(0, i).trim(), text: l.slice(i + 1).trim() } : { title: l }; }); if (!parts.length) return;
      await flush();
      try { const r = await cl.breakdown(S.name, S.etag, ids[0], parts, by); S.etag = r.etag || S.etag; await reload(true); say(parts.length + ' parts added under the card.'); return; } catch (e) { if (e.status !== 404) return say(e.message, true); }
      // no service for it (an older hub): the same thing here, laid out under the parent
      const p = ed.item(ids[0]), a = ed.abs(p), w = 220, gap = 24, total = parts.length * w + (parts.length - 1) * gap, patch = [];
      parts.forEach((part, i) => { const id = 'i' + (ed.doc.seq + 1 + i); patch.push({ type: 'add', kind: 'card', id, x: a.x + p.w / 2 - total / 2 + i * (w + gap) - (ed.abs(p).x - p.x), y: p.y + p.h + 80, w, h: 140, parent: p.parent || null, props: Object.assign({ title: part.title, status: 'idea' }, part.text ? { text: part.text } : {}) }); patch.push({ type: 'connect', from: { item: p.id, port: 'out' }, to: { item: id, port: 'in' }, props: { kind: 'splits' } }); });
      const r = ed.applyPatch(patch); if (!r.ok) say(r.error, true); else say(parts.length + ' parts added under the card.');
    }
    async function openItem(it) {
      const p = it.props || {}; if (p.url && !p.file) { if (typeof root.open === 'function' && /^https?:/i.test(p.url)) root.open(p.url, '_blank', 'noopener'); return; }
      if (p.file) { showPane('files'); if (side.hidden) { side.hidden = false; sideBtn.classList.add('on'); } showFile(p.file); }
    }

    // -- the right-click menu
    function menuFor(info) {
      const out = [], it = info.item && ed.item(info.item), lk = info.link && ed.link(info.link), sel = ed.selection();
      if (lk) {
        for (const k of K.LINK_KINDS) out.push({ label: ((lk.props && lk.props.kind) || 'flow') === k ? '● ' + k : '○ ' + k, action: () => run({ type: 'setLinkProp', ids: [lk.id], key: 'kind', value: k }) });
        out.push({ sep: true }, { label: 'Label…', action: async () => { const t = await askText('Label', 'A few words on this link', (lk.props && lk.props.label) || ''); if (t !== null) run({ type: 'setLinkProp', ids: [lk.id], key: 'label', value: t }); } });
        if (lk.ghost) out.push({ label: 'Accept proposal', action: () => settle([lk.id], true) }, { label: 'Reject proposal', action: () => settle([lk.id], false), danger: true });
        out.push({ sep: true }, { label: 'Remove link', action: () => run({ type: 'disconnect', id: lk.id }), danger: true });
        return out;
      }
      if (it) {
        out.push({ label: 'Edit…', action: () => editItem(it) });
        if (it.kind === 'card') { for (const s of K.STATUS) out.push({ label: ((it.props || {}).status === s ? '● ' : '○ ') + s, action: () => run({ type: 'setProp', ids: sel.length ? sel : [it.id], key: 'status', value: s }) }); out.push({ label: (it.props || {}).pinned ? 'Unpin' : 'Pin', action: () => run({ type: 'setProp', ids: [it.id], key: 'pinned', value: !(it.props || {}).pinned }) }, { label: 'Break down…', action: () => { ed.select([it.id]); breakDown(); } }); }
        if (it.kind === 'sticky') for (const c of K.NOTE_COLORS) out.push({ label: ((it.props || {}).color === c ? '● ' : '○ ') + c, action: () => run({ type: 'setProp', ids: [it.id], key: 'color', value: c }) });
        if (it.kind === 'frame') { for (const c of K.COLORS) out.push({ label: ((it.props || {}).color === c ? '● ' : '○ ') + c, action: () => run({ type: 'setProp', ids: [it.id], key: 'color', value: c }) }); out.push({ label: 'Export as markdown', action: () => exportIt('markdown', it.id) }); }
        if (it.kind === 'card') {
          out.push({ sep: true });
          if (!(it.props || {}).file && !(it.props || {}).url) out.push({ label: 'Save as a file…', action: () => saveAsFile(it.id) }); // a board-only note becomes a file of the folder
          if (opts.toTask) out.push({ label: (it.props || {}).task ? 'Board task ' + it.props.task : 'Make a board task', action: () => toTask(it.id), disabled: !!(it.props || {}).task });
        }
        out.push({ sep: true }, { label: 'Start a thread', action: () => startThread(it.id) }, { label: 'Duplicate', action: () => ed.duplicate(sel.length ? sel : [it.id]) });
        if (it.parent && ed.item(it.parent)) out.push({ label: 'Take out of ' + (ed.item(it.parent).kind === 'thread' ? 'the thread' : 'the frame'), action: () => run({ type: 'attach', id: it.id, parent: ed.item(it.parent).parent || null }) });
        if (sel.length > 1) out.push({ label: 'Export selection as a workflow', action: () => exportIt('workflow', sel) });
        if (it.ghost) out.push({ sep: true }, { label: 'Accept proposal', action: () => settle([it.id], true) }, { label: 'Reject proposal', action: () => settle([it.id], false), danger: true });
        out.push({ sep: true }, { label: 'Delete', action: () => run({ type: 'delete', ids: sel.length ? sel : [it.id] }), danger: true });
        return out;
      }
      for (const k of K.KINDS.filter((x) => x.palette !== false)) out.push({ label: 'Add ' + k.title.toLowerCase() + ' here', action: () => addKind(k.id, k.id === 'card' || k.id === 'sticky', info.world) });
      out.push({ sep: true }, { label: 'Paste', action: () => { const c = ed.copy(); if (c && c.items.length) ed.paste(c, { dx: 24, dy: 24 }); }, disabled: !ed.selection().length }, { label: 'Fit everything', action: () => view.fit() });
      if (ghostIds().length) out.push({ sep: true }, { label: 'Accept all proposals', action: () => settle(ghostIds(), true) }, { label: 'Reject all proposals', action: () => settle(ghostIds(), false), danger: true });
      return out;
    }
    // a board-only note is promoted to a file of the folder (5.93.0): the text goes into the file, the card points at it
    async function saveAsFile(id) {
      const it = ed.item(id); if (!it || it.kind !== 'card') return; const p = it.props || {};
      const slug = String(p.title || 'note').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 60) || 'note';
      const path = await askText('Save as a file', 'A path in the folder (markdown)', 'notes/' + slug + '.md'); if (path === null) return;
      const rel = String(path).trim().replace(/^\/+/, ''); if (!rel) return;
      const text = (p.title ? '# ' + p.title + '\n\n' : '') + (p.text || '');
      try { await cl.putFile(rel, text); forget(rel); S.files[rel] = { kind: K.fileKind(rel), size: text.length, mtime: S.now() }; }
      catch (e) { return say(e.message, true); }
      const r = run({ type: 'setProp', ids: [id], props: { file: rel, text: null } }); if (r.ok) say(K.baseName(rel) + ' written; the card shows the file now.');
    }
    // a card becomes a board task (the page makes it: toTask answers { id }); the card keeps the task's id
    async function toTask(id) {
      const it = ed.item(id); if (!it || !opts.toTask) return; const p = it.props || {};
      if (p.task) return say('This card is board task ' + p.task + ' already.');
      const title = K.titleOf(it) || 'Storyboard card'; const body = (p.text || '') + (p.file ? '\n\nFile: ' + p.file : '') + '\n\n_From the storyboard ' + (S.name || '') + ', card ' + id + '._';
      try { const r = await opts.toTask({ title, body: body.trim(), board: S.name, id }); if (r && r.id) { run({ type: 'setProp', ids: [id], key: 'task', value: String(r.id) }); say('Board task ' + r.id + ' made.'); } else if (r !== null) say('No task came back.', true); }
      catch (e) { say('The task was not made: ' + e.message, true); }
    }
    async function exportIt(what, ids) {
      await flush();
      try { const r = what === 'markdown' ? await cl.exportMarkdown(S.name, ids) : await cl.exportWorkflow(S.name, ids); const text = what === 'markdown' ? r.text : JSON.stringify(r.doc, null, 2); await showText(what === 'markdown' ? 'Markdown' : 'Workflow document', text); }
      catch (e) { say(e.status === 404 ? 'This hub cannot export yet.' : e.message, true); }
    }

    // -- the side panel: Properties, Files, Activity, AI
    function drawProps() {
      const P = propsPane; P.textContent = ''; const ids = ed.selection(), lk = view.selectedLink && view.selectedLink();
      if (lk && ed.link(lk)) {
        const l = ed.link(lk); P.append(h('h4', { text: 'Link' }));
        const kindSel = h('select', { 'aria-label': 'Link kind' }); for (const k of K.LINK_KINDS) kindSel.append(h('option', { value: k, text: k })); kindSel.value = (l.props && l.props.kind) || 'flow'; kindSel.onchange = () => run({ type: 'setLinkProp', ids: [lk], key: 'kind', value: kindSel.value });
        const label = h('input', { type: 'text', maxlength: '80', placeholder: 'Label' }); label.value = (l.props && l.props.label) || ''; label.onchange = () => run({ type: 'setLinkProp', ids: [lk], key: 'label', value: label.value });
        P.append(h('label', {}, ['Kind', kindSel]), h('label', {}, ['Label', label]), h('p', { class: 'sb-hint', text: l.from.item + ' → ' + l.to.item + '. Delete removes the link.' })); return;
      }
      if (!ids.length) { P.append(h('h4', { text: S.name ? 'Board' : 'No board' }), h('p', { class: 'sb-hint', text: S.name ? 'Nothing selected. Click an item, shift-click for more, drag a box around several, or right-click the canvas to add.' : 'Pick a board above, or make a new one.' })); const n = ghostIds().length; if (n) P.append(ghostBar(n)); if (S.name) P.append(h('p', { class: 'sb-hint', text: 'The board is .storyboard/' + S.name + '.board.json in the folder; every change is saved there as ' + K.who(by) + '.' })); return; }
      const fields = ed.propertySpec(ids), first = ed.item(ids[0]), k = ed.kindOf(first);
      P.append(h('h4', { text: ids.length > 1 ? ids.length + ' items' : (k && k.title) || first.kind }));
      if (ids.length === 1) P.append(h('p', { class: 'sb-hint', text: 'id ' + first.id + (first.by ? ' · by ' + K.who(first.by) : '') + (first.at ? ' · ' + K.ago(first.at, S.now()) : '') + (first.ghost ? ' · proposed by ' + K.who(first.ghost.by) : '') }));
      if (!fields.length) P.append(h('p', { class: 'sb-hint', text: ids.length > 1 ? 'Select items of one kind to edit them together.' : 'No properties.' }));
      for (const f of fields) {
        if (f.key === 'items' || f.key === 'order' || f.key === 'about') continue; // edited inline, or set by the view
        const err = h('div', { class: 'err' }); let inp;
        if (f.enum) { inp = h('select'); if (f.mixed || !f.required) inp.append(h('option', { value: '', text: f.mixed ? '(mixed)' : '' })); for (const e of f.enum) inp.append(h('option', { value: String(e), text: String(e) })); inp.value = f.mixed || f.value === undefined ? '' : String(f.value); }
        else if (f.type === 'boolean') { inp = h('input', { type: 'checkbox' }); inp.checked = f.value === true; }
        else if (f.type === 'array') { inp = h('input', { type: 'text', placeholder: f.mixed ? '(mixed)' : 'comma separated' }); inp.value = f.mixed ? '' : (f.value || []).map(String).join(', '); }
        else if (f.key === 'text' || (f.schema.maxLength || 0) > 300) { inp = h('textarea', { rows: '4' }); inp.value = f.mixed ? '' : f.value === undefined ? '' : String(f.value); if (f.mixed) inp.placeholder = '(mixed)'; }
        else { inp = h('input', { type: 'text' }); inp.value = f.mixed ? '' : f.value === undefined ? '' : String(f.value); if (f.mixed) inp.placeholder = '(mixed)'; }
        inp.onchange = () => {
          let v; if (f.type === 'boolean') v = inp.checked; else if (f.type === 'array') v = inp.value.split(',').map((x) => x.trim()).filter(Boolean); else v = inp.value;
          const r = ed.exec({ type: 'setProp', ids, key: f.key, value: v }); err.textContent = r.ok ? '' : r.error; inp.classList.toggle('bad', !r.ok);
        };
        P.append(h('label', {}, [f.title + (f.required ? ' *' : ''), inp]), err);
      }
      if (ids.length === 1 && first.ghost) P.append(h('div', { class: 'sb-row' }, [btn('Accept', 'Keep this proposal', () => settle([first.id], true), 'primary', 'check'), btn('Reject', 'Drop this proposal', () => settle([first.id], false), '', 'close')]));
      if (ids.length === 1) P.append(h('div', { class: 'sb-row' }, [btn('Edit…', 'Edit the title and text (double-click does the same)', () => editItem(first), '', 'edit'), btn('Thread', 'Start a thread about this item (T)', () => startThread(first.id), '', 'chat')]));
    }
    const ghostBar = (n) => h('div', { class: 'sb-ghostbar' }, [icon('sparkle'), h('span', { text: n + (n === 1 ? ' proposal waits' : ' proposals wait') }), h('span', { class: 'grow' }), btn('Accept all', '', () => settle(ghostIds(), true), 'primary'), btn('Reject all', '', () => settle(ghostIds(), false))]);
    let fileQ = '', fileViewer = null;
    async function drawFiles() {
      const P = filesPane; P.textContent = '';
      const q = h('input', { type: 'search', placeholder: 'Search the folder\'s files', 'aria-label': 'Search files' }); q.value = fileQ;
      const head = h('h4', { text: 'Files' + (S.folder ? ' · ' + (String(S.folder).replace(/[\\/]+$/, '').split(/[\\/]/).pop() || S.folder) : ''), title: S.folder || null });
      P.append(head, q, h('p', { class: 'sb-hint', text: 'Click to look at a file; drag one onto the board to make a card (or an image).' }));
      const list = h('div', { class: 'sb-filelist' }); P.append(list); if (fileViewer) P.append(fileViewer);
      let files = Object.keys(S.files || {}).map((p) => Object.assign({ path: p }, S.files[p]));
      if (fileQ.trim() || !files.length) { try { const r = await cl.files(fileQ.trim(), 300); files = r.files || files; } catch { /* the board's own list */ } }
      const words = fileQ.toLowerCase().split(/\s+/).filter(Boolean); files = files.filter((f) => words.every((w) => f.path.toLowerCase().includes(w))).sort((a, b) => a.path.localeCompare(b.path)).slice(0, 300);
      if (!files.length) list.append(h('p', { class: 'sb-hint', text: words.length ? 'No file matches.' : 'No files in this folder yet. Drop one on the board to add it.' }));
      for (const f of files) {
        const kind = f.kind || K.fileKind(f.path), row = h('button', { type: 'button', class: 'sb-file-row' + (f.missing ? ' missing' : ''), draggable: 'true', title: f.missing ? f.path + ' is named on the board but not in the folder' : f.path }, [icon(f.missing ? 'warn' : kind === 'image' ? 'image' : kind === 'code' ? 'code' : 'file'), h('span', { text: f.path }), h('small', { text: f.missing ? 'missing' : f.size !== undefined ? sizeOf(f.size) : kind })]);
        row.onclick = () => showFile(f.path); row.ondragstart = (e) => { e.dataTransfer.setData('text/plain', 'sb-file:' + f.path); e.dataTransfer.effectAllowed = 'copy'; };
        row.ondblclick = () => addFile(f.path, centre()); list.append(row);
      }
      q.oninput = () => { fileQ = q.value; clearTimeout(drawFiles.t); drawFiles.t = setTimeout(drawFiles, 200); };
    }
    const sizeOf = (n) => (n < 1024 ? n + ' B' : n < 1048576 ? Math.round(n / 1024) + ' KB' : Math.round(n / 104857.6) / 10 + ' MB');
    function showFile(path) {
      const kind = K.fileKind(path), box = h('div', { class: 'sb-fileview' }, [h('div', { class: 'sb-row' }, [h('b', { text: K.baseName(path) }), h('span', { class: 'grow' }), btn('Add to board', '', () => addFile(path, centre()), 'primary', 'plus'), btn('', 'Close', () => { fileViewer = null; drawFiles(); }, 'icon', 'close')]), h('p', { class: 'sb-hint', text: path })]);
      fileViewer = box; drawFiles();
      if (kind === 'image') { const url = fileUrl(path); if (url) { const img = h('img'); img.src = url; img.alt = path; box.append(img); } else box.append(h('p', { class: 'sb-hint', text: 'Loading…' })); return; }
      if (kind === 'pdf' || kind === 'other') { box.append(h('p', { class: 'sb-hint', text: 'This file is shown as a chip on the board.' })); return; }
      const t = fileText(path); if (t === undefined) box.append(h('p', { class: 'sb-hint', text: 'Loading…' })); else if (t === null) box.append(h('p', { class: 'sb-hint', text: 'The file could not be read.' })); else if (kind === 'markdown' && md) { const d = h('div', { class: 'sb-md' }); md(d, t); box.append(d); } else box.append(h('pre', { text: t.slice(0, 20000) }));
    }
    function addFile(path, at) { const kind = K.fileKind(path); const id = addKind(kind === 'image' ? 'image' : 'card', false, at, kind === 'image' ? { file: path } : { file: path, title: K.baseName(path).replace(/\.[a-z0-9]+$/i, '') }); if (id) say(K.baseName(path) + ' added.'); return id; }
    function drawActivity() {
      const P = actPane; P.textContent = ''; const rows = K.activity(ed.toJSON());
      P.append(h('h4', { text: 'Activity' })); if (!rows.length) P.append(h('p', { class: 'sb-hint', text: 'Nothing has been changed on this board yet.' }));
      for (const r of rows.slice(0, 200)) { const row = h('div', { class: 'sb-act', role: 'button', tabindex: '0' }, [avatar(r.by), h('b', { text: K.who(r.by) + (r.ghost ? ' proposed ' : ' changed ') + (r.what === 'link' ? 'a ' + r.kind + ' link' : 'the ' + r.kind + ' "' + (r.title || r.id) + '"') }), h('small', { text: K.ago(r.at, S.now()) + ' · ' + r.id })]); row.onclick = () => { if (r.what === 'item') { ed.select([r.id]); view.panTo(r.id); } }; P.append(row); }
    }
    // which AI answers on this board: '' = the person's default (what Work uses), else 'provider|model' from aiChoices()
    const aiValue = () => (S.ai && (S.ai.provider || S.ai.model) ? (S.ai.provider || '') + '|' + (S.ai.model || '') : '');
    const aiParts = (v) => { const i = String(v || '').indexOf('|'); return i < 0 ? { provider: '', model: String(v || '') } : { provider: String(v).slice(0, i), model: String(v).slice(i + 1) }; };
    function drawChat() {
      if (!aiPane) return; const P = aiPane; P.textContent = '';
      const log = h('div', { class: 'sb-chatlog' }), ta = h('textarea', { placeholder: 'Ask about the board, or ask for cards, links, a breakdown… New items come as proposals you accept.', 'aria-label': 'Message to the AI' }), n = ghostIds().length;
      // the picker: the same choices as Work's model picker (the page gives them); the choice is the board's, kept with its chat
      let pick = null;
      const choices = typeof opts.aiChoices === 'function' ? (opts.aiChoices() || []) : [];
      if (choices.length) {
        const sel = h('select', { 'aria-label': 'Which AI answers on this board', title: 'Which AI answers on this board (saved with the board, for everyone on it)' });
        sel.append(h('option', { value: '', text: 'Default (what Work uses)' }));
        for (const c of choices) if (c && c.value) { const o = h('option', { value: c.value, text: c.label || c.value }); if (c.disabled) o.disabled = true; sel.append(o); }
        sel.value = aiValue(); if (sel.selectedIndex < 0) { const cur = aiValue(); sel.append(h('option', { value: cur, text: cur.replace('|', ' · ') + ' (not yours)' })); sel.value = cur; }
        sel.onchange = async () => { const p = sel.value ? aiParts(sel.value) : {}; S.ai = p; if (S.name && S.chatKept !== false) { try { const r = await cl.chatPost(S.name, { ai: sel.value ? p : null }); if (r && r.ai) S.ai = r.ai; } catch (e) { say('The choice was not saved: ' + e.message, true); } } say(sel.value ? 'This board asks ' + (((sel.options && sel.options[sel.selectedIndex]) || {}).text || sel.value) + '.' : 'This board asks your default AI.'); };
        pick = h('div', { class: 'sb-ai-pick' }, [icon('sparkle'), sel]);
      }
      if (!S.chat.length) log.append(h('p', { class: 'sb-hint', text: 'The AI reads this board (and your selection) and answers here. What it adds appears dashed until you accept it.' + (S.chatKept === false ? ' This conversation is kept on screen only.' : ' The conversation is kept with the board, for everyone on it.') }));
      for (const m of S.chat) {
        const d = h('div', { class: 'sb-msg' + (m.who === 'me' ? ' me' : '') }, [h('small', { text: (m.who === 'me' ? K.who(m.by || by) : m.by ? K.who(m.by) + ' (AI)' : 'AI') + (m.at ? ' · ' + K.ago(m.at, S.now()) : '') }), m.text || (m.error ? 'Could not ask: ' + m.error : '')]);
        const added = m.added !== undefined ? m.added : m.proposed;
        if (added || m.refused) d.append(h('span', { class: 'sb-meta', text: (added ? added + (added === 1 ? ' proposal' : ' proposals') : '') + (m.refused ? (added ? ' · ' : '') + 'refused: ' + m.refused : '') }));
        log.append(d);
      }
      if (S.busy) log.append(h('p', { class: 'sb-hint', text: 'Thinking…' }));
      const send = async () => { const t = String(ta.value || '').trim(); if (!t || S.busy) return; ta.value = ''; await askAi(t); };
      ta.onkeydown = (e) => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send(); } };
      const bar = ghostBar(n); bar.hidden = !n;
      const clear = btn('', 'Forget this conversation (the board stays)', async () => { if (!S.name) return; S.chat = []; if (S.chatKept !== false) { try { await cl.chatPost(S.name, { clear: true }); } catch (e) { say(e.message, true); } } drawChat(); }, 'icon', 'close'); clear.disabled = !S.chat.length || S.busy;
      P.append(h('div', { class: 'sb-chat' }, [pick, log, bar, ta, h('div', { class: 'sb-row' }, [btn('Send', 'Enter sends, Shift+Enter makes a new line', send, 'primary', 'send'), h('span', { class: 'sb-hint', text: 'Answers are signed by the AI.' }), h('span', { class: 'grow' }), clear])]));
      log.scrollTop = 1e9;
    }
    async function askAi(message) {
      const mine = { who: 'me', text: message, by, at: S.now() }; S.chat.push(mine); S.busy = true; drawChat(); await flush();
      const name = S.name;
      try {
        const q = { name, doc: ed.toJSON(), selection: ed.selection(), message }; const p = aiValue() ? aiParts(aiValue()) : null; if (p) { q.provider = p.provider; q.model = p.model; }
        const a = await S.ask(q) || {};
        if (S.name !== name) return;
        const m = { who: 'ai', text: a.text || '', by: a.by || 'ai', at: S.now() }; const cmds = Array.isArray(a.commands) ? a.commands : Array.isArray(a.patch) ? a.patch : [];
        if (cmds.length) { const r = proposeLocal(cmds, a.by || 'ai'); if (r.ok) m.added = ghostIds().length; else m.refused = 'command ' + ((r.index || 0) + 1) + ': ' + r.error; }
        // the service kept the turn (ask answers the whole conversation); else it stays on screen
        if (Array.isArray(a.messages) && a.messages.length) { S.chat = a.messages.slice(); S.chatKept = true; const last = S.chat[S.chat.length - 1]; if (last && last.who === 'ai') { if (m.added !== undefined) last.added = m.added; if (m.refused) last.refused = m.refused; } }
        else S.chat.push(m);
      } catch (e) { if (S.name === name) S.chat.push({ who: 'ai', error: e.message, at: S.now() }); }
      finally { S.busy = false; drawChat(); }
    }

    // -- dialogs: inline edit, a text question, text to copy, the palette, help
    let dialog = null;
    function openDialog(box, onClose) { closeDialog(); const scrim = h('div', { class: 'sb-scrim' }, [box]); scrim.onclick = (e) => { if (e.target === scrim) closeDialog(); }; scrim.onkeydown = (e) => { if (e.key === 'Escape') { e.stopPropagation(); closeDialog(); } }; rootEl.appendChild(scrim); dialog = { el: scrim, onClose }; const f = box.querySelector ? box.querySelector('input,textarea') : null; if (f && f.focus) f.focus(); return scrim; }
    function closeDialog() { if (!dialog) return; const d = dialog; dialog = null; d.el.remove(); if (d.onClose) d.onClose(); }
    function editItem(it) {
      it = ed.item(it.id); if (!it) return; const k = ed.kindOf(it) || {}, p = it.props || {}, props = (k.schema && k.schema.properties) || {};
      const titleKey = props.title ? 'title' : props.caption ? 'caption' : null, textKey = props.text ? 'text' : null, fileText_ = p.file && K.fileKind(p.file) === 'markdown';
      const title = titleKey ? h('input', { type: 'text', placeholder: titleKey === 'caption' ? 'Caption' : 'Title', 'aria-label': 'Title', maxlength: String((props[titleKey] && props[titleKey].maxLength) || 200) }) : null; if (title) title.value = p[titleKey] || '';
      const ta = textKey || fileText_ ? h('textarea', { placeholder: fileText_ ? 'The file\'s markdown' : 'Markdown', 'aria-label': 'Text', spellcheck: 'true' }) : null;
      if (ta) ta.value = fileText_ ? (fileText(p.file) || '') : p[textKey] || '';
      const preview = h('div', { class: 'sb-preview sb-md' }); preview.hidden = true;
      const togglePv = btn('Preview', 'See the markdown rendered', () => { preview.hidden = !preview.hidden; togglePv.classList.toggle('on', !preview.hidden); if (!preview.hidden) { if (md) md(preview, ta.value); else preview.textContent = ta.value; } });
      const save = async () => {
        const set = {}; if (title && (title.value || '') !== (p[titleKey] || '')) set[titleKey] = title.value;
        if (ta && textKey && ta.value !== (p[textKey] || '')) set[textKey] = ta.value;
        if (Object.keys(set).length) { const r = ed.exec({ type: 'setProp', ids: [it.id], props: set }); if (!r.ok) return say(r.error, true); }
        if (ta && fileText_ && ta.value !== (fileText(p.file) || '')) { try { await cl.putFile(p.file, ta.value); forget(p.file); say(K.baseName(p.file) + ' saved.'); redraw(); } catch (e) { return say(e.message, true); } }
        closeDialog();
      };
      const box = h('div', { class: 'sb-dialog', role: 'dialog', 'aria-label': 'Edit' }, [h('h3', { text: 'Edit ' + (k.title || it.kind).toLowerCase() + (fileText_ ? ' · ' + K.baseName(p.file) : '') }), title, ta, preview,
        h('div', { class: 'sb-row' }, [ta ? togglePv : null, h('span', { class: 'grow' }), h('span', { class: 'sb-hint', text: 'Ctrl+Enter saves · Esc cancels' }), btn('Cancel', '', () => closeDialog()), btn('Save', '', save, 'primary', 'check')])]);
      box.onkeydown = (e) => { if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') { e.preventDefault(); save(); } };
      if (!title && !ta) return say('This ' + it.kind + ' is edited on the board itself.');
      openDialog(box); if (ta && ta.select) ta.select(); if (ta && ta.focus) ta.focus();
    }
    function askText(titleText, hint, initial, multi) {
      return new Promise((resolve) => {
        const inp = multi ? h('textarea', { 'aria-label': hint }) : h('input', { type: 'text', 'aria-label': hint }); inp.value = initial || ''; inp.placeholder = hint || '';
        let done = false; const finish = (v) => { if (done) return; done = true; closeDialog(); resolve(v); };
        const box = h('div', { class: 'sb-dialog', role: 'dialog' }, [h('h3', { text: titleText }), inp, h('div', { class: 'sb-row' }, [h('span', { class: 'grow' }), btn('Cancel', '', () => finish(null)), btn('OK', '', () => finish(inp.value), 'primary', 'check')])]);
        inp.onkeydown = (e) => { if (e.key === 'Enter' && (!multi || e.ctrlKey || e.metaKey)) { e.preventDefault(); finish(inp.value); } };
        openDialog(box, () => finish(null)); if (inp.focus) inp.focus();
      });
    }
    function showText(titleText, text) { const ta = h('textarea', { readonly: true, 'aria-label': titleText }); ta.value = text || ''; openDialog(h('div', { class: 'sb-dialog', role: 'dialog' }, [h('h3', { text: titleText }), ta, h('div', { class: 'sb-row' }, [h('span', { class: 'grow' }), btn('Copy', '', async () => { try { await navigator.clipboard.writeText(ta.value); say('Copied.'); } catch { if (ta.select) ta.select(); } }, '', 'copy'), btn('Close', '', () => closeDialog(), 'primary')])])); }
    function palette(entries, titleText) {
      const inp = h('input', { type: 'search', placeholder: 'Type to filter…', 'aria-label': 'Command palette' }), list = h('div', { class: 'sb-cmds', role: 'listbox' }); let cur = 0, shown = [];
      const all = entries || commands();
      const draw = () => {
        list.textContent = ''; const q = inp.value.trim().toLowerCase(); shown = all.filter((c) => !q || (c.label + ' ' + (c.hint || '')).toLowerCase().includes(q)).slice(0, 40); cur = Math.min(cur, Math.max(0, shown.length - 1));
        shown.forEach((c, i) => { const b = h('button', { type: 'button', class: 'sb-cmd' + (i === cur ? ' on' : ''), role: 'option' }, [icon(c.icon || 'sparkle'), h('span', { text: c.label }), h('small', { text: c.hint || '' })]); b.onclick = () => { closeDialog(); c.action(); }; list.append(b); });
        if (!shown.length) list.append(h('p', { class: 'sb-hint', text: 'Nothing matches.' }));
      };
      inp.oninput = draw; inp.onkeydown = (e) => { if (e.key === 'ArrowDown') { cur = Math.min(shown.length - 1, cur + 1); draw(); e.preventDefault(); } else if (e.key === 'ArrowUp') { cur = Math.max(0, cur - 1); draw(); e.preventDefault(); } else if (e.key === 'Enter' && shown[cur]) { e.preventDefault(); const c = shown[cur]; closeDialog(); c.action(); } };
      draw(); openDialog(h('div', { class: 'sb-dialog', role: 'dialog', 'aria-label': titleText || 'Commands' }, [inp, list])); if (inp.focus) inp.focus();
    }
    function commands() {
      const out = K.KINDS.filter((k) => k.palette !== false).map((k) => ({ label: 'Add ' + k.title.toLowerCase(), hint: 'at the middle of the screen', icon: KIND_ICON[k.id], action: () => addKind(k.id, k.id !== 'frame') }));
      out.push({ label: 'New board', hint: 'in this folder', icon: 'plus', action: newBoard }, { label: 'Fit everything', hint: 'zoom so the whole board shows', icon: 'eye', action: () => view.fit() }, { label: 'Zoom to 100%', icon: 'search', action: () => view.zoomTo(1) }, { label: 'Keyboard help', hint: '?', icon: 'warn', action: help }, { label: 'Save now', hint: 'Ctrl+S', icon: 'check', action: () => flush() });
      if (ghostIds().length) out.push({ label: 'Accept all proposals', icon: 'check', action: () => settle(ghostIds(), true) }, { label: 'Reject all proposals', icon: 'close', action: () => settle(ghostIds(), false) });
      for (const b of S.boards) if (b.name !== S.name) out.push({ label: 'Open board ' + (b.title || b.name), hint: b.name, icon: 'board', action: () => open(b.name) });
      for (const it of Object.values(ed.doc.items)) if (it.kind !== 'reply') out.push({ label: 'Go to ' + (K.titleOf(it) || it.kind), hint: it.kind + ' · ' + it.id, icon: KIND_ICON[it.kind] || 'file', action: () => { ed.select([it.id]); view.panTo(it.id); } });
      return out;
    }
    function help() { const dl = h('dl'); for (const [k, v] of KEYS) dl.append(h('dt', {}, [h('span', { class: 'sb-kbd', text: k })]), h('dd', { text: v })); openDialog(h('div', { class: 'sb-dialog sb-help', role: 'dialog', 'aria-label': 'Keyboard help' }, [h('h3', { text: 'Keys' }), dl, h('div', { class: 'sb-row' }, [h('span', { class: 'grow' }), btn('Close', '', () => closeDialog(), 'primary')])])); }

    // -- search with live hits
    const drawHits = () => {
      const q = searchIn.value.trim(); hits.textContent = ''; hits.hidden = !q; if (!q) return;
      const found = K.search(ed.toJSON(), q).slice(0, 12);
      if (!found.length) hits.append(h('p', { class: 'sb-hint', text: 'Nothing on this board matches.', style: 'padding:6px 8px;margin:0' }));
      for (const f of found) { const b = h('button', { type: 'button', class: 'sb-hit', role: 'option' }, [icon(KIND_ICON[f.kind] || 'file'), h('b', { text: f.title || f.kind }), h('small', { text: f.snippet || f.kind })]); b.onclick = () => { ed.select([f.id]); view.panTo(f.id); hits.hidden = true; searchIn.value = ''; }; hits.append(b); }
    };
    searchIn.oninput = drawHits; searchIn.onfocus = drawHits; searchIn.onkeydown = (e) => { if (e.key === 'Escape') { searchIn.value = ''; hits.hidden = true; searchIn.blur && searchIn.blur(); } else if (e.key === 'Enter') { const b = hits.firstChild; if (b && b.onclick) b.onclick(); } };
    rootEl.addEventListener('pointerdown', (e) => { let n = e.target, inside = false; while (n) { if (n === hits || n === searchIn) inside = true; n = n.parentNode; } if (!inside) hits.hidden = true; });

    // -- drops on the canvas: a file of the folder (from the Files tab), or files from the OS
    const svg = view.svg;
    svg.addEventListener('dragover', (e) => { e.preventDefault(); canvasHost.classList.add('sb-drop'); });
    svg.addEventListener('dragleave', () => canvasHost.classList.remove('sb-drop'));
    svg.addEventListener('drop', async (e) => {
      canvasHost.classList.remove('sb-drop'); const dt = e.dataTransfer || {}; const t = dt.getData ? dt.getData('text/plain') : '';
      if (/^sb-file:/.test(t)) { e.preventDefault(); addFile(t.slice(8), view.toWorld(e)); return; }
      const files = dt.files && dt.files.length ? [...dt.files] : []; if (!files.length) return; e.preventDefault();
      const at = view.toWorld(e); let dx = 0;
      for (const f of files) {
        try {
          const safe = String(f.name || 'file').replace(/[^A-Za-z0-9._-]+/g, '-'), path = '.storyboard/assets/' + safe, kind = K.fileKind(path);
          if (kind === 'image' || kind === 'pdf' || kind === 'other') { const b64 = await readBase64(f); await cl.putBinary(path, b64); } else { await cl.putFile(path, await readText(f)); }
          forget(path); S.files[path] = { kind, size: f.size, mtime: S.now() }; addFile(path, { x: at.x + dx, y: at.y }); dx += 260;
        } catch (err) { say((f.name || 'The file') + ' could not be added: ' + err.message, true); }
      }
    });
    const readBase64 = (f) => new Promise((res, rej) => { const r = new FileReader(); r.onload = () => res(String(r.result).split(',')[1] || ''); r.onerror = () => rej(new Error('could not read it')); r.readAsDataURL(f); });
    const readText = (f) => new Promise((res, rej) => { const r = new FileReader(); r.onload = () => res(String(r.result)); r.onerror = () => rej(new Error('could not read it')); r.readAsText(f); });

    // -- keys of the screen (the view has the canvas's own)
    rootEl.addEventListener('keydown', (e) => {
      const tag = String((e.target && (e.target.tagName || e.target.tag)) || '').toLowerCase(), typing = ['input', 'textarea', 'select'].includes(tag);
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); palette(); return; }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') { e.preventDefault(); flush(); return; }
      if (typing || dialog) return;
      if (e.key === '?') { e.preventDefault(); help(); } else if (e.key === '/') { e.preventDefault(); searchIn.focus(); }
      else if (!e.ctrlKey && !e.metaKey && !e.altKey) { const k = e.key.toLowerCase(), map = { n: 'card', s: 'sticky', f: 'frame', o: 'outline' }; if (map[k]) { e.preventDefault(); addKind(map[k], map[k] !== 'frame'); } else if (k === 't' && ed.selection().length === 1) { e.preventDefault(); startThread(ed.selection()[0]); } else if (k === 'e' && ed.selection().length === 1) { e.preventDefault(); editItem(ed.item(ed.selection()[0])); } }
    });

    // -- wiring
    const drawAll = () => { const blank = !ed.shown().length; empty.hidden = !blank; canvasHost.classList.toggle('sb-blank', blank); drawProps(); const on = [...tabs.children].find((b) => b.className.includes('on')); if (on && on.dataset.tab === 'activity') drawActivity(); if (on && on.dataset.tab === 'ai') drawChat(); bUndo.disabled = !ed.history().canUndo; bRedo.disabled = !ed.history().canRedo; breakBtn.disabled = !(ed.selection().length === 1 && ed.item(ed.selection()[0]) && ed.item(ed.selection()[0]).kind === 'card'); };
    const offs = [ed.on('change', (ev) => { if (ev && ev.kind !== 'load') schedule(); drawAll(); }), ed.on('select', () => { drawAll(); sayPresence(); }), ed.on('history', () => { bUndo.disabled = !ed.history().canUndo; bRedo.disabled = !ed.history().canRedo; })];
    showPane('props'); drawAll(); listBoards();
    const inst = {
      editor: ed, view, client: cl, element: rootEl, state: S, say, open, flush, reload, commandsFor, settle, showPane, listBoards, menu: menuFor, saveAsFile, toTask, loadChat, sayPresence,
      destroy() { S.watchGen++; if (S.name && S.presenceOn) cl.presence(S.name, S.client, [], true).catch(() => {}); S.name = null; clearTimeout(sayPresence.t); clearTimeout(S.timer); for (const f of offs) f(); view.destroy(); for (const u of S.urls) { try { URL.revokeObjectURL(u); } catch { /* gone */ } } rootEl.remove(); if (current === inst) current = null; },
    };
    current = inst; return inst;
  }
  let current = null;
  root.STORYBOARD = { mount, client, commandsFor, open: (name) => (current ? current.open(name) : Promise.resolve(false)), destroy: () => { if (current) current.destroy(); }, get current() { return current; } };
})(typeof window !== 'undefined' ? window : typeof self !== 'undefined' ? self : this);
