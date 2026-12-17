// VibeRoller Chat service worker: lets the page install as an app and keeps the app shell (this site's own
// files) opening even on a slow connection. Network first, cache as the fallback, and NEVER anything
// that is not this site's own static file: hub answers (/api, /v1, the tunnel address) always go to the
// network untouched, so nothing stale or private is ever served from a cache.

const SHELL = 'viberoller-shell-v5';
const OWN = ['index.html', 'deskunity.js', 'polish.css', 'storyboard.css', 'md.js', 'identity.js', 'attach.js', 'library.js', 'localai.js', 'hyperwork.js', 'board.js', 'menu.js', 'sessions.js', 'queue.js', 'attention.js', 'composer.js', 'apisetup.js', 'tools.js', 'agents.js', 'agents-panel.js', 'calls.js', 'coview.js', 'presence.js', 'siteadmin.js', 'aiadmin.js', 'machines.js', 'editor/core.js', 'editor/view.js', 'editor/kinds-workflow.js', 'editor/kinds-boxes.js', 'editor/workflows-ui.js', 'editor/kinds-storyboard.js', 'storyboard-ui.js', 'storyboard.html', 'company-ui.js', 'company.css', 'company.html', 'guilds.js', 'guild-settings.js', 'profile.js', 'notes.js', 'docs.js', 'rules.js', 'mcp.js', 'app.js', 'manifest.webmanifest', 'icons/mills.svg', 'icons/mills-maskable.svg'];
self.addEventListener('install', (e) => { e.waitUntil(caches.open(SHELL).then((c) => c.addAll(OWN.map((f) => new URL(f, self.registration.scope).href)).catch(() => {}))); self.skipWaiting(); });
self.addEventListener('activate', (e) => { e.waitUntil(caches.keys().then((ks) => Promise.all(ks.filter((k) => k !== SHELL).map((k) => caches.delete(k)))).then(() => self.clients.claim())); });
self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url);
  const own = url.origin === self.location.origin && e.request.method === 'GET' && !url.pathname.includes('/api/') && !url.pathname.includes('/v1/');
  if (!own) return; // the hub's answers, other sites, YouTube: straight to the network
  e.respondWith(fetch(e.request).then((r) => { if (r.ok) { const copy = r.clone(); caches.open(SHELL).then((c) => c.put(e.request, copy)).catch(() => {}); } return r; })
    .catch(() => caches.match(e.request, { ignoreSearch: url.pathname.endsWith('index.html') || url.pathname.endsWith('/') }).then((hit) => hit || new Response('VibeRoller Chat is offline and this file is not cached yet.', { status: 503, headers: { 'Content-Type': 'text/plain' } }))));
});
