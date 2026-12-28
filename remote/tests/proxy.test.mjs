import assert from "node:assert/strict";
import { timingSafeEqual } from "node:crypto";
import test from "node:test";
import proxy, { viaProxy } from "../worker/proxy.js";

crypto.subtle.timingSafeEqual ??= timingSafeEqual;
const env = { ISSUER: "https://public.test", UPSTREAM: "https://private.test", PROXY_SECRET: "fixture" };
const ip = "2001:db8::1";
const headers = { "cf-connecting-ip": ip, "x-autosynth-address": "forged", "x-autosynth-proxy": "forged" };

test("only the proxy can supply the browser address and public origin", async (t) => {
  const path = "//untrusted.test/authorize?x=%2F";
  const request = new Request(env.ISSUER + path, { method: "POST", body: "payload",
    headers: { ...headers, cookie: "consent", authorization: "Bearer client", origin: env.ISSUER } });
  const reply = new Response(null, { status: 303, headers: { location: "https://callback.test", "set-cookie": "done" } });
  t.mock.method(globalThis, "fetch", async (upstream, options) => {
    assert.equal(upstream.url, env.UPSTREAM + path);
    assert.equal(options.redirect, "manual");
    assert.equal(options.cache, "no-store");
    upstream.headers.set("cf-connecting-ip", "2a06:98c0:3600::103");
    return viaProxy(upstream, env, {}, async (original) => {
      assert.equal(original.url, env.ISSUER + path);
      assert.equal(original.headers.get("cf-connecting-ip"), ip);
      assert.equal(original.headers.has("x-autosynth-address"), false);
      assert.equal(original.headers.has("x-autosynth-proxy"), false);
      for (const name of ["cookie", "authorization", "origin"]) {
        assert.equal(original.headers.get(name), request.headers.get(name));
      }
      assert.equal(await original.text(), "payload");
      return reply;
    });
  });
  assert.equal(await proxy.fetch(request, env), reply);
});

test("reject direct traffic, absent secrets, forged keys and incorrect hosts", async (t) => {
  t.mock.method(globalThis, "fetch", () => assert.fail("refused requests must not reach the origin"));
  const valid = { "x-autosynth-address": ip, "x-autosynth-proxy": env.PROXY_SECRET };
  const without = { ...env, PROXY_SECRET: "" };
  const blocked = (data, config = env, url = env.UPSTREAM) =>
    assert.equal(viaProxy(new Request(url, { headers: data }), config, {}, assert.fail).status, 404);
  blocked({});
  blocked({ ...valid, "x-autosynth-proxy": "invalid" });
  blocked({ ...valid, "x-autosynth-proxy": "" }, without);
  blocked({ "x-autosynth-proxy": env.PROXY_SECRET });
  blocked({ "x-autosynth-address": ip });
  blocked(valid, env, env.ISSUER);
  assert.equal((await proxy.fetch(new Request(env.ISSUER), env)).status, 404);
  assert.equal((await proxy.fetch(new Request(env.UPSTREAM, { headers }), env)).status, 404);
  assert.equal((await proxy.fetch(new Request(env.ISSUER, { headers }), without)).status, 404);
});
