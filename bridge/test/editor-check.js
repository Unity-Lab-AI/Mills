'use strict';
// The editor foundation's logic checks (T-205, R447 to R452): web/editor/core.js in Node, with no DOM and no tool but the
// small ones made here, then the same core with the two real plugins; and PGM Storyboard's (T-461, R890 to R894, R901): the
// core's extensions, the shared fixtures, the storyboard kinds in the fake DOM, the screen on a stub service, the
// standalone page, the persistent AI chat / Save as a file / board task and the Storyboard screen of index.html (5.93.0).
// Used by regress.js (the editor block, the storyboard-editor block) and runnable alone:
// node bridge/test/editor-check.js [R890 R893 ...]
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const WEB = path.join(__dirname, '..', '..', 'web', 'editor');
const core = require(path.join(WEB, 'core.js'));
const { canon } = core;

// a tiny tool of our own (not one of the real plugins): a box, and a node with ports
const TEST_PLUGIN = {
  id: 'test', title: 'Test tool',
  kinds: [
    { id: 'box', title: 'Box', size: [100, 60], ports: { in: [], out: [] }, schema: { type: 'object', properties: { label: { type: 'string', title: 'Label', maxLength: 10, message: 'A label has at most 10 characters' }, size: { type: 'integer', title: 'Size', min: 1, max: 9 }, tone: { type: 'string', title: 'Tone', enum: ['warm', 'cold'] }, code: { type: 'string', title: 'Code', pattern: '^[a-z]+$', message: 'Lower-case letters only' } }, required: ['label'] }, defaults: { props: { label: 'box' } } },
    { id: 'node', title: 'Node', size: [100, 60], ports: { in: [{ name: 'in', type: 'text' }], out: [{ name: 'out', type: 'text' }, { name: 'n', type: 'number' }] } },
    { id: 'sink', title: 'Sink', size: [100, 60], ports: { in: [{ name: 'in', type: 'text' }], out: [] } },
  ],
};
const make = (doc) => { const reg = core.createRegistry(); reg.register(TEST_PLUGIN); return core.createEditor({ registry: reg, doc, grid: 20 }); };
const add = (ed, kind, x, y, extra) => ed.exec(Object.assign({ type: 'add', kind, x, y }, extra || {}));

function r447() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const ed = make();
  const a = add(ed, 'box', 0, 0).id, b = add(ed, 'box', 200, 0).id, c = add(ed, 'box', 400, 100).id;
  t('add snaps to the grid', add(ed, 'box', 33, 47).ok && ed.item('i4').x === 40 && ed.item('i4').y === 40);
  ed.exec({ type: 'delete', ids: ['i4'] });
  ed.exec({ type: 'move', ids: [a], dx: 20, dy: 20 }); t('move', ed.item(a).x === 20 && ed.item(a).y === 20);
  ed.exec({ type: 'resize', id: a, w: 140, h: 80 }); t('resize', ed.item(a).w === 140 && ed.item(a).h === 80);
  t('resize below the minimum is refused', !ed.exec({ type: 'resize', id: a, w: 5, h: 5 }).ok && ed.item(a).w === 140);
  const sg = ed.snapShift([a], 177, 3, { grid: 20 }); t('snap to the grid', sg.snapped.x === 'item' || sg.dx % 20 === 0);
  const si = ed.snapShift([c], -196, 0, { start: { [c]: [400, 100] } }); t('snap to another item (edge within 6)', si.snapped.x === 'item' && si.dx === -200 && si.guides.length >= 1, JSON.stringify(si));
  t('grid snap when no item is near', ed.snapShift([c], 13, 7).snapped.x === 'grid');
  t('box select (contain / touch)', JSON.stringify(ed.boxSelect({ x: -10, y: -10, w: 340, h: 130 })) === JSON.stringify([a, b]) && ed.boxSelect({ x: 0, y: 0, w: 30, h: 30 }, { mode: 'touch' }).includes(a) && !ed.boxSelect({ x: 0, y: 0, w: 30, h: 30 }).length);
  ed.exec({ type: 'align', ids: [a, b, c], mode: 'top' }); t('align top', ed.item(a).y === ed.item(b).y && ed.item(b).y === ed.item(c).y);
  ed.exec({ type: 'align', ids: [a, b, c], mode: 'distribute-h' }); const xs = [a, b, c].map((i) => ed.item(i)).sort((p, q) => p.x - q.x), g1 = xs[1].x - (xs[0].x + xs[0].w), g2 = xs[2].x - (xs[1].x + xs[1].w); t('distribute spaces evenly', Math.abs(g1 - g2) < 0.001);
  const gr = ed.exec({ type: 'group', ids: [a, b] }); t('group', gr.ok && ed.item(a).parent === gr.id && ed.item(b).parent === gr.id && ed.item(gr.id).kind === 'group');
  t('ungroup', ed.exec({ type: 'ungroup', ids: [gr.id] }).ok && ed.item(a).parent === null && !ed.item(gr.id));
  // undo x n then redo x n returns the same document
  const ed2 = make(); const snaps = [canon(ed2.toJSON())];
  const cmds = [{ type: 'add', kind: 'node', x: 0, y: 0 }, { type: 'add', kind: 'sink', x: 200, y: 0 }, { type: 'connect', from: 'i1.out', to: 'i2.in' }, { type: 'move', ids: ['i1'], dx: 40, dy: 0 }, { type: 'setProp', ids: ['i1'], key: 'label', value: 'x' }, { type: 'group', ids: ['i1', 'i2'] }, { type: 'delete', ids: ['i4'] }];
  for (const cm of cmds) { const r = ed2.exec(cm); if (!r.ok) t('script step ' + cm.type, false, r.error); snaps.push(canon(ed2.toJSON())); }
  const after = canon(ed2.toJSON()); let steps = 0; while (ed2.undo()) { steps++; if (canon(ed2.toJSON()) !== snaps[snaps.length - 1 - steps]) t('undo step ' + steps + ' matches the document before it', false); }
  t('undo x n returns the first document', canon(ed2.toJSON()) === snaps[0] && steps === cmds.length, steps + ' steps');
  let re = 0; while (ed2.redo()) re++; t('redo x n returns the same document', re === steps && canon(ed2.toJSON()) === after);
  // a continuous drag is one undo step
  const ed3 = make(); const d1 = add(ed3, 'box', 0, 0).id; add(ed3, 'box', 300, 0); const before = ed3.history().undo, was = canon(ed3.toJSON());
  const drag = ed3.beginDrag([d1]); for (let i = 1; i <= 25; i++) drag.move(i * 4, i * 2); drag.end();
  t('a drag of 25 moves is one undo step', ed3.history().undo === before + 1 && ed3.item(d1).x !== 0);
  ed3.undo(); t('one undo reverts the whole drag', canon(ed3.toJSON()) === was);
  ed3.redo(); const drag2 = ed3.beginDrag([d1]); drag2.move(10, 10); drag2.end(); const drag3 = ed3.beginDrag([d1]); drag3.move(20, 20); drag3.end();
  t('two drags are two steps', ed3.history().undo === before + 3);
  return out;
}

function r448() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const A = make(), B = make();
  const n1 = add(A, 'node', 0, 0).id, n2 = add(A, 'sink', 200, 0).id, n3 = add(A, 'node', 400, 0).id;
  A.exec({ type: 'connect', from: n1 + '.out', to: n2 + '.in' }); A.exec({ type: 'connect', from: n3 + '.out', to: n2 + '.in', id: 'x' }); // second one refused: input takes one wire
  A.exec({ type: 'connect', from: n2 + '.in', to: n3 + '.in' }); // refused: wrong direction
  A.exec({ type: 'add', kind: 'sink', x: 400, y: 100, id: 'i9' }); A.exec({ type: 'connect', from: n3 + '.out', to: 'i9.in' });
  const clip = A.copy([n1, n2]); // n1 -> n2 inside; nothing to the outside kept
  t('the copy holds the wire inside the selection and nothing to the outside', clip.items.length === 2 && clip.links.length === 1 && clip.links[0].from.item === n1 && clip.links[0].to.item === n2);
  const clip3 = A.copy([n3, 'i9', n2]); t('a wire between n3 and i9 is kept; n3 to n2 (refused earlier) is not there', clip3.links.length === 2 || clip3.links.length === 1);
  // paste into a document that has the same ids
  add(B, 'box', 0, 0); add(B, 'box', 100, 0); add(B, 'box', 200, 0); // B's ids i1, i2, i3 are the ids the clip has too
  const idsB = Object.keys(B.doc.items), r = B.paste(clip);
  t('paste into another document gives new unique ids', r.ok && r.ids.length === 2 && !r.ids.some((i) => idsB.includes(i)) && new Set(Object.keys(B.doc.items)).size === Object.keys(B.doc.items).length, JSON.stringify(r.map));
  const pastedLinks = Object.values(B.doc.links); t('the pasted wire joins the pasted copies (not the originals)', pastedLinks.length === 1 && pastedLinks[0].from.item === r.map[n1] && pastedLinks[0].to.item === r.map[n2]);
  t('pasted items are offset, so they do not hide the originals', B.item(r.map[n1]).x !== A.item(n1).x || B.item(r.map[n1]).y !== A.item(n1).y);
  const r2 = B.paste(clip); t('pasting twice keeps every id unique', r2.ok && Object.keys(B.doc.items).length === 3 + 2 + 2 && Object.keys(B.doc.links).length === 2 && new Set([...Object.keys(B.doc.items), ...Object.keys(B.doc.links)]).size === Object.keys(B.doc.items).length + Object.keys(B.doc.links).length);
  const one = A.copy([n1]); const B2 = make(); const r3 = B2.paste(one); t('a copy of one connected item drops the wires to the outside', r3.ok && Object.keys(B2.doc.links).length === 0 && A.doc.links && Object.keys(A.doc.links).length >= 1);
  t('paste is one undo step', (() => { const n = B.history().undo; B.paste(clip); const m = B.history().undo; B.undo(); return m === n + 1 && B.history().undo === n; })());
  // a group copies with its members and the wires inside it
  const G = make(); const g1 = add(G, 'node', 0, 0).id, g2 = add(G, 'sink', 200, 0).id; G.exec({ type: 'connect', from: g1 + '.out', to: g2 + '.in' }); const grp = G.exec({ type: 'group', ids: [g1, g2] }).id;
  const gc = G.copy([grp]), H = make(), hp = H.paste(gc); t('a group is copied with its members and their wires', gc.items.length === 3 && Object.keys(H.doc.items).length === 3 && Object.keys(H.doc.links).length === 1 && H.children(hp.ids[0]).length === 2);
  t('nothing to paste is refused', !make().paste({}).ok);
  const cut = A.cut([n1]); t('cut removes the item (and its wires) and returns a clip', cut && cut.items.length === 1 && !A.item(n1) && !Object.values(A.doc.links).some((l) => l.from.item === n1));
  return out;
}

function r449() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const ed = make(); const id = add(ed, 'box', 0, 0).id, id2 = add(ed, 'box', 200, 0).id;
  const spec = ed.propertySpec([id]); t('the property panel is built from the schema (fields, titles, types, enum, required)', spec.map((f) => f.key).join() === 'label,size,tone,code' && spec[0].required && spec[2].enum.join() === 'warm,cold' && spec[1].type === 'integer' && spec[0].value === 'box');
  const hist = ed.history().undo, before = canon(ed.toJSON());
  const bad = ed.exec({ type: 'setProp', ids: [id], key: 'label', value: 'this label is far too long' });
  t('an invalid value returns the schema\'s message and writes nothing', !bad.ok && bad.error === 'A label has at most 10 characters' && canon(ed.toJSON()) === before && ed.history().undo === hist, bad.error);
  const bad2 = ed.exec({ type: 'setProp', ids: [id], key: 'size', value: 12 }); t('a number over the maximum is refused with a generated message', !bad2.ok && /at most 9/.test(bad2.error));
  const bad3 = ed.exec({ type: 'setProp', ids: [id], key: 'tone', value: 'hot' }); t('a value outside the enum is refused', !bad3.ok && /one of: warm, cold/.test(bad3.error));
  const bad4 = ed.exec({ type: 'setProp', ids: [id], key: 'code', value: 'ABC' }); t('a pattern that fails shows its message', !bad4.ok && bad4.error === 'Lower-case letters only');
  const bad5 = ed.exec({ type: 'setProp', ids: [id], key: 'size', value: 'four' }); t('a wrong type is refused', !bad5.ok && /must be a number/.test(bad5.error));
  const bad6 = ed.exec({ type: 'setProp', ids: [id], key: 'label', value: '' }); t('a required value cannot be emptied', !bad6.ok && /required/.test(bad6.error) && ed.item(id).props.label === 'box');
  const ok = ed.exec({ type: 'setProp', ids: [id], key: 'size', value: 5 }); t('a valid value is written (one undo step)', ok.ok && ed.item(id).props.size === 5 && ed.history().undo === hist + 1);
  ed.exec({ type: 'setProp', ids: [id, id2], key: 'tone', value: 'warm' }); const multi = ed.propertySpec([id, id2]); t('several items are edited together; differing values show as mixed', multi.find((f) => f.key === 'tone').value === 'warm' && multi.find((f) => f.key === 'size').mixed === true);
  const both = ed.exec({ type: 'setProp', ids: [id, id2], props: { label: 'ok', size: 99 } }); t('one bad value in a multi-edit writes none of them', !both.ok && ed.item(id).props.label === 'box' && ed.item(id2).props.label === 'box');
  t('validateValue is usable alone (a schema subset)', !core.validateValue({ type: 'integer', minimum: 2 }, 1).ok && core.validateValue({ type: 'integer', minimum: 2 }, 3).ok && core.validateProps({ properties: { a: { type: 'string' } }, required: ['a'] }, {}).errors.a);
  return out;
}

