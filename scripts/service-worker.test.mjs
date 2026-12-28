import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const SOURCE = readFileSync(new URL("../apps/desktop/public/sw.js", import.meta.url), "utf8");
const ORIGIN = "https://koteviq.example";

/** Runs the service worker with a server that answers each path as `serve` says. */
function worker(serve) {
  const stores = new Map([["koteviq-shell-v1", new Map([["/", "an older version"]])]]);
  const pathOf = (request) => new URL(request.url ?? request, ORIGIN).pathname;
  const open = async (name) => {
    if (!stores.has(name)) stores.set(name, new Map());
    return { put: async (request, response) => void stores.get(name).set(pathOf(request), await response.text()) };
  };
  const caches = {
    open,
    keys: async () => [...stores.keys()],
    delete: async (name) => stores.delete(name),
    match: async (request) => {
      const text = [...stores.values()].map((store) => store.get(pathOf(request))).find((hit) => hit !== undefined);
      return text === undefined ? undefined : new Response(text);
    },
  };
  const listeners = {};
  const self = {
    addEventListener: (type, listener) => {
      listeners[type] = listener;
    },
    skipWaiting: async () => {},
    clients: { claim: async () => {} },
    location: { origin: ORIGIN },
  };
  runInNewContext(SOURCE, { self, caches, fetch: async (request) => serve(pathOf(request)), URL, Response });
  const life = async (type) => {
    let done;
    listeners[type]({ waitUntil: (work) => (done = work) });
    await done;
  };
  const get = async (path) => {
    let answer;
    const request = { method: "GET", url: ORIGIN + path, mode: "navigate" };
    listeners.fetch({ request, respondWith: (work) => (answer = work) });
    const text = await (await answer).text();
    await new Promise((resolve) => setImmediate(resolve));
    return text;
  };
  return { stores, start: () => life("install").then(() => life("activate")), get };
}

const notice = () => new Response("You are about to visit", { headers: { "ngrok-error-code": "ERR_NGROK_6024" } });

test("the_app_opens_without_a_connection_once_it_was_open_and_drops_the_files_of_older_workers", async () => {
  let isOnline = true;
  const { stores, start, get } = worker(async (path) => {
    if (!isOnline) throw new TypeError("offline");
    return new Response(`now ${path}`);
  });
  await start();
  assert.deepEqual([...stores.keys()], ["koteviq-shell-v2"]);
  isOnline = false;
  assert.equal(await get("/"), "now /");
  assert.equal(await get("/organisation"), "now /index.html");
});

test("the_notice_of_ngrok_is_shown_and_never_kept_as_the_app", async () => {
  let serve = notice;
  const { stores, start, get } = worker(async (path) => serve(path));
  await start();
  assert.equal(stores.get("koteviq-shell-v2").size, 0);
  assert.equal(await get("/"), "You are about to visit");
  assert.equal(stores.get("koteviq-shell-v2").size, 0);
  serve = (path) => new Response(`now ${path}`);
  assert.equal(await get("/"), "now /");
  assert.equal(stores.get("koteviq-shell-v2").get("/"), "now /");
});
