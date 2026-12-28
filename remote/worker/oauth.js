import { OAuthAuthorizationServer, AuthorizationError } from "@cloudflare/workers-oauth-provider";
import { Session } from "./access.js";
import { address, handle, ledger, publicLimit, read } from "./server.js";

const clients = new Map([
  ["https://claude.ai/oauth/mcp-oauth-client-metadata", ["Claude", "https://claude.ai/api/mcp/auth_callback"]],
  ["https://chatgpt.com/oauth/client.json", ["ChatGPT", "https://chatgpt.com/connector_platform_oauth_redirect"]],
]);
// An explicitly selected public client for installations that cannot fetch
// ChatGPT's document. A rejected CIMD lookup never switches client modes.
const fixed = {
  clientId: "autosynth-chatgpt", clientName: "ChatGPT", tokenEndpointAuthMethod: "none",
  redirectUris: [clients.get("https://chatgpt.com/oauth/client.json")[1]],
  grantTypes: ["authorization_code", "refresh_token"], responseTypes: ["code"],
};
clients.set(fixed.clientId, [fixed.clientName, fixed.redirectUris[0]]);
const resourcePath = "/.well-known/oauth-protected-resource/mcp";
const scope = "synth";
const problem = (description, status = 400, headers = {}) => Response.json({
  error: status === 429 ? "temporarily_unavailable" : "invalid_request", error_description: description,
}, { status, headers: { "cache-control": "no-store", ...headers } });

function server(issuer) {
  return new OAuthAuthorizationServer({
    issuer, resources: [issuer + "/mcp"], scopesSupported: [scope],
    clientIdMetadataDocumentEnabled: true, clientIdMetadataDocumentFallback: false,
    accessTokenTTL: 3600, refreshTokenTTL: 7 * 86400,
    onError: () => {}, // Never log a request or credential.
  });
}

function page({ headers, handle }, client, sitekey) {
  const [name, callback] = client;
  const host = new URL(callback).hostname;
  headers.set("Content-Type", "text/html; charset=utf-8");
  // A no-referrer page sends Origin: null on a browser form POST.
  headers.set("Referrer-Policy", "same-origin");
  headers.set("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; " +
    "script-src https://challenges.cloudflare.com; frame-src https://challenges.cloudflare.com; " +
    "style-src 'unsafe-inline'; form-action 'self' " + callback);
  return new Response(`<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Connect to autosynth</title>
<style>body{margin:12vh auto;padding:0 1.2rem;max-width:29rem;font:1.05rem/1.6 system-ui;color:#222}
h1{line-height:1.2}button{background:#193f35;color:white;border:0;border-radius:.5rem;
font:inherit;font-weight:600;cursor:pointer;width:100%;margin-top:1rem;padding:.7rem}</style>
<script src="https://challenges.cloudflare.com/turnstile/v0/api.js" async defer></script>
<main><h1>Connect to autosynth</h1>
<p>Allow <strong>${name} (${host})</strong> to check, audit and render patches, with public audio links for a day (scope <code>synth</code>).</p>
<p>We store a random connection ID, token records and usage counts, plus a separate daily network code to limit new connections.</p>
<form action="/authorize" method="post">
<input type="hidden" name="handle" value="${handle}">
<div class="cf-turnstile" data-sitekey="${sitekey}" data-action="connect" data-size="flexible"></div>
<button>Connect</button></form></main></html>`, { headers });
}

async function verified(env, token, url) {
  if (!token || token.length > 2048 || !env.TURNSTILE_SECRET) return false;
  const response = await fetch("https://challenges.cloudflare.com/turnstile/v0/siteverify", {
    method: "POST", redirect: "manual", signal: AbortSignal.timeout(6000),
    body: new URLSearchParams({ secret: env.TURNSTILE_SECRET, response: token }),
  });
  if (!response.ok) return false;
  const result = await response.json();
  if (result.success !== true) return false;
  if (result.metadata?.result_with_testing_key || token === "XXXX.DUMMY.TOKEN.XXXX") {
    return url.hostname === "127.0.0.1" && env.TURNSTILE_SECRET === "1x0000000000000000000000000000000AA";
  }
  return result.hostname === url.hostname && result.action === "connect";
}