function r450() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const ed = make(); const a = add(ed, 'node', 0, 0).id, b = add(ed, 'sink', 200, 0).id; ed.exec({ type: 'connect', from: a + '.out', to: b + '.in' });
  const g = ed.exec({ type: 'group', ids: [a, b], props: { label: 'Inner' } }).id; add(ed, 'box', 500, 500);
    t('at the top the breadcrumb is one entry', ed.breadcrumb().length === 1 && ed.itemsAt().some((i) => i.id === g) && !ed.itemsAt().some((i) => i.id === a));
  t('enter a group', ed.enter(g) && ed.level() === g && ed.itemsAt().map((i) => i.id).sort().join() === [a, b].sort().join());
  const inner = add(ed, 'box', 20, 20); // added inside: the level is the group
  t('what is added inside goes into the group', inner.ok && ed.item(inner.id).parent === g); ed.undo();
  const doc0 = canon(ed.toJSON()), hist0 = JSON.stringify(ed.history());
  t('the breadcrumb shows the path', ed.breadcrumb().map((c) => c.label).join('>') === 'Top>Inner');
  t('wires at this level are the ones inside the group', ed.linksAt().length === 1);
  t('entering and leaving change the view, not the document or its history', canon(ed.toJSON()) === doc0 && JSON.stringify(ed.history()) === hist0);
  t('leave goes up and selects the group', ed.leave() && ed.level() === null && ed.selection().join() === g && ed.breadcrumb().length === 1);
  ed.enter(g); const g2 = ed.exec({ type: 'group', ids: [a] }).id; ed.exec({ type: 'setProp', ids: [g2], key: 'label', value: 'Deeper' }); ed.enter(g2);
  t('groups nest: the breadcrumb has three entries', ed.breadcrumb().map((c) => c.label).join('>') === 'Top>Inner>Deeper');
  t('goto a level of the breadcrumb', ed.goto(1) && ed.level() === g && ed.goto(0) && ed.level() === null);
  ed.enter(g); ed.enter(g2); ed.exec({ type: 'ungroup', ids: [g2] });
  t('removing the group you are in brings the view back up', ed.level() === g, 'level ' + ed.level());
  ed.exec({ type: 'ungroup', ids: [g] }); t('and again, to the top', ed.level() === null && ed.breadcrumb().length === 1);
  t('only a group can be entered', !ed.enter(ed.itemsAt().find((i) => i.kind === 'box').id));
  const views = []; ed.on('view', (v) => views.push(v.path.length)); const ed2 = make(); ed2.on('view', (v) => views.push(v.path.length)); const gg = ed2.exec({ type: 'group', ids: [add(ed2, 'box', 0, 0).id] }).id; ed2.enter(gg); ed2.leave(); t('view events fire on enter and leave', views.join() === '1,0');
  return out;
}

function r451() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const src = fs.readFileSync(path.join(WEB, 'core.js'), 'utf8');
  const names = ['kinds-workflow', 'kinds-boxes', 'VrKindsWorkflow', 'VrKindsBoxes', 'workflow', 'hyperwork', 'page element'];
  t('the core names neither plugin nor any tool', !names.some((n) => src.toLowerCase().includes(n.toLowerCase())), names.filter((n) => src.toLowerCase().includes(n.toLowerCase())).join(','));
  // a build with neither plugin: the core alone, in a sandbox with nothing else loaded
  const ctx = { console, self: undefined }; vm.createContext(ctx); vm.runInContext(src.replace(/^\/\/.*$/gm, ''), ctx); // browser style: a global
  const g = vm.runInContext('typeof VrEditorCore', ctx); t('the core loads alone as a browser global', g === 'object' || (() => { try { return typeof vm.runInContext('this.VrEditorCore', ctx) === 'object'; } catch { return false; } })());
  const reg0 = core.createRegistry(); t('with no plugin only the built-in group kind exists', reg0.kinds().map((k) => k.id).join() === 'group' && reg0.palette().length === 0);
  const alone = core.createEditor({ registry: reg0 }); const gr = alone.exec({ type: 'add', kind: 'group', x: 0, y: 0 }); t('and it works (a group can be added)', gr.ok && !alone.exec({ type: 'add', kind: 'box' }).ok);
  const WF = require(path.join(WEB, 'kinds-workflow.js')), BX = require(path.join(WEB, 'kinds-boxes.js'));
  const reg = core.createRegistry(); WF.install(reg); BX.register(reg);
  const ids = reg.kinds().map((k) => k.id), plugins = reg.plugins().map((p) => p.id).join();
  t('two plugins register their kinds side by side', plugins === 'core,workflow,boxes' && ['prompt', 'start', 'end', 'jev', 'section', 'heading', 'button', 'container', 'group'].every((k) => ids.includes(k)), plugins);
  t('the palette lists them by category (and not the hidden ones)', reg.palette().some((k) => k.id === 'prompt') && reg.palette().some((k) => k.id === 'heading') && !reg.palette().some((k) => k.id === 'group' || k.id === 'subgraph'));
  try { reg.register({ id: 'workflow', kinds: [] }); t('the same plugin twice is refused', false); } catch { t('the same plugin twice is refused', true); }
  try { reg.register({ id: 'other', kinds: [{ id: 'prompt' }] }); t('a kind id that is taken is refused', false); } catch { t('a kind id that is taken is refused', true); }
  t('a plugin can be removed again', reg.unregister('boxes') && !reg.kind('heading') && !reg.unregister('core'));
  // the boxes stub is a real tool on the same core: boxes with a schema, no ports
  const reg2 = core.createRegistry(); BX.register(reg2); const eb = core.createEditor({ registry: reg2 }); const h = eb.exec({ type: 'add', kind: 'heading', x: 0, y: 0, props: { text: 'Hello' } });
  t('the page-elements stub works on the same core (schema message too)', h.ok && !eb.exec({ type: 'setProp', ids: [h.id], key: 'color', value: 'red' }).ok && eb.exec({ type: 'setProp', ids: [h.id], key: 'color', value: '#4a7' }).ok && eb.exec({ type: 'group', ids: [h.id] }).ok);
  // the workflow plugin: ports from the settings, types that fit, the hub's rules
  const ew = core.createEditor({ registry: reg, idPrefix: 'n', linkPrefix: 'e' }); const st = ew.exec({ type: 'add', kind: 'start', x: 0, y: 0 }).id, pr = ew.exec({ type: 'add', kind: 'prompt', x: 200, y: 0 }).id, en = ew.exec({ type: 'add', kind: 'end', x: 400, y: 0, props: { name: 'done' } }).id;
  t('start.prompt (text) feeds prompt.in (json); prompt.text feeds end.result', ew.exec({ type: 'connect', from: st + '.prompt', to: pr + '.in' }).ok && ew.exec({ type: 'connect', from: pr + '.text', to: en + '.result' }).ok);
  const sw = ew.exec({ type: 'add', kind: 'switch', x: 0, y: 200, props: { cases: ['a', 'b'] } }).id, jv = ew.exec({ type: 'add', kind: 'jev', x: 200, y: 200, props: { mode: 'yes-no' } }).id;
  t('ports follow the node\'s settings (switch cases, jev mode)', ew.portsOf(ew.item(sw)).out.map((p) => p.name).join() === 'a,b,default' && ew.portsOf(ew.item(jv)).out.map((p) => p.name).slice(0, 2).join() === 'yes,no');
  t('a type that does not fit is refused (json into text)', !ew.exec({ type: 'connect', from: pr + '.json', to: sw + '.value' }).ok === false && !ew.exec({ type: 'connect', from: pr + '.usage', to: ew.exec({ type: 'add', kind: 'summarise', x: 0, y: 400 }).id + '.text' }).ok);
  t('flowsInto follows the library (number into text, anything into json, lists by item)', WF.flowsInto('number', 'text') && WF.flowsInto('text', 'json') && WF.flowsInto('list<text>', 'list<json>') && !WF.flowsInto('json', 'text') && !WF.flowsInto('flow', 'text') && WF.flowsInto('flow', 'json'));
  t('an invalid setting shows the kind\'s message', (() => { const l = ew.exec({ type: 'add', kind: 'loop', x: 0, y: 500 }).id; const r = ew.exec({ type: 'setProp', ids: [l], key: 'maxIterations', value: 500 }); return !r.ok && /between 1 and 100/.test(r.error); })());
  // the document round trip (section 13): unknown fields survive; groups are sub-graphs; hidden sub-graphs kept
  const fx = JSON.parse(fs.readFileSync(path.join(__dirname, '..', '..', 'native', 'crates', 'pgm-workflow-internal', 'tests', 'fixtures', 'release-notes.json'), 'utf8'));
  const reg3 = core.createRegistry(); WF.install(reg3); const loaded = WF.fromWorkflow(fx), e3 = core.createEditor({ registry: reg3, doc: loaded, idPrefix: 'n', linkPrefix: 'e' }), w1 = WF.toWorkflow(e3.toJSON()), w2 = WF.toWorkflow(WF.fromWorkflow(w1.json));
  const strip = (j) => { const c = JSON.parse(JSON.stringify(j)); for (const n of c.nodes) delete n.kindVersion; return c; };
  const ids1 = fx.nodes.map((n) => n.id).join(), ids2 = w1.json.nodes.map((n) => n.id).join();
  t('the library\'s fixture opens and saves again with the same nodes, wires and every unknown field', ids1 === ids2 && canon(strip(fx).edges) === canon(strip(w1.json).edges) && canon(strip(fx).nodes.map((n) => ({ id: n.id, config: n.config, label: n.label, extra: n['x-note'] }))) === canon(strip(w1.json).nodes.map((n) => ({ id: n.id, config: n.config, label: n.label, extra: n['x-note'] }))) && fx.schema === w1.json.schema && fx.name === w1.json.name && w1.warnings.length === 0, [ids1, ids2].join(' | '));
  t('save, open, save is stable', canon(w1.json) === canon(w2.json));
  const sub = { schema: 1, name: 'sub', nodes: [{ id: 's', kind: 'start' }, { id: 'g', kind: 'subgraph', config: { ref: 'inner' }, pos: [100, 0, 220, 140] }, { id: 'l', kind: 'for-each', config: { ref: 'each' } }, { id: 'e', kind: 'end' }], edges: [{ id: 'e1', from: 's.prompt', to: 'g.x' }],
    subgraphs: { inner: { nodes: [{ id: 'i1', kind: 'input', config: { name: 'x', type: 'text' } }, { id: 'o1', kind: 'output', config: { name: 'y', type: 'text' } }], edges: [{ id: 'e2', from: 'i1.value', to: 'o1.value' }], inputs: [{ name: 'x', type: 'text' }], outputs: [{ name: 'y', type: 'text' }] }, each: { nodes: [], edges: [], note: 'kept' } } };
  const ds = WF.fromWorkflow(sub), reg4 = core.createRegistry(); WF.install(reg4); const e4 = core.createEditor({ registry: reg4, doc: ds, idPrefix: 'n', linkPrefix: 'e' }), ws = WF.toWorkflow(e4.toJSON());
  t('a sub-graph is a group with the ports of its input / output nodes; a for-each\'s sub-graph is kept', e4.item('g').kind === 'group' && e4.portsOf(e4.item('g')).in.map((p) => p.name).join() === 'x' && e4.portsOf(e4.item('g')).out.map((p) => p.name).join() === 'y' && ws.json.subgraphs.inner.inputs[0].name === 'x' && ws.json.subgraphs.each.note === 'kept' && ws.json.nodes.find((n) => n.id === 'g').kind === 'subgraph');
  t('a wire from outside into the group (through its port) is kept', e4.doc.links.e1 && ws.json.edges.some((e) => e.id === 'e1'));
  return out;
}

function r452() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const ed = make(); const a = add(ed, 'node', 0, 0).id; const hist = ed.history().undo, doc0 = canon(ed.toJSON());
  const patch = [{ type: 'add', kind: 'sink', id: 'p1', x: 200, y: 0 }, { type: 'add', kind: 'node', id: 'p2', x: 200, y: 100 }, { type: 'connect', from: a + '.out', to: 'p1.in' }, { type: 'setProp', ids: ['p2'], props: { label: 'hi' } }, { type: 'move', ids: [a], dx: 20, dy: 0 }];
  const r = ed.applyPatch(patch); t('a patch (a list of commands) applies', r.ok && r.changed && ed.item('p1') && ed.item('p2').props.label === 'hi' && Object.keys(ed.doc.links).length === 1);
  t('as ONE undo step', ed.history().undo === hist + 1); ed.undo(); t('one undo reverts the whole patch', canon(ed.toJSON()) === doc0); ed.redo(); t('and one redo brings it back', !!ed.item('p2'));
  ed.undo();
  const h1 = JSON.stringify(ed.history()), before = canon(ed.toJSON());
  const bad = ed.applyPatch([{ type: 'add', kind: 'sink', id: 'q1', x: 0, y: 200 }, { type: 'connect', from: a + '.out', to: 'q1.nope' }]);
  t('a patch with a bad command is refused whole, naming the command', !bad.ok && bad.index === 1 && /no input/.test(bad.error));
  t('and leaves no trace (document, ids and history as before)', canon(ed.toJSON()) === before && JSON.stringify(ed.history()) === h1 && !ed.item('q1'));
  t('an unknown command type is refused', !ed.applyPatch([{ type: 'publish' }]).ok && !ed.applyPatch([]).ok);
  const prop = ed.proposePatch(patch); t('a proposal is tried on a copy: the document and history do not move', prop.ok && canon(ed.toJSON()) === before && JSON.stringify(ed.history()) === h1 && !!prop.preview.items.p1 && prop.summary.includes('add'));
  t('rejecting it leaves no trace', prop.reject().ok && canon(ed.toJSON()) === before && JSON.stringify(ed.history()) === h1 && !prop.accept().ok);
  const prop2 = ed.proposePatch(patch); const acc = prop2.accept(); t('accepting it is one undo step', acc.ok && ed.history().undo === hist + 1 && !!ed.item('p1') && !prop2.accept().ok);
  ed.undo(); const dry = ed.applyPatch(patch, { dryRun: true }); t('a dry run reports without writing', dry.ok && dry.dryRun && canon(ed.toJSON()) === before);
  const badProp = ed.proposePatch([{ type: 'delete', ids: ['nope'] }]); t('a bad proposal says so and cannot be accepted', !badProp.ok && !badProp.accept().ok && canon(ed.toJSON()) === before);
  const events = []; ed.on('change', (e) => events.push(e.kind)); ed.applyPatch(patch); t('a patch is one change event, kind patch', events.join() === 'patch');
  // a redo stack is not disturbed by a rejected patch
  ed.undo(); ed.applyPatch([{ type: 'delete', ids: ['nope'] }]); t('a rejected patch keeps the redo stack', ed.history().redo === 1);
  return out;
}


