const CACHE_NAME = "koteviq-shell-v2";
const SHELL_URLS = ["/", "/index.html", "/manifest.webmanifest", "/theme-boot.js"];

// ngrok puts a notice of its own in front of the first visit, with status 200. Kept, it would stand in for the app.
const isFromTheApp = (response) => response.ok && !response.headers.has("ngrok-error-code");

async function keepShell() {
  const cache = await caches.open(CACHE_NAME);
  const responses = await Promise.all(SHELL_URLS.map((url) => fetch(url, { cache: "reload" })));
  if (responses.every(isFromTheApp)) await Promise.all(SHELL_URLS.map((url, n) => cache.put(url, responses[n])));
}

self.addEventListener("install", (event) => {
  event.waitUntil(keepShell().then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE_NAME).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith("/v1/") || url.pathname === "/healthz" || url.pathname === "/metrics") {
    return;
  }
  event.respondWith(
    fetch(request)
      .then((response) => {
        if (isFromTheApp(response) && (url.pathname.startsWith("/assets/") || SHELL_URLS.includes(url.pathname))) {
          const copy = response.clone();
          void caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
        }
        return response;
      })
      .catch(() =>
        caches.match(request).then((hit) => {
          if (hit) return hit;
          if (request.mode === "navigate") return caches.match("/index.html");
          return Response.error();
        }),
      ),
  );
});
