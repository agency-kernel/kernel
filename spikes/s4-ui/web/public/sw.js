// The app's service worker (f-phone-app; measured in spikes/phone-app/RESULTS.md). Its scope is the app's folder.
// It keeps the app's own files so an installed app opens without a network, and nothing else:
// - never a request that carries a token (Authorization): records under access checks stay off the device;
// - the app's own page (the scope's root or index.html, nothing else: another app served under this scope, such as
//   native/, is neither kept nor a replacement for it) and the files it names (content-hashed) after each online
//   open, the files of an older build dropped then;
// - the screen documents, their texts (G-PCW-58), themes and client list (config, not records): the network first, the
//   last copy offline;
// - anything else (the API, a pack's media): the network only.
// Offline, a page opens from the kept copy; without one, offline.html.
const CACHE = 'app-v1';
const SHELL = new URL('./index.html', self.registration.scope).href;
const OFFLINE = new URL('./offline.html', self.registration.scope).href;
// paths relative to the scope (the app's folder): another app's files under it never match
const CONFIG = /^(?:(?:docs|texts|theme|brand|data)\/|(?:clients|blocks|index)\.json$)/;
const ASSETS = /^assets\//;
const rel = (url) => new URL(url).pathname.slice(new URL(self.registration.scope).pathname.length);

// the page and the files it names, kept together; kept files of an older build are dropped
async function keepShell(page) {
  const c = await caches.open(CACHE);
  const named = [...page.matchAll(/(?:src|href)="(\.\/assets\/[^"]+)"/g)].map((m) => new URL(m[1], self.registration.scope).href);
  await c.addAll(named);
  await c.put(SHELL, new Response(page, { headers: { 'content-type': 'text/html; charset=utf-8' } }));
  for (const req of await c.keys()) if (ASSETS.test(rel(req.url)) && !named.includes(req.url)) await c.delete(req);
}

self.addEventListener('install', (e) => {
  e.waitUntil((async () => {
    const page = await (await fetch(SHELL, { cache: 'no-cache' })).text();
    await keepShell(page);
    await (await caches.open(CACHE)).add(OFFLINE);
    await self.skipWaiting();
  })());
});

self.addEventListener('activate', (e) => {
  e.waitUntil((async () => {
    for (const k of await caches.keys()) if (k !== CACHE) await caches.delete(k);
    await self.clients.claim();
  })());
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET' || req.headers.has('authorization') || !req.url.startsWith(self.registration.scope)) return;
  const path = rel(req.url);
  if (req.mode === 'navigate') {
    const shell = path === '' || path === 'index.html';
    e.respondWith((async () => {
      try {
        const r = await fetch(req);
        const type = r.headers.get('content-type') ?? '';
        if (shell && r.ok && type.startsWith('text/html')) e.waitUntil(r.clone().text().then(keepShell).catch(() => undefined));
        return r;
      } catch {
        // offline: the app's own page from the kept copy; any other page (another app) gets the offline page
        return (shell && (await caches.match(SHELL))) || (await caches.match(OFFLINE)) || Response.error();
      }
    })());
    return;
  }
  if (ASSETS.test(path)) {
    // content-hashed names: the same name is the same bytes, whatever a server's Vary says
    e.respondWith(caches.match(req, { ignoreVary: true }).then((hit) => hit ?? fetch(req)));
    return;
  }
  if (CONFIG.test(path)) {
    e.respondWith((async () => {
      try {
        const r = await fetch(req);
        if (r.ok) {
          const copy = r.clone();
          e.waitUntil(caches.open(CACHE).then((c) => c.put(req, copy)));
        }
        return r;
      } catch {
        return (await caches.match(req)) ?? Response.error();
      }
    })());
  }
});