// A separate counter expires at midnight. No raw address goes into the ledger or grant.
async function networkKey(env, request) {
  const bytes = new TextEncoder();
  const key = await crypto.subtle.importKey("raw", bytes.encode(env.TURNSTILE_SECRET),
    { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const network = address(request.headers.get("cf-connecting-ip"));
  const day = Math.floor(Date.now() / 86_400_000);
  const mac = await crypto.subtle.sign("HMAC", key, bytes.encode(`autosynth-network:${day}:${network}`));
  return { day, tag: btoa(String.fromCharCode(...new Uint8Array(mac))) };
}

async function save(session, action, response, network) {
  if (!session.writes.size) return response;
  const { conflict, reason, until } = await session.commit(action, network);
  if (conflict) return Response.json({ error: "invalid_grant" }, { status: 400 });
  if (reason) return problem(`Limit reached for ${reason}. Try again at ${new Date(until).toISOString()}.`, 429,
    { "retry-after": new Date(until).toUTCString() });
  return response;
}

function unique(params) {
  return new Set(params.keys()).size === params.size;
}

async function authorize(request, url, env, api, session) {
  const params = url.searchParams;
  const client = clients.get(params.get("client_id"));
  if (!client || !unique(params) || params.get("redirect_uri") !== client[1]) return problem("Unknown client or callback.");
  if (params.get("code_challenge_method") !== "S256" || !/^[\w-]{43}$/.test(params.get("code_challenge") ?? "")) {
    return problem("S256 PKCE required.");
  }
  if (params.get("scope") && params.get("scope") !== scope) return problem("Unknown scope.");
  if (!/^[\w-]{10,100}$/.test(env.TURNSTILE_SITEKEY ?? "") || !env.TURNSTILE_SECRET) return problem("Connection unavailable.", 503);
  const auth = await api.parseAuthRequest(request);
  return save(session, "start", page(await api.beginConsent(auth), client, env.TURNSTILE_SITEKEY));
}

async function submit(request, url, env, api, session, form) {
  if (request.headers.get("origin") !== url.origin) return problem("Wrong origin.", 403);
  const approved = await api.approveConsent(request, form.get("handle"), { scope: [scope] });
  if (!await verified(env, form.get("cf-turnstile-response"), url)) return problem("Verification failed.", 403);
  const { redirectTo } = await api.completeAuthorization({
    request: approved.request, revokeExistingGrants: false, userId: crypto.randomUUID(), metadata: {}, scope: [scope], props: {},
  });
  approved.headers.set("Location", redirectTo);
  return save(session, "connect", new Response(null, { status: 303, headers: approved.headers }),
    await networkKey(env, request));
}

async function oauth(request, url, env, ctx) {
  const issuer = url.origin;
  const resource = issuer + "/mcp";
  const path = url.pathname;
  if (path === resourcePath || path === "/.well-known/oauth-protected-resource") {
    return Response.json({ resource, authorization_servers: [issuer], scopes_supported: [scope], bearer_methods_supported: ["header"] });
  }
  const provider = server(issuer);
  if (path === "/.well-known/oauth-authorization-server") {
    const metadata = await (await provider.fetch(new Request(url), {}, ctx)).json();
    // Both clients advertise public-client exchange. No secret or client assertions.
    metadata.token_endpoint_auth_methods_supported = ["none"];
    delete metadata.token_endpoint_auth_signing_alg_values_supported;
    return Response.json(metadata);
  }
  if (request.url.length > 4096) return problem("Request too long.", 414);
  const session = new Session(ledger(env), fixed);
  const bindings = { OAUTH_KV: session };
  const api = provider.getOAuthApi(bindings);
  if (path === "/authorize" && request.method === "GET") return authorize(request, url, env, api, session);
  if (request.method !== "POST" || url.search) return problem("POST the form.", 405);
  if (!/^application\/x-www-form-urlencoded\s*(;|$)/i.test(request.headers.get("content-type") ?? "")) return problem("Expected form.", 415);
  const body = await read(request);
  if (body instanceof Response) return body;
  if (body.length > 8192) return problem("Form too large.", 413);
  const form = new URLSearchParams(new TextDecoder().decode(body));
  if (!unique(form)) return problem("Repeated parameter.");
  if (path === "/authorize") return submit(request, url, env, api, session, form);
  const client = clients.get(form.get("client_id"));
  if (!client || request.headers.has("authorization") || form.has("client_secret") ||
      form.has("client_assertion") || form.has("client_assertion_type")) return problem("Expected public client.");
  if (form.get("grant_type") === "authorization_code" &&
      (form.get("redirect_uri") !== client[1] || !/^[\w.~-]{43,128}$/.test(form.get("code_verifier") ?? ""))) {
    return problem("Invalid callback or PKCE verifier.");
  }
  const exchange = new Request(url, { method: "POST", body: form });
  const result = await provider.fetch(exchange, bindings, ctx);
  return save(session, "token", result);
}

export async function connect(request, env, ctx, engine) {
  const url = new URL(request.url);
  if (url.origin !== env.ISSUER) return problem("Unknown issuer.", 400);
  const mcp = url.pathname === "/mcp";
  const bearer = /^Bearer ([^\s]{1,512})$/i.exec(request.headers.get("authorization") ?? "");
  if (mcp && bearer) {
    const auth = await server(url.origin).validateToken(url.origin + "/mcp", bearer[1], { OAUTH_KV: new Session(ledger(env)) });
    if (auth?.userId && auth.scope?.includes(scope)) return handle(request, env, ctx, engine, auth.userId);
  }
  const denied = await publicLimit(request, env);
  if (denied) return denied;
  if (mcp) return new Response("Connect to autosynth.", { status: 401, headers: {
    "WWW-Authenticate": `Bearer resource_metadata="${url.origin + resourcePath}", scope="synth"` + (bearer ? ', error="invalid_token"' : ""),
    "Cache-Control": "no-store",
  } });
  if (["/authorize", "/oauth/token", "/.well-known/oauth-authorization-server", resourcePath,
    "/.well-known/oauth-protected-resource"].includes(url.pathname)) {
    try {
      return await oauth(request, url, env, ctx);
    } catch (error) {
      return error instanceof AuthorizationError ? problem("Invalid or expired connection request.") : problem("Connection unavailable.", 503);
    }
  }
  return handle(request, env, ctx, engine);
}