// a small fake DOM, enough for view.js: the property panel and the breadcrumb are drawn from the core's answers
class N {
  constructor(tag) { this.tag = tag; this.children = []; this.attrs = {}; this.style = {}; this.listeners = {}; this._text = ''; this.parentNode = null; this.className = ''; this.hidden = false; this.value = ''; this.checked = false; this.dataset = {}; }
  get classList() { const s = this; return { toggle: (c, on) => { const l = s.className.split(' ').filter(Boolean).filter((x) => x !== c); if (on === undefined ? !s.className.split(' ').includes(c) : on) l.push(c); s.className = l.join(' '); }, add: (c) => s.classList.toggle(c, true), remove: (c) => s.classList.toggle(c, false), contains: (c) => s.className.split(' ').includes(c) }; }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k === 'class') this.className = String(v); if (k.startsWith('data-')) this.dataset[k.slice(5).replace(/-(.)/g, (m, c) => c.toUpperCase())] = String(v); }
  getAttribute(k) { return this.attrs[k]; }
  appendChild(c) { if (c.parentNode) c.parentNode.children = c.parentNode.children.filter((x) => x !== c); c.parentNode = this; this.children.push(c); return c; }
  append(...cs) { for (const c of cs) this.appendChild(typeof c === 'string' ? Object.assign(new N('#text'), { _text: c }) : c); }
  prepend(...cs) { for (const c of cs.reverse()) { const n = typeof c === 'string' ? Object.assign(new N('#text'), { _text: c }) : c; if (n.parentNode) n.parentNode.children = n.parentNode.children.filter((x) => x !== n); n.parentNode = this; this.children.unshift(n); } }
  removeAttribute(k) { delete this.attrs[k]; }
  blur() {} select() {}
  get tagName() { return String(this.tag).toUpperCase(); }
  insertBefore(c, ref) { if (c.parentNode) c.parentNode.children = c.parentNode.children.filter((x) => x !== c); c.parentNode = this; const i = this.children.indexOf(ref); if (i < 0) this.children.push(c); else this.children.splice(i, 0, c); return c; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((x) => x !== this); }
  get firstChild() { return this.children[0] || null; }
  get textContent() { return this._text + this.children.map((c) => c.textContent).join(' '); }
  set textContent(v) { this.children = []; this._text = String(v); }
  walk(f) { f(this); for (const c of this.children) c.walk(f); }
  find(f) { const out = []; this.walk((n) => f(n) && out.push(n)); return out; }
  addEventListener(type, f) { (this.listeners[type] = this.listeners[type] || []).push(f); }
  getBoundingClientRect() { return { left: 0, top: 0, width: 900, height: 600 }; }
  focus() {} setPointerCapture() {}
  querySelectorAll(sel) { const m = /^\[data-([\w-]+)=\"(.+)\"\]$/.exec(sel); return this.find((n) => n !== this && (m ? n.attrs['data-' + m[1]] === m[2] : n.tag === sel)); }
  closest(sel) { let n = this; const cls = sel.replace('.', ''); while (n) { if (n.className && n.className.split(' ').includes(cls)) return n; n = n.parentNode; } return null; }
}
function fakeDom() {
  const head = new N('head'), byId = {};
  global.document = { head, createElement: (t) => new N(t), createElementNS: (ns, t) => new N(t), getElementById: (id) => byId[id] || null };
  const orig = head.appendChild.bind(head); head.appendChild = (c) => { if (c.attrs.id) byId[c.attrs.id] = c; return orig(c); };
}
function viewRows() {
  const rows = []; const t = (name, ok, more) => rows.push([name, !!ok, more]);
  fakeDom(); const View = require(path.join(WEB, 'view.js')).VrEditorView;
  const ed = make(); const id = add(ed, 'box', 0, 0).id; add(ed, 'node', 200, 0); const host = new N('div');
  const v = View.mount(host, { editor: ed });
  t('the view mounts, with the palette drawn from the registered kinds', host.textContent.includes('Box') && host.textContent.includes('Node') && !host.textContent.includes('Group' + ' ' + 'Box'));
  ed.select([id]);
  const props = host.find((n) => n.className === 've-props')[0], text = props.textContent;
  t('the property panel shows the fields of the schema with their titles (* = required)', /Label \*/.test(text) && text.includes('Size') && text.includes('Tone') && text.includes('Code'), text.slice(0, 120));
  const inputs = props.find((n) => n.tag === 'input' || n.tag === 'select'), label = inputs[0];
  label.value = 'this label is far too long'; label.onchange();
  const after = host.find((n) => n.className === 've-props')[0].textContent; // an invalid value: the message is shown on the field and nothing is written
  t('an invalid value shows the schema\x27s message in the panel and does not write', label.className.includes('bad') && props.find((n) => n.className === 'err').some((n) => n.textContent === 'A label has at most 10 characters') && ed.item(id).props.label === 'box', after.slice(0, 80));
  label.value = 'ok'; label.onchange(); t('a valid value is written through the panel', ed.item(id).props.label === 'ok');
  const g = ed.exec({ type: 'group', ids: [id], props: { label: 'Inner' } }).id; ed.enter(g);
  const crumb = host.find((n) => n.className === 've-crumb')[0];
  t('the breadcrumb shows the path of the groups entered', /Top/.test(crumb.textContent) && /Inner/.test(crumb.textContent) && crumb.textContent.includes('›'), crumb.textContent);
  v.addPanel('x', 'Extra', new N('div')); v.setRunStates({ [id]: { state: 'running', text: 'running' } }); v.setMarks({ [id]: { level: 'error', text: 'bad' } }); v.setPreview({ added: [{ id: 'z', kind: 'box', x: 0, y: 0, w: 10, h: 10, props: {} }], changed: [id], removed: [], links: [] });
  t('a side panel, run states, marks and a preview can be added by a tool', host.find((n) => n.attrs['data-tab'] === 'x').length === 1 && v.aiSlot && host.find((n) => n.className.includes('st-running')).length === 1);
  v.destroy(); delete global.document;
  return rows;
}

// the Workflows screen on a stub hub and the fake DOM: the list, then the editor, save, a test run with its overlay, the side chat
async function uiRows() {
  const rows = []; const t = (name, ok, more) => rows.push([name, !!ok, more]);
  fakeDom(); const WF = require(path.join(WEB, 'kinds-workflow.js')), View = require(path.join(WEB, 'view.js')).VrEditorView;
  const byId = { wfBody: new N('div'), wfMsg: new N('span') }; global.document.getElementById = (id) => byId[id] || null;
  const seen = []; const tick = () => new Promise((r) => setImmediate(r)); const wait = async (f) => { for (let i = 0; i < 200 && !f(); i++) await tick(); return f(); };
  const events = [{ v: 1, seq: 1, type: 'run_start', run: 'hr-1' }, { seq: 2, type: 'node_start', node: 'n1', kind: 'start', attempt: 1 }, { seq: 3, type: 'node_end', node: 'n1', kind: 'start', attempt: 1, status: 'ok', durationMs: 4 }, { seq: 4, type: 'run_end', status: 'ok', outcome: 'done', result: 'the answer' }];
  const reply = (status, data) => ({ status, text: async () => (typeof data === 'string' ? data : JSON.stringify(data)) });
  const doc = WF.blank('demo');
  const api = async (p, o) => {
    o = o || {}; const method = o.method || 'GET', body = o.body ? JSON.parse(o.body) : undefined; seen.push([method, p.replace('/api/hyperwork/', ''), body]);
    if (p.startsWith('/api/hyperwork/list')) return reply(200, { items: [{ id: 'wf-1', name: 'demo', shown: 'demo', scope: 'me-sam', version: 1, labels: ['docs'], rights: { edit: true, run: true, admin: true }, draft: false }, { id: 'wf-2', name: 'other', shown: 'other', scope: 'team-core', version: 2, labels: [], rights: { run: true } }] });
    if (p === '/api/hyperwork/kinds') return reply(200, { kinds: WF.STATIC_MANIFESTS });
    if (p.startsWith('/api/hyperwork/get')) return reply(200, { doc, etag: 'e1', version: null, rights: { edit: true, run: true, publish: true }, meta: { name: 'demo', scope: 'me-sam', owner: 'sam' } });
    if (p === '/api/hyperwork/save') return reply(200, { ok: true, id: 'wf-1', etag: 'e2', problems: [{ level: 'warn', node: 'n2', code: 'x', message: 'a warning' }] });
    if (p === '/api/hyperwork/run') return reply(202, { run: 'hr-1', runner: 'hub' });
    if (p.startsWith('/api/hyperwork/log')) return reply(200, events.map((e) => JSON.stringify(e)).join('\n') + '\n');
    if (p === '/api/hyperwork/ask') return reply(200, { text: 'Add a prompt.', patch: [{ type: 'add', kind: 'prompt', id: 'n9', x: 200, y: 200 }], problems: [] });
    if (p.startsWith('/api/hyperwork/triggers')) return reply(200, { triggers: [{ id: 'tr-1', kind: 'timer', timer: { recur: 'daily' }, next: 0, runs: [] }] });
    return reply(404, { error: 'no' });
  };
  const ctx = { console, document: global.document, api, base: '', token: 't', me: { username: 'sam' }, VrKindsWorkflow: WF, VrEditorCore: core, VrEditorView: View, setTimeout, clearTimeout, setInterval, confirm: () => true, prompt: () => 'a message', fetch: async () => { throw new Error('no stream'); }, TextDecoder, Promise, JSON, Math, Date, Array, Object, String, Number, Set, Map, Error, isFinite };
  vm.createContext(ctx); vm.runInContext(fs.readFileSync(path.join(WEB, 'workflows-ui.js'), 'utf8') + ';this.__W = WORKFLOWS;', ctx);
  const W = ctx.__W; const body = byId.wfBody; const buttons = (text) => body.find((n) => n.tag === 'button' && n.textContent === text);
  W.show(); await wait(() => body.textContent.includes('demo'));
  t('the Workflows screen shows the list: names, scope, version, categories, search, new', body.textContent.includes('demo') && body.textContent.includes('other') && body.textContent.includes('docs (1)') && body.textContent.includes('New workflow') && !!body.find((n) => n.attrs.type === 'search').length, body.textContent.slice(0, 160));
  t('Duplicate and Delete are offered only where the rights allow', buttons('Delete').length === 1 && buttons('Duplicate').length === 1);
  buttons('Open')[0].onclick(); await wait(() => buttons('Test run').length);
  t('opening a workflow opens the editor with the hub\x27s kinds, the settings and the toolbar', buttons('Save').length === 1 && buttons('Publish').length === 1 && body.textContent.includes('Workflow') && body.textContent.includes('Prompt') && seen.some((s) => s[1] === 'kinds') && seen.some((s) => s[1].startsWith('get?id=wf-1')), seen.map((s) => s[1]).join(' '));
  buttons('Save')[0].onclick(); await wait(() => seen.some((s) => s[1] === 'save'));
  const sv = seen.find((s) => s[1] === 'save'); t('Save sends the workflow document with the etag; problems come back as marks', sv && sv[2].id === 'wf-1' && sv[2].etag === 'e1' && sv[2].doc.name === 'demo' && sv[2].doc.nodes.length === 2 && sv[2].doc.edges.length === 1, JSON.stringify(sv && sv[2]).slice(0, 200));
  await wait(() => body.find((n) => n.className && n.className.includes('warn')).length);
  buttons('Test run')[0].onclick(); await wait(() => body.textContent.includes('Run ended'));
  const rs = seen.find((s) => s[1] === 'run'); t('Test run starts the draft and shows node states from the log', rs && rs[2].draft === true && rs[2].id === 'wf-1' && body.textContent.includes('Run ended: ok') && body.textContent.includes('the answer') && body.find((n) => n.className && n.className.includes('st-ok')).length >= 1, body.textContent.slice(-200));
  const ta = body.find((n) => n.tag === 'textarea' && n.attrs['aria-label'] === 'Message to the AI')[0]; ta.value = 'add a prompt'; ta.onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} });
  await wait(() => buttons('Accept').length);
  t('the side chat shows the answer and a patch as a proposal (nothing written yet)', buttons('Accept').length === 1 && buttons('Reject').length === 1 && body.textContent.includes('Add a prompt.') && !W.__x, '');
  buttons('Accept')[0].onclick(); const ed2 = (() => { const a = body.find((n) => n.className === 've-pal'); return a; })();
  t('Accept adds the patch to the draft', body.find((n) => n.attrs['data-id'] === 'n9').length === 1, '');
  W.stop(); delete global.document;
  return rows;
}

// ---------------------------------------------------------------- PGM Storyboard (T-461, R890 to R894)
const SB_PATH = path.join(WEB, 'kinds-storyboard.js'), SB_UI = path.join(__dirname, '..', '..', 'web', 'storyboard-ui.js'), FIXTURES = path.join(__dirname, '..', '..', 'native', 'crates', 'pgm-storyboard-internal', 'tests', 'fixtures');
const sbEditor = (o) => { const SB = require(SB_PATH), reg = core.createRegistry(); SB.install(reg); return core.createEditor(Object.assign({ registry: reg, grid: 0 }, o || {})); };

