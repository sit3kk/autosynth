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
