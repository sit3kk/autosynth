// Real library, SQLite, ledger and Wasm. Substitute only the Workers loader,
// bindings, client documents and Siteverify. See connect.mjs for local workerd.
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { registerHooks } from "node:module";
import { DatabaseSync } from "node:sqlite";
import { client, claude, chatgpt } from "./connect.mjs";

globalThis.Cloudflare = { compatibilityFlags: { global_fetch_strictly_public: true } };
registerHooks({
  resolve(name, context, next) {
    const module = (source) => ({ shortCircuit: true, url: "data:text/javascript," + encodeURIComponent(source) });
    if (name === "cloudflare:workers") return module("export class DurableObject {} export class WorkerEntrypoint {}");
    if (name.endsWith(".wasm")) {
      const file = new URL(name, context.parentURL);
      return module(`import { readFileSync } from "node:fs"; export default new WebAssembly.Module(readFileSync(new URL("${file}")))`);
    }
    return next(name, context);
  },
});
const { default: worker, Budget } = await import("../worker/index.js");
const origin = "https://synth.test";
const day = 86_400_000;
const now = Date.UTC(2026, 0, 1, 12);
const config = {
  ISSUER: origin, TURNSTILE_SITEKEY: "public-sitekey", TURNSTILE_SECRET: "fixture",
  CALLS_TEN_MINUTES: "20", CALLS_DAY: "100", GRANTS_ADDRESS_DAY: "3", GRANTS_DAY: "100",
  CONSENTS_DAY: "2000", TOKENS_ID_DAY: "32",
  HOUR_SECONDS: "1800", DAY_SECONDS: "7200", DAY_FILES: "700", DAY_BYTES: "2000000000", DAY_READS: "15000",
};

beforeEach((t) => {
  t.mock.timers.enable({ apis: ["Date"], now });
  t.mock.method(globalThis, "fetch", async (url, init) => {
    if (String(url) === "https://challenges.cloudflare.com/turnstile/v0/siteverify") {
      const value = init.body.get("response");
      return Response.json({
        success: value !== "bad" && init.body.get("secret") === config.TURNSTILE_SECRET,
        hostname: value === "host" ? "other.test" : "synth.test", action: value === "action" ? "login" : "connect",
      });
    }
    const app = [claude, chatgpt].find((item) => item.client_id === String(url));
    assert.ok(app, "never fetch another client");
    return Response.json({
      client_id: app.client_id, client_name: "Test", redirect_uris: [app.redirect_uri, app.redirect_uri + "/extra"],
      token_endpoint_auth_method: "none", grant_types: ["authorization_code", "refresh_token"], response_types: ["code"],
    });
  });
});

function world(options) {
  const values = new Map();
  const db = new DatabaseSync(":memory:");
  const storage = {
    kv: { get: (name) => structuredClone(values.get(name)), put: (name, value) => values.set(name, structuredClone(value)) },
    sql: { exec(query, ...args) {
      const rows = db.prepare(query).all(...args);
      return { toArray: () => rows };
    } },
    transactionSync: (run) => {
      db.exec("BEGIN");
      try { const result = run(); db.exec("COMMIT"); return result; }
      catch (err) { db.exec("ROLLBACK"); throw err; }
    },
  };
  const env = { ...config, ...options, REQUESTS: { limit: async () => ({ success: true }) } };
  const budget = new Budget({ storage }, env);
  env.BUDGET = { idFromName: () => "all", get: () => budget };
  function send(request) {
    if (!request.headers.has("cf-connecting-ip")) request.headers.set("cf-connecting-ip", "192.0.2.1");
    return worker.fetch(request, env, { waitUntil() {} });
  }
  return { send, env, budget, db, a: client(send, origin), b: client(send, origin, chatgpt) };
}

async function tokens(a) {
  const response = await a.exchange(await a.code());
  assert.equal(response.status, 200);
  return response.json();
}
const result = async (response) => (await response.json()).result;

