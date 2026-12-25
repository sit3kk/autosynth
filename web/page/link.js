// A patch in a link: compact JSON, deflated, in base64 for addresses. It stands
// after the #, which a browser does not send to the server.
const MOST_TEXT = 1 << 20; // As in src/lib.rs.

const through = (bytes, stream) => new Blob([bytes]).stream().pipeThrough(stream);

export async function pack(patch) {
  const stream = through(JSON.stringify(patch), new CompressionStream("deflate-raw"));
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
      throw new Error("too long");
    }
    text += decoder.decode(value, { stream: true });
  }
  const patch = JSON.parse(text + decoder.decode());
  if (patch === null || typeof patch !== "object" || Array.isArray(patch)) throw new Error("not a patch");
  return patch;
}
