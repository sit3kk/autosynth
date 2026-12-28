// With Wrangler running on loopback, use the public Turnstile test keys only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";

export const claude = {
  client_id: "https://claude.ai/oauth/mcp-oauth-client-metadata",
  redirect_uri: "https://claude.ai/api/mcp/auth_callback",
};
export const chatgpt = {
  client_id: "https://chatgpt.com/oauth/client.json",
  redirect_uri: "https://chatgpt.com/connector_platform_oauth_redirect",
};

export function client(send, origin, app = claude) {
  const resource = origin + "/mcp";
  const verifier = randomBytes(32).toString("base64url");
  const auth = {
    ...app, resource, response_type: "code", scope: "synth", state: "roundtrip",
    code_challenge_method: "S256", code_challenge: createHash("sha256").update(verifier).digest("base64url"),
  };
  const page = (more) => send(new Request(origin + "/authorize?" + new URLSearchParams({ ...auth, ...more })));
  const post = (path, data, headers) => send(new Request(origin + path, {
    method: "POST", redirect: "manual", headers, body: new URLSearchParams(data),
  }));
  async function start() {
    const response = await page();
    assert.equal(response.status, 200, "consent page");
    assert.equal(response.headers.get("x-frame-options"), "DENY");
    assert.match(response.headers.get("content-security-policy"), /frame-ancestors 'none'/);
    const cookie = response.headers.get("set-cookie").split(";")[0];
    const handle = (await response.text()).match(/name="handle" value="([^"]+)"/)[1];
    return { cookie, handle };
  }
  const approve = ({ cookie, handle }, headers, token = origin.startsWith("http://127.0.0.1:") ? "XXXX.DUMMY.TOKEN.XXXX" : "ok") =>
    post("/authorize", { handle, "cf-turnstile-response": token }, { origin, cookie, ...headers });
  async function code() {
    const response = await approve(await start());
    assert.equal(response.status, 303, "approval");
    const location = new URL(response.headers.get("location"));
    assert.equal(location.origin + location.pathname, app.redirect_uri);
    assert.equal(location.searchParams.get("iss"), origin);
    assert.equal(location.searchParams.get("state"), auth.state);
    return location.searchParams.get("code");
  }
  const token = (data) => post("/oauth/token", { client_id: app.client_id, ...data });
  const exchange = (code, more) => token({ ...app, grant_type: "authorization_code", code, resource, code_verifier: verifier, ...more });
  const refresh = (refresh_token) => token({ grant_type: "refresh_token", resource, refresh_token });
  const revoke = (value) => token({ token: value });
  const call = (access, name = "check_patch", headers, subject) => send(new Request(resource, {
    method: "POST",
    headers: { "content-type": "application/json", ...(access ? { authorization: "Bearer " + access } : {}), ...headers },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name, _meta: { "openai/subject": subject }, arguments: { preset: "dry_sub", ...(name === "render_patch" ? { file: "a.wav" } : {}) } } }),
  }));
  return { page, start, approve, code, exchange, refresh, revoke, call };
}

if (import.meta.main) {
  const origin = "http://127.0.0.1:" + Number(process.argv[2] ?? 8787);
  const app = process.argv.includes("--predefined") ? { ...chatgpt, client_id: "autosynth-chatgpt" }
    : process.argv.includes("--chatgpt") ? chatgpt : claude;
  const a = client(fetch, origin, app);
  const missing = await a.call();
  assert.equal(missing.status, 401);
  const metadata = missing.headers.get("www-authenticate").match(/resource_metadata="([^"]+)"/)[1];
  assert.equal((await (await fetch(metadata)).json()).resource, origin + "/mcp");
  const server = await (await fetch(origin + "/.well-known/oauth-authorization-server")).json();
  assert.equal(server.client_id_metadata_document_supported, true);
  assert.deepEqual(server.token_endpoint_auth_methods_supported, ["none"]);
  assert.equal(server.registration_endpoint, undefined);
  console.log("Discovery and challenge OK");
  if (process.argv.includes("--deny")) {
    assert.equal((await a.approve(await a.start())).status, 403);
    console.log("Siteverify refused the connection");
    process.exit(0);
  }
  const code = await a.code();
  console.log("Consent, Turnstile and callback OK");
  const reply = await a.exchange(code);
  assert.equal(reply.status, 200, "exchange");
  const tokens = await reply.json();
  assert.equal((await (await a.call(tokens.access_token)).json()).result.structuredContent.ok, true);
  const rotated = await (await a.refresh(tokens.refresh_token)).json();
  assert.ok(rotated.access_token && rotated.refresh_token);
  const rendered = await (await a.call(rotated.access_token, "render_patch")).json();
  const { wav, mp3 } = rendered.result.structuredContent;
  assert.equal((await a.revoke(rotated.refresh_token)).status, 200);
  assert.equal((await a.call(rotated.access_token)).status, 401);
  assert.equal((await a.exchange(code)).status, 400);
  for (const link of [wav, mp3]) assert.equal((await fetch(link)).status, 200);
  console.log("Exchange, check, rotation, render, revocation, spent code and public audio OK");
}
