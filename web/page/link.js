// A patch in a link: compact JSON, deflated, in base64 for addresses. It stands
// after the #, which a browser does not send to the server.
const MOST_TEXT = 1 << 20; // As in src/lib.rs.
const MOST_DEPTH = 32; // Of lists and objects in each other; a preset has under 10.

const through = (bytes, stream) => new Blob([bytes]).stream().pipeThrough(stream);

/** The patch in the text. Throws when it is none, or one that the page could choke on. */
function read(text) {
  let depth = 0;
  for (const [mark] of text.matchAll(/"(?:[^"\\]|\\.)*"|[[\]{}]/g)) {
    if (mark === "[" || mark === "{") depth++;
    else if (mark === "]" || mark === "}") depth--;
    if (depth > MOST_DEPTH) throw new Error("it is nested too deep");
  }
  const patch = JSON.parse(text);
  if (patch === null || typeof patch !== "object" || Array.isArray(patch)) throw new Error("it is not a patch");
  return patch;
}

/** The part of a link after `#patch=`. Throws when `open` would refuse it. */
export async function pack(patch) {
  const json = new TextEncoder().encode(JSON.stringify(patch));
  if (json.length > MOST_TEXT) throw new Error("it is too long");
  read(JSON.stringify(patch));
  const stream = through(json, new CompressionStream("deflate-raw"));
  const bytes = new Uint8Array(await new Response(stream).arrayBuffer());
  const text = Array.from(bytes, (b) => String.fromCharCode(b)).join("");
  return btoa(text).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
}

/** The patch of a link. Throws when it holds none. */
export async function open(packed) {
  const bytes = Uint8Array.from(atob(packed.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
  const reader = through(bytes, new DecompressionStream("deflate-raw")).getReader();
  const decoder = new TextDecoder();
  let text = "";
  // A short link can unpack to a great deal.
  for (let size = 0; ; ) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MOST_TEXT) {
      reader.cancel();
      throw new Error("it is too long");
    }
    text += decoder.decode(value, { stream: true });
  }
  return read(text + decoder.decode());
}