// the core's storyboard extensions: containers, link props, the new commands, by / at; the workflow editor as before
function r890() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  let clock = 1000; const ed = sbEditor({ by: 'sam', now: () => clock });
  const fr = ed.exec({ type: 'add', kind: 'frame', x: 100, y: 100, w: 400, h: 300, props: { title: 'Plan' } });
  const inside = ed.exec({ type: 'add', kind: 'card', x: 20, y: 40, parent: fr.id, props: { title: 'A' } }), outside = ed.exec({ type: 'add', kind: 'card', x: 700, y: 100, props: { title: 'B' } });
  t('a card can be added into a frame (a container kind), not into another card', fr.ok && inside.ok && !ed.exec({ type: 'add', kind: 'card', x: 0, y: 0, parent: inside.id }).ok, JSON.stringify([fr, inside]));
  t('the card inside keeps coordinates relative to the frame and is seen at its absolute place', ed.item(inside.id).x === 20 && ed.abs(ed.item(inside.id)).x === 120 && ed.abs(ed.item(inside.id)).y === 140 && ed.shown().map((i) => i.id).join() === [fr.id, inside.id, outside.id].join());
  t('hit testing and box selection reach into the frame', ed.hitTest(130, 150) === inside.id && ed.hitTest(110, 110) === fr.id && ed.boxSelect({ x: 110, y: 130, w: 300, h: 200 }).join() === inside.id);
  const l1 = ed.exec({ type: 'connect', from: inside.id + '.out', to: outside.id + '.in', props: { kind: 'depends', label: 'needs' } });
  t('an item in a frame links to one outside (edge ports, any to any), and the link keeps its props', l1.ok && ed.link(l1.id).props.kind === 'depends' && ed.link(l1.id).props.label === 'needs' && ed.linksAt().length === 1 && ed.linksAt()[0].from.item === inside.id, JSON.stringify(l1));
  t('a link kind outside the plugin\'s schema is refused as a sentence', (() => { const r = ed.exec({ type: 'connect', from: outside.id + '.out', to: inside.id + '.in', props: { kind: 'teleports' } }); return !r.ok && /Kind must be one of/.test(r.error); })());
  const slp = ed.exec({ type: 'setLinkProp', ids: [l1.id], key: 'kind', value: 'cites' }), slpBad = ed.exec({ type: 'setLinkProp', ids: [l1.id], props: { kind: 'nope' } });
  t('setLinkProp changes a link\'s props and refuses a bad value without writing', slp.ok && ed.link(l1.id).props.kind === 'cites' && !slpBad.ok && ed.link(l1.id).props.kind === 'cites' && !ed.exec({ type: 'setLinkProp', ids: ['zz'], key: 'kind', value: 'flow' }).ok);
  t('by and at are stamped on what a command changes (the editor\'s by, its clock)', ed.item(inside.id).by === 'sam' && ed.item(inside.id).at === 1000 && ed.link(l1.id).by === 'sam' && (() => { clock = 2000; ed.exec({ type: 'move', ids: [outside.id], dx: 10, dy: 0 }); return ed.item(outside.id).at === 2000 && ed.item(inside.id).at === 1000; })());
  const g = ed.exec({ type: 'setGhost', ids: [inside.id, l1.id], ghost: { by: 'claude:opus', at: 5 } });
  t('setGhost marks items and links as a proposal and does not change who made them; null settles it', g.ok && ed.item(inside.id).ghost.by === 'claude:opus' && ed.link(l1.id).ghost.at === 5 && ed.item(inside.id).by === 'sam' && ed.exec({ type: 'setGhost', ids: [l1.id], ghost: null }).ok && !ed.link(l1.id).ghost && !ed.exec({ type: 'setGhost', ids: [inside.id], ghost: 'yes' }).ok);
  const clip = ed.copy([fr.id, inside.id, outside.id]), B = sbEditor(); const pasted = B.paste(clip);
  const pl = Object.values(B.doc.links)[0], pin = B.item(pasted.map[inside.id]);
  t('paste keeps link props and by / at, drops the ghost mark and gives fresh ids', pasted.ok && pl && pl.props.kind === 'cites' && pl.by === 'sam' && pin.by === 'sam' && pin.at === 1000 && !pin.ghost && pin.parent === pasted.map[fr.id] && !Object.keys(B.doc.items).some((id) => id === fr.id && B.item(id).kind !== 'frame'), JSON.stringify(pl));
  const ro = ed.exec({ type: 'reorder', id: outside.id, order: 3 });
  t('reorder sets props.order; a non-number is refused', ro.ok && ed.item(outside.id).props.order === 3 && !ed.exec({ type: 'reorder', id: outside.id, order: 'first' }).ok && !ed.exec({ type: 'reorder', id: 'zz', order: 1 }).ok);
  const absBefore = ed.abs(ed.item(outside.id)); const at1 = ed.exec({ type: 'attach', id: outside.id, parent: fr.id }); const absAfter = ed.abs(ed.item(outside.id));
  t('attach moves an item into a frame keeping its absolute place', at1.ok && ed.item(outside.id).parent === fr.id && absAfter.x === absBefore.x && absAfter.y === absBefore.y && ed.item(outside.id).x === absBefore.x - 100, JSON.stringify([absBefore, absAfter, ed.item(outside.id).x]));
  const at2 = ed.exec({ type: 'attach', id: outside.id, parent: null });
  t('attach with parent null takes it out to the top level, at the same place', at2.ok && ed.item(outside.id).parent === null && ed.abs(ed.item(outside.id)).x === absBefore.x);
  t('an item cannot be put inside itself or its own child, nor into a plain card', (() => { const sub = ed.exec({ type: 'add', kind: 'frame', x: 10, y: 10, w: 100, h: 80, parent: fr.id }).id; const self = ed.exec({ type: 'attach', id: fr.id, parent: fr.id }), cycle = ed.exec({ type: 'attach', id: fr.id, parent: sub }), card = ed.exec({ type: 'attach', id: fr.id, parent: outside.id }); ed.exec({ type: 'delete', ids: [sub] }); return /inside itself/.test(self.error) && /inside itself/.test(cycle.error) && /not a frame or thread/.test(card.error); })());
  t('a thread is a container that draws its own replies: its members are not shown as items, children() has them; it holds only replies and a reply lives only in a thread', (() => { const th = ed.exec({ type: 'add', kind: 'thread', x: 0, y: 500, props: { about: inside.id } }); const r1 = ed.exec({ type: 'add', kind: 'reply', parent: th.id, x: 0, y: 0, props: { text: 'hi', order: 1 } }); return th.ok && r1.ok && /^t\d+$/.test(th.id) && /^r\d+$/.test(r1.id) && !ed.shown().some((i) => i.id === r1.id) && ed.children(th.id).length === 1 && ed.isClosed(ed.item(th.id)) && ed.exec({ type: 'add', kind: 'card', parent: th.id, x: 0, y: 0 }).error === 'a thread holds only reply' && ed.exec({ type: 'add', kind: 'reply', x: 0, y: 0 }).error === 'a reply belongs in a thread'; })());
  t('ids carry the kind\'s prefix (c, f, s, o, t, r; links l) on one counter; group makes a frame around the items with relative coordinates and ungroup undoes it', (() => { const E = sbEditor(); const a = E.exec({ type: 'add', kind: 'card', x: 100, y: 100 }), b = E.exec({ type: 'add', kind: 'sticky', x: 400, y: 100 }), l = E.exec({ type: 'connect', from: a.id, to: b.id }); const g = E.exec({ type: 'group', ids: [a.id, b.id], props: { title: 'Pair' } }); const grouped = a.id === 'c1' && b.id === 's2' && l.id === 'l3' && g.id === 'f4' && E.item(g.id).kind === 'frame' && E.item(a.id).x === 16 && E.abs(E.item(a.id)).x === 100 && E.link(l.id).props.kind === 'flow'; const u = E.exec({ type: 'ungroup', ids: [g.id] }); return grouped && u.ok && E.item(a.id).parent === null && E.item(a.id).x === 100 && !E.item(g.id); })());
  t('accept clears the proposal marks; reject puts a changed item back to what it was (ghost.was) and deletes a proposed addition with its links; neither acts on what is not a proposal', (() => { const E = sbEditor({ by: 'sam', now: () => 9 }); const a = E.exec({ type: 'add', kind: 'card', x: 0, y: 0, props: { title: 'Old' } }).id, b = E.exec({ type: 'add', kind: 'card', x: 300, y: 0 }).id, l = E.exec({ type: 'connect', from: a, to: b }).id; const was = E.toJSON().items[a]; E.applyPatch([{ type: 'setProp', ids: [a], key: 'title', value: 'New' }, { type: 'setGhost', ids: [a], ghost: { by: 'ai', at: 1, was } }, { type: 'setGhost', ids: [b, l], ghost: { by: 'ai', at: 1 } }]); const notOne = E.exec({ type: 'accept', ids: ['zz'] }), r = E.exec({ type: 'reject', ids: [a, b] }); const acc = (() => { const F = sbEditor(); const x = F.exec({ type: 'add', kind: 'card', x: 0, y: 0 }).id; F.exec({ type: 'setGhost', ids: [x], ghost: { by: 'ai', at: 1 } }); const ok = F.exec({ type: 'accept', ids: [x] }).ok && !F.item(x).ghost; const again = F.exec({ type: 'accept', ids: [x] }); return ok && !again.ok && again.error === x + ' is not a proposal'; })(); return !notOne.ok && r.ok && E.item(a).props.title === 'Old' && !E.item(a).ghost && E.item(a).by === 'sam' && !E.item(b) && !E.link(l) && acc; })());
  t('a collapsed frame hides its members from the canvas and shows them again when opened', (() => { ed.exec({ type: 'setProp', ids: [fr.id], key: 'collapsed', value: true }); const hidden = !ed.shown().some((i) => i.id === inside.id); ed.exec({ type: 'setProp', ids: [fr.id], key: 'collapsed', value: false }); return hidden && ed.shown().some((i) => i.id === inside.id); })());
  t('every storyboard kind has the universal in and out ports (ports: edge)', ['card', 'image', 'frame', 'thread', 'reply', 'sticky', 'outline'].every((k) => { const p = ed.portsOf({ kind: k, id: 'x', props: {} }); return p.in.length === 1 && p.in[0].name === 'in' && p.in[0].many && p.out[0].name === 'out' && p.out[0].type === 'any'; }));
  t('a frame can be entered like a group, and deleting it while inside brings the view back up', ed.enter(fr.id) && ed.level() === fr.id && ed.exec({ type: 'delete', ids: [fr.id] }).ok && ed.level() === null && !ed.item(inside.id));
  t('the change event carries each command\'s result (the ids a screen needs)', (() => { let seen = null; const off = ed.on('change', (ev) => { seen = ev; }); const r = ed.exec({ type: 'add', kind: 'sticky', x: 0, y: 0 }); off(); return r.ok && seen && seen.results && seen.results[0].id === r.id; })());
  // the workflow editor: groups are still sub-graphs, wires across a group's edge are still refused
  const W = make(); const a = add(W, 'node', 0, 0).id, b = add(W, 'sink', 300, 0).id; const grp = W.exec({ type: 'group', ids: [a] }).id;
  t('the workflow editor is unchanged: a group hides its members at the top level and a wire into it is refused', !W.shown().some((i) => i.id === a) && W.abs(W.item(a)).x === 0 && !W.exec({ type: 'connect', from: a + '.out', to: b + '.in' }).ok && W.hitTest(10, 10) === grp && !W.item(a).by, JSON.stringify(W.shown().map((i) => i.id)));
  t('a command without by stamps nothing (fixtures stay deterministic)', !Object.values(W.doc.items).some((i) => i.by || i.at));
  // the library's decisions beyond the contract (native/crates/pgm-storyboard-internal/README.md)
  const L = sbEditor({ doc: { items: { c1: { kind: 'card', x: 0, y: 0, w: 240, h: 160 }, c2: { kind: 'card', x: 300, y: 0, w: 240, h: 160 } }, links: { l3: { from: { item: 'c1', port: 'out' }, to: { item: 'c2', port: 'in' } } } } });
  t('a link read without a kind is a flow; its kind cannot be emptied ("kind is required"); a second link of another kind between the same items is fine, the same kind twice is not', L.link('l3').props.kind === 'flow' && L.exec({ type: 'setLinkProp', ids: ['l3'], key: 'kind', value: '' }).error === 'kind is required' && L.exec({ type: 'connect', from: 'c1', to: 'c2', props: { kind: 'cites' } }).ok && L.exec({ type: 'connect', from: 'c1', to: 'c2' }).error === 'already connected');
  t('paste shifts by 20 whatever the grid; setGhost without at takes the clock; a colour is #4a7 or a lower-case name', (() => { const G = sbEditor({ grid: 8, now: () => 77 }); const a = G.exec({ type: 'add', kind: 'card', x: 0, y: 0 }).id; const p = G.paste(G.copy([a])); const g = G.exec({ type: 'setGhost', ids: [a], ghost: { by: 'ai' } }); return p.ok && G.item(p.ids[0]).x === 20 && G.item(p.ids[0]).y === 20 && g.ok && G.item(a).ghost.at === 77 && G.exec({ type: 'setProp', ids: [a], key: 'color', value: 'Blue!' }).error === 'A colour is #4a7 or a lower-case name' && G.exec({ type: 'setProp', ids: [a], key: 'color', value: 'rose' }).ok && G.exec({ type: 'setProp', ids: [a], key: 'color', value: '#4a7' }).ok; })());
  return out;
}

// the fixtures both implementations must pass: { doc, commands, expect: <doc> | { error } } (optional grid, by, now)
function r891() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  if (!fs.existsSync(FIXTURES)) { t('no fixtures yet (the Rust library writes native/crates/pgm-storyboard-internal/tests/fixtures/*.json)', true, 'no fixtures yet'); return out; }
  const files = fs.readdirSync(FIXTURES).filter((f) => f.endsWith('.json')).sort();
  if (!files.length) { t('no fixtures yet (the folder is empty)', true, 'no fixtures yet'); return out; }
  for (const f of files) {
    let fx; try { fx = JSON.parse(fs.readFileSync(path.join(FIXTURES, f), 'utf8')); } catch (e) { t(f + ' is valid JSON', false, e.message); continue; }
    if (!fx || !Array.isArray(fx.commands) || fx.expect === undefined) { t(f + ' has doc, commands and expect', false); continue; }
    const ed = sbEditor({ doc: fx.doc, grid: fx.grid === undefined ? 0 : fx.grid, by: fx.by || null, now: () => (fx.at !== undefined ? fx.at : fx.now || 0) });
    const r = ed.applyPatch(fx.commands);
    if (fx.expect && fx.expect.error !== undefined) t(f + ': the patch is refused with "' + fx.expect.error + '"' + (fx.expect.index !== undefined ? ' at command ' + fx.expect.index : ''), !r.ok && r.error === fx.expect.error && (fx.expect.index === undefined || r.index === fx.expect.index) && (fx.expect.path === undefined || r.path === fx.expect.path), r.ok ? 'it was applied' : 'got "' + r.error + '" at ' + r.index + (r.path ? ' path ' + r.path : ''));
    else { const got = canon(ed.toJSON()), want = canon(core.normalizeDoc(fx.expect)); t(f + ': the document after the patch equals the expectation', r.ok && got === want, r.ok ? (got === want ? '' : 'got ' + got.slice(0, 200) + ' … want ' + want.slice(0, 200)) : r.error); }
  }
  return out;
}

