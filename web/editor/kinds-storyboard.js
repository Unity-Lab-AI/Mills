// Plugin for the editor foundation (T-461): PGM Storyboard's kinds (plans/storyboard-contract.md § 1). The core (core.js)
// knows nothing of this file: `install(registry)` is the only contact. Logic with no DOM of its own except what each
// kind's render.html builds into the element the view hands it, so it runs in the page and in Node (the suite).
//   - the 7 kinds: card, image, frame (a container), thread (a container of replies, hanging off `props.about`), reply,
//     sticky, outline, each with its size, schema, defaults and render.html; every item has one in-port and one out-port
//     (ports: 'edge'): any item may link to any item;
//   - the 6 link kinds (props.kind): flow, depends, relates, cites, splits, answers, and how each is drawn (linkStyle);
//   - helpers the screen (web/storyboard-ui.js) and the checks use: search, activity, ago, fileKind, titleOf.
// What a kind's render.html gets (ctx): editor, exec(cmd), selected, zoom, by, now(), md(el, text) (markdown into an
// element; MD.render when the page has it), fileText(path) -> text | undefined (loading) | null (not readable),
// fileUrl(path) -> url | null, icon(name) -> element, reply(threadItem, text), open(item), say(text).

(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.VrKindsStoryboard = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';
  const STATUS = ['idea', 'doing', 'decided', 'dropped'];
  const LINK_KINDS = ['flow', 'depends', 'relates', 'cites', 'splits', 'answers'];
  const COLORS = ['slate', 'blue', 'teal', 'green', 'amber', 'rose', 'violet'];
  const NOTE_COLORS = ['yellow', 'pink', 'green', 'blue', 'purple'];
  // how each link kind is drawn: the hue as a CSS variable the page may set, a fallback hue behind it
  const LINK_STYLE = {
    flow: { arrowEnd: true, width: 1.5, color: 'var(--sb-link-flow, var(--muted, #8b93a7))' },
    depends: { dash: '6 4', arrowEnd: true, width: 1.5, color: 'var(--sb-link-depends, #e6a14f)' },
    relates: { dash: '2 4', width: 1.5, color: 'var(--sb-link-relates, var(--muted, #8b93a7))' },
    cites: { arrowStart: true, width: 1, color: 'var(--sb-link-cites, var(--accent, #7c9cff))' },
    splits: { arrowEnd: true, width: 1.5, opacity: 0.6, color: 'var(--sb-link-splits, var(--muted, #8b93a7))' },
    answers: { dash: '3 3', width: 1, color: 'var(--sb-link-answers, var(--muted, #8b93a7))' },
  };
  const linkStyle = (link) => { const k = (link && link.props && link.props.kind) || 'flow', s = Object.assign({}, LINK_STYLE[k] || LINK_STYLE.flow); if (link && link.props && link.props.color) s.color = link.props.color; return s; };

  // ---- small helpers (no DOM)
  const ext = (p) => { const m = /\.([a-z0-9]+)$/i.exec(String(p || '')); return m ? m[1].toLowerCase() : ''; };
  const CODE = new Set(['js', 'mjs', 'cjs', 'ts', 'tsx', 'jsx', 'rs', 'py', 'go', 'java', 'kt', 'c', 'h', 'cpp', 'hpp', 'cs', 'rb', 'php', 'sh', 'bat', 'cmd', 'ps1', 'json', 'toml', 'yaml', 'yml', 'xml', 'html', 'css', 'sql', 'lua', 'swift', 'dart', 'zig']);
  const IMAGE = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'avif', 'bmp']);
  // the kind of a file by its name: markdown | text | code | image | pdf | other (the service's x-sb-kind says the same)
  function fileKind(p) { const e = ext(p); if (e === 'md' || e === 'markdown') return 'markdown'; if (e === 'txt' || e === 'log' || e === 'csv') return 'text'; if (CODE.has(e)) return 'code'; if (IMAGE.has(e)) return 'image'; if (e === 'pdf') return 'pdf'; return 'other'; }
  const baseName = (p) => String(p || '').split('/').pop();
  // a relative time in a few words
  function ago(at, now) {
    if (!at) return ''; const d = Math.max(0, (now === undefined ? Date.now() : now) - at), m = Math.round(d / 60000);
    if (m < 1) return 'just now'; if (m < 60) return m + ' min ago'; const h = Math.round(m / 60); if (h < 24) return h + ' h ago'; const days = Math.round(h / 24); if (days === 1) return 'yesterday'; if (days < 14) return days + ' d ago';
    const dt = new Date(at); return dt.getFullYear() + '-' + String(dt.getMonth() + 1).padStart(2, '0') + '-' + String(dt.getDate()).padStart(2, '0');
  }
  const who = (by) => String(by || '').replace(/^[a-z]+:/, '').split('@')[0] || 'someone';
  const initials = (by) => { const w = who(by); return (w.split(/[\s._-]+/).filter(Boolean).slice(0, 2).map((x) => x[0]).join('') || w.slice(0, 2)).toUpperCase(); };
  const hue = (s) => { let h = 0; for (const c of String(s || '')) h = (h * 31 + c.charCodeAt(0)) >>> 0; return h % 360; };
  const titleOf = (it) => { const p = (it && it.props) || {}; return p.title || p.caption || (p.text ? String(p.text).split('\n')[0].replace(/^#+\s*/, '').slice(0, 80) : '') || (p.file ? baseName(p.file) : '') || p.url || ''; };
  const firstLines = (t, n) => String(t || '').split('\n').slice(0, n).join('\n');

  // search a board: titles, text, file names, urls, tags, replies; hits [{ id, kind, title, snippet }] best first
  function search(doc, q) {
    const words = String(q || '').toLowerCase().split(/\s+/).filter(Boolean); if (!words.length) return [];
    const out = [];
    for (const it of Object.values((doc && doc.items) || {})) {
      const p = it.props || {}, fields = [p.title, p.text, p.file, p.url, p.caption, (p.tags || []).join(' '), p.status, p.owner, ...(p.items ? flatOutline(p.items) : [])].filter((x) => x !== undefined && x !== null).map(String);
      const hay = fields.join('\n').toLowerCase(); if (!words.every((w) => hay.includes(w))) continue;
      let score = 0; const title = titleOf(it).toLowerCase(); for (const w of words) { if (title.includes(w)) score += 3; if (hay.includes(w)) score += 1; }
      const at = hay.indexOf(words[0]), snippet = hay.slice(Math.max(0, at - 30), at + 60).replace(/\s+/g, ' ').trim();
      out.push({ id: it.id, kind: it.kind, title: titleOf(it) || it.kind, snippet, score });
    }
    return out.sort((a, b) => b.score - a.score).map(({ id, kind, title, snippet }) => ({ id, kind, title, snippet }));
  }
  const flatOutline = (items) => { const out = []; const walk = (l) => { for (const i of l || []) { if (i && i.text) out.push(i.text); if (i && i.children) walk(i.children); } }; walk(items); return out; };
  // who changed what, newest first: from by / at on items and links
  function activity(doc) {
    const out = [];
    for (const it of Object.values((doc && doc.items) || {})) if (it.at) out.push({ id: it.id, what: 'item', kind: it.kind, by: it.by || '', at: it.at, title: titleOf(it) || it.kind, ghost: !!it.ghost });
    for (const l of Object.values((doc && doc.links) || {})) if (l.at) out.push({ id: l.id, what: 'link', kind: (l.props && l.props.kind) || 'flow', by: l.by || '', at: l.at, title: l.from.item + ' → ' + l.to.item, ghost: !!l.ghost });
    return out.sort((a, b) => b.at - a.at);
  }
  // the replies of a thread in their order
  const repliesOf = (ed, threadId) => ed.children(threadId).filter((c) => c.kind === 'reply').sort((a, b) => ((a.props || {}).order || 0) - ((b.props || {}).order || 0) || (a.at || 0) - (b.at || 0));
  // the height a thread needs for its replies (the view sizes the box; the list scrolls past 480)
  const threadHeight = (n) => Math.min(480, 92 + Math.max(1, n) * 68);

  // ---- DOM helpers for the renderers (the element comes from the view; nothing here is ever assigned as HTML)
  const h = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined && text !== null) e.textContent = String(text); return e; };
  const icon = (ctx, name) => { if (ctx && typeof ctx.icon === 'function') return ctx.icon(name); const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), u = document.createElementNS('http://www.w3.org/2000/svg', 'use'); s.setAttribute('class', 'ic'); s.setAttribute('aria-hidden', 'true'); u.setAttribute('href', '#i-' + name); s.appendChild(u); return s; };
  // markdown into an element: the page's renderer when it is there, else paragraphs of plain text
  function md(ctx, el, text) {
    if (ctx && typeof ctx.md === 'function') { try { ctx.md(el, text); return; } catch { /* the plain fallback below */ } }
    el.textContent = '';
    for (const para of String(text || '').split(/\n{2,}/).slice(0, 12)) { const t = para.replace(/^#+\s*/gm, '').replace(/^[-*]\s+/gm, '• ').replace(/[*_`]/g, '').trim(); if (t) el.append(h('p', '', t)); }
  }
  const btn = (cls, title, text, fn, ctx, iconName) => { const b = h('button', cls, text); b.type = 'button'; if (title) b.title = title; b.dataset.nodrag = ''; if (iconName) b.prepend(icon(ctx, iconName)); b.onclick = (e) => { e.stopPropagation(); fn(e); }; return b; };
  const footer = (it, ctx) => { const f = h('div', 'sb-foot'); if (it.by || it.at) { f.append(h('span', 'sb-by', who(it.by)), h('span', 'sb-dot', '·'), h('time', 'sb-when', ago(it.at, ctx && ctx.now ? ctx.now() : undefined))); } return f; };
  const colorStyle = (name, fallbackVar) => { if (!name) return ''; const c = /^#|^rgb|^hsl|^oklch/.test(name) ? name : COLORS.includes(name) ? 'var(--sb-c-' + name + ', ' + fallbackVar + ')' : fallbackVar; return '--sb-tint:' + c; };

  // ---- the renderers
  function renderCard(it, el, ctx) {
    const p = it.props || {}, kind = p.file ? fileKind(p.file) : p.url ? 'url' : 'text';
    el.className = 've-html sb-card sb-kind-' + kind + (p.pinned ? ' sb-pinned' : '') + (ctx.selected ? ' sel' : '');
    if (p.color) el.setAttribute('style', colorStyle(p.color, 'var(--accent, #7c9cff)'));
    const head = h('div', 'sb-head');
    head.append(icon(ctx, kind === 'markdown' || kind === 'text' ? 'file' : kind === 'code' ? 'code' : kind === 'image' ? 'image' : kind === 'url' ? 'link' : kind === 'pdf' || kind === 'other' ? 'file' : 'edit'));
    head.append(h('span', 'sb-title', p.title || titleOf(it) || 'Untitled card'));
    if (p.status) head.append(h('span', 'sb-status sb-status-' + p.status, p.status));
    if (p.pinned) { const pin = icon(ctx, 'pin'); pin.setAttribute('class', 'ic sb-pin'); head.append(pin); }
    el.append(head);
    const body = h('div', 'sb-body');
    if (kind === 'url') { const a = h('a', 'sb-chip sb-link', ''); let shown = p.url; try { const u = new URL(p.url); shown = u.host + (u.pathname !== '/' ? u.pathname : ''); } catch { /* shown as typed */ } a.append(icon(ctx, 'link'), h('span', '', shown)); a.href = /^https?:/i.test(p.url) ? p.url : '#'; a.target = '_blank'; a.rel = 'noopener noreferrer nofollow'; a.dataset.nodrag = ''; body.append(a); if (p.text) { const d = h('div', 'sb-md'); md(ctx, d, p.text); body.append(d); } }
    else if (kind === 'text') { const d = h('div', 'sb-md'); md(ctx, d, p.text || ''); if (!p.text) d.append(h('p', 'sb-empty', 'Double-click to write')); body.append(d); }
    else if (kind === 'image') { const url = ctx.fileUrl ? ctx.fileUrl(p.file) : null; if (url) { const img = h('img', 'sb-img'); img.src = url; img.alt = p.title || baseName(p.file); body.append(img); } else body.append(h('p', 'sb-empty', 'Loading ' + baseName(p.file) + '…')); }
    else if (kind === 'pdf' || kind === 'other') { const c = h('div', 'sb-chip sb-file'); c.append(icon(ctx, 'file'), h('span', '', baseName(p.file)), h('small', '', kind === 'pdf' ? 'PDF' : ext(p.file).toUpperCase() || 'file')); c.dataset.nodrag = ''; c.onclick = (e) => { e.stopPropagation(); if (ctx.open) ctx.open(it); }; body.append(c); }
    else { // markdown, text or code from the file
      const text = ctx.fileText ? ctx.fileText(p.file) : undefined;
      if (text === undefined) body.append(h('p', 'sb-empty', 'Loading ' + baseName(p.file) + '…'));
      else if (text === null) body.append(h('p', 'sb-empty', baseName(p.file) + ' could not be read'));
      else if (kind === 'markdown') { const d = h('div', 'sb-md'); md(ctx, d, text); body.append(d); }
      else { const pre = h('pre', 'sb-code', firstLines(text, 14)); body.append(pre); }
      body.append(h('div', 'sb-path', p.file));
    }
    body.append(h('div', 'sb-fade'));
    el.append(body);
    // tags, the owner (a person or an agent) and the board task the card became (5.93.0), on one row
    if ((Array.isArray(p.tags) && p.tags.length) || p.owner || p.task) {
      const t = h('div', 'sb-tags');
      for (const tag of (p.tags || []).slice(0, 8)) t.append(h('span', 'sb-tag', tag));
      if (p.owner) { const o = h('span', 'sb-tag sb-owner', ''); o.append(h('span', 'sb-avatar', initials(p.owner)), who(p.owner)); o.title = 'Owner: ' + who(p.owner); t.append(o); }
      if (p.task) { const k = h('span', 'sb-tag sb-task', ''); k.append(icon(ctx, 'tasks'), p.task); k.title = 'Board task ' + p.task; t.append(k); }
      el.append(t);
    }
    el.append(footer(it, ctx));
  }
  function renderImage(it, el, ctx) {
    const p = it.props || {}; el.className = 've-html sb-image' + (ctx.selected ? ' sel' : '');
    const url = p.file ? (ctx.fileUrl ? ctx.fileUrl(p.file) : null) : (/^https?:/i.test(p.url || '') ? p.url : null);
    if (url) { const img = h('img', 'sb-img'); img.src = url; img.alt = p.caption || baseName(p.file) || 'image'; img.draggable = false; el.append(img); }
    else { const ph = h('div', 'sb-imgph'); ph.append(icon(ctx, 'image'), h('span', '', p.file || p.url ? 'Loading…' : 'Drop an image here')); el.append(ph); }
    if (p.caption) el.append(h('div', 'sb-caption', p.caption));
  }
  function renderFrame(it, el, ctx) {
    const p = it.props || {}, n = ctx.editor ? ctx.editor.children(it.id).length : 0;
    el.className = 've-html sb-frame' + (p.collapsed ? ' collapsed' : '') + (ctx.selected ? ' sel' : '');
    el.setAttribute('style', colorStyle(p.color, 'var(--accent, #7c9cff)'));
    const tab = h('div', 'sb-tab');
    tab.append(btn('sb-collapse', p.collapsed ? 'Show what is inside' : 'Collapse the frame', p.collapsed ? '▸' : '▾', () => ctx.exec({ type: 'setProp', ids: [it.id], key: 'collapsed', value: !p.collapsed }), ctx));
    tab.append(h('span', 'sb-title', p.title || 'Frame'));
    if (p.collapsed || n) tab.append(h('span', 'sb-count', n + (n === 1 ? ' item' : ' items')));
    el.append(tab);
  }
  function renderThread(it, el, ctx) {
    const p = it.props || {}, replies = ctx.editor ? repliesOf(ctx.editor, it.id) : [];
    el.className = 've-html sb-thread' + (ctx.selected ? ' sel' : '');
    const head = h('div', 'sb-head'); head.append(icon(ctx, 'chat'), h('span', 'sb-title', p.title || 'Thread'), h('span', 'sb-count', replies.length + (replies.length === 1 ? ' reply' : ' replies'))); el.append(head);
    const list = h('div', 'sb-replies');
    if (!replies.length) list.append(h('p', 'sb-empty', 'Nothing said yet. Write the first reply below.'));
    for (const r of replies) list.append(bubble(r, ctx));
    el.append(list);
    const box = h('div', 'sb-replybox'), ta = h('textarea', 'sb-replyin'); ta.placeholder = 'Reply…'; ta.rows = 1; ta.dataset.nodrag = ''; ta.setAttribute('aria-label', 'Reply');
    const send = () => { const t = String(ta.value || '').trim(); if (!t) return; ta.value = ''; if (ctx.reply) ctx.reply(it, t); else ctx.exec({ type: 'add', kind: 'reply', parent: it.id, x: 0, y: 0, props: { text: t, order: replies.length + 1 } }); };
    ta.onkeydown = (e) => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send(); } e.stopPropagation(); };
    box.append(ta, btn('sb-send', 'Send (Enter)', '', send, ctx, 'send')); el.append(box);
  }
  function bubble(r, ctx) {
    const p = r.props || {}, b = h('div', 'sb-bubble' + (r.ghost ? ' ghost' : '')), av = h('span', 'sb-avatar', initials(r.by)); av.setAttribute('style', '--sb-hue:' + hue(who(r.by)));
    const meta = h('div', 'sb-meta'); meta.append(h('b', '', who(r.by)), h('time', 'sb-when', ago(r.at, ctx && ctx.now ? ctx.now() : undefined)));
    const text = h('div', 'sb-md'); md(ctx, text, p.text || ''); const col = h('div', 'sb-bubble-body'); col.append(meta, text); b.append(av, col); b.dataset.reply = r.id; return b;
  }
  function renderReply(it, el, ctx) { el.className = 've-html sb-reply'; el.append(bubble(it, ctx)); }
  function renderSticky(it, el, ctx) {
    const p = it.props || {}, c = NOTE_COLORS.includes(p.color) ? p.color : 'yellow';
    el.className = 've-html sb-sticky sb-sticky-' + c + (ctx.selected ? ' sel' : '');
    if (p.color && !NOTE_COLORS.includes(p.color)) el.setAttribute('style', '--sb-note:' + p.color);
    const d = h('div', 'sb-md'); md(ctx, d, p.text || ''); if (!p.text) d.append(h('p', 'sb-empty', 'A note…')); el.append(d); el.append(footer(it, ctx));
  }
  function renderOutline(it, el, ctx) {
    const p = it.props || {}, items = Array.isArray(p.items) ? p.items : [];
    el.className = 've-html sb-outline' + (ctx.selected ? ' sel' : '');
    const head = h('div', 'sb-head'); head.append(icon(ctx, 'tasks'), h('span', 'sb-title', p.title || 'Outline')); const total = flatOutline(items).length, done = countDone(items); if (total) head.append(h('span', 'sb-count', done + '/' + total)); el.append(head);
    const clone = () => JSON.parse(JSON.stringify(items));
    const save = (list) => ctx.exec({ type: 'setProp', ids: [it.id], key: 'items', value: list });
    const draw = (list, path) => {
      const ul = h('ul', 'sb-list');
      list.forEach((entry, i) => {
        const li = h('li', entry.done ? 'done' : ''), cb = h('input', 'sb-check'); cb.type = 'checkbox'; cb.checked = !!entry.done; cb.dataset.nodrag = ''; cb.setAttribute('aria-label', 'Done: ' + (entry.text || ''));
        cb.onchange = () => { const l = clone(); at(l, path.concat(i)).done = cb.checked; save(l); };
        const label = h('span', 'sb-text', entry.text || ''); label.dataset.nodrag = '';
        label.onclick = (e) => { e.stopPropagation(); if (!ctx.prompt) return; const t = ctx.prompt('Entry', entry.text || ''); if (t === null || t === undefined) return; const l = clone(); if (t.trim()) at(l, path.concat(i)).text = t.trim(); else drop(l, path.concat(i)); save(l); };
        li.append(cb, label, btn('sb-x', 'Remove this entry', '×', () => { const l = clone(); drop(l, path.concat(i)); save(l); }, ctx));
        if (entry.children && entry.children.length) li.append(draw(entry.children, path.concat(i, 'children')));
        ul.append(li);
      });
      return ul;
    };
    el.append(draw(items, []));
    const add = h('input', 'sb-addin'); add.type = 'text'; add.placeholder = 'Add an entry (Tab indents under the last)'; add.dataset.nodrag = ''; add.setAttribute('aria-label', 'Add an entry');
    add.onkeydown = (e) => {
      e.stopPropagation(); const t = String(add.value || '').trim();
      if (e.key === 'Enter' && t) { e.preventDefault(); const l = clone(); l.push({ text: t, done: false, children: [] }); add.value = ''; save(l); }
      else if (e.key === 'Tab' && t && items.length) { e.preventDefault(); const l = clone(); const last = l[l.length - 1]; (last.children = last.children || []).push({ text: t, done: false, children: [] }); add.value = ''; save(l); }
    };
    el.append(add);
  }
  const at = (list, path) => { let cur = list; for (let i = 0; i < path.length - 1; i++) cur = cur[path[i]]; return cur[path[path.length - 1]]; };
  const drop = (list, path) => { let cur = list; for (let i = 0; i < path.length - 1; i++) cur = cur[path[i]]; cur.splice(path[path.length - 1], 1); };
  const countDone = (items) => { let n = 0; const walk = (l) => { for (const i of l || []) { if (i && i.done) n++; if (i && i.children) walk(i.children); } }; walk(items); return n; };

  // ---- the kinds (schemas as the contract names the props)
  const S = (title, extra) => Object.assign({ type: 'string', title }, extra || {});
  const text = (title, max) => S(title, { maxLength: max || 20000 });
  const colour = () => S('Colour', { maxLength: 40, pattern: '^(#[0-9a-fA-F]{3,8}|[a-z][a-z0-9-]*)$', message: 'A colour is #4a7 or a lower-case name' }); // the only pattern-checked prop (as the library)
  // ids are <prefix><seq> per kind (c1, f2, s3 …; links l<seq>), one counter for the board, as the Rust library's fixtures say
  const KINDS = [
    { id: 'card', title: 'Card', category: 'Storyboard', idPrefix: 'c', size: [240, 160], minSize: [80, 40], ports: 'edge',
      schema: { type: 'object', properties: { title: S('Title', { maxLength: 200 }), text: text('Text'), file: S('File', { maxLength: 500 }), url: S('Link', { maxLength: 2000 }), tags: { type: 'array', title: 'Tags', maxItems: 20 }, status: S('Status', { enum: STATUS }), owner: S('Owner', { maxLength: 80 }), color: colour(), pinned: { type: 'boolean', title: 'Pinned' }, task: S('Board task', { maxLength: 40 }) } },
      defaults: { props: { status: 'idea', tags: [] } }, render: { resizable: true, html: renderCard, radius: 12 } },
    { id: 'image', title: 'Image', category: 'Storyboard', idPrefix: 'i', size: [240, 180], minSize: [80, 40], ports: 'edge',
      schema: { type: 'object', properties: { file: S('File', { maxLength: 500 }), url: S('Address', { maxLength: 2000 }), caption: S('Caption', { maxLength: 300 }) } },
      render: { resizable: true, keepAspect: true, html: renderImage, radius: 12 } },
    { id: 'frame', title: 'Frame', category: 'Storyboard', idPrefix: 'f', size: [480, 320], minSize: [80, 40], ports: 'edge', container: true, closed: (it) => !!(it.props && it.props.collapsed),
      schema: { type: 'object', properties: { title: S('Title', { maxLength: 120 }), color: colour(), collapsed: { type: 'boolean', title: 'Collapsed' } } },
      defaults: { props: { title: 'Frame' } }, render: { resizable: true, shape: 'frame', html: renderFrame, radius: 14 } },
    { id: 'thread', title: 'Thread', category: 'Storyboard', idPrefix: 't', size: [260, 120], minSize: [80, 40], ports: 'edge', container: true, holds: ['reply'], closed: () => true,
      schema: { type: 'object', properties: { about: S('About (item id)', { maxLength: 40 }), title: S('Title', { maxLength: 120 }) } },
      render: { resizable: true, attachTo: (it) => it.props && it.props.about, html: renderThread, radius: 14 } },
    { id: 'reply', title: 'Reply', category: 'Storyboard', idPrefix: 'r', size: [236, 60], minSize: [80, 40], ports: 'edge', palette: false, parentKind: 'thread',
      schema: { type: 'object', properties: { text: text('Text', 8000), order: { type: 'number', title: 'Order' } } },
      render: { html: renderReply, radius: 10 } },
    { id: 'sticky', title: 'Sticky note', category: 'Storyboard', idPrefix: 's', size: [160, 120], minSize: [80, 40], ports: 'edge',
      schema: { type: 'object', properties: { text: text('Text', 4000), color: colour() } },
      render: { resizable: true, html: renderSticky, radius: 6 } },
    { id: 'outline', title: 'Outline', category: 'Storyboard', idPrefix: 'o', size: [280, 240], minSize: [80, 40], ports: 'edge',
      schema: { type: 'object', properties: { title: S('Title', { maxLength: 120 }), items: { type: 'array', title: 'Entries' } } },
      defaults: { props: { title: 'Outline', items: [] } }, render: { resizable: true, html: renderOutline, radius: 12 } },
  ];
  const LINK_SCHEMA = { type: 'object', properties: { kind: S('Kind', { enum: LINK_KINDS }), label: S('Label', { maxLength: 80 }), color: colour() } };
  // a new link is a flow; `group` makes a frame
  const plugin = { id: 'storyboard', title: 'PGM Storyboard', kinds: KINDS, canConnect: () => true, linkSchema: LINK_SCHEMA, linkDefaults: { kind: 'flow' }, groupKind: 'frame', linkStyle: (link) => linkStyle(link) };
  // register the storyboard kinds in a registry (again, when the kinds change)
  function install(registry) { registry.unregister('storyboard'); return registry.register(plugin); }

  return { id: 'storyboard', version: '1.0.0', plugin, KINDS, STATUS, LINK_KINDS, LINK_STYLE, LINK_SCHEMA, COLORS, NOTE_COLORS, install, register: install, linkStyle, fileKind, ago, who, initials, hue, titleOf, search, activity, repliesOf, threadHeight, baseName };
});
