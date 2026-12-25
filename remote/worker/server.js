// HTTP around the engine: MCP at /mcp, and the sounds at /s/.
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
  const parts = head.split(":");
  if (tail !== undefined) while (parts.length < 4) parts.push("0");
  return parts.slice(0, 4).map((p) => parseInt(p || "0", 16).toString(16)).join(":");
}

export async function handle(request, env, ctx, engine) {
  const url = new URL(request.url);
  const key = address(request.headers.get("cf-connecting-ip"));
  if (!(await env.REQUESTS.limit({ key })).success) {
    return plain(429, "Too many requests.", { "retry-after": "60" });
  }
  if (url.pathname === "/mcp") {
    // A client that hangs up must not leave its work uncounted.
    const answer = mcp(request, url, env, engine, key);
    ctx.waitUntil(answer);
    return answer;
  }
  const sound = SOUND.exec(url.pathname);
  if (sound) return send(request, env, sound[1], sound[2]);
  if (url.pathname === "/") return Response.redirect(HOME, 302);
  return plain(404, "There is nothing here.");
}

/// The body, or nothing when it is too long.
async function read(request) {
  if (Number(request.headers.get("content-length")) > MOST_BYTES) return;
  const parts = [];
  let n = 0;
  for await (const part of request.body ?? []) {
    n += part.length;
    if (n > MOST_BYTES) return;
    parts.push(part);
  }
  const body = new Uint8Array(n);
  n = 0;
  for (const part of parts) {
    body.set(part, n);
    n += part.length;
  }
  return body;
}

async function mcp(request, url, env, engine, key) {
  if (request.method !== "POST") {
    return plain(405, "This is an MCP server: send a POST.", { allow: "POST" });
  }
  // A page elsewhere cannot send this type unasked, and it is told no: there
  // are no CORS headers.
  const type = request.headers.get("content-type") ?? "";
  if (!/^application\/json\s*(;|$)/i.test(type)) return plain(415, "Send application/json.");
  const from = request.headers.get("origin");
  if (from !== null && !from.startsWith("https://")) return plain(403, "Not from there.");
  const body = await read(request);
  if (!body) return plain(413, `A message is over ${MOST_BYTES} bytes.`);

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
  const budget = env.BUDGET.get(env.BUDGET.idFromName("all"));
  try {
    call = engine.look(context, body);
    if (call.status === 202) return new Response(null, { status: 202 });
    if (call.status) return json(call.status, call.answer);
    if (call.counts) {
      if (!(await env.RENDERS.limit({ key })).success) {
        context.refuse = "too many calls in a minute from this address; wait a minute";
      } else if (!(end = await turn.take())) {
        context.refuse = "the server is busy; call again";
      } else {
        held = await budget.hold(call.work);
        if (held.until) {
          const until = new Date(held.until).toISOString();
          context.refuse = `this free server has done its work for now; try again after ${until}, ${LOCAL}`;
        }
      }
    }
    let done;
    try {
      done = engine.run(context, body);
    } catch (error) {
      if (!error.short) throw error;
      context.refuse = `the sound needs more memory than this server has; make it shorter, or take out delays, rooms or oversample, ${LOCAL}`;
      done = engine.run(context, body);
    }
    const seconds = held?.id ? await budget.settle(held.id) : 0;
    const { isError, structuredContent } = JSON.parse(done.text).result;
    if (done.mp3) {
      const { mp3, wav } = structuredContent;
      await Promise.all([keep(env, mp3, done.mp3, "audio/mpeg"), keep(env, wav, done.wav, "audio/wav")]);
    }
    // No patch, no name and no address goes into the log.
    const bytes = (done.mp3?.length ?? 0) + (done.wav?.length ?? 0);
    console.log(JSON.stringify({ tool: call.tool, refused: isError, seconds, bytes }));
    return json(200, done.text);
  } catch (error) {
    if (error.short && !call) return json(400, failed(null, -32600, "reading this takes more memory than this server has"));
    console.error(JSON.stringify({ tool: call?.tool, failed: String(error?.message ?? error) }));
    return json(200, failed(call?.id ?? null, -32603, "the tool failed"));
  } finally {
    end?.();
  }
}

const keep = (env, link, bytes, contentType) =>
  env.SOUNDS.put(new URL(link).pathname.slice(3), bytes, { httpMetadata: { contentType } });

async function send(request, env, name, kind) {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return plain(405, "Send a GET.", { allow: "GET, HEAD" });
  }
  const ranged = request.headers.has("range") && request.method === "GET";
  let sound;
  try {
    sound =
      request.method === "HEAD"
        ? await env.SOUNDS.head(name)
        : await env.SOUNDS.get(name, ranged ? { range: request.headers } : {});
  } catch {
    return plain(416, "There is no such range.");
  }
  // The bucket removes a file some time after its day, the link ends with it.
  const left = sound ? sound.uploaded.getTime() + KEPT - Date.now() : 0;
  if (left <= 0) {
    await sound?.body?.cancel();
    return plain(404, "There is no such sound, or its day is over: render it again.");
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