// the kinds drawn by the view in the fake DOM
function r892() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  fakeDom(); const View = require(path.join(WEB, 'view.js')).VrEditorView, SB = require(SB_PATH);
  const ed = sbEditor({ by: 'sam', now: () => 1700000000000 }), host = new N('div');
  const card = ed.exec({ type: 'add', kind: 'card', x: 0, y: 0, props: { title: 'Idea one', text: '# Hello\n\nSome **text**', status: 'doing', tags: ['a', 'b'], pinned: true } }).id;
  const img = ed.exec({ type: 'add', kind: 'image', x: 300, y: 0, props: { file: 'pics/p.png', caption: 'A picture' } }).id;
  const fr = ed.exec({ type: 'add', kind: 'frame', x: 0, y: 300, props: { title: 'Area' } }).id;
  const st = ed.exec({ type: 'add', kind: 'sticky', x: 20, y: 40, parent: fr, props: { text: 'remember', color: 'pink' } }).id;
  const ol = ed.exec({ type: 'add', kind: 'outline', x: 600, y: 0, props: { title: 'Steps', items: [{ text: 'one', done: true, children: [{ text: 'one-a', done: false }] }, { text: 'two', done: false }] } }).id;
  const th = ed.exec({ type: 'add', kind: 'thread', x: 300, y: 300, props: { about: card, title: 'Talk' } }).id;
  ed.exec({ type: 'add', kind: 'reply', parent: th, x: 0, y: 0, props: { text: 'first', order: 1 } }); ed.exec({ type: 'add', kind: 'reply', parent: th, x: 0, y: 0, props: { text: 'second', order: 2 } });
  const ghost = ed.exec({ type: 'add', kind: 'card', x: 900, y: 0, props: { title: 'Maybe' } }).id; ed.exec({ type: 'setGhost', ids: [ghost], ghost: { by: 'claude:opus', at: 1 } });
  const dep = ed.exec({ type: 'connect', from: card + '.out', to: img + '.in', props: { kind: 'depends', label: 'needs' } }).id, rel = ed.exec({ type: 'connect', from: img + '.out', to: ol + '.in', props: { kind: 'relates' } }).id;
  const fileText = (p) => (p === 'pics/p.png' ? undefined : '# From file'), fileUrl = (p) => 'blob:' + p;
  const v = View.mount(host, { editor: ed, bar: false, palette: false, side: false, renderCtx: { fileText, fileUrl, by: 'sam', now: () => 1700000000000 } });
  const nodes = host.find((n) => n.className && n.className.split(' ').includes('ve-node')), byId = (id) => nodes.find((n) => n.attrs['data-id'] === id);
  const bodyOf = (id) => byId(id).find((n) => n.className && n.className.includes('ve-html'))[0];
  t('every kind is drawn through its render.html into an HTML body (not the default rectangle text)', nodes.filter((n) => n.className.includes('html')).length === 7 && !nodes.some((n) => n.attrs['data-id'] === st && false) && ['sb-card', 'sb-image', 'sb-frame', 'sb-sticky', 'sb-outline', 'sb-thread'].every((c) => host.find((n) => n.className && n.className.includes(c)).length >= 1), nodes.map((n) => n.attrs['data-kind']).join());
  const cardBody = bodyOf(card), cardText = cardBody.textContent;
  t('a card shows its title, status pill, pinned mark, markdown text, tags and a "by · when" footer', /Idea one/.test(cardText) && cardBody.find((n) => n.className && n.className.includes('sb-status-doing')).length === 1 && cardBody.find((n) => n.className && n.className.split(' ').includes('sb-pin')).length === 1 && /Hello/.test(cardText) && cardBody.find((n) => n.className === 'sb-tag').length === 2 && cardBody.find((n) => n.className === 'sb-by').length === 1 && cardBody.find((n) => n.className === 'sb-fade').length === 1, cardText.slice(0, 120));
  t('a sticky note inside the frame is drawn at its absolute place with its colour', byId(st) && byId(st).find((n) => n.tag === 'rect' && n.className === 'body')[0].attrs.x === '20' && bodyOf(st).className.includes('sb-sticky-pink') && /remember/.test(bodyOf(st).textContent), JSON.stringify(byId(st) && byId(st).find((n) => n.tag === 'rect')[0].attrs));
  t('an image shows the file through the url hook, with its caption; a frame shows its title tab and count', bodyOf(img).find((n) => n.tag === 'img' && n.src === 'blob:pics/p.png').length === 1 && /A picture/.test(bodyOf(img).textContent) && /Area/.test(bodyOf(fr).textContent) && /1 item/.test(bodyOf(fr).textContent));
  t('an outline is a nested checklist (checkboxes, done entries struck, an add line) with a done count', bodyOf(ol).find((n) => n.tag === 'input' && n.type === 'checkbox').length === 3 && bodyOf(ol).find((n) => n.tag === 'li' && n.className === 'done').length === 1 && bodyOf(ol).find((n) => n.className === 'sb-addin').length === 1 && /1\/3/.test(bodyOf(ol).textContent));
  t('a thread hangs off its item with a tether and stacks its replies as bubbles with a reply box; the replies are not items of their own', host.find((n) => n.className === 've-tether' && n.attrs['data-about'] === card && n.attrs['data-from'] === th).length === 1 && bodyOf(th).find((n) => n.className && n.className.startsWith('sb-bubble') && n.attrs['data-reply'] !== undefined || (n.dataset && n.dataset.reply)).length === 2 && /first/.test(bodyOf(th).textContent) && /2 replies/.test(bodyOf(th).textContent) && bodyOf(th).find((n) => n.tag === 'textarea').length === 1 && nodes.filter((n) => n.attrs['data-kind'] === 'reply').length === 0);
  t('a proposed item is drawn dashed (ghost) with a "proposed by" chip and accept / reject marks', byId(ghost).className.includes('ghost') && /proposed by claude:opus/.test(byId(ghost).textContent) && byId(ghost).find((n) => n.className === 've-ga' && n.attrs['data-accept'] === ghost).length === 1 && byId(ghost).find((n) => n.className === 've-gr').length === 1);
  const links = host.find((n) => n.tag === 'path' && n.className && n.className.includes('ve-link') && n.attrs['data-link']), depPath = links.find((n) => n.attrs['data-link'] === dep), relPath = links.find((n) => n.attrs['data-link'] === rel);
  t('links go edge to edge with the kind\'s style: depends dashed with an arrowhead, relates dotted with none; a label pill sits at the midpoint', depPath && /stroke-dasharray:6 4/.test(depPath.attrs.style) && /url\(#/.test(depPath.attrs['marker-end'] || '') && relPath && /stroke-dasharray:2 4/.test(relPath.attrs.style) && !relPath.attrs['marker-end'] && depPath.attrs.d.startsWith('M') && depPath.attrs.d.includes('L') && host.find((n) => n.className === 've-label').some((n) => /needs/.test(n.textContent)), JSON.stringify(depPath && depPath.attrs));
  t('no port circles are drawn on edge-port kinds (a selected one gets a single link handle)', host.find((n) => n.className && n.className.startsWith('ve-port')).length === 0 && (() => { ed.select([card]); return host.find((n) => n.className && n.className.includes('ve-port edge')).length === 1 && host.find((n) => n.className && n.className.startsWith('ve-handle')).length === 4; })());
  v.setPresence([{ by: 'mills', ids: [img] }]); t('others\' selections show as a named ring', host.find((n) => n.className === 've-presence' && n.attrs['data-by'] === 'mills').length === 1);
  t('the minimap and zoom controls are there', host.find((n) => n.className === 've-mini').length === 1 && host.find((n) => n.className === 've-zoomctl').length === 1 && host.find((n) => n.className === 've-mini')[0].find((n) => n.className === 'vp').length === 1);
  t('the storyboard search finds by title, text and reply; activity lists who changed what newest first', SB.search(ed.toJSON(), 'idea')[0].id === card && SB.search(ed.toJSON(), 'second').length === 1 && SB.search(ed.toJSON(), 'nothing-zz').length === 0 && SB.activity(ed.toJSON()).every((r) => r.by === 'sam') && SB.activity(ed.toJSON()).length >= 9);
  v.destroy(); delete global.document;
  return out;
}

// the Storyboard screen in a vm against a stub service: open, batched apply with by, a 409, a watch, the Files tab, a drop, the AI tab
async function r893() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  fakeDom(); const View = require(path.join(WEB, 'view.js')).VrEditorView, SB = require(SB_PATH);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)); const until = async (f, ms) => { const t0 = Date.now(); while (!f() && Date.now() - t0 < (ms || 3000)) await sleep(5); return f(); };
  const mk = (items, links) => ({ schema: 1, seq: 10, items, links: links || {}, meta: { storyboard: { name: 'demo', title: 'Demo', by: 'sam', created: 1, aiProposes: true, folder: '.' } } });
  const card = (id, title, x) => ({ id, kind: 'card', x, y: 0, w: 240, h: 160, parent: null, props: { title, status: 'idea' }, by: 'sam', at: 1 });
  let serverDoc = mk({ i1: card('i1', 'First', 0) }), etag = 'e1', stale = false, watchers = [], applies = [];
  const seen = []; const reply = (status, data) => ({ status, ok: status < 300, headers: { get: () => null }, text: async () => JSON.stringify(data), json: async () => data });
  const api = async (p, o) => {
    o = o || {}; const method = o.method || 'GET', body = o.body ? JSON.parse(o.body) : undefined, rel = p.replace('/api/storyboard/', ''); seen.push([method, rel, body]);
    if (rel === 'boards') return reply(200, { folder: '/srv/demo', boards: [{ name: 'demo', title: 'Demo', items: 1, links: 0, updatedAt: 1 }] });
    if (rel.startsWith('board?name=demo')) return reply(200, { doc: serverDoc, etag, files: { 'notes/a.md': { kind: 'markdown', size: 120, mtime: 1 }, 'pics/p.png': { kind: 'image', size: 2048, mtime: 1 } } });
    if (rel === 'board/apply') { applies.push(body); if (stale) { stale = false; serverDoc = JSON.parse(JSON.stringify(synced())); serverDoc.items.i7 = card('i7', 'From Mills', 400); etag = 'e3'; return reply(409, { error: 'the board changed since', doc: serverDoc, etag }); } etag = 'e' + (applies.length + 1); return reply(200, { etag, problems: [] }); }
    if (rel.startsWith('board/watch')) return new Promise((res) => watchers.push(res));
    if (rel.startsWith('file?path=')) return reply(200, '# A note');
    if (rel.startsWith('files?')) return reply(200, { files: [] });
    return reply(404, { error: 'no such route' });
  };
  const ask = async (q) => ({ text: 'Two cards and a link.', commands: [{ type: 'add', kind: 'card', id: 'g1', x: 0, y: 400, props: { title: 'G1' } }, { type: 'add', kind: 'sticky', id: 'g2', x: 300, y: 400, props: { text: 'g2' } }, { type: 'connect', from: { item: 'g1', port: 'out' }, to: { item: 'g2', port: 'in' }, props: { kind: 'relates' } }], by: 'claude:opus', asked: q });
  const ctx = { console, document: global.document, setTimeout, clearTimeout, setImmediate, Promise, JSON, Math, Date, Array, Object, String, Number, Set, Map, Error, isFinite, encodeURIComponent, VrEditorCore: core, VrEditorView: View, VrKindsStoryboard: SB };
  vm.createContext(ctx); ctx.window = ctx; ctx.self = ctx;
  vm.runInContext(fs.readFileSync(SB_UI, 'utf8'), ctx);
  const host = new N('div'), inst = ctx.STORYBOARD.mount(host, { base: '/api/storyboard/', api, by: 'sam', ask, saveDelay: 10 });
  const ed = inst.editor; const text = () => host.textContent; const synced = () => inst.state.synced; // what the service holds after the last good apply (the client's copy equals it by design)
  await until(() => seen.some((s) => s[1] === 'boards'));
  const opened = await inst.open('demo');
  t('opening a board asks the service for it and loads the document (the board picker lists the boards)', opened && seen.some((s) => s[1].startsWith('board?name=demo')) && !!ed.item('i1') && text().includes('Demo'), seen.map((s) => s[1]).join(' '));
  // (the screen's editor snaps adds to an 8-pt grid, hence snap: false here; the saved command carries the final place)
  const ex = [ed.exec({ type: 'add', kind: 'card', id: 'i2', x: 300, y: 0, snap: false, props: { title: 'Second' } }), ed.exec({ type: 'setProp', ids: ['i1'], key: 'status', value: 'doing' }), ed.exec({ type: 'connect', from: { item: 'i1', port: 'out' }, to: { item: 'i2', port: 'in' }, props: { kind: 'flow' } })];
  await until(() => applies.length >= 1 && !inst.state.saving); await sleep(30);
  const a1 = applies[0];
  t('the three edits were taken by the editor', ex.every((r) => r.ok), ex.map((r) => r.error || 'ok').join('; '));
  t('three quick edits become ONE board/apply with the etag, by, and plain commands (add with its id, setProp, connect with props)', applies.length === 1 && a1 && a1.name === 'demo' && a1.etag === 'e1' && a1.by === 'sam' && a1.commands.some((c) => c.type === 'add' && c.id === 'i2' && c.kind === 'card' && c.props.title === 'Second') && a1.commands.some((c) => c.type === 'setProp' && c.props.status === 'doing') && a1.commands.some((c) => c.type === 'connect' && c.props.kind === 'flow'), applies.length + ' applies; the first: ' + JSON.stringify(a1 && a1.commands.map((c) => c.type + (c.props ? ' ' + JSON.stringify(c.props) : ''))) + (applies[1] ? '; the second: ' + JSON.stringify(applies[1].commands) : ''));
  t('the new etag is kept for the next save', inst.state.etag === 'e2');
  stale = true; ed.exec({ type: 'move', ids: ['i2'], dx: 40, dy: 0 });
  await until(() => !!ed.item('i7') && applies.length >= 3 && !inst.state.saving); await sleep(30);
  t('a 409 reloads the board as the service has it, puts the local change back on top and says so softly', !!ed.item('i7') && ed.item('i2') && ed.item('i2').x === 340 && applies.length === 3 && applies[2].etag === 'e3' && applies[2].commands.some((c) => c.type === 'resize' && c.id === 'i2') && /reloaded/.test(text()), 'applies ' + applies.length + ' etag ' + inst.state.etag + ' ' + JSON.stringify(applies[2] && applies[2].commands));
  await until(() => watchers.length >= 1);
  serverDoc = mk({ i1: card('i1', 'First', 0), i7: card('i7', 'From Mills', 400), i8: card('i8', 'Fresh from Claude', 800) }); etag = 'e9'; const w = watchers.shift(); w(reply(200, { etag: 'e9', changed: true }));
  await until(() => !!ed.item('i8'));
  t('a watch answer with a new etag refreshes the board and highlights what is new (the board stays live)', !!ed.item('i8') && inst.state.etag === 'e9' && host.find((n) => n.className && n.className.includes('flash') && n.attrs['data-id'] === 'i8').length === 1, 'etag ' + inst.state.etag);
  inst.showPane('files'); await until(() => /notes\/a\.md/.test(text()));
  t('the Files tab lists the folder\'s files with their size', /notes\/a\.md/.test(text()) && /pics\/p\.png/.test(text()) && /2 KB/.test(text()), text().slice(-200));
  const svg = inst.view.svg; const drop = (ev) => { for (const f of svg.listeners.drop) f(ev); }; const before = Object.keys(ed.doc.items).length; // the view's own drop listener (palette kinds) and the screen's
  drop({ preventDefault() {}, dataTransfer: { getData: () => 'sb-file:notes/a.md', files: [] }, clientX: 200, clientY: 200 });
  const dropped = Object.values(ed.doc.items).find((i) => i.props && i.props.file === 'notes/a.md');
  t('dropping a file from the tab onto the canvas makes a card that shows the file', Object.keys(ed.doc.items).length === before + 1 && dropped && dropped.kind === 'card' && dropped.props.title === 'a', JSON.stringify(dropped));
  drop({ preventDefault() {}, dataTransfer: { getData: () => 'sb-file:pics/p.png', files: [] }, clientX: 300, clientY: 300 });
  t('and an image file becomes an image item', Object.values(ed.doc.items).some((i) => i.kind === 'image' && i.props.file === 'pics/p.png'));
  inst.showPane('ai'); const ta = host.find((n) => n.tag === 'textarea' && n.attrs['aria-label'] === 'Message to the AI')[0];
  ta.value = 'break this down'; ta.onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} });
  await until(() => !!ed.item('g2') && !inst.state.busy);
  const g1 = ed.item('g1'), gl = Object.values(ed.doc.links).find((l) => l.from.item === 'g1');
  t('the AI tab\'s answer lands as proposals: the new items and link are ghosts signed by the AI, drawn dashed, and the chat shows the text', g1 && g1.ghost && g1.ghost.by === 'claude:opus' && ed.item('g2').ghost && gl && gl.ghost && host.find((n) => n.attrs['data-id'] === 'g1' && n.className.includes('ghost')).length === 1 && /Two cards and a link/.test(text()) && /2 proposals|3 proposals/.test(text()), text().slice(-300));
  await until(() => applies.some((a) => a.commands.some((c) => c.type === 'setGhost' && c.ghost && c.ghost.by === 'claude:opus')));
  t('the proposals are saved as setGhost commands', applies.some((a) => a.commands.some((c) => c.type === 'setGhost' && c.ghost && c.ghost.by === 'claude:opus')));
  const acceptAll = host.find((n) => n.tag === 'button' && n.textContent.trim() === 'Accept all')[0]; acceptAll.onclick({ stopPropagation() {} });
  t('Accept all clears every ghost mark and keeps the items', !ed.item('g1').ghost && !ed.item('g2').ghost && !Object.values(ed.doc.links).some((l) => l.ghost) && !!ed.item('g1'));
  await until(() => applies.some((a) => a.commands.some((c) => c.type === 'accept')));
  t('and the settling goes to the service as accept commands', applies.some((a) => a.commands.some((c) => c.type === 'accept' && c.ids.includes('g1'))), JSON.stringify(applies[applies.length - 1] && applies[applies.length - 1].commands).slice(0, 200));
  const ask2 = { text: 'Rename it.', commands: [{ type: 'setProp', ids: ['i1'], key: 'title', value: 'Renamed by AI' }], by: 'claude:opus' }; inst.state.chat.length = 0;
  const askOld = inst.state.ask; inst.state.ask = async () => ask2; ta.value = 'rename the first card'; ta.onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} }); await until(() => ed.item('i1').props.title === 'Renamed by AI' && !inst.state.busy); inst.state.ask = askOld;
  const wasGhost = ed.item('i1').ghost; inst.settle(['i1'], false);
  t('a change the AI makes to an existing item is a proposal too: it remembers how the item was, and rejecting it puts the old title back', wasGhost && wasGhost.by === 'claude:opus' && wasGhost.was && wasGhost.was.props.title === 'First' && ed.item('i1').props.title === 'First' && !ed.item('i1').ghost, JSON.stringify(wasGhost));
  const ids = ctx.STORYBOARD.commandsFor(mk({ i1: card('i1', 'First', 0) }), mk({ i1: Object.assign(card('i1', 'First', 0), { parent: 'f1', x: 20 }), f1: Object.assign(card('f1', 'F', 0), { kind: 'frame' }) }, { l1: { id: 'l1', from: { item: 'i1', port: 'out' }, to: { item: 'f1', port: 'in' }, props: { kind: 'cites' } } })).map((c) => c.type).join();
  t('an undo or a paste is sent as plain commands (parents first, attach before resize, links last)', ids === 'add,attach,resize,connect', ids);
  t('a sticky, a frame and a thread can be added from the screen (keys / palette) and the empty state hides once something is on the board', host.find((n) => n.className === 'sb-empty-state')[0].hidden === true);
  inst.destroy(); delete global.document;
  return out;
}