test("missing and forged credentials reach neither the engine nor a hold", async () => {
  const { a, env, budget } = world();
  const { access_token } = await tokens(a);
  for (const token of [undefined, "invalid", access_token + "X"]) {
    const res = await a.call(token, "render_patch", { "x-openai-subject": "trusted" });
    assert.equal(res.status, 401);
    assert.match(res.headers.get("www-authenticate"), /oauth-protected-resource\/mcp/);
  }
  assert.equal(budget.ledger.read().today, 0);
  env.REQUESTS.limit = async () => ({ success: false });
  assert.equal((await a.call()).status, 429);
  assert.equal((await a.call(access_token)).status, 200);
});

test("expired access, refresh rotation, revocation and cleanup", async (t) => {
  const { a, budget, db } = world();
  const first = await tokens(a);
  t.mock.timers.tick(first.expires_in * 1000);
  assert.equal((await a.call(first.access_token)).status, 401);
  const next = await (await a.refresh(first.refresh_token)).json();
  assert.ok(next.refresh_token && next.refresh_token !== first.refresh_token);
  assert.equal((await a.call(next.access_token)).status, 200);
  assert.equal((await a.revoke(next.refresh_token)).status, 200);
  assert.equal((await a.call(next.access_token)).status, 401);
  assert.equal((await a.refresh(next.refresh_token)).status, 400);
  const unused = await tokens(a);
  t.mock.timers.tick(8 * day);
  assert.equal((await a.refresh(unused.refresh_token)).status, 400);
  budget.expire();
  assert.equal(db.prepare("SELECT count(*) AS n FROM access").get().n, 0);
});

test("a spent code cannot issue again and a revoked access token is refused", async () => {
  const { a } = world();
  const code = await a.code();
  const first = await a.exchange(code);
  assert.equal(first.status, 200);
  const { access_token } = await first.json();
  assert.equal((await a.revoke(access_token)).status, 200);
  assert.equal((await a.call(access_token)).status, 401);
  assert.equal((await a.exchange(code)).status, 400);
});

test("one code can be spent only once, including parallel exchanges", async () => {
  const { a } = world();
  const code = await a.code();
  const responses = await Promise.all([a.exchange(code), a.exchange(code)]);
  assert.deepEqual(responses.map((r) => r.status).sort(), [200, 400]);
  assert.equal((await a.exchange(code)).status, 400);
});

test("exact callback, client, audience and S256 proof are binding", async () => {
  const { a } = world();
  for (const bad of [{ client_id: "https://other.test/x" }, { redirect_uri: claude.redirect_uri + "/extra" },
    { code_challenge_method: "plain" }, { code_challenge: "" }, { code_challenge: "short" }, { resource: "https://other.test/mcp" }]) {
    assert.equal((await a.page(bad)).status, 400);
  }
  const code = await a.code();
  for (const bad of [{ redirect_uri: "" }, { redirect_uri: claude.redirect_uri + "?extra" },
    { code_verifier: "a".repeat(43) }, { resource: "https://other.test/mcp" }, chatgpt]) {
    assert.equal((await a.exchange(code, bad)).status, 400);
  }
  assert.equal((await a.exchange(code)).status, 200);
});

test("consent is browser bound and checks origin, Turnstile, hostname and action", async () => {
  const { a, budget } = world();
  // A real browser serializes the form POST origin as "null" under no-referrer.
  assert.equal((await a.page()).headers.get("referrer-policy"), "same-origin");
  const start = await a.start();
  assert.equal((await a.approve(start, { origin: "null" }, "ok")).status, 403);
  assert.equal((await a.approve(start, { origin: "https://other.test" }, "ok")).status, 403);
  assert.equal((await a.approve(start, { cookie: "" }, "ok")).status, 400);
  for (const token of ["bad", "host", "action", "XXXX.DUMMY.TOKEN.XXXX"]) {
    assert.equal((await a.approve(start, {}, token)).status, 403);
  }
  assert.equal(budget.lookup("grants"), null);
  const approvals = await Promise.all([a.approve(start, {}, "ok"), a.approve(start, {}, "ok")]);
  assert.deepEqual(approvals.map((r) => r.status).sort(), [303, 400]);
});

