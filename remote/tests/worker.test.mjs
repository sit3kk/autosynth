// The Worker's script over the built WebAssembly, with stand-ins for what
// Cloudflare binds to it: node --test remote/tests/worker.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { beforeEach, test } from "node:test";
import { Budget, limits, MP3, WAV } from "../worker/budget.js";
import { engine } from "../worker/engine.js";
import { turns } from "../worker/turn.js";
import { address, handle as serve, publicLimit, read } from "../worker/server.js";

const wasm = new WebAssembly.Module(readFileSync(new URL("../dist/autosynth.wasm", import.meta.url)));
const one = engine(wasm);
const HOUR = 3_600_000;

// An actual UTC hour boundary during a render would expire its hold.
// Keep wall time fixed unless a test advances it. Leave real I/O timers alone.
beforeEach((t) => {
  t.mock.timers.enable({ apis: ["Date"], now: Date.UTC(2026, 0, 1, 10, 30) });
});

function storage() {
  const all = new Map();
  return {
    get: (k) => structuredClone(all.get(k)),
    delete: (k) => all.delete(k),
    put: (k, v) => void all.set(k, structuredClone(v)),
  };
}

const defaults = { hour: 1800, day: 7200, files: 700, bytes: 2_000_000_000, reads: 15000 };
const pair = MP3 + WAV;

function world(options = {}, now) {
  const files = new Map();
  const allow = { limit: async () => ({ success: true }) };
  const env = {
    files,
    budget: new Budget(storage(), { ...defaults, ...options }, now),
    REQUESTS: { ...allow },
    BUDGET: { idFromName: () => "all", get: () => ({
      hold: (render) => env.budget.hold(render),
      settle: (...args) => env.budget.settle(...args),
      download: (name) => env.budget.download(name),
    }) },
    SOUNDS: {
      put: async (name, bytes, meta) => void files.set(name, { ...meta, bytes, uploaded: new Date() }),
      head: async (name) => {
        const f = files.get(name);
        return f ? { size: f.bytes.length, customMetadata: f.customMetadata, uploaded: f.uploaded } : null;
      },
      get: async (name, { range } = {}) => {
        const f = files.get(name);
        if (!f) return null;
        const [, a, b] = /bytes=(\d+)-(\d+)/.exec(range?.get("range") ?? "") ?? [];
        const offset = Number(a ?? 0);
        const end = Number(b ?? f.bytes.length - 1) + 1;
        const body = new Blob([f.bytes.subarray(offset, end)]).stream();
        return { size: f.bytes.length, customMetadata: f.customMetadata, uploaded: f.uploaded, range: { offset, length: end - offset }, body };
      },
    },
  };
  return env;
}

// These transport tests start after token validation. oauth.test.mjs exercises the entry point.
const handle = (request, env, ctx, engine) => serve(request, env, ctx, engine, "test-connection");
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
  const env = world({ hour: 1 });
  const refused = await result(await ask(post(render()), env));
  assert.equal(refused.isError, true);
  assert.match(refused.structuredContent.issues[0].problem, /try again after .*own machine/);
  env.BUDGET.get = () => { throw Error("cached refusal reached the object"); };
  assert.equal((await result(await ask(post(render()), env))).isError, true);
  assert.equal(env.files.size, 0);
  const list = { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "list_modules" } };
  assert.equal((await result(await ask(post(list), env))).isError, false);
});