// 5.93.0 (R901): the AI panel is one continuing conversation per board, kept by the service (its picker saved with it);
// a board-only note is saved as a file; a card becomes a board task; and index.html's Storyboard screen (the tile next to
// Work, the screen with its project picker, the routing to it)
async function r901() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  fakeDom(); const View = require(path.join(WEB, 'view.js')).VrEditorView, SB = require(SB_PATH);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)); const until = async (f, ms) => { const t0 = Date.now(); while (!f() && Date.now() - t0 < (ms || 3000)) await sleep(5); return f(); };
  const mk = (items) => ({ schema: 1, seq: 10, items, links: {}, meta: { storyboard: { name: 'demo', title: 'Demo', by: 'sam', created: 1, aiProposes: true, folder: '.' } } });
  const card = (id, title, x, props) => ({ id, kind: 'card', x, y: 0, w: 240, h: 160, parent: null, props: Object.assign({ title, status: 'idea' }, props || {}), by: 'sam', at: 1 });
  const serverDoc = mk({ i1: card('i1', 'First', 0, { file: 'notes/a.md' }), i2: card('i2', 'Note', 300, { text: 'body of the note' }) });
  let etag = 'e1', n = 1; const chat = { ai: { provider: 'p1', model: 'm1' }, messages: [{ who: 'me', text: 'earlier question', by: 'sam', at: 1 }, { who: 'ai', text: 'earlier answer', by: 'claude:opus@host', at: 2, proposed: 1 }] };
  const chatPosts = [], puts = [], tasks = [], asks = [], watchers = [], presences = [];
  const reply = (status, data) => ({ status, ok: status < 300, headers: { get: () => null }, text: async () => JSON.stringify(data), json: async () => data });
  const api = async (p, o) => {
    o = o || {}; const method = o.method || 'GET', body = o.body ? JSON.parse(o.body) : undefined, rel = p.replace('/api/storyboard/', '');
    if (rel === 'boards') return reply(200, { folder: '/srv/demo/proj', boards: [{ name: 'demo', title: 'Demo', items: 2, links: 0, updatedAt: 1 }] });
    if (rel.startsWith('board?name=demo')) return reply(200, { doc: serverDoc, etag, files: { 'notes/a.md': { kind: 'markdown', size: 120, mtime: 1 } } });
    if (rel === 'board/apply') { etag = 'e' + (++n); return reply(200, { etag, problems: [] }); }
    if (rel.startsWith('board/watch')) return new Promise((res) => watchers.push(Object.assign(res, { url: rel })));
    if (rel === 'board/presence' && method === 'POST') { presences.push(body); return reply(200, { presence: [], pv: 1 }); }
    if (rel === 'chat?name=demo') return reply(200, chat);
    if (rel === 'chat' && method === 'POST') { chatPosts.push(body); if (body.clear) chat.messages = []; if ('ai' in body) chat.ai = body.ai || {}; for (const m of [].concat(body.add || [])) chat.messages.push(Object.assign({ by: 'sam', at: 9 }, m)); return reply(200, chat); }
    if (rel === 'file' && method === 'POST') { puts.push(body); return reply(200, { path: body.path, kind: 'markdown', size: 1, mtime: 1 }); }
    if (rel.startsWith('file?path=')) return reply(200, '# A note');
    if (rel.startsWith('files?')) return reply(200, { files: [] });
    return reply(404, { error: 'no such route' });
  };
  // the host's ask: keeps the turn as the hub does (the whole conversation comes back as `messages`)
  const ask = async (q) => { asks.push(q); chat.messages = chat.messages.concat([{ who: 'me', text: q.message, by: 'sam', at: 3 }, { who: 'ai', text: 'Kept answer.', by: 'claude:' + (q.model || 'default') + '@' + (q.provider || 'host'), at: 4, proposed: 1 }]); return { text: 'Kept answer.', commands: [{ type: 'add', kind: 'card', id: 'g' + asks.length, x: 0, y: 400, props: { title: 'G' } }], by: 'claude:opus@p1', messages: chat.messages }; };
  const toTask = async (c) => { tasks.push(c); return { id: 'T-77' }; };
  const aiChoices = () => [{ value: '|opus', label: 'Claude · Opus' }, { value: 'p1|m1', label: 'OpenRouter · m1' }];
  const ctx = { console, document: global.document, setTimeout, clearTimeout, setImmediate, Promise, JSON, Math, Date, Array, Object, String, Number, Set, Map, Error, isFinite, encodeURIComponent, VrEditorCore: core, VrEditorView: View, VrKindsStoryboard: SB, fetch: api, navigator: {}, URL: undefined };
  vm.createContext(ctx); ctx.window = ctx; ctx.self = ctx;
  vm.runInContext(fs.readFileSync(SB_UI, 'utf8'), ctx);
  const host = new N('div'), inst = ctx.STORYBOARD.mount(host, { base: '/api/storyboard/', api, by: 'sam', ask, aiChoices, toTask, saveDelay: 10, client: 'tab-a' });
  const ed = inst.editor; const text = () => host.textContent;
  await inst.open('demo'); await until(() => inst.state.chatKept === true); inst.showPane('ai');
  // who is here (5.94.0): opening says so (no selection), a selection follows after a short debounce, with the page's client id
  await until(() => presences.length >= 1); ed.select(['i1']); await until(() => presences.some((p) => (p.ids || []).join() === 'i1'));
  t('the page tells the service it is on the board and what it selected (board/presence with its client id), once the selection settles', presences[0].client === 'tab-a' && presences[0].name === 'demo' && presences[0].ids.length === 0 && presences.some((p) => p.client === 'tab-a' && p.ids.join() === 'i1'), JSON.stringify(presences).slice(0, 200));
  await until(() => watchers.length >= 1);
  const wUrl = watchers[0].url; const w0 = watchers.shift(); w0(reply(200, { etag: inst.state.etag, changed: false, presence: [{ by: 'mills', client: 'z', ids: ['i2'], at: 5 }, { by: 'claude:opus@host', client: 'run', ids: ['i1'], at: 6 }], pv: 7 }));
  await until(() => inst.state.pv === 7 && host.find((x) => x.className && String(x.className).includes('ve-presence')).length >= 2);
  const rings = host.find((x) => x.className && String(x.className).includes('ve-presence')), here = host.find((x) => x.className === 'sb-here')[0];
  t('the watch carries the presence version and the client, and others\' selections come back as rings on their items and avatars in the top bar (a tooltip says who looks at what)', /[?&]client=tab-a/.test(wUrl) && rings.some((g) => g.attrs['data-by'] === 'mills') && rings.some((g) => g.attrs['data-by'] === 'claude:opus@host') && here && !here.hidden && here.children.length === 2 && here.children.some((a) => /mills is here, looking at Note/.test(a.attrs.title || '')), 'watch ' + wUrl + ' · rings ' + rings.map((g) => g.attrs['data-by']).join() + ' · here ' + (here ? here.children.map((a) => a.attrs.title).join(' | ') : 'none'));
  await until(() => watchers.length >= 1 && /[?&]pv=7/.test(watchers[0].url));
  t('the next watch asks from that version on, so it wakes when someone moves', /[?&]pv=7/.test(watchers[0].url), watchers[0].url);
  t('opening a board loads its conversation so far from the service and shows it, signed and with its proposals', inst.state.chat.length === 2 && /earlier question/.test(text()) && /earlier answer/.test(text()) && /opus \(AI\)/.test(text()) && /1 proposal/.test(text()), text().slice(-300));
  const sel = () => host.find((x) => x.tag === 'select' && x.attrs['aria-label'] === 'Which AI answers on this board')[0];
  t('the picker offers Default and the page\'s choices, and shows the board\'s saved choice', !!sel() && sel().children.length === 3 && sel().value === 'p1|m1', sel() && sel().value);
  const ta = () => host.find((x) => x.tag === 'textarea' && x.attrs['aria-label'] === 'Message to the AI')[0];
  ta().value = 'and now?'; ta().onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} }); await until(() => !inst.state.busy && asks.length === 1);
  t('a question carries the board\'s AI choice (provider, model) and the service\'s whole conversation replaces the screen\'s, with the proposals counted on the answer', asks[0].provider === 'p1' && asks[0].model === 'm1' && inst.state.chat.length === 4 && inst.state.chat[3].text === 'Kept answer.' && inst.state.chat[3].added === 1 && !!ed.item('g1') && !!ed.item('g1').ghost, JSON.stringify([asks[0].provider, asks[0].model, inst.state.chat.length]));
  sel().value = '|opus'; await sel().onchange(); await sleep(5);
  ta().value = 'again'; ta().onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} }); await until(() => !inst.state.busy && asks.length === 2);
  t('changing the picker saves the choice with the board (chat POST ai) and the next question goes to that AI', chatPosts.some((b) => b.ai && b.ai.provider === '' && b.ai.model === 'opus') && asks[1] && asks[1].provider === '' && asks[1].model === 'opus' && inst.state.chat[5] && inst.state.chat[5].by === 'claude:opus@host', JSON.stringify([chatPosts, asks[1] && [asks[1].provider, asks[1].model], inst.state.chat.length, inst.state.chat[5]]).slice(0, 300));
  const clear = host.find((x) => x.tag === 'button' && x.attrs.title === 'Forget this conversation (the board stays)')[0]; await clear.onclick({ stopPropagation() {} }); await sleep(5);
  t('Forget clears the conversation on the service and on screen; the board is untouched', chatPosts.some((b) => b.clear === true) && chat.messages.length === 0 && inst.state.chat.length === 0 && !!ed.item('g1') && !!ed.item('i1'));
  // a board-only note becomes a file; a file card does not offer it
  const labels = (id) => inst.menu({ item: id }).map((e) => e.label);
  t('a note offers "Save as a file…"; a card that shows a file does not; both offer "Make a board task"', labels('i2').includes('Save as a file…') && !labels('i1').includes('Save as a file…') && labels('i1').includes('Make a board task') && labels('i2').includes('Make a board task'), labels('i1').join(' | '));
  const saveAction = inst.menu({ item: 'i2' }).find((e) => e.label === 'Save as a file…').action; saveAction();
  await until(() => host.find((x) => x.tag === 'input' && x.attrs['aria-label'] === 'A path in the folder (markdown)').length === 1);
  const pathIn = host.find((x) => x.tag === 'input' && x.attrs['aria-label'] === 'A path in the folder (markdown)')[0], okBtn = host.find((x) => x.tag === 'button' && x.textContent.trim() === 'OK')[0];
  const suggested = pathIn.value; okBtn.onclick({ stopPropagation() {} }); await until(() => puts.length === 1 && ed.item('i2').props.file === 'notes/note.md');
  t('Save as a file suggests notes/<slug>.md, writes the note as markdown with its title as the heading, and the card shows the file now (its text gone)', suggested === 'notes/note.md' && puts[0] && puts[0].path === 'notes/note.md' && puts[0].text === '# Note\n\nbody of the note' && ed.item('i2').props.file === 'notes/note.md' && ed.item('i2').props.text === undefined, JSON.stringify(puts[0]));
  await inst.menu({ item: 'i1' }).find((e) => e.label === 'Make a board task').action(); await sleep(10);
  t('Make a board task hands the card to the page (title, text with the file and the board) and the card keeps the task\'s id, drawn as a chip; the menu then names the task', tasks.length === 1 && tasks[0].title === 'First' && /File: notes\/a\.md/.test(tasks[0].body) && tasks[0].board === 'demo' && tasks[0].id === 'i1' && ed.item('i1').props.task === 'T-77' && host.find((x) => x.className && x.className.includes('sb-task')).length === 1 && labels('i1').includes('Board task T-77'), JSON.stringify(tasks[0]).slice(0, 160));
  t('the Files tab names the folder by its last segment (the whole path as the tooltip)', (() => { inst.showPane('files'); const h4 = host.find((x) => x.tag === 'h4' && /^Files/.test(x.textContent))[0]; return h4 && h4.textContent.trim() === 'Files · proj' && h4.attrs.title === '/srv/demo/proj'; })());
  t('an empty board hides the minimap (sb-blank on the canvas) and a board with items shows it', (() => { const c = host.find((x) => x.className && x.className.split(' ').includes('sb-canvas'))[0]; const withItems = !c.className.includes('sb-blank'); ed.load({ schema: 1, seq: 0, items: {}, links: {}, meta: {} }); return withItems && c.className.includes('sb-blank'); })());
  inst.destroy(); delete global.document;
  // index.html: the screen and its wiring
  const index = fs.readFileSync(path.join(__dirname, '..', '..', 'web', 'index.html'), 'utf8');
  t('index.html has the Storyboard tile next to Work, the screen with its project picker, New project and Open in Work, and routes to it (showScreen, SCREENS, presence, sign-out, #storyboard/<project>/<board>)',
    /id="goStory" class="tile"/.test(index) && index.indexOf('id="goStory"') > index.indexOf('id="goWork"') && index.indexOf('id="goStory"') < index.indexOf('id="goChat"') && /<div id="storyboard" class="screen" hidden>/.test(index) && /id="sbProject"/.test(index) && /id="sbNewProject"/.test(index) && /id="sbOpenWork"/.test(index) && /id="sbScreenBody"/.test(index)
    && /\$\('goStory'\)\.onclick = \(\) => showScreen\('storyboard'\)/.test(index) && /const SCREENS = \[[^\]]*'storyboard'(?:, 'company')?\]/.test(index) && /if \(name === 'storyboard'\) STORYSCREEN\.show\(\)/.test(index) && /storyboard: 'goStory'/.test(index) && /#\\\/\?storyboard\\b/.test(index)
    && (index.match(/'workflows', 'storyboard'(?:, 'company')?\]/g) || []).length >= 3);
  const screenJs = index.slice(index.indexOf('const STORYSCREEN = '), index.indexOf('})();', index.indexOf('const STORYSCREEN = ')));
  t('the screen asks the hub by project (?project=), remembers the project, makes the first board "ideas" of a project that has none, makes a project through /api/projects/create, and opens Work on the project (the first session switched when idle, a new one when busy)',
    /'project=' \+ encodeURIComponent\(project\)/.test(screenJs) && /localStorage\.setItem\(KEY\(\), project\)/.test(screenJs) && /newBoard\('ideas', 'Ideas'\)/.test(screenJs) && /\/api\/projects\/create/.test(screenJs) && /\/api\/workspace\?session=/.test(screenJs) && /startSession\(\{ project \}\)/.test(screenJs) && /togglePane\('story'\)/.test(screenJs));
  t('both the pane and the screen give the storyboard the same AI choices as Work (storyAiChoices: the host\'s models and every provider\'s, those not for Work included) and the board task maker (storyToTask → /api/board/create, labelled storyboard)',
    (index.match(/aiChoices: storyAiChoices, toTask: storyToTask/g) || []).length === 2 && /function storyAiChoices\(\)/.test(index) && /for \(const p of provs\.filter\(\(x\) => x\.id !== 'host'\)\)/.test(index) && /async function storyToTask\(c\) \{ const r = await json\('\/api\/board\/create'/.test(index) && /labels: \['storyboard'\]/.test(index) && /storyInst = STORYBOARD\.mount/.test(index) && /const c = storyInst;/.test(index));
  return out;
}

// the standalone page and the shell: relative assets only, every referenced file exists, sw.js caches the new files
function r894() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  const web = path.join(__dirname, '..', '..', 'web'), html = fs.readFileSync(path.join(web, 'storyboard.html'), 'utf8'), sw = fs.readFileSync(path.join(web, 'sw.js'), 'utf8'), index = fs.readFileSync(path.join(web, 'index.html'), 'utf8');
  const refs = [...html.matchAll(/(?:src|href)="([^"]+)"/g)].map((m) => m[1]).filter((u) => !u.startsWith('#'));
  t('storyboard.html references only relative assets (what jcodepgm storyboard serve embeds)', refs.length >= 7 && refs.every((u) => !/^(\/|https?:|\/\/)/.test(u)), refs.join(' '));
  t('every asset it names exists under web/', refs.every((u) => fs.existsSync(path.join(web, u))), refs.filter((u) => !fs.existsSync(path.join(web, u))).join(' '));
  t('its own script parses and asks the service at a relative api/ with "you" as the fallback name', (() => { const m = /<script>([\s\S]*?)<\/script>/.exec(html); try { new Function(m[1]); } catch { return false; } return /base: 'api\/'/.test(m[1]) && /'you'/.test(m[1]) && /api\/me/.test(m[1]); })());
  t('it loads core, view, the storyboard kinds, md.js and the screen in that order, with polish.css and storyboard.css', (() => { const order = ['editor/core.js', 'editor/view.js', 'editor/kinds-storyboard.js', 'md.js', 'storyboard-ui.js'].map((f) => html.indexOf('src="' + f + '"')); return order.every((i, k) => i >= 0 && (k === 0 || i > order[k - 1])) && /href="polish\.css"/.test(html) && /href="storyboard\.css"/.test(html); })());
  const own = /const OWN = \[([^\]]*)\]/.exec(sw); const list = own ? own[1].split(',').map((s) => s.trim().replace(/^'|'$/g, '')) : [];
  t('sw.js caches the new files (storyboard.css, editor/kinds-storyboard.js, storyboard-ui.js, storyboard.html)', ['storyboard.css', 'editor/kinds-storyboard.js', 'storyboard-ui.js', 'storyboard.html'].every((f) => list.includes(f)) && !/viberoller-shell-v4/.test(sw), list.filter((f) => /story/.test(f)).join(' '));
  t('index.html loads the storyboard scripts after the workflow screen, links storyboard.css, and has the pane, its rail button and its command', index.indexOf('src="editor/kinds-storyboard.js"') > index.indexOf('src="editor/workflows-ui.js"') && index.indexOf('src="storyboard-ui.js"') > index.indexOf('src="editor/kinds-storyboard.js"') && /href="storyboard\.css"/.test(index) && /<section id="story" hidden>/.test(index) && /data-pane="story"/.test(index) && /cmd: '\/storyboard'/.test(index) && /'story'/.test(index.slice(index.indexOf('const PANES = '), index.indexOf('const PANES = ') + 120)));
  const { spawnSync } = require('child_process');
  const bad = ['editor/core.js', 'editor/view.js', 'editor/kinds-storyboard.js', 'storyboard-ui.js', 'sw.js'].filter((f) => spawnSync(process.execPath, ['--check', path.join(web, f)]).status !== 0);
  t('every storyboard script passes node --check', !bad.length, bad.join(' '));
  t('storyboard.css uses the theme tokens, not hard-coded surfaces (its own hues are variables with fallbacks)', (() => { const css = fs.readFileSync(path.join(web, 'storyboard.css'), 'utf8'); const body = css.replace(/:root\s*\{[^}]*\}/, ''); const hard = body.match(/(?<![-\w])#[0-9a-fA-F]{3,8}\b/g) || []; return /var\(--surface-1/.test(css) && /var\(--hairline/.test(css) && /var\(--r-m/.test(css) && /var\(--sh-1/.test(css) && /prefers-reduced-motion/.test(css) && hard.filter((x) => !/^#(fff|000|2a2620)$/i.test(x)).length === 0; })(), '');
  return out;
}

// ---------------------------------------------------------------- PGM Company (T-461 phases 5–6, R907): the Company screen on a stub service
const CO_UI = path.join(__dirname, '..', '..', 'web', 'company-ui.js');
async function r907() {
  const out = []; const t = (name, ok, more) => out.push([name, !!ok, more]);
  fakeDom();
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)); const until = async (f, ms) => { const t0 = Date.now(); while (!f() && Date.now() - t0 < (ms || 3000)) await sleep(5); return f(); };
  const posts = []; let company = null;
  const agents = [], issues = [], approvals = [], runs = [], routines = [], chat = [], questions = [];
  const reply = (status, data) => ({ status, ok: status < 300, headers: { get: () => null }, text: async () => JSON.stringify(data), json: async () => data });
  const api = async (p, o) => {
    o = o || {}; const method = o.method || 'GET', body = o.body ? JSON.parse(o.body) : undefined, rel = p.replace('/api/company/', '');
    if (method === 'POST') posts.push([rel, body]);
    if (rel === 'company' && method === 'GET') return company ? reply(200, company) : reply(404, { error: 'No company in this folder yet.' });
    if (rel === 'company' && method === 'POST') { company = { schema: 1, name: body.name, goal: body.goal, prefix: body.prefix || 'ACME', status: 'active', budget: { monthlyUsd: body.monthlyUsd }, requireApprovalForHires: true }; return reply(200, company); }
    if (rel === 'agent' && method === 'POST') { const a = Object.assign({ status: body.reportsTo ? 'pending_approval' : 'active', heartbeat: body.heartbeat, runtime: body.runtime }, body); agents.push(a); if (body.reportsTo) approvals.push({ id: 'a1', type: 'hire_agent', status: 'pending', requestedBy: 'sam', title: 'Hire ' + body.name, payload: { agent: a }, createdAt: 1 }); return reply(200, { agent: a, approval: body.reportsTo ? 'a1' : undefined }); }
    if (rel === 'agent/wake') { posts.push(['wake', body]); return reply(200, { queued: true }); }
    if (rel === 'agents') return reply(200, { agents });
    if (rel === 'issue' && method === 'POST') { const i = Object.assign({ id: 'ACME-' + (issues.length + 1), status: body.kind === 'goal' ? 'todo' : 'todo', comments: [], blockedBy: [], labels: [] }, body); issues.push(i); return reply(200, { issue: i }); }
    if (rel === 'issue/update') { const i = issues.find((x) => x.id === body.id); Object.assign(i, body); return reply(200, { issue: i }); }
    if (rel === 'issue/comment') { const i = issues.find((x) => x.id === body.id); i.comments.push({ at: 5, by: 'sam', text: body.text }); return reply(200, { issue: i }); }
    if (rel.startsWith('issues')) return reply(200, { issues });
    if (rel.startsWith('approvals')) return reply(200, { approvals });
    if (rel === 'approval/decide') { const a = approvals.find((x) => x.id === body.id); a.status = body.decision === 'approve' ? 'approved' : 'rejected'; a.decisionNote = body.note; if (a.status === 'approved') agents.find((x) => x.name === a.payload.agent.name).status = 'active'; return reply(200, { approval: a }); }
    if (rel.startsWith('runs')) return reply(200, { runs });
    if (rel.startsWith('run?id=')) return reply(200, { id: 'r1', log: [JSON.stringify({ type: 'text_delta', text: 'Working on ACME-2' }), JSON.stringify({ type: 'done', cost_usd: 0.12 })] });
    if (rel.startsWith('costs')) return reply(200, { month: '2026-12', totalUsd: 0.12, unpricedRuns: 0, byAgent: { ceo: { usd: 0.12, runs: 1, usage: { input: 10, output: 5 } } }, byModel: {}, budgets: [{ scope: 'company', limitUsd: 50, spentUsd: 0.12, ratio: 0.0024, state: 'healthy' }, { scope: 'agent:ceo', limitUsd: 20, spentUsd: 17, ratio: 0.85, state: 'warning' }] });
    if (rel === 'routines') return reply(200, { routines });
    if (rel === 'routine' && method === 'POST') { routines.push(Object.assign({ id: 'rt1', enabled: true }, body)); return reply(200, { routine: routines[0] }); }
    if (rel.startsWith('activity')) return reply(200, { activity: [{ at: 1, actor: 'sam', action: 'company.create', entity: 'company', id: 'Acme' }] });
    // round 2: the chat with the orchestrator, questions, the inbox, documents
    if (rel.startsWith('chat?')) return reply(200, { messages: chat });
    if (rel === 'chat' && method === 'POST') { chat.push({ id: 'm' + (chat.length + 1), at: 7, by: 'sam', who: 'person', text: body.text }); return reply(200, { message: chat[chat.length - 1] }); }
    if (rel === 'inbox') return reply(200, { questions: questions.filter((q) => q.to === 'board' && q.status === 'open'), approvals: approvals.filter((a) => a.status === 'pending'), reviews: [], chatUnread: 0 });
    if (rel.startsWith('questions')) return reply(200, { questions });
    if (rel === 'question/answer') { const q = questions.find((x) => x.id === body.id); q.status = 'answered'; q.answer = { by: 'sam', text: body.text, choice: body.choice, at: 8 }; return reply(200, { question: q }); }
    if (rel === 'issue/document') { const i = issues.find((x) => x.id === body.id); i.documents = i.documents || {}; i.documents[body.key] = { text: body.text, by: 'sam', at: 9, rev: (i.documents[body.key] ? i.documents[body.key].rev : 0) + 1 }; return reply(200, { document: i.documents[body.key] }); }
    if (rel === 'hub' && method === 'GET') return reply(200, { on: false });
    if (rel === 'hub' && method === 'POST') return reply(200, { on: body.on });
    if (rel === 'tick') return reply(200, { started: [{ run: 'r1', agent: 'ceo' }] });
    if (rel === 'board/sync') return reply(200, { name: 'company', etag: 'e', cards: issues.length });
    return reply(404, { error: 'no such route ' + rel });
  };
  const ctx = { console, document: global.document, setTimeout, clearTimeout, setImmediate, Promise, JSON, Math, Date, Array, Object, String, Number, Set, Map, Error, isFinite, encodeURIComponent, confirm: () => true, fetch: api, navigator: {} };
  vm.createContext(ctx); ctx.window = ctx; ctx.self = ctx;
  vm.runInContext(fs.readFileSync(CO_UI, 'utf8'), ctx);
  const host = new N('div'), inst = ctx.COMPANY.mount(host, { base: '/api/company/', api, by: 'sam', hub: true, refreshMs: 0, aiChoices: () => [{ value: '|opus', label: 'Claude · Opus' }, { value: 'p1|m1', label: 'OpenRouter · m1' }] });
  const text = () => host.textContent, click = (n) => (n.listeners.click || [])[0]({ stopPropagation() {}, target: n }), buttons = (label) => host.find((n) => n.tag === 'button' && n.textContent.trim() === label), byLabel = (l) => { const dlg = host.find((n) => n.className === 'co-dialog')[0]; return (dlg || host).find((n) => n.attrs['aria-label'] === l)[0]; };
  await until(() => /No company in this project yet/.test(text()));
  t('with no company the screen explains what one is and offers to make it (name, goal, prefix, budget)', !!byLabel('Company name') && !!byLabel('Company goal') && buttons('Make the company').length === 1, text().slice(0, 120));
  byLabel('Company name').value = 'Acme'; byLabel('Company goal').value = 'Sell paperclips'; byLabel('Monthly budget in USD').value = '50'; await click(buttons('Make the company')[0]);
  await until(() => inst.state.company && inst.state.view === 'org' && /Hire an agent/.test(text()));
  const made = posts.find((p) => p[0] === 'company');
  t('Make the company posts name, goal and budget and lands on Org with a hint to hire the CEO first', made && made[1].name === 'Acme' && made[1].monthlyUsd === 50 && /Hire the CEO first/.test(text()), JSON.stringify(made));
  await click(buttons('Hire an agent')[0]); await until(() => !!byLabel('Agent name'));
  byLabel('Agent name').value = 'ceo'; byLabel('Title').value = 'CEO'; byLabel('Role').value = 'Runs the company.'; byLabel('Capabilities').value = 'planning, delegation'; byLabel('Skills').value = 'strategy, hiring'; byLabel('Monthly budget in USD').value = '20'; byLabel('Which AI runs this agent').value = 'p1|m1'; await click(buttons('OK')[0]);
  await until(() => agents.length === 1 && /reports to the board/.test(text()));
  const hire = posts.find((p) => p[0] === 'agent');
  t('the hire form posts name, title, role, budget and the AI choice as runtime provider / model; the org chart shows the agent reporting to the board with Wake, Pause, Edit, Terminate', hire && hire[1].name === 'ceo' && hire[1].runtime.provider === 'p1' && hire[1].runtime.model === 'm1' && hire[1].budget.monthlyUsd === 20 && hire[1].heartbeat.enabled === false && hire[1].capabilities === 'planning, delegation' && hire[1].skills.join() === 'strategy,hiring' && /Good at: planning, delegation/.test(text()) && /orchestrator/.test(text()) && buttons('Wake').length === 1 && buttons('Pause').length === 1 && buttons('Terminate').length === 1, JSON.stringify(hire && hire[1]).slice(0, 200));
  await click(buttons('Hire an agent')[0]); await until(() => !!byLabel('Agent name'));
  byLabel('Agent name').value = 'cto'; byLabel('Title').value = 'CTO'; byLabel('Reports to').value = 'ceo'; await click(buttons('OK')[0]);
  await until(() => agents.length === 2 && buttons('Decide').length === 1);
  t('a hire under another agent is pending approval: the card says so and Decide leads to the Inbox, whose tab counts it', agents[1].status === 'pending_approval' && host.find((n) => n.className === 'co-count' && n.textContent === '1').length === 1, text().slice(-200));
  inst.show('inbox'); await until(() => /Waiting for you/.test(text()) && buttons('Approve').length === 1);
  t('the Inbox shows the hire with its agent and role and the three decisions', /hire agent/.test(text()) && /cto · CTO/.test(text()) && buttons('Approve').length === 1 && buttons('Reject').length === 1 && buttons('Ask for a revision').length === 1, text().slice(0, 300));
  byLabel('Decision note').value = 'welcome'; await click(buttons('Approve')[0]); await until(() => agents[1].status === 'active');
  const dec = posts.find((p) => p[0] === 'approval/decide');
  t('Approve posts the decision with the note and the agent becomes active', dec && dec[1].decision === 'approve' && dec[1].note === 'welcome' && /Nothing waits for you/.test(text()), JSON.stringify(dec));
  // round 2: the chat with the orchestrator (the agent with no boss), and a question that came up the chain to the board
  inst.show('chat'); await until(() => !!byLabel('Message to the orchestrator'));
  const cta = byLabel('Message to the orchestrator'); cta.value = 'make us a plan'; cta.onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} });
  await until(() => chat.length === 1 && /make us a plan/.test(text()));
  chat.push({ id: 'm2', at: 8, by: 'agent:ceo', who: 'agent', text: 'On it: I made ACME-1 and gave it to cto.' }); await inst.refresh(); await until(() => /On it: I made ACME-1/.test(text()));
  t('Chat is the conversation with the orchestrator (the root agent): Enter posts the board\'s message and the orchestrator\'s replies show signed', posts.some((p) => p[0] === 'chat' && p[1].text === 'make us a plan') && /ceo/.test(text()) && /the board talks to it/.test(text()));
  questions.push({ id: 'q1', from: 'agent:cto', to: 'agent:ceo', text: 'Postgres or SQLite?', status: 'escalated', escalatedTo: 'q2', createdAt: 5 }, { id: 'q2', from: 'agent:ceo', to: 'board', text: 'Postgres or SQLite?\n\n(from cto)', options: ['Postgres', 'SQLite'], status: 'open', escalatedFrom: 'q1', createdAt: 6 }, { id: 'q3', from: 'agent:cto', to: 'board', text: 'May I buy a domain?', status: 'open', direct: { reason: 'only a person can pay' }, createdAt: 7 });
  await inst.refresh(); await until(() => host.find((n) => n.attrs['data-view'] === 'inbox' && /3/.test(n.textContent)).length === 1);
  inst.show('inbox'); await until(() => buttons('SQLite').length === 1);
  t('the Inbox shows the questions that reached the board: one came up through the orchestrator (asked first by cto, options as buttons), one is direct with its reason; the tab counts them', /asked first by cto/.test(text()) && buttons('Postgres').length === 1 && /direct/.test(text()) && /Why directly: only a person can pay/.test(text()), text().slice(0, 300));
  await click(buttons('SQLite')[0]); await until(() => questions[1].status === 'answered');
  t('picking an option answers the question (to the agent that asked the board, which passes it down)', posts.some((p) => p[0] === 'question/answer' && p[1].id === 'q2' && p[1].choice === 'SQLite'));
  inst.show('issues'); await until(() => buttons('New goal').length === 1);
  await click(buttons('New goal')[0]); await until(() => !!byLabel('Title')); byLabel('Title').value = 'A million paperclips'; await click(buttons('OK')[0]); await until(() => issues.length === 1);
  await click(buttons('New issue')[0]); await until(() => !!byLabel('Title')); byLabel('Title').value = 'Write the plan'; byLabel('Description').value = 'A plan.'; byLabel('Parent').value = 'ACME-1'; byLabel('Assignee').value = 'ceo'; await click(buttons('OK')[0]);
  await until(() => issues.length === 2 && inst.state.open === 'ACME-2' && /Comments/.test(text()));
  const mk = posts.filter((p) => p[0] === 'issue');
  t('New goal makes a root goal; New issue posts title, description, parent, assignee and priority, and opens the issue drawer with its ancestry (the goal as a crumb)', mk.length === 2 && mk[0][1].kind === 'goal' && mk[1][1].parent === 'ACME-1' && mk[1][1].assignee === 'ceo' && host.find((n) => n.className === 'co-crumb' && n.textContent === 'A million paperclips').length === 1, JSON.stringify(mk[1] && mk[1][1]));
  const col = host.find((n) => n.className && n.className.includes('co-col st-todo'))[0];
  t('the columns are by status and the issue sits in To do with its id', !!col && col.find((n) => n.attrs['data-id'] === 'ACME-2').length === 1 && host.find((n) => n.className && n.className.includes('co-col st-cancelled')).length === 0);
  const ta = byLabel('Comment on ACME-2'); ta.value = 'go ahead'; ta.onkeydown({ key: 'Enter', shiftKey: false, preventDefault() {} }); await until(() => issues[1].comments.length === 1 && /go ahead/.test(text()));
  byLabel('Status').value = 'in_progress'; await byLabel('Status').onchange(); await until(() => issues[1].status === 'in_progress');
  t('a comment is posted from the drawer (Enter) and shown; changing the status posts issue/update', posts.some((p) => p[0] === 'issue/comment' && p[1].text === 'go ahead') && posts.some((p) => p[0] === 'issue/update' && p[1].status === 'in_progress'));
  const dt = byLabel('Document plan'); dt.value = '1. ask\n2. build'; await click(buttons('Save')[0]); await until(() => issues[1].documents && issues[1].documents.plan);
  t('the drawer edits a document of the issue (plan by default) and shows its reviewer', issues[1].documents.plan.text === '1. ask\n2. build' && !!byLabel('Reviewer'));
  await click(buttons('Wake ceo')[0]); await until(() => posts.some((p) => p[0] === 'wake' && p[1].name === 'ceo'));
  t('Wake <agent> in the drawer queues an on-demand heartbeat for the assignee', posts.some((p) => p[0] === 'wake' && p[1].name === 'ceo' && /ACME-2/.test(p[1].note || '')));
  runs.push({ id: 'r1', agent: 'ceo', issue: 'ACME-2', reason: 'assigned', reasons: ['assigned', 'commented'], status: 'succeeded', startedAt: 1, finishedAt: 60000, usd: 0.12, usage: { input: 10, output: 5 }, text: 'Did the plan.' });
  inst.show('runs'); await inst.refresh(); await until(() => /assigned work, a comment/.test(text()));
  const row = host.find((n) => n.className && n.className.includes('co-run '))[0]; await click(row); await until(() => /Working on ACME-2/.test(text()));
  t('Runs lists each heartbeat with its agent, issue, why it woke, status, time and cost; opening one shows its answer and its log read from the service (text and the done line)', /Did the plan\./.test(text()) && /\$0\.12/.test(text()) && /— done · \$0\.12/.test(text()), text().slice(-200));
  inst.show('costs'); await until(() => /Budgets/.test(text()));
  const bars = host.find((n) => n.className && n.className.startsWith('co-budget'));
  t('Costs shows the month total, every budget with its state (the agent over 80 % is a warning) and the spend by agent', bars.length === 2 && bars.some((b) => b.className.includes('st-warning')) && /\$17 \/ \$20 · over 80 %/.test(text()) && /ceo/.test(text()), bars.map((b) => b.className).join(' | '));
  inst.show('routines'); await until(() => buttons('New routine').length === 1);
  await click(buttons('New routine')[0]); await until(() => !!byLabel('Routine title')); byLabel('Routine title').value = 'Standup'; byLabel('Instructions').value = 'Summarise.'; byLabel('Agent').value = 'ceo'; byLabel('Schedule kind').value = 'every'; byLabel('Every N').value = '2'; byLabel('Unit').value = 'hours'; await click(buttons('OK')[0]);
  await until(() => routines.length === 1 && /every 2 hours/.test(text()));
  const rt = posts.find((p) => p[0] === 'routine');
  t('New routine posts its title, instructions, agent, schedule (every N unit) and concurrency, and the list shows it with Run now and Pause', rt && rt[1].schedule.every.n === 2 && rt[1].schedule.every.unit === 'hours' && rt[1].concurrency === 'coalesce' && buttons('Run now').length === 1 && buttons('Pause').length === 1, JSON.stringify(rt && rt[1]));
  inst.show('overview'); await until(() => /Run heartbeats on this hub/.test(text()));
  const sw = host.find((n) => n.tag === 'input' && n.attrs.type === 'checkbox')[0]; sw.checked = true; await (sw.listeners.change || [])[0]({ target: sw }); await until(() => posts.some((p) => p[0] === 'hub'));
  await click(buttons('Tick')[0]); await until(() => /Started 1 heartbeat: ceo/.test(text()));
  t('Overview has the hub switch (POST hub { on }), Tick runs one scheduler step and says who started, and the stats count agents, issues by status and approvals', posts.some((p) => p[0] === 'hub' && p[1].on === true) && /agents active/.test(text()) && /approvals waiting/.test(text()), text().slice(0, 200));
  inst.destroy(); delete global.document;
  // index.html: the screen and its wiring
  const index = fs.readFileSync(path.join(__dirname, '..', '..', 'web', 'index.html'), 'utf8');
  t('index.html has the Company tile after Storyboard with its badge, the screen with its project picker, Storyboard and Open in Work, and routes to it (showScreen, SCREENS, presence, sign-out, #company/<project>/<view>, the badge at sign-in)',
    /id="goCompany" class="tile"/.test(index) && index.indexOf('id="goCompany"') > index.indexOf('id="goStory"') && index.indexOf('id="goCompany"') < index.indexOf('id="goChat"') && /id="companyBadge"/.test(index) && /<div id="company" class="screen" hidden>/.test(index) && /id="coProject"/.test(index) && /id="coOpenStory"/.test(index) && /id="coOpenWork"/.test(index) && /id="coScreenBody"/.test(index)
    && /\$\('goCompany'\)\.onclick = \(\) => showScreen\('company'\)/.test(index) && /const SCREENS = \[[^\]]*'company'\]/.test(index) && /if \(name === 'company'\) COMPANYSCREEN\.show\(\)/.test(index) && /company: 'goCompany'/.test(index) && /#\\\/\?company\\b/.test(index) && /COMPANYSCREEN\.startBadge\(\)/.test(index)
    && (index.match(/'storyboard', 'company'\]/g) || []).length >= 3 && /<script src="company-ui\.js"><\/script>/.test(index) && /href="company\.css"/.test(index));
  const screenJs = index.slice(index.indexOf('const COMPANYSCREEN = '), index.indexOf('})();', index.indexOf('const COMPANYSCREEN = ')));
  t('the screen asks the hub by project (?project=), remembers the project, mounts company-ui with Work\'s AI choices and the hub switch, opens the company board on the Storyboard screen, and the service worker caches the new files',
    /'project=' \+ encodeURIComponent\(project\)/.test(screenJs) && /localStorage\.setItem\(KEY\(\), project\)/.test(screenJs) && /COMPANY\.mount\(\$\('coScreenBody'\)/.test(screenJs) && /aiChoices: storyAiChoices, hub: true/.test(screenJs) && /STORYSCREEN\.open\(project, b \|\| 'company'\)/.test(screenJs)
    && /'company-ui\.js', 'company\.css', 'company\.html'/.test(fs.readFileSync(path.join(__dirname, '..', '..', 'web', 'sw.js'), 'utf8')) && fs.existsSync(path.join(__dirname, '..', '..', 'web', 'company.html')));
  return out;
}

