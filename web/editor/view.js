// editor-view (T-205): a DOM / SVG view on top of core.js. Pan / zoom, drag with snapping, resize, link drawing, a
// palette built from the registered kinds (with a search), a property panel built from the kinds' json schema, a
// breadcrumb for groups you entered, tabbed side panels (a tool adds its own: the AI chat slot is one), and overlays a
// tool can draw on items: run states, problem marks and a patch preview. Plain styling from the page's CSS variables;
// a tool brings its own look on top (web/storyboard.css). The view knows no tool.
//   const v = VrEditorView.mount(element, { editor, ...options });
//   options (T-461): bar / palette / side: false hides that chrome; onEdit(item) on a double-click; contextMenu(info) ->
//     [{ label, action, disabled, sep, danger }] for the right-click menu; onAccept(ids) / onReject(ids) for a proposal's
//     affordance; renderCtx: what a kind's render.html(item, element, ctx) gets besides the editor; say(text) replaces the
//     bar's message line; minimap / zoomControls: false hides them; onDragEnd(ids, point) after a drag that moved;
//     wheelPans: true makes the wheel pan (Ctrl + wheel zooms) instead of zooming
//   v.aiSlot            the element for the AI chat (a side panel)
//   v.addButton(text, title, fn) · v.addPanel(id, title, element) · v.showPanel(id)
//   v.setRunStates({ id: { state, text, title } }) · v.setMarks({ id: { level, text } }) · v.setPreview({ added, changed, removed, links })
//   v.setPresence([{ by, ids, color? }]) · v.highlight(ids, ms) · v.panTo(id) · v.zoomTo(z) · v.fit() · v.svg · v.canvas
//   v.destroy();
// Kinds may add (core.js registry): render.html(item, el, ctx) fills an HTML body instead of the default rectangle text;
// ports: 'edge' draws links edge to edge with the plugin's linkStyle (dash, colour, arrowheads, width) and a label pill;
// render.resizable gives four corner handles (render.keepAspect keeps the ratio); render.attachTo(item) -> id draws a
// small tether to that item; items and links with `ghost` are drawn dashed with a "proposed by" chip and accept / reject.
// PROVISIONAL DECISION (open question 11): plain-JavaScript core first; native shows this same web module in its
// webview; a Rust port later must pass the same fixtures (R453).
(function (root) {
  'use strict';
  const NS = 'http://www.w3.org/2000/svg', XH = 'http://www.w3.org/1999/xhtml';
  const CSS = `
.ve{display:flex;flex-direction:column;height:100%;min-height:320px;background:var(--bg,#0f1115);color:var(--text,#e6e8ee);font:13px system-ui,sans-serif}
.ve *{box-sizing:border-box}
.ve-bar{display:flex;gap:6px;align-items:center;flex-wrap:wrap;padding:6px 8px;border-bottom:1px solid var(--line,#2a2f3a);background:var(--panel,#171a21)}
.ve-bar button,.ve-pal button,.ve-tabs button{background:var(--bg,#0f1115);color:var(--text,#e6e8ee);border:1px solid var(--line,#2a2f3a);border-radius:6px;padding:4px 8px;cursor:pointer;font:inherit}
.ve-bar button:disabled{opacity:.4;cursor:default}.ve-bar button:hover:not(:disabled),.ve-pal button:hover,.ve-tabs button:hover{border-color:var(--accent,#7c9cff)}
.ve-bar .sep{width:1px;align-self:stretch;background:var(--line,#2a2f3a);margin:0 2px}
.ve-crumb{display:flex;gap:4px;align-items:center;color:var(--muted,#8b93a7)}.ve-crumb button{border:0;background:none;color:var(--accent,#7c9cff);padding:2px 4px}.ve-crumb b{color:var(--text,#e6e8ee)}
.ve-msg{margin-left:auto;color:var(--bad,#ff6b6b);min-height:1em}
.ve-main{display:flex;flex:1;min-height:0}
.ve-pal{width:170px;overflow:auto;border-right:1px solid var(--line,#2a2f3a);background:var(--panel,#171a21);padding:6px}
.ve-pal input{width:100%;margin-bottom:6px;background:var(--bg,#0f1115);color:var(--text,#e6e8ee);border:1px solid var(--line,#2a2f3a);border-radius:6px;padding:4px 6px;font:inherit}
.ve-pal h4{margin:8px 0 4px;font-size:11px;text-transform:uppercase;color:var(--muted,#8b93a7)}.ve-pal button{display:block;width:100%;text-align:left;margin-bottom:4px}.ve-pal button.off{opacity:.5}
.ve-canvas{flex:1;min-width:0;position:relative}.ve-canvas svg.ve-svg{width:100%;height:100%;display:block;touch-action:none;outline:none}
.ve-side{width:300px;display:flex;flex-direction:column;border-left:1px solid var(--line,#2a2f3a);background:var(--panel,#171a21);min-height:0}
.ve-tabs{display:flex;gap:4px;padding:6px;border-bottom:1px solid var(--line,#2a2f3a);flex-wrap:wrap}.ve-tabs button.on{border-color:var(--accent,#7c9cff);color:var(--accent,#7c9cff)}
.ve-panel{flex:1;min-height:0;overflow:auto}.ve-panel[hidden]{display:none}
.ve-props{padding:8px}.ve-props label{display:block;margin:8px 0 2px;color:var(--muted,#8b93a7);font-size:12px}
.ve-props input,.ve-props select,.ve-props textarea{width:100%;background:var(--bg,#0f1115);color:var(--text,#e6e8ee);border:1px solid var(--line,#2a2f3a);border-radius:6px;padding:4px 6px;font:inherit}
.ve-props input[type=checkbox]{width:auto}
.ve-props .bad{border-color:var(--bad,#ff6b6b)}.ve-props .err{color:var(--bad,#ff6b6b);font-size:12px;min-height:1em}
.ve-node rect.body{fill:var(--panel,#171a21);stroke:var(--line,#2a2f3a);stroke-width:1.5}.ve-node.sel rect.body{stroke:var(--accent,#7c9cff);stroke-width:2.5}
.ve-node text{fill:var(--text,#e6e8ee);font-size:12px;pointer-events:none}.ve-node text.sub{fill:var(--muted,#8b93a7);font-size:10px}
.ve-node.group rect.body{stroke-dasharray:6 4;fill:color-mix(in srgb,var(--accent,#7c9cff) 8%,transparent)}.ve-node.frame rect.body{fill:color-mix(in srgb,var(--accent,#7c9cff) 6%,transparent)}
.ve-node.off rect.body{stroke-dasharray:3 3;opacity:.7}
.ve-node.st-running rect.body{stroke:var(--accent,#7c9cff);stroke-width:3;animation:vepulse 1s infinite}
.ve-node.st-ok rect.body{stroke:var(--good,#4fd18b);stroke-width:3}.ve-node.st-error rect.body{stroke:var(--bad,#ff6b6b);stroke-width:3}
.ve-node.st-waiting rect.body,.ve-node.st-retrying rect.body{stroke:var(--warn,#e6a14f);stroke-width:3}.ve-node.st-skipped{opacity:.45}.ve-node.st-cancelled rect.body{stroke:var(--muted,#8b93a7);stroke-width:3}
.ve-node text.state{font-size:10px;fill:var(--muted,#8b93a7)}
@keyframes vepulse{50%{stroke-opacity:.4}}
.ve-mark.error{fill:var(--bad,#ff6b6b)}.ve-mark.warn{fill:var(--warn,#e6a14f)}
.ve-port{fill:var(--bg,#0f1115);stroke:var(--muted,#8b93a7);stroke-width:1.5;cursor:crosshair}.ve-port:hover{fill:var(--accent,#7c9cff)}
.ve-port.flow{stroke-dasharray:2 2}
.ve-link{fill:none;stroke:var(--muted,#8b93a7);stroke-width:2}.ve-link.sel{stroke:var(--accent,#7c9cff);stroke-width:3}.ve-link.tmp{stroke:var(--accent,#7c9cff);stroke-dasharray:5 4}
.ve-hit{fill:none;stroke:transparent;stroke-width:12;cursor:pointer}.ve-guide{stroke:var(--good,#4fd18b);stroke-width:1;stroke-dasharray:4 3}
.ve-band{fill:color-mix(in srgb,var(--accent,#7c9cff) 15%,transparent);stroke:var(--accent,#7c9cff);stroke-dasharray:4 3}
.ve-handle{fill:var(--accent,#7c9cff);cursor:nwse-resize}.ve-handle.ne,.ve-handle.sw{cursor:nesw-resize}
.ve-pv.added{fill:color-mix(in srgb,var(--good,#4fd18b) 15%,transparent);stroke:var(--good,#4fd18b);stroke-dasharray:5 3;stroke-width:2}
.ve-pv.changed{fill:none;stroke:var(--warn,#e6a14f);stroke-width:3}.ve-pv.removed{fill:color-mix(in srgb,var(--bad,#ff6b6b) 12%,transparent);stroke:var(--bad,#ff6b6b);stroke-dasharray:5 3;stroke-width:2}
.ve-pvlink{fill:none;stroke:var(--good,#4fd18b);stroke-width:2.5;stroke-dasharray:6 3}
.ve-node.html rect.body{fill:transparent}.ve-html{width:100%;height:100%;overflow:hidden;font:13px system-ui,sans-serif;color:var(--text,#e6e8ee)}
.ve-node.ghost rect.body,.ve-link.ghost{stroke-dasharray:5 4;opacity:.75}.ve-node.ghost .ve-html{opacity:.78}
.ve-ghostchip rect{fill:var(--panel,#171a21);stroke:var(--line,#2a2f3a)}.ve-ghostchip text{font-size:10px;fill:var(--muted,#8b93a7);pointer-events:none}
.ve-ga circle,.ve-gr circle{cursor:pointer;stroke-width:1.5}.ve-ga circle{fill:var(--good,#4fd18b);stroke:var(--good,#4fd18b)}.ve-gr circle{fill:var(--bad,#ff6b6b);stroke:var(--bad,#ff6b6b)}
.ve-ga path,.ve-gr path{stroke:var(--on-accent,#fff);stroke-width:1.6;fill:none;pointer-events:none}
.ve-label rect{fill:var(--panel,#171a21);stroke:var(--line,#2a2f3a);stroke-width:1}.ve-label text{font-size:10px;fill:var(--text,#e6e8ee);pointer-events:none}
.ve-tether{fill:none;stroke:var(--muted,#8b93a7);stroke-width:1.2;stroke-dasharray:3 3;opacity:.8}
.ve-presence rect{fill:none;stroke-width:2;stroke-dasharray:2 3}.ve-presence text{font-size:10px;font-weight:600}
.ve-node.flash rect.body{stroke:var(--accent,#7c9cff);stroke-width:3;animation:veflash 1.2s ease-out}
@keyframes veflash{0%{stroke-opacity:1;filter:drop-shadow(0 0 8px var(--accent,#7c9cff))}100%{stroke-opacity:.2}}
.ve-mini{position:absolute;right:12px;bottom:12px;width:160px;height:100px;border:1px solid var(--line,#2a2f3a);border-radius:8px;background:color-mix(in srgb,var(--panel,#171a21) 88%,transparent);cursor:pointer;overflow:hidden}
.ve-mini rect.it{fill:var(--muted,#8b93a7);opacity:.55}.ve-mini rect.vp{fill:color-mix(in srgb,var(--accent,#7c9cff) 18%,transparent);stroke:var(--accent,#7c9cff);stroke-width:1}
.ve-zoomctl{position:absolute;right:12px;bottom:124px;display:flex;flex-direction:column;gap:2px;border:1px solid var(--line,#2a2f3a);border-radius:8px;background:color-mix(in srgb,var(--panel,#171a21) 88%,transparent);padding:2px}
.ve-zoomctl button{background:transparent;color:var(--text,#e6e8ee);border:0;border-radius:6px;min-width:30px;height:26px;font:inherit;font-size:12px;cursor:pointer}.ve-zoomctl button:hover{background:color-mix(in srgb,var(--accent,#7c9cff) 16%,transparent)}
.ve-menu{position:absolute;z-index:30;min-width:180px;padding:4px;border:1px solid var(--line,#2a2f3a);border-radius:8px;background:var(--panel,#171a21);box-shadow:0 8px 24px rgba(0,0,0,.35);font:13px system-ui,sans-serif}
.ve-menu button{display:block;width:100%;text-align:left;background:transparent;color:var(--text,#e6e8ee);border:0;border-radius:6px;padding:6px 10px;font:inherit;cursor:pointer}
.ve-menu button:hover:not(:disabled){background:color-mix(in srgb,var(--accent,#7c9cff) 16%,transparent)}.ve-menu button:disabled{opacity:.45;cursor:default}.ve-menu button.danger{color:var(--bad,#ff6b6b)}
.ve-menu .sep{height:1px;margin:4px 6px;background:var(--line,#2a2f3a)}`;

  const el = (tag, attrs, kids) => { const e = document.createElement(tag); for (const k of Object.keys(attrs || {})) { if (k === 'text') e.textContent = attrs[k]; else if (k === 'class') e.className = attrs[k]; else e.setAttribute(k, attrs[k]); } for (const c of kids || []) e.appendChild(c); return e; };
  const sv = (tag, attrs, kids) => { const e = document.createElementNS(NS, tag); for (const k of Object.keys(attrs || {})) { if (k === 'text') e.textContent = attrs[k]; else e.setAttribute(k, attrs[k]); } for (const c of kids || []) e.appendChild(c); return e; };
  const truncate = (s, n) => (String(s).length > n ? String(s).slice(0, Math.max(1, n - 1)) + '…' : String(s));
  // where the line from a box's centre towards a point leaves the box
  const edgePoint = (r, tx, ty) => { const cx = r.x + r.w / 2, cy = r.y + r.h / 2, dx = tx - cx, dy = ty - cy; if (!dx && !dy) return { x: cx, y: cy }; const s = Math.min(dx ? (r.w / 2) / Math.abs(dx) : Infinity, dy ? (r.h / 2) / Math.abs(dy) : Infinity); return { x: cx + dx * s, y: cy + dy * s }; };
  const hashHue = (s) => { let h = 0; for (const c of String(s)) h = (h * 31 + c.charCodeAt(0)) >>> 0; return h % 360; };
  const safeId = (s) => String(s).replace(/[^a-zA-Z0-9]/g, (c) => '_' + c.charCodeAt(0).toString(16));

  function mount(host, o) {
    const ed = o.editor;
    if (!document.getElementById('ve-style')) { const s = el('style', { id: 've-style' }); s.textContent = CSS; document.head.appendChild(s); }
    const bar = el('div', { class: 've-bar' }), crumb = el('div', { class: 've-crumb' }), msg = el('div', { class: 've-msg' });
    const pal = el('div', { class: 've-pal' }), palSearch = el('input', { type: 'search', placeholder: 'Search the palette', 'aria-label': 'Search the palette' }), palList = el('div');
    pal.append(palSearch, palList);
    const props = el('div', { class: 've-props' }), ai = el('div', { 'data-slot': 'ai-chat' });
    const tabs = el('div', { class: 've-tabs' }), panels = {};
    const svg = sv('svg', { tabindex: '0', 'aria-label': 'Canvas', class: 've-svg' }), defs = sv('defs'), world = sv('g'), gridG = sv('g'), linksG = sv('g'), itemsG = sv('g'), overG = sv('g'), pvG = sv('g'), tmpG = sv('g');
    const canvas = el('div', { class: 've-canvas' }, [svg]); svg.appendChild(defs); svg.appendChild(gridG); svg.appendChild(world); world.append(linksG, itemsG, overG, pvG, tmpG);
    const side = el('div', { class: 've-side' }, [tabs]);
    const main = el('div', { class: 've-main' }, [pal, canvas, side]);
    const root_ = el('div', { class: 've' }, [bar, main]);
    if (o.bar === false) bar.hidden = true; if (o.palette === false) pal.hidden = true; if (o.side === false) side.hidden = true;
    host.appendChild(root_);
    // the floating zoom controls and the minimap (in the canvas corner)
    const mini = sv('svg', { class: 've-mini', 'aria-label': 'Minimap', viewBox: '0 0 160 100' }), zoomCtl = el('div', { class: 've-zoomctl', role: 'group', 'aria-label': 'Zoom' });
    if (o.minimap !== false) canvas.appendChild(mini); if (o.zoomControls !== false) canvas.appendChild(zoomCtl);

    function addPanel(id, title, element) {
      const p = el('div', { class: 've-panel', 'data-panel': id }, [element]); p.hidden = true; panels[id] = p; side.appendChild(p);
      const b = el('button', { type: 'button', text: title, 'data-tab': id }); b.onclick = () => showPanel(id); tabs.appendChild(b); return p;
    }
    function showPanel(id) { for (const k of Object.keys(panels)) panels[k].hidden = k !== id; for (const b of tabs.children) b.classList.toggle('on', b.dataset.tab === id); }
    addPanel('props', 'Properties', props); addPanel('ai', 'AI chat', ai); showPanel('props');
    ai.appendChild(el('p', { text: 'The AI chat is not connected for this tool.', style: 'padding:8px;color:var(--muted,#8b93a7)' }));

    const btn = (text, title, fn) => { const b = el('button', { text, title, type: 'button' }); b.onclick = fn; bar.insertBefore(b, crumb); return b; };
    let dead = false; const timers = new Set(); // the view's own timers, dropped by destroy
    const say = (t) => { if (o.say) return o.say(t); msg.textContent = t || ''; if (t) { clearTimeout(say.t); say.t = setTimeout(() => { msg.textContent = ''; }, 6000); } };
    const run = (cmd, opt) => { const r = ed.exec(cmd, opt); if (!r.ok) say(r.error); return r; };
    const sel = () => ed.selection();
    let selLink = null, clip = null, runStates = {}, marks = {}, preview = null, spaceDown = false, presence = [], flashed = new Set(), menuEl = null;
    bar.append(crumb, msg);
    const bUndo = btn('Undo', 'Ctrl+Z', () => ed.undo()), bRedo = btn('Redo', 'Ctrl+Y', () => ed.redo());
    btn('Group', 'Ctrl+G', () => doGroup()); btn('Ungroup', 'Ctrl+Shift+G', () => doUngroup());
    btn('Open group', 'Enter, or double-click a group', () => { const g = sel().filter((id) => ed.item(id).kind === 'group'); if (g.length === 1) ed.enter(g[0]); else say('Select one group to open'); });
    btn('Delete', 'Delete', () => doDelete());
    btn('Copy', 'Ctrl+C', () => { clip = ed.copy(); }); btn('Paste', 'Ctrl+V', () => clip && ed.paste(clip, { dx: 20, dy: 20 })); btn('Duplicate', 'Ctrl+D', () => sel().length && ed.duplicate());
    for (const [t, m, ti] of [['⇤', 'left', 'Align left'], ['↔', 'center', 'Align centres'], ['⇥', 'right', 'Align right'], ['⤒', 'top', 'Align top'], ['↕', 'middle', 'Align middles'], ['⤓', 'bottom', 'Align bottom']]) btn(t, ti, () => (sel().length > 1 ? run({ type: 'align', ids: sel(), mode: m }) : say('Select two or more items to align')));
    btn('−', 'Zoom out', () => zoomBy(1 / 1.25)); btn('+', 'Zoom in', () => zoomBy(1.25)); btn('Fit', 'Show everything', () => fit());
    for (const [t, ti, fn] of [['+', 'Zoom in', () => zoomBy(1.25)], ['−', 'Zoom out', () => zoomBy(1 / 1.25)], ['1:1', 'Zoom to 100%', () => zoomTo(1)], ['Fit', 'Show everything', () => fit()]]) { const b = el('button', { type: 'button', text: t, title: ti }); b.onclick = fn; zoomCtl.appendChild(b); }
    const doGroup = () => { if (!sel().length) return; const r = run({ type: 'group', ids: sel() }); if (r.ok) ed.select([r.id]); };
    const doUngroup = () => { const g = sel().filter((id) => ed.item(id).kind === 'group'); if (g.length) run({ type: 'ungroup', ids: g }); };
    const doDelete = () => { if (selLink) { const id = selLink; selLink = null; run({ type: 'disconnect', id }); } else if (sel().length) run({ type: 'delete', ids: sel() }); };

    // ---- coordinates
    const toWorld = (e) => { const r = svg.getBoundingClientRect(), v = ed.viewState(); return { x: (e.clientX - r.left - v.pan.x) / v.zoom, y: (e.clientY - r.top - v.pan.y) / v.zoom }; };
    function zoomBy(f, cx, cy) { const v = ed.viewState(), r = svg.getBoundingClientRect(), z = Math.min(4, Math.max(0.2, v.zoom * f)), mx = cx === undefined ? r.width / 2 : cx, my = cy === undefined ? r.height / 2 : cy; ed.setView({ zoom: z, pan: { x: mx - ((mx - v.pan.x) / v.zoom) * z, y: my - ((my - v.pan.y) / v.zoom) * z } }); }
    function zoomTo(z) { const v = ed.viewState(); zoomBy(z / v.zoom); }
    // an item's box on this canvas (absolute, with the height it is drawn at)
    const boxOf = (it) => { const a = ed.abs(it); return { x: a.x, y: a.y, w: it.w, h: ed.effH(it) }; };
    const shownBox = () => { const its = ed.shown(); if (!its.length) return null; const bs = its.map(boxOf); return { x: Math.min(...bs.map((b) => b.x)), y: Math.min(...bs.map((b) => b.y)), w: 0, h: 0, x2: Math.max(...bs.map((b) => b.x + b.w)), y2: Math.max(...bs.map((b) => b.y + b.h)) }; };
    function fit() {
      const b = shownBox(); if (!b) return ed.setView({ pan: { x: 40, y: 40 }, zoom: 1 });
      b.w = b.x2 - b.x; b.h = b.y2 - b.y; const r = svg.getBoundingClientRect();
      const z = Math.min(1.5, Math.max(0.2, Math.min((r.width - 80) / (b.w || 1), (r.height - 80) / (b.h || 1))));
      ed.setView({ zoom: z, pan: { x: (r.width - b.w * z) / 2 - b.x * z, y: (r.height - b.h * z) / 2 - b.y * z } });
    }
    function panTo(id) { const it = ed.item(id); if (!it) return false; const b = boxOf(it), v = ed.viewState(), r = svg.getBoundingClientRect(); ed.setView({ pan: { x: r.width / 2 - (b.x + b.w / 2) * v.zoom, y: r.height / 2 - (b.y + b.h / 2) * v.zoom } }); return true; }
    const where = () => { const r = svg.getBoundingClientRect(), v = ed.viewState(); return { x: (r.width / 2 - v.pan.x) / v.zoom - 80, y: (r.height / 2 - v.pan.y) / v.zoom - 30 }; };

    // ---- palette: every registered kind, by category, with a search; click adds at the middle of the screen, drag drops where you let go
    function drawPalette() {
      palList.textContent = ''; const by = {}, q = palSearch.value.trim().toLowerCase();
      for (const k of ed.registry.palette()) { if (q && !((k.title || k.id) + ' ' + k.id + ' ' + (k.category || '')).toLowerCase().includes(q)) continue; (by[k.category || 'other'] = by[k.category || 'other'] || []).push(k); }
      for (const c of Object.keys(by)) {
        palList.appendChild(el('h4', { text: c }));
        for (const k of by[c]) {
          const off = k.render && k.render.runnable === false, b = el('button', { text: k.title || k.id, type: 'button', draggable: 'true', title: off ? 'This kind cannot run here yet' : k.id, class: off ? 'off' : '' });
          b.onclick = () => { const w = where(), r = run({ type: 'add', kind: k.id, x: w.x, y: w.y }); if (r.ok) ed.select([r.id]); };
          b.ondragstart = (e) => e.dataTransfer.setData('text/plain', 'vr-kind:' + k.id); palList.appendChild(b);
        }
      }
      if (!palList.firstChild) palList.appendChild(el('p', { text: 'Nothing matches.', style: 'color:var(--muted,#8b93a7)' }));
    }
    palSearch.oninput = drawPalette;
    svg.addEventListener('dragover', (e) => e.preventDefault());
    svg.addEventListener('drop', (e) => { const t = e.dataTransfer.getData('text/plain'); if (!/^vr-kind:/.test(t)) return; e.preventDefault(); const p = toWorld(e), r = run({ type: 'add', kind: t.slice(8), x: p.x, y: p.y }); if (r.ok) ed.select([r.id]); });

    // ---- drawing (a full redraw per change: fine for the sizes a canvas has)
    const linkPath = (a, b) => { const dx = Math.max(40, Math.abs(b.x - a.x) / 2); return `M${a.x},${a.y} C${a.x + dx},${a.y} ${b.x - dx},${b.y} ${b.x},${b.y}`; };
    const isEdge = (it) => { const k = ed.kindOf(it); return !!(k && k.ports === 'edge'); };
    const endPos = (r, dir) => { const it = ed.item(r.item); if (!it) return null; const a = ed.abs(it), ox = a.x - it.x, oy = a.y - it.y; if (r.inside) return { x: (dir === 'out' ? it.x + it.w : it.x) + ox, y: it.y + ed.effH(it) / 2 + oy }; const p = ed.portPos(it, dir, r.port); return p ? { x: p.x + ox, y: p.y + oy } : null; };
    function drawGrid() {
      gridG.textContent = ''; const v = ed.viewState(), g = (ed.grid || 20) * v.zoom; if (!(g >= 8) || ed.grid === 0) return;
      const id = 've-grid-' + Math.random().toString(36).slice(2, 7);
      gridG.appendChild(sv('pattern', { id, width: g, height: g, patternUnits: 'userSpaceOnUse', x: v.pan.x % g, y: v.pan.y % g }, [sv('circle', { cx: 1, cy: 1, r: 1, fill: 'var(--line,#2a2f3a)' })]));
      gridG.appendChild(sv('rect', { width: '100%', height: '100%', fill: 'url(#' + id + ')', 'data-bg': '1' }));
    }
    const applyView = () => { const v = ed.viewState(); world.setAttribute('transform', `translate(${v.pan.x},${v.pan.y}) scale(${v.zoom})`); drawGrid(); drawMini(); };
    function drawCrumb() {
      crumb.textContent = ''; const bc = ed.breadcrumb();
      bc.forEach((c, i) => { if (i) crumb.appendChild(el('span', { text: '›' })); if (i === bc.length - 1) crumb.appendChild(el('b', { text: c.label })); else { const b = el('button', { text: c.label, type: 'button' }); b.onclick = () => ed.goto(c.depth); crumb.appendChild(b); } });
    }
    const isFrameKind = (it, k) => it.kind === 'group' || !!k.container || (k.render && k.render.shape === 'frame');
    // arrowheads: one marker per colour (and direction), made when first needed
    const markers = {};
    const markerFor = (color, start) => {
      const key = safeId(color) + (start ? 's' : 'e'); if (markers[key]) return markers[key];
      const id = 've-m-' + key + '-' + Math.random().toString(36).slice(2, 6);
      const m = sv('marker', { id, viewBox: '0 0 10 10', refX: start ? 1 : 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: start ? 'auto-start-reverse' : 'auto', markerUnits: 'strokeWidth' });
      m.appendChild(sv('path', { d: 'M1,1 L9,5 L1,9 z', fill: color })); defs.appendChild(m); markers[key] = 'url(#' + id + ')'; return markers[key];
    };
    const ghostChip = (x, y, ghost, ids, align) => {
      const who = 'proposed by ' + ((ghost && ghost.by) || '?'), w = Math.min(220, who.length * 5.6 + 50), g = sv('g', { class: 've-ghostchip', 'data-ghost': ids.join() });
      const x0 = align === 'end' ? x - w : x;
      g.appendChild(sv('rect', { x: x0, y: y - 9, width: w, height: 18, rx: 9 }));
      g.appendChild(sv('text', { x: x0 + 8, y: y + 3.5, text: truncate(who, 36) }));
      const acc = sv('g', { class: 've-ga', 'data-accept': ids.join() }, [sv('circle', { cx: x0 + w - 30, cy: y, r: 7 }), sv('path', { d: `M${x0 + w - 33.5},${y} l2.5,2.5 l4.5,-5` })]);
      const rej = sv('g', { class: 've-gr', 'data-reject': ids.join() }, [sv('circle', { cx: x0 + w - 11, cy: y, r: 7 }), sv('path', { d: `M${x0 + w - 14},${y - 3} l6,6 M${x0 + w - 8},${y - 3} l-6,6` })]);
      acc.appendChild(sv('title', { text: 'Accept this proposal' })); rej.appendChild(sv('title', { text: 'Reject this proposal' }));
      g.append(acc, rej); return g;
    };
    function draw() {
      linksG.textContent = ''; itemsG.textContent = ''; overG.textContent = ''; const s = new Set(sel());
      for (const l of ed.linksAt()) {
        const fi = ed.item(l.from.item), ti = ed.item(l.to.item); if (!fi || !ti) continue;
        const edge = isEdge(fi) || isEdge(ti), style = (ed.registry.linkStyle && ed.registry.linkStyle(l.link, fi, ti)) || null;
        let a, b, d;
        if (edge) { const ra = boxOf(fi), rb = boxOf(ti); a = edgePoint(ra, rb.x + rb.w / 2, rb.y + rb.h / 2); b = edgePoint(rb, ra.x + ra.w / 2, ra.y + ra.h / 2); d = `M${a.x},${a.y} L${b.x},${b.y}`; }
        else { a = endPos(l.from, 'out'); b = endPos(l.to, 'in'); if (!a || !b) continue; d = linkPath(a, b); }
        const g = sv('g', { 'data-link-kind': (l.link.props && l.link.props.kind) || '' });
        const p = sv('path', { d, class: 've-link' + (selLink === l.link.id ? ' sel' : '') + (l.link.ghost ? ' ghost' : '') + (edge ? ' edge' : ''), 'data-link': l.link.id });
        if (style) {
          let st = ''; const color = style.color || 'var(--muted,#8b93a7)';
          if (style.color) st += 'stroke:' + style.color + ';'; if (style.width) st += 'stroke-width:' + style.width + ';'; if (style.dash) st += 'stroke-dasharray:' + style.dash + ';'; if (style.opacity !== undefined) st += 'opacity:' + style.opacity + ';';
          if (st) p.setAttribute('style', st);
          if (style.arrowEnd) p.setAttribute('marker-end', markerFor(color, false)); if (style.arrowStart) p.setAttribute('marker-start', markerFor(color, true));
        }
        g.appendChild(p); const h = sv('path', { d, class: 've-hit', 'data-link': l.link.id });
        h.addEventListener('pointerdown', (e) => { e.stopPropagation(); selLink = l.link.id; ed.clearSelection(); draw(); svg.focus(); });
        g.appendChild(h);
        const mx = (a.x + b.x) / 2, my = (a.y + b.y) / 2, label = (style && style.label) || (l.link.props && l.link.props.label);
        if (label) { const t = String(label), w = Math.min(160, t.length * 5.8 + 14), lg = sv('g', { class: 've-label' }); lg.appendChild(sv('rect', { x: mx - w / 2, y: my - 9, width: w, height: 18, rx: 9 })); lg.appendChild(sv('text', { x: mx, y: my + 3.5, 'text-anchor': 'middle', text: truncate(t, 28) })); g.appendChild(lg); }
        if (l.link.ghost) g.appendChild(ghostChip(mx - 40, my + (label ? 18 : 0), l.link.ghost, [l.link.id]));
        linksG.appendChild(g);
      }
      // frames (groups, sections, containers) under everything; an inline container's members right after it
      const list = []; const walk = (p) => { const its = ed.itemsAt(p), fr = its.filter((it) => isFrameKind(it, ed.kindOf(it) || {})); for (const it of fr) { list.push(it); if (ed.isInline(it) && !ed.isClosed(it)) walk(it.id); } for (const it of its) if (!fr.includes(it)) list.push(it); };
      walk(ed.level());
      const v = ed.viewState();
      for (const it of list) {
        const k = ed.kindOf(it) || {}, frame = isFrameKind(it, k), bx = boxOf(it), h = bx.h, st = runStates[it.id], mk = marks[it.id], html = k.render && typeof k.render.html === 'function';
        const g = sv('g', { class: 've-node ' + (it.kind === 'group' ? 'group ' : frame ? 'frame ' : '') + (html ? 'html ' : '') + (it.ghost ? 'ghost ' : '') + (flashed.has(it.id) ? 'flash ' : '') + (s.has(it.id) ? 'sel ' : '') + (st ? 'st-' + st.state + ' ' : '') + (k.id ? '' : 'off'), 'data-id': it.id, 'data-kind': it.kind });
        const body = sv('rect', { class: 'body', x: bx.x, y: bx.y, width: it.w, height: h, rx: (k.render && k.render.radius) || 8 }); if (k.render && k.render.color && !s.has(it.id) && !st) body.setAttribute('style', 'stroke:' + k.render.color);
        g.appendChild(body);
        if (html) {
          const fo = sv('foreignObject', { x: bx.x, y: bx.y, width: it.w, height: h }), div = document.createElementNS ? document.createElementNS(XH, 'div') : el('div');
          div.setAttribute('class', 've-html'); div.className = 've-html';
          const ctx = Object.assign({}, o.renderCtx || {}, { editor: ed, view: api, kind: k, selected: s.has(it.id), zoom: v.zoom, box: bx, exec: run, say });
          try { k.render.html(it, div, ctx); } catch (e) { div.textContent = 'This ' + it.kind + ' cannot be drawn: ' + e.message; if (typeof console !== 'undefined') console.error(e); }
          fo.appendChild(div); g.appendChild(fo);
        } else {
          const title = (it.props && (it.props.label || it.props.title || it.props.text || it.props.name)) || k.title || it.kind;
          g.appendChild(sv('text', { x: bx.x + 10, y: bx.y + 18, text: truncate(title, Math.max(6, Math.floor(it.w / 7))) }));
          g.appendChild(sv('text', { x: bx.x + 10, y: bx.y + 32, class: 'sub', text: k.id ? (it.kind === 'group' ? 'group (sub-graph)' : k.title || it.kind) : it.kind + ' (unknown kind)' }));
        }
        if (st) { const t = sv('text', { x: bx.x + 10, y: bx.y + h - 8, class: 'state', text: st.text || st.state }); if (st.title) t.appendChild(sv('title', { text: st.title })); g.appendChild(t); }
        if (mk) { const c = sv('circle', { class: 've-mark ' + mk.level, cx: bx.x + it.w - 8, cy: bx.y + 8, r: 5 }); c.appendChild(sv('title', { text: mk.text })); g.appendChild(c); }
        if (!isEdge(it)) {
          const ports = ed.portsOf(it);
          for (const dir of ['in', 'out']) for (const p of ports[dir]) {
            const pp0 = ed.portPos(it, dir, p.name); if (!pp0) continue; const pp = { x: pp0.x + bx.x - it.x, y: pp0.y + bx.y - it.y };
            const c = sv('circle', { class: 've-port' + (p.type === 'flow' ? ' flow' : ''), cx: pp.x, cy: pp.y, r: 5, 'data-port': p.name, 'data-dir': dir, 'data-item': it.id }); c.appendChild(sv('title', { text: p.name + ': ' + (p.type || 'any') + (p.many ? ' (many)' : '') + (p.required ? ' (required)' : '') })); g.appendChild(c);
            g.appendChild(sv('text', { class: 'sub', x: dir === 'in' ? pp.x + 8 : pp.x - 8, y: pp.y + 3, 'text-anchor': dir === 'in' ? 'start' : 'end', text: truncate(p.label || p.name, 14) }));
          }
        } else if (s.has(it.id) && s.size === 1) { // one universal out-port handle to start a link from (the item itself takes links)
          const c = sv('circle', { class: 've-port edge', cx: bx.x + it.w, cy: bx.y + h / 2, r: 6, 'data-port': 'out', 'data-dir': 'out', 'data-item': it.id }); c.appendChild(sv('title', { text: 'Drag to another item to link them' })); g.appendChild(c);
        }
        if (k.render && typeof k.render.attachTo === 'function') { // a tether to the item this one hangs off
          const about = ed.item(k.render.attachTo(it)); if (about && ed.levelOf(about) === ed.level()) { const rb = boxOf(about), from = { x: bx.x + 24, y: bx.y }, to = edgePoint(rb, from.x, from.y); overG.appendChild(sv('path', { class: 've-tether', 'data-about': about.id, 'data-from': it.id, d: `M${from.x},${from.y} C${from.x},${(from.y + to.y) / 2} ${to.x},${(from.y + to.y) / 2} ${to.x},${to.y}` })); overG.appendChild(sv('circle', { class: 've-tether-dot', cx: to.x, cy: to.y, r: 3, fill: 'var(--muted,#8b93a7)' })); }
        }
        if (it.ghost) g.appendChild(ghostChip(bx.x + it.w - 6, bx.y - 2, it.ghost, [it.id], 'end'));
        const resizable = s.has(it.id) && s.size === 1 && ((k.render && k.render.resizable) || it.kind === 'group');
        if (resizable) for (const [corner, cx, cy] of [['nw', bx.x, bx.y], ['ne', bx.x + it.w, bx.y], ['sw', bx.x, bx.y + h], ['se', bx.x + it.w, bx.y + h]]) g.appendChild(sv('rect', { class: 've-handle ' + corner, x: cx - 6, y: cy - 6, width: 12, height: 12, rx: 2, 'data-handle': it.id, 'data-corner': corner }));
        itemsG.appendChild(g);
      }
      for (const p of presence) { // who else is looking where
        const color = p.color || `hsl(${hashHue(p.by)} 70% 60%)`;
        for (const id of p.ids || []) { const it = ed.item(id); if (!it) continue; const bx = boxOf(it), g = sv('g', { class: 've-presence', 'data-by': p.by }); g.appendChild(sv('rect', { x: bx.x - 4, y: bx.y - 4, width: it.w + 8, height: bx.h + 8, rx: 10, style: 'stroke:' + color })); g.appendChild(sv('text', { x: bx.x - 2, y: bx.y - 8, text: p.by, style: 'fill:' + color })); overG.appendChild(g); }
      }
      drawPreview(); drawMini();
    }
    function drawPreview() {
      pvG.textContent = ''; if (!preview) return;
      const pitems = {}; for (const it of preview.added || []) pitems[it.id] = it;
      for (const it of preview.added || []) { const k = ed.kindOf(it) || {}; pvG.appendChild(sv('rect', { class: 've-pv added', x: it.x, y: it.y, width: it.w, height: ed.effH(it), rx: 8 })); pvG.appendChild(sv('text', { x: it.x + 10, y: it.y + 18, class: 'sub', fill: 'currentColor', text: 'new: ' + truncate((it.props && (it.props.label || it.props.title)) || k.title || it.kind, 22) })); }
      for (const id of preview.changed || []) { const it = ed.item(id); if (it) { const b = boxOf(it); pvG.appendChild(sv('rect', { class: 've-pv changed', x: b.x - 3, y: b.y - 3, width: it.w + 6, height: b.h + 6, rx: 10 })); } }
      for (const id of preview.removed || []) { const it = ed.item(id); if (it) { const b = boxOf(it); pvG.appendChild(sv('rect', { class: 've-pv removed', x: b.x, y: b.y, width: it.w, height: b.h, rx: 8 })); } }
      const posOf = (end, dir) => { const it = pitems[end.item] || ed.item(end.item); return it ? ed.portPos(it, dir, end.port) : null; };
      for (const l of preview.links || []) { const a = posOf(l.from, 'out'), b = posOf(l.to, 'in'); if (a && b) pvG.appendChild(sv('path', { class: 've-pvlink', d: linkPath(a, b) })); }
    }
    function drawMini() {
      if (o.minimap === false) return; mini.textContent = '';
      const b = shownBox(), r = svg.getBoundingClientRect(), v = ed.viewState(); if (!b || !r.width) return;
      const vw = r.width / v.zoom, vh = r.height / v.zoom, vx = -v.pan.x / v.zoom, vy = -v.pan.y / v.zoom;
      const x1 = Math.min(b.x, vx), y1 = Math.min(b.y, vy), x2 = Math.max(b.x2, vx + vw), y2 = Math.max(b.y2, vy + vh), sc = Math.min(150 / ((x2 - x1) || 1), 90 / ((y2 - y1) || 1));
      const ox = (160 - (x2 - x1) * sc) / 2 - x1 * sc, oy = (100 - (y2 - y1) * sc) / 2 - y1 * sc;
      for (const it of ed.shown()) { const bx = boxOf(it); mini.appendChild(sv('rect', { class: 'it', x: bx.x * sc + ox, y: bx.y * sc + oy, width: Math.max(2, bx.w * sc), height: Math.max(2, bx.h * sc), rx: 1 })); }
      mini.appendChild(sv('rect', { class: 'vp', x: vx * sc + ox, y: vy * sc + oy, width: vw * sc, height: vh * sc, rx: 2 }));
      mini.onclick = (e) => { const mr = mini.getBoundingClientRect(), px = ((e.clientX - mr.left) * (160 / (mr.width || 160)) - ox) / sc, py = ((e.clientY - mr.top) * (100 / (mr.height || 100)) - oy) / sc; ed.setView({ pan: { x: r.width / 2 - px * v.zoom, y: r.height / 2 - py * v.zoom } }); };
    }

    // ---- the property panel, from the schema (the core decides the fields; invalid values show the schema's message)
    function drawProps() {
      props.textContent = ''; const ids = sel();
      if (!ids.length) { props.appendChild(el('p', { text: selLink ? 'A wire is selected: Delete removes it.' : 'Nothing selected. Click an item, shift-click for more, or drag a box.', style: 'color:var(--muted,#8b93a7)' })); return; }
      const fields = ed.propertySpec(ids);
      props.appendChild(el('div', { text: ids.length > 1 ? ids.length + ' items' : (ed.kindOf(ed.item(ids[0])) || {}).title || ed.item(ids[0]).kind, style: 'font-weight:600' }));
      if (ids.length === 1) props.appendChild(el('div', { text: 'id ' + ids[0], style: 'font-size:11px;color:var(--muted,#8b93a7)' }));
      if (!fields.length) props.appendChild(el('p', { text: ids.length > 1 ? 'Select items of one kind to edit them together.' : 'No properties.', style: 'color:var(--muted,#8b93a7)' }));
      for (const f of fields) {
        if (f.schema && f.schema.hidden) continue;
        const err = el('div', { class: 'err' }); let inp;
        const toText = (v) => (f.type === 'array' ? (v || []).map((x) => (typeof x === 'string' ? x : JSON.stringify(x))).join('\n') : f.type === 'object' ? JSON.stringify(v || {}) : v === undefined ? '' : String(v));
        if (f.enum) { inp = el('select'); if (f.mixed || !f.required) inp.appendChild(el('option', { value: '', text: f.mixed ? '(mixed)' : '' })); for (const e of f.enum) inp.appendChild(el('option', { value: String(e), text: String(e) })); inp.value = f.mixed || f.value === undefined ? '' : String(f.value); }
        else if (f.type === 'boolean') { inp = el('input', { type: 'checkbox' }); inp.checked = f.value === true; }
        else if (f.type === 'number' || f.type === 'integer') { inp = el('input', { type: 'number' }); const mn = f.schema.minimum !== undefined ? f.schema.minimum : f.schema.min, mx = f.schema.maximum !== undefined ? f.schema.maximum : f.schema.max; if (mn !== undefined) inp.min = mn; if (mx !== undefined) inp.max = mx; inp.value = f.mixed ? '' : toText(f.value); if (f.mixed) inp.placeholder = '(mixed)'; }
        else if (f.type === 'array' || f.type === 'object' || !f.schema.maxLength || f.schema.maxLength > 120) { inp = el('textarea', { rows: f.type === 'string' ? 4 : 3 }); inp.value = f.mixed ? '' : toText(f.value); if (f.mixed) inp.placeholder = '(mixed)'; }
        else { inp = el('input', { type: 'text' }); inp.value = f.mixed ? '' : toText(f.value); if (f.mixed) inp.placeholder = '(mixed)'; }
        inp.onchange = () => {
          let v;
          if (f.type === 'boolean') v = inp.checked;
          else if (f.type === 'number' || f.type === 'integer') v = inp.value === '' ? undefined : Number(inp.value);
          else if (f.type === 'array') v = inp.value.split('\n').map((x) => x.trim()).filter(Boolean).map((x) => { if (/^[{["]/.test(x)) { try { return JSON.parse(x); } catch { /* a plain line */ } } return x; });
          else if (f.type === 'object') { try { v = inp.value.trim() ? JSON.parse(inp.value) : undefined; } catch { err.textContent = 'That is not valid JSON'; inp.classList.add('bad'); return; } }
          else v = inp.value;
          const r = ed.exec({ type: 'setProp', ids, key: f.key, value: v });
          if (!r.ok) { err.textContent = r.error; inp.classList.add('bad'); } else { err.textContent = ''; inp.classList.remove('bad'); }
        };
        props.appendChild(el('label', { text: f.title + (f.required ? ' *' : '') })); props.appendChild(inp); props.appendChild(err);
      }
    }
    const refresh = () => { draw(); drawCrumb(); bUndo.disabled = !ed.history().canUndo; bRedo.disabled = !ed.history().canRedo; };

    // ---- the right-click menu (entries come from the tool)
    function closeMenu() { if (menuEl) { menuEl.remove(); menuEl = null; } }
    function openMenu(e, p) {
      closeMenu(); if (!o.contextMenu) return;
      const n = e.target.closest && e.target.closest('.ve-node'), lk = e.target.closest && e.target.closest('.ve-hit');
      const info = { item: n ? n.dataset.id : null, link: lk ? lk.dataset.link : null, x: e.clientX, y: e.clientY, world: p, selection: sel() };
      if (info.item && !sel().includes(info.item)) ed.select([info.item]);
      const entries = o.contextMenu(info) || []; if (!entries.length) return;
      const r = canvas.getBoundingClientRect(), m = el('div', { class: 've-menu', role: 'menu' });
      for (const en of entries) {
        if (en.sep) { m.appendChild(el('div', { class: 'sep' })); continue; }
        const b = el('button', { type: 'button', text: en.label, class: en.danger ? 'danger' : '', role: 'menuitem' }); b.disabled = !!en.disabled;
        b.onclick = () => { closeMenu(); try { en.action(info); } catch (x) { say(x.message); } }; m.appendChild(b);
      }
      m.style.left = Math.max(0, Math.min(e.clientX - r.left, (r.width || 1e9) - 200)) + 'px'; m.style.top = Math.max(0, Math.min(e.clientY - r.top, (r.height || 1e9) - 40 * entries.length)) + 'px';
      canvas.appendChild(m); menuEl = m;
    }

    // ---- pointer: drag items, resize, draw links, box select, pan
    let gesture = null;
    const tmp = (n) => { tmpG.textContent = ''; if (n) tmpG.appendChild(n); };
    const inField = (t) => { let n = t; while (n && n !== svg) { const tag = String(n.tagName || n.tag || '').toLowerCase(); if (['input', 'textarea', 'button', 'select', 'a', 'label'].includes(tag) || (n.dataset && n.dataset.nodrag !== undefined)) return true; n = n.parentNode; } return false; };
    svg.addEventListener('pointerdown', (e) => {
      closeMenu(); const p = toWorld(e), t = e.target;
      if (inField(t)) return; // a field inside an item's HTML body: the browser has it
      svg.focus();
      if (e.button === 1 || e.button === 2 || spaceDown) { gesture = { type: 'pan', sx: e.clientX, sy: e.clientY, pan: ed.viewState().pan, moved: false }; svg.setPointerCapture(e.pointerId); return; }
      const ga = t.closest && t.closest('.ve-ga'), gr = t.closest && t.closest('.ve-gr');
      if (ga || gr) { e.stopPropagation(); const ids = ((ga || gr).dataset[ga ? 'accept' : 'reject'] || '').split(',').filter(Boolean); if (ga && o.onAccept) o.onAccept(ids); if (gr && o.onReject) o.onReject(ids); return; }
      const handle = t.closest && t.closest('.ve-handle');
      if (handle) { const it = ed.item(handle.dataset.handle); gesture = { type: 'resize', id: it.id, corner: handle.dataset.corner || 'se', sx: p.x, sy: p.y, x: it.x, y: it.y, w: it.w, h: it.h, key: 'resize:' + it.id + ':' + Date.now() }; ed.endGesture(); svg.setPointerCapture(e.pointerId); return; }
      const portEl = t.closest && t.closest('.ve-port');
      if (portEl && portEl.dataset.dir === 'out') { gesture = { type: 'link', item: portEl.dataset.item, port: portEl.dataset.port }; svg.setPointerCapture(e.pointerId); return; }
      const nodeEl = t.closest && t.closest('.ve-node');
      if (nodeEl) {
        const id = nodeEl.dataset.id; selLink = null;
        if (e.shiftKey) ed.select([id], 'toggle'); else if (!sel().includes(id)) ed.select([id]);
        const ids = sel().filter((x) => ed.item(x)); if (!ids.length) return;
        gesture = { type: 'drag', sx: p.x, sy: p.y, ids, drag: ed.beginDrag(ids), moved: false, alt: e.altKey }; svg.setPointerCapture(e.pointerId); return;
      }
      selLink = null; if (!e.shiftKey) ed.clearSelection(); else draw();
      gesture = { type: 'band', sx: p.x, sy: p.y, add: e.shiftKey }; svg.setPointerCapture(e.pointerId);
    });
    svg.addEventListener('pointermove', (e) => {
      if (!gesture) return; const p = toWorld(e);
      if (gesture.type === 'pan') { if (Math.hypot(e.clientX - gesture.sx, e.clientY - gesture.sy) > 3) gesture.moved = true; ed.setView({ pan: { x: gesture.pan.x + e.clientX - gesture.sx, y: gesture.pan.y + e.clientY - gesture.sy } }); return; }
      if (gesture.type === 'drag') {
        const dx = p.x - gesture.sx, dy = p.y - gesture.sy; if (!gesture.moved && Math.hypot(dx, dy) * ed.viewState().zoom < 3) return; gesture.moved = true;
        const r = gesture.drag.move(dx, dy, { grid: e.altKey ? false : undefined, items: e.altKey ? false : undefined });
        tmp(null); for (const gd of r.guides || []) tmpG.appendChild(sv('line', Object.assign({ class: 've-guide' }, gd.axis === 'x' ? { x1: gd.at, x2: gd.at, y1: -1e5, y2: 1e5 } : { y1: gd.at, y2: gd.at, x1: -1e5, x2: 1e5 })));
        return;
      }
      if (gesture.type === 'resize') {
        const g = gesture, k = ed.kindOf(ed.item(g.id)) || {}, min = k.minSize || [20, 20], dx = p.x - g.sx, dy = p.y - g.sy, c = g.corner;
        let x = g.x, y = g.y, w = g.w, h = g.h;
        if (c.includes('e')) w = g.w + dx; if (c.includes('s')) h = g.h + dy;
        if (c.includes('w')) { w = g.w - dx; x = g.x + dx; } if (c.includes('n')) { h = g.h - dy; y = g.y + dy; }
        if (k.render && k.render.keepAspect && g.w && g.h) { const ratio = g.w / g.h; if (Math.abs(w - g.w) >= Math.abs(h - g.h) * ratio) h = w / ratio; else w = h * ratio; if (c.includes('w')) x = g.x + g.w - w; if (c.includes('n')) y = g.y + g.h - h; }
        if (w < min[0]) { if (c.includes('w')) x = g.x + g.w - min[0]; w = min[0]; } if (h < min[1]) { if (c.includes('n')) y = g.y + g.h - min[1]; h = min[1]; }
        const r = ed.exec({ type: 'resize', id: g.id, x, y, w, h, snap: !e.altKey }, { mergeKey: g.key }); if (!r.ok) say(r.error); return;
      }
      if (gesture.type === 'link') { const it = ed.item(gesture.item), bx = boxOf(it); const a = isEdge(it) ? edgePoint(bx, p.x, p.y) : (() => { const pp = ed.portPos(it, 'out', gesture.port); return { x: pp.x + bx.x - it.x, y: pp.y + bx.y - it.y }; })(); tmp(sv('path', { d: isEdge(it) ? `M${a.x},${a.y} L${p.x},${p.y}` : linkPath(a, p), class: 've-link tmp' })); return; }
      if (gesture.type === 'band') tmp(sv('rect', { class: 've-band', x: Math.min(gesture.sx, p.x), y: Math.min(gesture.sy, p.y), width: Math.abs(p.x - gesture.sx), height: Math.abs(p.y - gesture.sy) }));
    });
    const endGesture = (e) => {
      if (!gesture) return; const g = gesture; gesture = null; const p = toWorld(e); tmp(null);
      if (g.type === 'pan') { lastPanMoved = g.moved; }
      if (g.type === 'drag') { g.drag.end(); if (g.moved && o.onDragEnd) o.onDragEnd(g.ids, p); }
      if (g.type === 'resize') ed.endGesture();
      if (g.type === 'link') {
        const over = ed.hitTest(p.x, p.y), oi = over && ed.item(over);
        if (oi && oi.id !== g.item && isEdge(oi)) run({ type: 'connect', from: { item: g.item, port: g.port }, to: { item: oi.id, port: 'in' } });
        else { const t = ed.portAt(p.x, p.y, 14 / ed.viewState().zoom, 'in'); if (t && t.item !== g.item) run({ type: 'connect', from: { item: g.item, port: g.port }, to: { item: t.item, port: t.port } }); else draw(); }
      }
      if (g.type === 'band') { const ids = ed.boxSelect({ x: g.sx, y: g.sy, w: p.x - g.sx, h: p.y - g.sy }, { mode: 'touch' }); if (Math.hypot(p.x - g.sx, p.y - g.sy) > 3 && (ids.length || !g.add)) ed.select(ids, g.add ? 'add' : 'set'); }
    };
    let lastPanMoved = false;
    svg.addEventListener('pointerup', endGesture); svg.addEventListener('pointercancel', endGesture);
    svg.addEventListener('contextmenu', (e) => { e.preventDefault(); if (lastPanMoved) { lastPanMoved = false; return; } openMenu(e, toWorld(e)); });
    svg.addEventListener('dblclick', (e) => { if (inField(e.target)) return; const n = e.target.closest && e.target.closest('.ve-node'); if (!n) return; const it = ed.item(n.dataset.id); if (!it) return; if (o.onEdit) o.onEdit(it); else if (it.kind === 'group') ed.enter(it.id); });
    svg.addEventListener('wheel', (e) => { if (inField(e.target)) return; e.preventDefault(); const r = svg.getBoundingClientRect(); if (e.ctrlKey || e.metaKey || !o.wheelPans) zoomBy(e.deltaY < 0 ? 1.1 : 1 / 1.1, e.clientX - r.left, e.clientY - r.top); else { const v = ed.viewState(); ed.setView({ pan: { x: v.pan.x - e.deltaX, y: v.pan.y - e.deltaY } }); } }, { passive: false });
    svg.addEventListener('keyup', (e) => { if (e.key === ' ') spaceDown = false; });
    svg.addEventListener('keydown', (e) => {
      if (e.target !== svg && inField(e.target)) return; // typing in an item's field
      const ctrl = e.ctrlKey || e.metaKey, k = e.key.toLowerCase(), ids = sel(); let used = true;
      if (e.key === ' ') spaceDown = true;
      else if (ctrl && k === 'z') (e.shiftKey ? ed.redo() : ed.undo()); else if (ctrl && k === 'y') ed.redo();
      else if (ctrl && k === 'a') ed.selectAll(); else if (ctrl && k === 'c') clip = ed.copy();
      else if (ctrl && k === 'x') { if (ids.length) clip = ed.cut(); } else if (ctrl && k === 'v') { if (clip) ed.paste(clip, { dx: 20, dy: 20 }); }
      else if (ctrl && k === 'd') ed.duplicate(); else if (ctrl && k === 'g') (e.shiftKey ? doUngroup() : doGroup());
      else if (e.key === 'Delete' || e.key === 'Backspace') doDelete();
      else if (e.key.startsWith('Arrow') && ids.length) { const s = e.shiftKey ? (ed.grid || 20) : 1, d = { ArrowLeft: [-s, 0], ArrowRight: [s, 0], ArrowUp: [0, -s], ArrowDown: [0, s] }[e.key]; run({ type: 'move', ids, dx: d[0], dy: d[1] }, { mergeKey: 'key:' + ids.join() }); }
      else if (e.key === 'Enter' && ids.length === 1 && (ed.item(ids[0]).kind === 'group' || o.onEdit)) { if (o.onEdit && ed.item(ids[0]).kind !== 'group') o.onEdit(ed.item(ids[0])); else ed.enter(ids[0]); }
      else if (e.key === 'Escape') { if (menuEl) closeMenu(); else if (selLink) { selLink = null; draw(); } else if (ids.length) ed.clearSelection(); else ed.leave(); }
      else used = false;
      if (used) e.preventDefault();
    });

    const offs = [ed.on('change', () => { drawProps(); refresh(); }), ed.on('select', () => { selLink = null; draw(); drawProps(); }), ed.on('view', () => { applyView(); draw(); drawCrumb(); }), ed.on('history', refresh), ed.on('load', () => { drawPalette(); selLink = null; preview = null; runStates = {}; marks = {}; })];
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => applyView()) : null; if (ro) ro.observe(svg);
    const api = {
      aiSlot: ai, element: root_, bar, canvas, svg, say, fit, panTo, zoomTo, zoomBy, showPanel, addPanel, toWorld, closeMenu,
      addButton: (text, title, fn) => btn(text, title, fn),
      addSeparator: () => bar.insertBefore(el('span', { class: 'sep' }), crumb),
      setRunStates: (m) => { runStates = m || {}; draw(); },
      setMarks: (m) => { marks = m || {}; draw(); },
      setPreview: (p) => { preview = p || null; drawPreview(); },
      setPresence: (list) => { presence = Array.isArray(list) ? list : []; draw(); },
      // (the fade timer is dropped by destroy: a draw after the view is gone has no document to draw into)
      highlight: (ids, ms) => { for (const id of ids || []) flashed.add(id); draw(); timers.add(setTimeout(() => { if (dead) return; for (const id of ids || []) flashed.delete(id); draw(); }, ms || 1400)); },
      selectedLink: () => selLink,
      redraw: () => { drawPalette(); refresh(); drawProps(); },
      destroy() { dead = true; for (const t of timers) clearTimeout(t); timers.clear(); clearTimeout(say.t); for (const f of offs) f(); if (ro) ro.disconnect(); closeMenu(); root_.remove(); },
    };
    ed.setView({ pan: { x: 40, y: 40 }, zoom: 1 }); drawPalette(); drawProps(); refresh(); applyView();
    return api;
  }
  root.VrEditorView = { mount, edgePoint };
})(typeof self !== 'undefined' ? self : this);