test("grant caps share IPv6 /64s, serialize at the server edge and reset daily", async (t) => {
  const { a, db } = world({ GRANTS_ADDRESS_DAY: "1", GRANTS_DAY: "2" });
  const approve = async (ip) => a.approve(await a.start(), { "cf-connecting-ip": ip }, "ok");
  assert.equal((await approve("2001:db8:1:2::1")).status, 303);
  const same = await approve("2001:db8:1:2:3:4:5:6");
  assert.equal(same.status, 429);
  assert.match(await same.text(), /network.*T00:00:00/);
  const parallel = await Promise.all(["192.0.2.2", "192.0.2.3"].map(approve));
  assert.deepEqual(parallel.map((r) => r.status).sort(), [303, 429]);
  assert.match(await parallel.find((r) => r.status === 429).text(), /server.*T00:00:00/);
  assert.doesNotMatch(JSON.stringify(db.prepare("SELECT * FROM access").all()), /2001:db8|192\.0\.2/);
  t.mock.timers.tick(day);
  assert.equal((await approve("2001:db8:1:2::1")).status, 303);
});

test("page and token writes have independent caps", async () => {
  const { a } = world({ CONSENTS_DAY: "1", TOKENS_ID_DAY: "1" });
  const first = await tokens(a);
  assert.equal((await a.page()).status, 429);
  assert.equal((await a.refresh(first.refresh_token)).status, 429);
});

test("parallel calls share one rolling allowance across refresh but not across people", async (t) => {
  const { a, b, env, budget } = world({ CALLS_TEN_MINUTES: "2", CALLS_DAY: "3" });
  const first = await tokens(a);
  const second = await tokens(b);
  const rotated = await (await a.refresh(first.refresh_token)).json();
  env.REQUESTS.limit = async () => ({ success: false });
  assert.equal((await result(await a.call(first.access_token))).isError, false);
  const pair = await Promise.all(["one", "two"].map(async (subject) =>
    result(await a.call(rotated.access_token, "check_patch", {}, subject))));
  assert.equal(pair.filter((r) => !r.isError).length, 1);
  assert.match(JSON.stringify(pair), /ten minutes.*T12:10:00/);
  assert.equal((await result(await b.call(second.access_token))).isError, false);
  assert.equal(budget.ledger.read().today, 3);
  t.mock.timers.tick(600000);
  assert.equal((await result(await a.call(first.access_token))).isError, false);
  for (const name of ["render_patch", "audit_patch", "check_patch"]) {
    const refused = await result(await a.call(rotated.access_token, name));
    assert.match(JSON.stringify(refused), /daily calls.*T00:00:00/);
  }
  assert.equal((await result(await b.call(second.access_token))).isError, false);
});

test("the rolling window crosses midnight and missing caps fail closed", (t) => {
  for (const key of ["CALLS_DAY", "CALLS_TEN_MINUTES", "GRANTS_DAY", "GRANTS_ADDRESS_DAY", "CONSENTS_DAY", "TOKENS_ID_DAY"]) {
    for (const value of ["0", undefined, "1.5"]) assert.throws(() => world({ [key]: value }));
  }
  const { budget } = world({ CALLS_TEN_MINUTES: "1" });
  const midnight = now + day / 2;
  t.mock.timers.setTime(midnight - 1);
  assert.ok(budget.hold(false, "x").id);
  t.mock.timers.tick(1);
  assert.equal(budget.hold(false, "x").until, midnight - 1 + 600000);
});

test("expired pages are reclaimed even when the scheduled sweep is late", async (t) => {
  const { a, db } = world();
  await a.start();
  t.mock.timers.tick(601000);
  await a.start();
  assert.equal(db.prepare("SELECT count(*) AS n FROM access WHERE name LIKE 'transaction:%'").get().n, 1);
});
