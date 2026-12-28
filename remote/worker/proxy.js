// The public domain and the synth belong to separate Cloudflare accounts.
// Cross-zone fetch replaces CF-Connecting-IP. Only accept the original value
// from this proxy, and never trust a visitor's copy of either private header.
const key = "x-autosynth-proxy";
const address = "x-autosynth-address";
const connecting = "cf-connecting-ip";
const denied = () => new Response("Not found", { status: 404, headers: { "cache-control": "no-store" } });

function move(request, origin) {
  // A path beginning with // must never control the destination.
  const url = new URL(request.url);
  url.host = new URL(origin).host;
  const copy = new Request(url, request);
  copy.headers.delete("host");
  return copy;
}

export default {
  fetch(request, env) {
    const ip = request.headers.get(connecting);
    if (!ip || !env.PROXY_SECRET || new URL(request.url).origin !== env.ISSUER) return denied();
    const upstream = move(request, env.UPSTREAM);
    upstream.headers.set(key, env.PROXY_SECRET);
    upstream.headers.set(address, ip);
    // Never follow an OAuth redirect with a cookie or the shared secret.
    return fetch(upstream, { redirect: "manual", cache: "no-store" });
  },
};

export function viaProxy(request, env, ctx, handler) {
  const ip = request.headers.get(address);
  const bytes = new TextEncoder();
  const actual = bytes.encode(request.headers.get(key) ?? "");
  const expected = bytes.encode(env.PROXY_SECRET ?? "");
  if (!ip || !expected.length || new URL(request.url).origin !== env.UPSTREAM ||
      actual.length !== expected.length || !crypto.subtle.timingSafeEqual(actual, expected)) return denied();
  const original = move(request, env.ISSUER);
  original.headers.delete(key);
  original.headers.delete(address);
  original.headers.set(connecting, ip);
  return handler(original, env, ctx);
}