test("an address is held back", async () => {
  const env = world();
  const seen = [];
  env.REQUESTS.limit = async ({ key }) => ({ success: !seen.push(key) });
  const denied = await publicLimit(post(render(), { "cf-connecting-ip": "192.0.2.1" }), env);
  assert.equal(denied.status, 429);
  assert.deepEqual(seen, ["192.0.2.1"]);
  assert.equal(denied.headers.get("retry-after"), "60");
  assert.equal((await serve(post(render()), env, {}, one)).status, 401);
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
  assert.equal(await status(post(render(), { "mcp-name": "a".repeat(1025) })), 431);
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

test("the built Wasm cannot grow past 76 MiB", () => {
  const { memory } = new WebAssembly.Instance(wasm, {}).exports;
  memory.grow(((76 << 20) - memory.buffer.byteLength) / 65536);
  assert.throws(() => memory.grow(1), RangeError);
});

test("long delay and reverb lines are refused before allocation", async (t) => {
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
  let first;
  for (let i = 0; i < 30; i++) {
    // Three delays alone fit. The reverb lines put the patch over the cap.
    if (i === 10) {
      for (const line of lines.slice(3)) {
        line.type = "reverb";
        line.params = { size: 2, predelay_ms: 250, decay_s: 0.1 };
      }
    }
    // Short reverb lines compete for space outside the large allocation area.
    if (i === 20) {
      for (const line of lines) {
        line.type = "reverb";
        line.params = { size: 2, predelay_ms: 0, decay_s: 1 };
      }
    }
    const heavy = render({ preset: undefined, patch });
    const refused = await result(await ask(post(heavy), env));
    const problem = refused.structuredContent.issues[0].problem;
    assert.match(problem, i < 20 ? /over the 60 MB of this server/ : /effect buffers/);
    first ??= one.memory();
    assert.equal(one.memory(), first);
    if (i % 10 === 0) t.diagnostic(problem);
  }
  t.diagnostic(`Wasm ${first} bytes, Node peak RSS ${process.resourceUsage().maxRSS} KiB`);
  assert.equal(env.files.size, 0);
});

test("exhausting Wasm memory refuses the call and replaces the instance", async () => {
  const env = world();
  const exhausted = {
    look: one.look,
    // Force an allocation larger than the Wasm ceiling in the actual engine.
    run: (c, body) => one.run(c, c.refuse ? body : new Uint8Array(80 << 20)),
  };
  const refused = await result(await handle(post(render()), env, { waitUntil() {} }, exhausted));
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
  assert.equal(first.current(), true);
  const second = await t.take();
  assert.equal(first.current(), false);
  assert.equal(second.current(), true);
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
    settle: (...args) => (calls.push("settle"), budget.settle(...args)),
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
  assert.equal(address("2001:db8::1:2:3:4:5"), "2001:db8:0:1");
  assert.equal(address("::1"), "0:0:0:0");
  assert.equal(address(null), "none");
});

test("even a tiny estimate reserves the CPU ceiling, then counts the clock once", () => {
  let now = Date.UTC(2026, 0, 1, 10, 30);
  const b = world({ hour: 34, day: 60 }, () => now).budget;
  const { id } = b.hold(false);
  assert.ok(id);
  assert.deepEqual(b.hold(false), { until: Date.UTC(2026, 0, 1, 11), reason: "hourly server work", pending: true });
  now += 4000;
  assert.equal(b.settle(id, 0).took, 4);
  assert.equal(b.settle(id, 0), null, "once");
  const lost = b.hold(false);
  assert.ok(lost.id, "4 + 30 s are the hour");
  now += HOUR;
  assert.equal(b.settle(lost.id, 0), null);
  assert.deepEqual(b.hold(false), { until: Date.UTC(2026, 0, 2), reason: "daily server work", pending: false }, "lost work stays charged");
  now += 24 * HOUR;
  const next = b.hold(false);
  assert.ok(next.id);
  assert.equal(b.settle(next.id, 0).took, 1, "fast calls have a floor");
});

test("missing and invalid limits fail closed", () => {
  const vars = { HOUR_SECONDS: "1800", DAY_SECONDS: "7200", DAY_FILES: "700", DAY_BYTES: "2000000000", DAY_READS: "15000" };
  assert.deepEqual(limits(vars), defaults);
  for (const key of Object.keys(vars)) {
    for (const value of [undefined, "", " ", "0", "-1", "1.5", "Infinity", "NaN", "1e9", "9007199254740992"]) {
      assert.throws(() => new Budget(storage(), limits({ ...vars, [key]: value })), Error, key);
    }
  }
  for (const key of Object.keys(defaults)) {
    for (const value of [undefined, NaN, 0, Infinity]) assert.throws(() => world({ [key]: value }));
  }
});

test("file count refuses another pair, caches the refusal and lets checks and audits through", async () => {
  const env = world({ files: 3 });
  assert.equal((await result(await ask(post(render()), env))).isError, false);
  let holds = 0;
  const hold = env.budget.hold.bind(env.budget);
  env.budget.hold = (render) => (holds++, hold(render));
  for (let i = 0; i < 2; i++) {
    const denied = await result(await ask(post(render()), env));
    assert.match(denied.structuredContent.issues[0].problem, /try again after .*T00:00:00/);
  }
  assert.equal(holds, 1);
  assert.equal(env.files.size, 2);
  for (const name of ["check_patch", "audit_patch"]) {
    const message = render();
    message.params = { name, arguments: { preset: "dry_sub" } };
    assert.equal((await result(await ask(post(message), env))).isError, false);
  }
});

test("byte cap keeps actual bytes and refuses one byte over", () => {
  const b = world({ bytes: pair + 9 }).budget;
  const { id } = b.hold(true);
  assert.ok(b.settle(id, 10, "a").slot);
  assert.equal(b.read().bytes, 10);
  assert.ok(b.hold(true).until);
  assert.ok(b.hold(false).id);
});

test("parallel reservations at either edge cannot spend the same room", async () => {
  for (const cap of [{ files: 2 }, { bytes: pair }]) {
    const b = world(cap).budget;
    const grants = await Promise.all(Array.from({ length: 10 }, async () => b.hold(true)));
    assert.equal(grants.filter((x) => x.id).length, 1);
    assert.equal(b.read().bytes, pair);
    assert.equal(b.read().files, 2);
  }
});

test("failed render gives back only its own files, a cut-off render keeps its hold", async () => {
  const env = world({ files: 4, bytes: 2 * pair });
  const b = env.budget;
  const lost = b.hold(true);
  const failed = await result(await ask(post(render({ file: "../a.wav" })), env));
  assert.equal(failed.isError, true);
  assert.equal(env.files.size, 0);
  assert.equal(b.read().files, 2);
  assert.equal(b.read().bytes, pair);
  for (const n of [-1, NaN, Infinity, pair + 1]) assert.equal(b.settle(lost.id, n), null);
  assert.ok(b.hold(true).id);
  assert.ok(b.hold(true).until);
  assert.ok(b.settle(lost.id, 0));
  assert.equal(b.settle(lost.id, 0), null);
  assert.equal(b.read().files, 2);
});

test("upload fails halfway and both files and all bytes stay counted", async () => {
  const env = world({ files: 2 });
  const put = env.SOUNDS.put;
  let bytes = 0;
  env.SOUNDS.put = async (name, data, meta) => {
    bytes += data.length;
    if (name.endsWith(".wav")) throw Error("failed");
    return put(name, data, meta);
  };
  assert.equal((await (await ask(post(render()), env)).json()).error.code, -32603);
  assert.equal(env.files.size, 1);
  assert.equal(env.budget.read().bytes, bytes);
  assert.equal(env.budget.read().files, 2);
  assert.ok(env.budget.hold(true).until);
});

test("a render across the hour loses its hold without a refund or upload", async (t) => {
  const env = world();
  t.mock.timers.setTime(Date.UTC(2026, 0, 1, 11) - 1);
  const crossing = {
    look: one.look,
    run(context, body) {
      const done = one.run(context, body);
      t.mock.timers.tick(1);
      return done;
    },
  };
  const answer = await handle(post(render()), env, { waitUntil() {} }, crossing);
  assert.match((await answer.json()).error.message, /reservation expired/);
  assert.equal(env.files.size, 0);
  const used = env.budget.read();
  assert.equal(used.lately, 0);
  assert.equal(used.today, 30);
  assert.equal(used.files, 2);
  assert.equal(used.bytes, pair);
});

test("day change resets caps and an old settlement cannot fund a new render", () => {
  let now = Date.UTC(2026, 1, 1) - 1;
  const b = world({ files: 2, bytes: pair }, () => now).budget;
  const old = b.hold(true);
  assert.ok(b.hold(true).until);
  now++;
  const current = b.hold(true);
  assert.ok(current.id);
  assert.equal(b.settle(old.id, 0), null);
  assert.ok(b.hold(true).until);
  assert.equal(b.read().bytes, pair);
});

test("random and expired names never reach R2 and even HEAD spends a read", async () => {
  let now = Date.now();
  const env = world({ reads: 1 }, () => now);
  const { wav } = (await result(await ask(post(render()), env))).structuredContent;
  let calls = 0;
  const head = env.SOUNDS.head;
  env.SOUNDS.head = (key) => (calls++, head(key));
  const status = async (url) => (await ask(new Request(url, { method: "HEAD" }), env)).status;
  assert.equal(await status(wav.replace("sub", "other")), 404);
  assert.equal(await status(wav), 200);
  assert.equal(await status(wav), 429);
  assert.equal(calls, 1);
  now += 24 * HOUR;
  const fresh = { ...env };
  assert.equal((await ask(new Request(wav, { method: "HEAD" }), fresh)).status, 404);
  assert.equal(calls, 1);
});

test("reusing a slot cannot give an old file to a new link", async () => {
  let now = Date.now();
  const env = world({}, () => now);
  const link = async () => (await result(await ask(post(render()), env))).structuredContent.wav;
  const old = await link();
  now += 48 * HOUR;
  env.SOUNDS.put = async () => {};
  const next = await link();
  assert.equal(env.files.size, 2);
  for (const url of [next, old]) assert.equal((await ask(new Request(url), env)).status, 404);
});

test("a slow or oversized streamed body is cancelled", async () => {
  for (const size of [1, 65537]) {
    let cancelled = false;
    const body = new ReadableStream({
      start(c) { c.enqueue(new Uint8Array(size)); },
      cancel() { cancelled = true; },
    });
    const request = new Request("https://a.test/mcp", { method: "POST", body, duplex: "half" });
    assert.equal((await read(request, 5)).status, size === 1 ? 408 : 413);
    assert.ok(cancelled);
  }
});

test("disconnect after reservation stops the render and leaves the hold charged", async () => {
  const env = world();
  const ctl = new AbortController();
  const request = new Request(post(render()), { signal: ctl.signal });
  const hold = env.budget.hold.bind(env.budget);
  env.budget.hold = (render) => {
    const held = hold(render);
    ctl.abort();
    return held;
  };
  assert.equal((await ask(request, env)).status, 408);
  assert.equal(env.files.size, 0);
  assert.equal(env.budget.read().bytes, pair);
  assert.equal(env.budget.read().today, 30);
});

test("a lost settlement never permits a PUT", async () => {
  const env = world();
  env.budget.settle = () => null;
  const body = await (await ask(post(render()), env)).json();
  assert.equal(body.error.code, -32603);
  assert.match(body.error.message, /reservation expired/);
  assert.equal(env.files.size, 0);
  assert.equal(env.budget.read().files, 2);
});
