// The Worker's script over the built WebAssembly, with stand-ins for what
// Cloudflare binds to it: node --test remote/tests/worker.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Budget } from "../worker/budget.js";
import { engine } from "../worker/engine.js";
import { handle } from "../worker/server.js";

const one = engine(new WebAssembly.Module(readFileSync(new URL("../dist/autosynth.wasm", import.meta.url))));
const HOUR = 3_600_000;

function storage() {
  const all = new Map();
  return {
    get: async (k) => structuredClone(all.get(k)),
    put: async (k, v) => void all.set(k, structuredClone(v)),
  };
}

function world({ hour = 1800, day = 7200 } = {}) {
  const files = new Map();
  const allow = { limit: async () => ({ success: true }) };
  const env = {
    files,
    budget: new Budget(storage(), { hour, day }),
    REQUESTS: { ...allow },
    RENDERS: { ...allow },
    BUDGET: { idFromName: () => "all", get: () => env.budget },
    SOUNDS: {
      put: async (name, bytes) => void files.set(name, { bytes, uploaded: new Date() }),
      head: async (name) => {
        const f = files.get(name);
        return f ? { size: f.bytes.length, uploaded: f.uploaded } : null;
      },
      get: async (name, { range } = {}) => {
        const f = files.get(name);
        if (!f) return null;
        const [, a, b] = /bytes=(\d+)-(\d+)/.exec(range?.get("range") ?? "") ?? [];
        const offset = Number(a ?? 0);
        const end = Number(b ?? f.bytes.length - 1) + 1;
        const body = new Blob([f.bytes.subarray(offset, end)]).stream();
        return { size: f.bytes.length, uploaded: f.uploaded, range: { offset, length: end - offset }, body };
      },
    },
  };
  return env;
}

const post = (body, headers = {}) =>
  new Request("https://a.test/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
const render = (more) => ({
  jsonrpc: "2.0",
  id: 1,
  method: "tools/call",
  params: { name: "render_patch", arguments: { preset: "dry_sub", file: "sub.wav", ...more } },
});
const result = async (answer) => (await answer.json()).result;

test("a render gives links that work for a day", async () => {
  const env = world();
  const answer = await handle(post(render()), env, one);
  assert.equal(answer.status, 200);
  const { mp3, wav } = (await result(answer)).structuredContent;
  assert.match(mp3, /^https:\/\/a\.test\/s\/[0-9a-f]{32}\/sub\.mp3$/);
  const sound = await handle(new Request(mp3), env, one);
  assert.equal(sound.status, 200);
  assert.equal(sound.headers.get("content-type"), "audio/mpeg");
  assert.ok((await sound.arrayBuffer()).byteLength > 1000);
  const start = await handle(new Request(wav, { headers: { range: "bytes=0-3" } }), env, one);
  assert.equal(start.status, 206);
  assert.match(start.headers.get("content-range"), /^bytes 0-3\/\d+$/);
  assert.equal(await start.text(), "RIFF");
  const head = await handle(new Request(wav, { method: "HEAD" }), env, one);
  assert.equal(head.status, 200);
  for (const f of env.files.values()) f.uploaded = new Date(Date.now() - 25 * HOUR);
  assert.equal((await handle(new Request(mp3), env, one)).status, 404);
});

test("without budget nothing is rendered, and the rest still answers", async () => {
  const env = world({ hour: 0.001 });
  const refused = await result(await handle(post(render()), env, one));
  assert.equal(refused.isError, true);
  assert.match(refused.structuredContent.issues[0].problem, /try again after .*own machine/);
  assert.equal(env.files.size, 0);
  const list = { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "list_modules" } };
  assert.equal((await result(await handle(post(list), env, one))).isError, false);
});

test("an address is held back", async () => {
  const env = world();
  const seen = [];
  env.RENDERS.limit = async ({ key }) => ({ success: !seen.push(key) });
  const answer = await handle(post(render(), { "cf-connecting-ip": "192.0.2.1" }), env, one);
  assert.equal((await result(answer)).isError, true);
  assert.deepEqual(seen, ["192.0.2.1"]);
  env.REQUESTS.limit = async () => ({ success: false });
  assert.equal((await handle(post(render()), env, one)).status, 429);
  assert.equal(env.files.size, 0);
});

test("what is no request for this server is turned away", async () => {
  const env = world();
  const status = async (request) => (await handle(request, env, one)).status;
  assert.equal(await status(new Request("https://a.test/mcp")), 405);
  assert.equal(await status(post(render(), { "content-type": "text/plain" })), 415);
  assert.equal(await status(post(render(), { origin: "http://evil.test" })), 403);
  assert.equal(await status(post(" ".repeat(512 * 1024 + 1))), 413);
  assert.equal(await status(post("{")), 400);
  assert.equal(await status(post({ jsonrpc: "2.0", method: "notifications/initialized" })), 202);
  for (const path of ["/s/../a.wav", "/s/abc/a.wav", `/s/${"0".repeat(32)}/a.txt`, "/s/", "/x"]) {
    assert.equal(await status(new Request(`https://a.test${path}`)), 404, path);
  }
  assert.equal(await status(new Request(`https://a.test/s/${"0".repeat(32)}/a.wav`)), 404);
});

test("an engine that broke down is replaced", async () => {
  const env = world();
  env.SOUNDS.put = async () => {
    throw new Error("no room");
  };
  const lost = await (await handle(post(render()), env, one)).json();
  assert.deepEqual([lost.id, lost.error.code], [1, -32603]);
  assert.throws(() => one.look({ origin: 1 }, new Uint8Array()), WebAssembly.RuntimeError);
  assert.equal((await handle(post(render()), world(), one)).status, 200);
});

test("the budget holds the estimate, then counts the clock", async () => {
  let now = Date.UTC(2026, 0, 1, 10, 30);
  const b = new Budget(storage(), { hour: 20, day: 25 }, () => now);
  const { id } = await b.hold(5);
  assert.ok(id);
  assert.deepEqual(await b.hold(6), { until: Date.UTC(2026, 0, 1, 11) });
  now += 4000;
  assert.equal(await b.settle(id), 4);
  assert.equal(await b.settle(id), null, "once");
  assert.ok((await b.hold(8)).id, "4 + 16 s are the hour");
  now += HOUR;
  assert.deepEqual(await b.hold(3), { until: Date.UTC(2026, 0, 2) }, "never settled, so it counts");
  now += 24 * HOUR;
  assert.ok((await b.hold(10)).id);
});
