import { check } from "./link.js";

/** A file from presets/ or the page's patch editor. */
export function unpack(text) {
  const file = check(JSON.parse(text));
  if ("performance" in file) return { about: "", patch: file };
  const { about = "", instrument, example, ...other } = file;
  if (!instrument || !example || typeof about !== "string" || Object.keys(other).length) {
    throw new Error("Choose a preset with instrument and example, or a patch with instrument and performance.");
  }
  return { about, patch: { instrument, performance: example } };
}

/** Keep the knob positions when the instrument plays another phrase. */
export function presetFile(patch, about) {
  const { instrument, performance: example } = structuredClone(patch);
  for (const knob of instrument.macros ?? []) {
    if (Object.hasOwn(example.macros ?? {}, knob.name)) knob.default = example.macros[knob.name];
  }
  delete example.macros;
  return { about, instrument, example };
}

/** One VST3 component chunk. The plugin checks this JSON before loading it. */
export function vstPreset(text) {
  const encoder = new TextEncoder();
  const data = encoder.encode(text);
  const list = 48 + data.length;
  const bytes = new Uint8Array(list + 28);
  const view = new DataView(bytes.buffer);
  bytes.set(encoder.encode("VST3"));
  view.setUint32(4, 1, true);
  bytes.set(encoder.encode("C2B0300293604645B783195EE361E8A8"), 8);
  view.setBigUint64(40, BigInt(list), true);
  bytes.set(data, 48);
  bytes.set(encoder.encode("List"), list);
  view.setUint32(list + 4, 1, true);
  bytes.set(encoder.encode("Comp"), list + 8);
  view.setBigUint64(list + 12, 48n, true);
  view.setBigUint64(list + 20, BigInt(data.length), true);
  return bytes;
}
