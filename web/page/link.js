// A patch in a link: compact JSON, deflated, in base64 for addresses. It stands
// after the #, which a browser does not send to the server.
// The page writes the patch out with indents, which can make it many times as
// long. The largest preset has about 110 KB and a depth of 8.
const MOST_TEXT = 1 << 18;
const MOST_DEPTH = 16;

const through = (bytes, stream) => new Blob([bytes]).stream().pipeThrough(stream);

const deeper = (v, than) =>
  v !== null && typeof v === "object" && (than === 0 || Object.values(v).some((x) => deeper(x, than - 1)));

/** Throws when it is no patch, or one that the page could choke on. */
export function check(patch) {
  if (patch === null || typeof patch !== "object" || Array.isArray(patch)) throw new Error("it is not a patch");
  if (deeper(patch, MOST_DEPTH)) throw new Error("it is nested too deep");
  return patch;
}

/** The part of a link after `#patch=`. Throws when `open` would refuse it. */
export async function pack(patch) {
  const json = new TextEncoder().encode(JSON.stringify(check(patch)));
  if (json.length > MOST_TEXT) throw new Error("it is too long");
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
  return check(JSON.parse(text + decoder.decode()));
}
