// HTTP around the engine: MCP at /mcp, and the sounds at /s/.
import { WAV, MP3 } from "./budget.js";
import { turns } from "./turn.js";

const MOST_BYTES = 64 * 1024;
const KEPT = 24 * 3_600_000;
const SOUND = /^\/s\/([0-9a-f]{32}\/[A-Za-z0-9][A-Za-z0-9._-]{0,99}\.(mp3|wav))$/;
const HOME = "https://github.com/sit3kk/autosynth";
const LOCAL = "or run autosynth on your own machine, which has no such limit: " + HOME;

const turn = turns();

const plain = (status, text, headers) => new Response(`${text}\n`, { status, headers });
const json = (status, body) =>
  new Response(typeof body === "string" ? body : JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
const failed = (id, code, message) => ({ jsonrpc: "2.0", id, error: { code, message } });

/// Who asks. A network has 2^64 addresses of IPv6, so it counts as one.
export function address(ip) {
  if (!ip?.includes(":")) return ip ?? "none";
  const [head, tail] = ip.split("::");
  const parts = head ? head.split(":") : [];
  if (tail !== undefined) {
    const rest = tail ? tail.split(":") : [];
    while (parts.length + rest.length < 8) parts.push("0");
    parts.push(...rest);
  }
  return parts.slice(0, 4).map((p) => parseInt(p || "0", 16).toString(16)).join(":");
}

export async function publicLimit(request, env) {
  const key = address(request.headers.get("cf-connecting-ip"));
  if (!(await env.REQUESTS.limit({ key })).success) {
    return plain(429, "Request limit for this address reached. Try again in one minute.", { "retry-after": "60" });
  }
}

// Only the OAuth entry point supplies a connection id.
export async function handle(request, env, ctx, engine, person) {
  const url = new URL(request.url);
  if (url.pathname === "/mcp") {
    if (!person) return plain(401, "Connect first.");
    // A client that hangs up must not leave its work uncounted.
    const answer = mcp(request, url, env, engine, person);
    ctx.waitUntil(answer);
    return answer;
  }
  const sound = SOUND.exec(url.pathname);
  if (sound) return send(request, env, sound[1], sound[2]);
  if (url.pathname === "/") return Response.redirect(HOME, 302);
  return plain(404, "There is nothing here.");
}

// Keep only refusals locally. A fresh isolate must still ask the object.
const refusals = new WeakMap();
export const ledger = (env) => env.BUDGET.get(env.BUDGET.idFromName("all"));
function cache(env) {
  if (!refusals.has(env)) refusals.set(env, {});
  return refusals.get(env);
}

export async function read(request, timeout = 10_000) {
  const large = () => plain(413, `A message is over ${MOST_BYTES} bytes.`);
  if (Number(request.headers.get("content-length")) > MOST_BYTES) return large();
  if (!request.body) return new Uint8Array();
  const reader = request.body.getReader();
  let stopped = false;
  const stop = () => {
    stopped = true;
    reader.cancel().catch(() => {});
  };
  const timer = setTimeout(stop, timeout);
  request.signal.addEventListener("abort", stop);
  try {
    let n = 0;
    const body = new Uint8Array(MOST_BYTES);
    while (!stopped) {
      const { done, value } = await reader.read();
      if (done && !stopped) return body.subarray(0, n);
      if (stopped) break;
      if (n + value.length > MOST_BYTES) {
        stop();
        return large();
      }
      body.set(value, n);
      n += value.length;
    }
  } catch {
    // The client went away.
  } finally {
    clearTimeout(timer);
    request.signal.removeEventListener("abort", stop);
  }
  return plain(408, "The request body did not arrive in time.");
}

async function reserve(env, render, person) {
  const c = cache(env);
  const old = c.work?.retry > Date.now() ? c.work : render && c.files;
  if (old?.retry > Date.now()) return old;
  const held = await ledger(env).hold(render, person);
  if (held.personal) return held;
  if (held.until) {
    const retry = held.pending ? Math.min(Date.now() + 5000, held.until) : held.until;
    c[held.files ? "files" : "work"] = { ...held, retry };
  }
  return held;
}

async function mcp(request, url, env, engine, person) {
  if (request.method !== "POST") {
    return plain(405, "This is an MCP server: send a POST.", { allow: "POST" });
  }
  // A page elsewhere cannot send this type unasked, and it is told no: there
  // are no CORS headers.
  const type = request.headers.get("content-type") ?? "";
  if (!/^application\/json\s*(;|$)/i.test(type)) return plain(415, "Send application/json.");
  const from = request.headers.get("origin");
  if (from !== null && !from.startsWith("https://")) return plain(403, "Not from there.");
  for (const header of ["mcp-protocol-version", "mcp-method", "mcp-name"]) {
    if (request.headers.get(header)?.length > 1024) return plain(431, "MCP header too long.");
  }
  if (request.signal.aborted) return plain(408, "Cancelled.");
  const body = await read(request);
  if (body instanceof Response) return body;

  const id = [...crypto.getRandomValues(new Uint8Array(16))]
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
  const context = {
    version: request.headers.get("mcp-protocol-version"),
    method: request.headers.get("mcp-method"),
    name: request.headers.get("mcp-name"),
    origin: url.origin,
    folder: `${url.origin}/s/${id}/`,
    expires: new Date(Date.now() + KEPT).toISOString(),
  };
  let call;
  let held;
  let end;
  const gone = () => request.signal.aborted || (end && !end.current());
  try {
    if (gone()) return plain(408, "Cancelled.");
    call = engine.look(context, body);
    if (call.status === 202) return new Response(null, { status: 202 });
    if (call.status) return json(call.status, call.answer);
    if (call.counts) {
      if (!(end = await turn.take(request.signal))) {
        context.refuse = "the server is busy; call again";
      } else {
        held = await reserve(env, call.tool === "render_patch", person);
        if (gone()) return plain(408, "Cancelled.");
        if (held.id) context.expires = new Date(held.expires).toISOString();
        if (held.until) {
          const until = new Date(held.until).toISOString();
          const what = held.personal || held.reason;
          context.refuse = `${what} limit reached; try again after ${until}, ${LOCAL}`;
        }
      }
    }
    if (gone()) return plain(408, "Cancelled.");
    let done;
    try {
      done = engine.run(context, body);
    } catch (error) {
      if (!error.short) throw error;
      context.refuse = `the sound needs more memory than this server has; make it shorter, or take out delays, rooms or oversample, ${LOCAL}`;
      done = engine.run(context, body);
    }
    if (done.mp3 && (!held?.id || done.wav.length > WAV || done.mp3.length > MP3)) {
      throw Error("unreserved output");
    }
    const bytes = done.mp3 ? done.wav.length + done.mp3.length : 0;
    const name = bytes && new URL(JSON.parse(done.text).result.structuredContent.wav).pathname.slice(3, -4);
    const paid = held?.id && await ledger(env).settle(held.id, bytes, name);
    if (bytes) {
      if (!paid?.slot || gone() || Date.now() >= held.untilDay) {
        return json(200, failed(call.id, -32603, "the reservation expired; try again"));
      }
      const keep = (kind, data) => env.SOUNDS.put(`${paid.slot}.${kind}`, data, { customMetadata: { name } });
      const uploads = await Promise.allSettled([keep("mp3", done.mp3), keep("wav", done.wav)]);
      if (uploads.some((x) => x.status === "rejected")) throw Error("upload failed");
    }
    return json(200, done.text);
  } catch (error) {
    if (error.short && !call) return json(400, failed(null, -32600, "reading this takes more memory than this server has"));
    return json(200, failed(call?.id ?? null, -32603, "the tool failed"));
  } finally {
    end?.();
  }
}

async function send(request, env, name, kind) {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return plain(405, "Send a GET.", { allow: "GET, HEAD" });
  }
  const ranged = request.headers.has("range") && request.method === "GET";
  const missing = () => plain(404, "There is no such sound, or its day is over: render it again.");
  const stem = name.slice(0, -4);
  const c = cache(env);
  let link;
  try {
    if (!(c.reads > Date.now())) {
      link = await ledger(env).download(stem);
      if (!link) return missing();
      c.reads = link.until;
    }
    if (c.reads > Date.now()) {
      return plain(429, "Download limit reached.", { "retry-after": new Date(c.reads).toUTCString() });
    }
  } catch {
    return plain(503, "Downloads unavailable.");
  }
  if (!link?.slot || request.signal.aborted) return missing();
  const key = `${link.slot}.${kind}`;
  let sound;
  try {
    sound = request.method === "HEAD"
      ? await env.SOUNDS.head(key)
      : await env.SOUNDS.get(key, ranged ? { range: request.headers } : {});
  } catch {
    return plain(416, "There is no such range.");
  }
  // An old PUT or a failed replacement must never expose another sound.
  const left = sound ? Math.min(link.expires, sound.uploaded.getTime() + KEPT) - Date.now() : 0;
  if (left <= 0 || sound.customMetadata?.name !== stem) {
    await sound?.body?.cancel();
    return missing();
  }
  const headers = new Headers({
    "content-type": kind === "mp3" ? "audio/mpeg" : "audio/wav",
    "accept-ranges": "bytes",
    "access-control-allow-origin": "*",
    "cache-control": `private, max-age=${Math.floor(left / 1000)}`,
    "content-disposition": kind === "mp3" ? "inline" : "attachment",
    "content-security-policy": "default-src 'none'; media-src 'self'",
    "x-content-type-options": "nosniff",
    "x-robots-tag": "noindex",
  });
  // The bucket answers a range it does not understand with the whole file.
  const { offset = 0, length = sound.size } = (ranged && sound.range) || {};
  const part = length < sound.size;
  headers.set("content-length", length);
  if (part) headers.set("content-range", `bytes ${offset}-${offset + length - 1}/${sound.size}`);
  return new Response(sound.body ?? null, { status: part ? 206 : 200, headers });
}
