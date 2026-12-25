// The Worker's script over the built WebAssembly, with stand-ins for what
// Cloudflare binds to it: node --test remote/tests/worker.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Budget } from "../worker/budget.js";
import { engine } from "../worker/engine.js";
import { turns } from "../worker/turn.js";
import { address, handle } from "../worker/server.js";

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

const ask = (request, env, late = []) => handle(request, env, { waitUntil: (p) => late.push(p) }, one);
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
  const answer = await ask(post(render()), env);
  assert.equal(answer.status, 200);
  const { mp3, wav } = (await result(answer)).structuredContent;
  assert.match(mp3, /^https:\/\/a\.test\/s\/[0-9a-f]{32}\/sub\.mp3$/);
  const sound = await ask(new Request(mp3), env);
  assert.equal(sound.status, 200);
  assert.equal(sound.headers.get("content-type"), "audio/mpeg");
  assert.ok((await sound.arrayBuffer()).byteLength > 1000);
  const start = await ask(new Request(wav, { headers: { range: "bytes=0-3" } }), env);
  assert.equal(start.status, 206);
  assert.match(start.headers.get("content-range"), /^bytes 0-3\/\d+$/);
  assert.equal(await start.text(), "RIFF");
  const head = await ask(new Request(wav, { method: "HEAD" }), env);
  assert.equal(head.status, 200);
  for (const f of env.files.values()) f.uploaded = new Date(Date.now() - 25 * HOUR);
  assert.equal((await ask(new Request(mp3), env)).status, 404);
});

test("without budget nothing is rendered, and the rest still answers", async () => {
  const env = world({ hour: 0.001 });
  const refused = await result(await ask(post(render()), env));
  assert.equal(refused.isError, true);
  assert.match(refused.structuredContent.issues[0].problem, /try again after .*own machine/);
  assert.equal(env.files.size, 0);
  const list = { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "list_modules" } };
  assert.equal((await result(await ask(post(list), env))).isError, false);
});

test("an address is held back", async () => {
  const env = world();
  const seen = [];
  env.RENDERS.limit = async ({ key }) => ({ success: !seen.push(key) });
  const answer = await ask(post(render(), { "cf-connecting-ip": "192.0.2.1" }), env);
  assert.equal((await result(answer)).isError, true);
  assert.deepEqual(seen, ["192.0.2.1"]);
  env.REQUESTS.limit = async () => ({ success: false });
  assert.equal((await ask(post(render()), env)).status, 429);
  assert.equal(env.files.size, 0);
});

test("what is no request for this server is turned away", async () => {
  const env = world();
  const status = async (request) => (await ask(request, env)).status;
  assert.equal(await status(new Request("https://a.test/mcp")), 405);
  assert.equal(await status(post(render(), { "content-type": "text/plain" })), 415);
  assert.equal(await status(post(render(), { origin: "http://evil.test" })), 403);
  assert.equal(await status(post(" ".repeat(64 * 1024 + 1))), 413);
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
  const lost = await (await ask(post(render()), env)).json();
  assert.deepEqual([lost.id, lost.error.code], [1, -32603]);
  assert.throws(() => one.look({ origin: 1 }, new Uint8Array()), WebAssembly.RuntimeError);
  assert.equal((await ask(post(render()), world())).status, 200);
});

test("a patch the estimate misses ends at the memory of the server", async () => {
  const env = world();
  const lines = Array.from({ length: 16 }, (_, i) => ({
    id: `d${i}`,
    type: "delay",
    params: { time_ms: 4000, time_beats: 0, feedback: 0 },
    inputs: { in: i ? `d${i - 1}` : "voices" },
  }));
  const patch = {
    instrument: {
      oversample: 4,
      voice_nodes: [{ id: "o", type: "osc" }],
      voice_out: "o",
      shared_nodes: lines,
      out: "d15",
    },
    performance: { beats: 4, bpm: 120, notes: [{ bar: 0, beat: 0, length_beats: 1, note: "C4" }] },
  };
  const heavy = render({ preset: undefined, patch });
  const refused = await result(await ask(post(heavy), env));
  assert.match(refused.structuredContent.issues[0].problem, /more memory than this server has/);
  assert.equal((await ask(post(render()), env)).status, 200, "the next one is not hurt");
  assert.equal(env.files.size, 2);
});

test("a long render fits again and again, whatever came before", async () => {
  const sine = {
    instrument: { oversample: 4, voice_nodes: [{ id: "o", type: "osc" }], voice_out: "o" },
    performance: { beats: 60, bpm: 120, notes: [{ bar: 0, beat: 0, length_beats: 1, note: "C4" }] },
  };
  for (const more of [{}, { preset: undefined, patch: sine }, { preset: "evolving_pad" }]) {
    for (let k = 0; k < 2; k++) {
      const long = render({ preset: undefined, patch: sine });
      assert.equal((await result(await ask(post(long), world()))).isError, false);
      assert.equal((await result(await ask(post(render(more)), world()))).isError, false);
    }
  }
});

