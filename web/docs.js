// VibeRoller docs wiki, page side (T-423; hub side: vr-hub modules/docs.rs, spec: team note plans/docs-wiki.md).
// Loaded after the page script; uses its helpers at call time ($, json, me, ic, label, MD, store).
// A project picker, its wiki's pages on the left (with a search over every wiki), the page on the right: rendered with
// its [[links]] (they open the linked page, in any wiki or elsewhere in the vault) and backlinks, edit (Save sends
// the rev the page was read at, so two people never overwrite each other), delete (it can be restored), history
// with restore, and badges (hand-written / generated / mirrored / stub / needs review). Mirrored repo files and
// generated pages are read-only. The page refreshes when the wiki changes elsewhere (the chat poll's docsVer).
const DOCS = (() => {
  const D = { projects: [], project: '', folder: '', pages: [], open: null, page: null, dirty: false, ver: 0, q: '', editing: false, off: false };
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const msg = (t, bad) => { const m = $('dcMsg'); if (!m) return; m.textContent = t || ''; m.className = 'status' + (bad ? '' : ' on'); if (t) setTimeout(() => { if (m.textContent === t) m.textContent = ''; }, 5000); };
  const call = (p, body) => json('/api/docs/' + p, body ? { method: 'POST', body: JSON.stringify(body) } : undefined);
  const stripFm = (t) => { const m = /^---\r?\n[\s\S]*?\r?\n---\r?\n?/.exec(t || ''); return m ? t.slice(m[0].length) : (t || ''); };
  const ago = (ms) => { const s = Math.round((Date.now() - ms) / 1000); return s < 60 ? 'just now' : s < 3600 ? Math.round(s / 60) + ' min ago' : s < 86400 ? Math.round(s / 3600) + ' h ago' : Math.round(s / 86400) + ' d ago'; };

  async function loadProjects() {
    try { const d = await call('projects'); D.projects = d.projects || []; D.ver = d.ver || 0; D.off = false; }
    catch (e) { D.off = true; $('dcTree').textContent = ''; $('dcTree').append(el('div', 'bdNone', 'The docs wiki is not available on this hub (' + e.message + ').')); return; }
    const sel = $('dcProject'); sel.textContent = '';
    for (const p of D.projects) { const o = el('option', '', p.project + (p.pages ? ' (' + p.pages + ')' : '')); o.value = p.project; sel.append(o); }
    if (!D.project || !D.projects.some((p) => p.project === D.project)) D.project = store.get('mills.docs.project') || (D.projects[0] || {}).project || '';
    if (!D.projects.some((p) => p.project === D.project)) D.project = (D.projects[0] || {}).project || '';
    sel.value = D.project;
    await loadTree();
  }
  async function loadTree() {
    if (!D.project) return;
    try { const d = await call('tree?project=' + encodeURIComponent(D.project)); D.pages = d.pages || []; D.folder = d.folder; D.root = d.root; D.ver = d.ver || D.ver; }
    catch (e) { return msg(e.message, true); }
    renderTree();
  }
  function badgeRow(badges) { const b = el('span', 'dcBadges'); for (const x of badges || []) b.append(el('span', 'dcBadge dc-' + x.replace(/\s+/g, '-'), x)); return b; }
  function row(p, snippet) {
    const r = el('div', 'ntRow' + (D.open === p.path ? ' on' : '')); r.dataset.path = p.path;
    r.append(ic(p.mirror ? 'link' : 'file', 'lead'), el('span', 'ntName', (p.title || p.name || p.path).replace(new RegExp('^' + (D.folder || '').replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ' - '), '')));
    if (p.badges) r.append(badgeRow(p.badges.filter((x) => x !== 'hand-written')));
    if (snippet) r.append(el('div', 'ntSnip', snippet));
    r.onclick = () => open(p.path); return r;
  }
  async function renderTree() {
    const box = $('dcTree'); if (!box) return;
    box.textContent = '';
    if (D.q.trim()) {
      let hits = [];
      try { hits = (await call('search?q=' + encodeURIComponent(D.q) + ($('dcAll').checked ? '' : '&project=' + encodeURIComponent(D.project)))).hits || []; } catch (e) { return msg(e.message, true); }
      for (const h of hits) box.append(row({ path: h.path, title: h.title, name: h.title }, h.snippet));
      if (!hits.length) box.append(el('div', 'bdNone', 'Nothing matches.'));
      return;
    }
    let last = null;
    for (const p of D.pages) {
      if (p.folder !== last) { last = p.folder; if (p.folder) box.append(el('div', 'ruHead', p.folder)); }
      box.append(row(p));
    }
    if (!D.pages.length) box.append(el('div', 'bdNone', 'No pages yet. Make the first one with + Page.'));
  }
  // [[links]] in the rendered page: each opens the page it names (the page's own wiki first)
  function wikiLinks(root) {
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, { acceptNode: (n) => n.parentElement && n.parentElement.closest('code, pre, a') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT });
    const nodes = []; while (w.nextNode()) if (/\[\[[^\]]+\]\]/.test(w.currentNode.nodeValue)) nodes.push(w.currentNode);
    for (const n of nodes) {
      const frag = document.createDocumentFragment(); let at = 0; const s = n.nodeValue;
      for (const m of s.matchAll(/\[\[([^\]|#]+)(?:#[^\]|]*)?(?:\|([^\]]+))?\]\]/g)) {
        frag.append(s.slice(at, m.index));
        const a = el('a', 'dcLink', m[2] || m[1]); a.href = '#'; a.title = m[1]; a.onclick = (e) => { e.preventDefault(); open(null, m[1]); }; frag.append(a);
        at = m.index + m[0].length;
      }
      frag.append(s.slice(at)); n.replaceWith(frag);
    }
  }
  function show(p) {
    D.page = p; D.open = p.path; D.dirty = false; D.editing = false;
    $('dcTitle').textContent = p.title || p.name; $('dcBadgeBox').textContent = ''; $('dcBadgeBox').append(badgeRow(p.badges));
    $('dcMeta').textContent = (p.mirror ? 'mirrored from ' + p.source + ' (edit it in the repository)' : '') + (p.rev ? (p.mirror ? ' · ' : '') + 'rev ' + p.rev.slice(0, 8) : '');
    const ro = p.mirror || p.generated === 'true' || !p.wiki;
    $('dcEdit').hidden = ro; $('dcDelete').hidden = p.mirror || !p.wiki; $('dcSave').hidden = true; $('dcHistory').hidden = !p.wiki;
    $('dcEditor').hidden = true; $('dcView').hidden = false; $('dcHist').hidden = true;
    $('dcEditor').value = p.text;
    MD.render($('dcView'), stripFm(p.text) || '_Empty page._'); wikiLinks($('dcView'));
    const bl = $('dcBack'); bl.textContent = '';
    if ((p.backlinks || []).length) { bl.append(el('b', '', 'Linked from: ')); p.backlinks.forEach((x, i) => { const a = el('a', 'dcLink', x.title); a.href = '#'; a.onclick = (e) => { e.preventDefault(); open(x.path); }; if (i) bl.append(' · '); bl.append(a); }); }
    $('dcEmpty').hidden = true; $('dcDoc').hidden = false;
    if (p.wiki && p.wiki !== D.folder) { const pr = D.projects.find((x) => x.folder === p.wiki); if (pr && pr.project !== D.project) { D.project = pr.project; $('dcProject').value = pr.project; loadTree(); } }
    store.set('mills.docs.page', p.path);
    renderTree();
  }
  async function open(path, link) {
    if (D.dirty && !window.confirm('Leave without saving this page?')) return;
    try { show(await call('read?' + (link ? 'link=' + encodeURIComponent(link) + '&project=' + encodeURIComponent(D.project) : 'path=' + encodeURIComponent(path)))); }
    catch (e) { msg(e.message, true); }
  }
  function edit() {
    if (!D.page) return;
    D.editing = !D.editing;
    $('dcEditor').hidden = !D.editing; $('dcView').hidden = D.editing; $('dcSave').hidden = !D.editing;
    label($('dcEdit'), D.editing ? 'eye' : 'edit', D.editing ? 'View' : 'Edit');
    if (!D.editing) { MD.render($('dcView'), stripFm($('dcEditor').value) || '_Empty page._'); wikiLinks($('dcView')); }
  }
  async function save() {
    if (!D.page) return;
    try {
      const r = await call('write', { path: D.page.path, text: $('dcEditor').value, base: D.page.rev || undefined });
      D.dirty = false; msg(r.unchanged ? 'Nothing changed.' : 'Saved' + (r.pushed ? ' and pushed to Forgejo.' : '.'));
      await open(D.page.path); loadTree();
    } catch (e) {
      msg(e.message, true);
      if (/changed since|exists already/.test(e.message) && window.confirm('Someone else saved this page meanwhile. Open their version? (Your text is copied to the clipboard first.)')) {
        try { await navigator.clipboard.writeText($('dcEditor').value); } catch {}
        D.dirty = false; open(D.page.path);
      }
    }
  }
  async function newPage() {
    if (!D.folder) return;
    const name = window.prompt('Title of the new page (in ' + D.project + "'s wiki; a folder with /, e.g. Guides/Deploy):"); if (!name || !name.trim()) return;
    const parts = name.trim().replace(/\.md$/i, '').split('/'); const title = D.folder + ' - ' + parts.pop().trim();
    const p = D.root + '/' + [...parts.map((x) => x.trim()).filter(Boolean), title].join('/') + '.md';
    const text = '---\ntype: doc\nkind: page\ntitle: "' + title.replace(/"/g, "'") + '"\nproject: "' + D.project + '"\nstatus: draft\nowner: ' + (me ? me.username : '') + '\ntags:\n  - type/doc\n---\n\n# ' + title + '\n\nPart of [[' + D.folder + ' - docs]].\n';
    try { await call('write', { path: p, text }); await loadTree(); await open(p); edit(); } catch (e) { msg(e.message, true); }
  }
  async function remove() {
    if (!D.page) return;
    const b = $('dcDelete'); if (b.dataset.armed !== '1') { b.dataset.armed = '1'; label(b, 'trash', 'Click again: delete (it can be restored from History)'); setTimeout(() => { b.dataset.armed = ''; label(b, 'trash', 'Delete'); }, 4000); return; }
    try { await call('delete', { path: D.page.path, base: D.page.rev || undefined }); msg('Deleted. History → Restore brings it back.'); const gone = D.page.path; D.page = null; D.open = null; $('dcDoc').hidden = true; $('dcEmpty').hidden = false; $('dcEmpty').textContent = ''; const r = el('button', 'ghost', 'Restore ' + gone.split('/').pop().replace(/\.md$/, '')); r.onclick = () => restore(gone, ''); $('dcEmpty').append(r); loadTree(); }
    catch (e) { msg(e.message, true); }
  }
  async function restore(path, rev) {
    try { await call('restore', { path, rev: rev || undefined }); msg('Restored.'); await loadTree(); open(path); } catch (e) { msg(e.message, true); }
  }
  async function history() {
    if (!D.page) return;
    const box = $('dcHist'); if (!box.hidden) { box.hidden = true; return; }
    box.textContent = ''; box.hidden = false;
    let cs = []; try { cs = (await call('history?path=' + encodeURIComponent(D.page.path))).commits || []; } catch (e) { return msg(e.message, true); }
    for (const c of cs) {
      const r = el('div', 'dcHistRow'); r.append(el('span', '', c.action + ' by ' + c.author + ' · ' + ago(c.at)), el('small', '', c.message));
      if (c.rev !== D.page.rev && c.action !== 'deleted') { const b = el('button', 'ghost tiny', 'Restore this version'); b.onclick = () => restore(D.page.path, c.rev); r.append(b); }
      box.append(r);
    }
    if (!cs.length) box.append(el('div', 'bdNone', 'No history yet (the page is not committed).'));
  }
  function wire() {
    if (wire.done) return; wire.done = true;
    $('dcProject').onchange = () => { D.project = $('dcProject').value; store.set('mills.docs.project', D.project); D.q = ''; $('dcSearch').value = ''; loadTree(); };
    $('dcSearch').oninput = () => { D.q = $('dcSearch').value; clearTimeout(wire.t); wire.t = setTimeout(renderTree, 250); };
    $('dcAll').onchange = () => { if (D.q.trim()) renderTree(); };
    $('dcNew').onclick = newPage; $('dcEdit').onclick = edit; $('dcSave').onclick = save; $('dcDelete').onclick = remove; $('dcHistory').onclick = history;
    $('dcEditor').addEventListener('input', () => { D.dirty = true; });
    $('dcEditor').addEventListener('keydown', (e) => { if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); save(); } });
    window.addEventListener('beforeunload', (e) => { if (D.dirty && !$('docs').hidden) { e.preventDefault(); e.returnValue = ''; } });
  }
  return {
    show() { wire(); loadProjects().then(() => { const last = store.get('mills.docs.page'); if (last && !D.open && last.startsWith(D.root || '\0')) open(last).catch(() => {}); }); },
    // the wiki changed somewhere (a person, an agent, the mirror): the open screen refreshes; an open page that is not being edited reloads
    onVersion(v) {
      if (!v || v === D.ver || !$('docs') || $('docs').hidden || D.off) return;
      D.ver = v; loadTree();
      if (D.page && !D.dirty && !D.editing) open(D.page.path).catch(() => {});
    },
    stop() { D.open = null; D.page = null; D.dirty = false; D.pages = []; D.ver = 0; },
    dirty: () => !!D.dirty,
    state: D,
  };
})();
