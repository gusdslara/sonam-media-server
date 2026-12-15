// Sonam: keeps the app itself (HTML, JS, CSS) so it opens without a
// connection and can play what is saved on this device. Network first, so an
// update on the server is used as soon as it is reachable. The API, streams
// and the drive are never cached here.
const CACHE = 'sonam-shell-v1';

self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

self.addEventListener('fetch', (e) => {
  const req = e.request;
  const url = new URL(req.url);
  if (req.method !== 'GET' || url.origin !== location.origin) return;
  const shell = req.mode === 'navigate' || url.pathname.startsWith('/assets/');
  if (!shell) return;
  e.respondWith(
    fetch(req)
      .then((res) => {
        if (res.ok) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(req.mode === 'navigate' ? '/' : req, copy));
        }
        return res;
      })
      .catch(async () => (await caches.match(req.mode === 'navigate' ? '/' : req)) || Response.error())
  );
});