test("junk is turned away and leaves the memory as it was", async () => {
  const deep = `${'{"":'.repeat(100)}0${"}".repeat(100)}`;
  const junk = (n) =>
    `{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check_patch","arguments":{"preset":"acid","set":{"notes":[${Array(n).fill(deep)}]}}}}`;
  assert.ok(junk(127).length > 60_000 && junk(127).length <= 64 * 1024);
  const fresh = engine(new WebAssembly.Module(readFileSync(new URL("../dist/autosynth.wasm", import.meta.url))));
  const send = (body) => handle(post(body), world(), { waitUntil() {} }, fresh);
  const long = render({
    preset: undefined,
    patch: {
      instrument: { oversample: 4, voice_nodes: [{ id: "o", type: "osc" }], voice_out: "o" },
      performance: { beats: 60, bpm: 120, notes: [{ bar: 0, beat: 0, length_beats: 1, note: "C4" }] },
    },
  });
  for (let k = 0; k < 3; k++) {
    assert.equal((await send(junk(127))).status, 400);
    assert.equal((await send(junk(29))).status, 200, "as many objects as are read");
    assert.equal((await result(await send(long))).isError, false);
  }
});

test("calls at once take turns until their files are away", async () => {
  const env = world();
  let now = 0;
  let most = 0;
  const { put } = env.SOUNDS;
  env.SOUNDS.put = async (...file) => {
    most = Math.max(most, ++now);
    await new Promise((done) => setTimeout(done, 20));
    now--;
    return put(...file);
  };
  const all = await Promise.all(Array.from({ length: 4 }, () => ask(post(render()), env)));
  for (const a of all) assert.equal((await result(a)).isError, false);
  assert.equal(most, 2, "the two files of one render");
  assert.equal(env.files.size, 8);
});

test("a turn that never ends is taken over", async () => {
  let now = 0;
  const t = turns(() => now, async (ms) => void (now += ms));
  const first = await t.take();
  const second = await t.take();
  assert.equal(now, 45_000);
  first();
  let third;
  const waits = t.take().then((end) => (third = end));
  assert.equal(third, undefined, "the late end of the first is not that of the second");
  second();
  await waits;
  assert.ok(third);
  assert.ok(now < 46_000);
});

test("a wait has an end when others are always first", async () => {
  let now = 0;
  let end;
  const t = turns(
    () => now,
    async (ms) => {
      now += ms;
      if (now % 30_000) return;
      end();
      end = await t.take();
    },
  );
  end = await t.take();
  assert.equal(await t.take(), undefined);
  assert.ok(now >= 60_000 && now < 61_000);
});

test("a fault of the engine is no fault of the patch", async () => {
  const broken = { look: one.look, run: () => { throw new WebAssembly.RuntimeError("unreachable"); } };
  const answer = await handle(post(render()), world(), { waitUntil() {} }, broken);
  assert.equal((await answer.json()).error.code, -32603);
});

test("a check counts, a list does not, and a client that hangs up is counted", async () => {
  const env = world();
  const calls = [];
  const { budget } = env;
  env.budget = {
    hold: (work) => (calls.push("hold"), budget.hold(work)),
    settle: (id) => (calls.push("settle"), budget.settle(id)),
  };
  const tool = (name) => post({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: {} } });
  await ask(tool("list_modules"), env);
  assert.deepEqual(calls, []);
  const late = [];
  await ask(tool("check_patch"), env, late);
  await Promise.all(late);
  assert.equal(late.length, 1);
  assert.deepEqual(calls, ["hold", "settle"]);
});

test("a network of IPv6 is one address", () => {
  assert.equal(address("192.0.2.1"), "192.0.2.1");
  assert.equal(address("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2");
  assert.equal(address("2001:db8:1:2::9"), "2001:db8:1:2");
  assert.equal(address("2001:db8::9"), "2001:db8:0:0");
  assert.equal(address("::1"), "0:0:0:0");
  assert.equal(address(null), "none");
});

test("the budget holds the estimate, then counts the clock", async () => {
  assert.throws(() => new Budget(storage(), { hour: NaN, day: 25 }));
  let now = Date.UTC(2026, 0, 1, 10, 30);
  const b = new Budget(storage(), { hour: 20, day: 25 }, () => now);
  const { id } = await b.hold(5);
  assert.ok(id);
  assert.deepEqual(await b.hold(5), { until: Date.UTC(2026, 0, 1, 11) }, "11 s twice");
  now += 4000;
  assert.equal(await b.settle(id), 4);
  assert.equal(await b.settle(id), null, "once");
  assert.ok((await b.hold(7.5)).id, "4 + 16 s are the hour");
  now += HOUR;
  assert.deepEqual(await b.hold(3), { until: Date.UTC(2026, 0, 2) }, "never settled, so it counts");
  now += 24 * HOUR;
  assert.ok((await b.hold(9)).id);
});
