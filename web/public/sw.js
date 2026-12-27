// ExUI service worker.
//
// - Offline shell: pages are fetched from the network first and kept, so an installed app that
//   opens while the Mac is asleep shows ExUI ("Can't reach ExUI on your Mac", retrying)
//   instead of the browser's error page. Build assets (/_next/static, content-hashed) are kept
//   as they are used.
// - Web Push: shows a notification when Codex needs you or finishes, and opens that session.
//
// Never cached: the API, the event socket, the RSC payloads (*.txt), anything not GET.

const PAGES = "exui-pages-v1";
const STATIC = "exui-static-v1";
/** Build assets kept at most (older builds' files are dropped first). */
const STATIC_MAX = 400;

// A one-time login can navigate to Home before this worker controls the page.
// Keep a standalone recovery screen ready even if no Next.js assets are cached.
const OFFLINE = "/offline.html";

async function openCache(name) {
  try {
    return await caches.open(name);
  } catch {
    // Storage may be unavailable even when service workers are supported.
    return null;
  }
}

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    const cache = await openCache(PAGES);
    if (cache) await cache.add(new Request(OFFLINE, { cache: "reload" })).catch(() => {});
    await self.skipWaiting();
  })());
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      await self.clients.claim();
      try {
        for (const name of await caches.keys()) {
          if (name.startsWith("exui-") && name !== PAGES && name !== STATIC) await caches.delete(name);
        }
        await trim(STATIC, STATIC_MAX);
      } catch {
        // Cache maintenance must not interrupt online use in a private browser.
      }
    })(),
  );
});

async function trim(cacheName, max) {
  const cache = await caches.open(cacheName);
  const keys = await cache.keys();
  for (const req of keys.slice(0, Math.max(0, keys.length - max))) await cache.delete(req);
}

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (req.mode === "navigate" && url.pathname !== "/api" && !url.pathname.startsWith("/api/")) {
    event.respondWith(page(req, url));
  } else if (url.pathname.startsWith("/_next/static/")) {
    event.respondWith(asset(req));
  }
});

/** Prefer the exact page. A cached Home at a different route can fail hydration. */
async function page(req, url) {
  const cache = await openCache(PAGES);
  if (!cache) return fetch(req);
  // One copy per page: /s?id=a and /s?id=b are the same page.
  const key = url.origin + url.pathname;
  try {
    const res = await fetch(req);
    if (res.ok && res.type === "basic" && res.headers.get("content-type")?.includes("text/html")) {
      await cache.put(key, res.clone()).catch(() => {});
    }
    return res;
  } catch (err) {
    const saved = (await cache.match(key)) ?? (await cache.match(OFFLINE)) ?? (await cache.match(url.origin + "/"));
    if (saved) return saved;
    throw err;
  }
}

/** Content-hashed files never change: the cached copy is the file. */
async function asset(req) {
  const cache = await openCache(STATIC);
  if (!cache) return fetch(req);
  const hit = await cache.match(req).catch(() => null);
  if (hit) return hit;
  const res = await fetch(req);
  if (res.ok && res.type === "basic") await cache.put(req, res.clone()).catch(() => {});
  return res;
}

// ---------------------------------------------------------------- push

self.addEventListener("push", (event) => {
  let data = {};
  try {
    data = event.data ? event.data.json() : {};
  } catch {
    data = { title: "ExUI", body: event.data ? event.data.text() : "" };
  }
  const title = data.title || "ExUI";
  event.waitUntil(
    (async () => {
      // An open, visible ExUI window already shows it (and the badge): don't double up.
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      if (windows.some((w) => w.visibilityState === "visible" && w.focused)) return;
      await self.registration.showNotification(title, {
        body: data.body || "",
        tag: data.tag || data.sessionId || undefined,
        data: { url: data.sessionId ? `/s?id=${encodeURIComponent(data.sessionId)}` : "/" },
        icon: "/icon-192.png",
        badge: "/icon-192.png",
      });
      if (typeof data.waiting === "number" && "setAppBadge" in self.navigator) {
        await (data.waiting > 0 ? self.navigator.setAppBadge(data.waiting) : self.navigator.clearAppBadge()).catch(() => {});
      }
    })(),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const target = new URL(event.notification.data?.url || "/", self.location.origin).href;
  event.waitUntil(
    (async () => {
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      const existing = windows.find((w) => new URL(w.url).origin === self.location.origin);
      if (existing) {
        // The page moves there itself (a soft navigation keeps its connection and state).
        existing.postMessage({ type: "open", url: target });
        await existing.focus().catch(() => {});
        return;
      }
      await self.clients.openWindow(target);
    })(),
  );
});