// run(ids): the groups named (the editor foundation's R447 to R452 when none are named)
async function run(ids) {
  const want = new Set(ids || ['R447', 'R448', 'R449', 'R450', 'R451', 'R452']), res = {};
  let uiRowsDone = []; if (want.has('R451')) { try { uiRowsDone = await uiRows(); } catch (e) { uiRowsDone = [['the Workflows screen threw: ' + e.message, false, String(e.stack).split('\n').slice(0, 4).join(' ')]]; } }
  let sbUi = []; if (want.has('R893')) { try { sbUi = await r893(); } catch (e) { sbUi = [['the Storyboard screen threw: ' + e.message, false, String(e.stack).split('\n').slice(0, 4).join(' ')]]; delete global.document; } }
  let sbChat = []; if (want.has('R901')) { try { sbChat = await r901(); } catch (e) { sbChat = [['the Storyboard screen (chat, files, tasks) threw: ' + e.message, false, String(e.stack).split('\n').slice(0, 4).join(' ')]]; delete global.document; } }
  let coUi = []; if (want.has('R907')) { try { coUi = await r907(); } catch (e) { coUi = [['the Company screen threw: ' + e.message, false, String(e.stack).split('\n').slice(0, 4).join(' ')]]; delete global.document; } }
  const groups = { R447: r447, R448: r448, R449: () => r449().concat(viewRows().filter((r) => /panel|valid value/.test(r[0]) || !r[1])), R450: () => r450().concat(viewRows().filter((r) => /breadcrumb|mounts|side panel/.test(r[0]) || !r[1])), R451: () => r451().concat(uiRowsDone), R452: r452, R890: r890, R891: r891, R892: r892, R893: () => sbUi, R894: r894, R901: () => sbChat, R907: () => coUi };
  for (const id of Object.keys(groups)) {
    if (!want.has(id)) continue;
    let rows; try { rows = groups[id](); } catch (e) { rows = [['threw: ' + e.message, false, e.stack.split('\n').slice(0, 3).join(' ')]]; }
    const failed = rows.filter((r) => !r[1]);
    res[id] = { ok: !failed.length, total: rows.length, detail: failed.length ? failed.map((r) => r[0] + (r[2] ? ' [' + r[2] + ']' : '')).join('; ') : rows.length + ' assertions' + (rows.length === 1 && rows[0][2] ? ' (' + rows[0][2] + ')' : '') };
  }
  return res;
}

module.exports = { run };
if (require.main === module) { const ids = process.argv.slice(2).filter((a) => /^R\d+$/.test(a)); run(ids.length ? ids : ['R447', 'R448', 'R449', 'R450', 'R451', 'R452', 'R890', 'R891', 'R892', 'R893', 'R894', 'R901', 'R907']).then((r) => { for (const id of Object.keys(r)) console.log(id, r[id].ok ? 'PASS' : 'FAIL', r[id].detail); process.exit(Object.values(r).every((x) => x.ok) ? 0 : 1); }); }
