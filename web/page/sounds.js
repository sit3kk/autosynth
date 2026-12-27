// The sounds that the reader saved. They stay in this browser.
const key = "autosynth.sounds";
const fields = (v) => [v?.text, v?.name, v?.about].every((x) => typeof x === "string");

function opens(s) {
  try {
    return typeof s.id === "string" && fields(s) && fields(s.original) && Boolean(JSON.parse(s.text)?.instrument);
  } catch {
    return false;
  }
}

/** All that is stored, with entries that this version cannot open. */
function stored() {
  const list = JSON.parse(localStorage.getItem(key) ?? "[]");
  if (!Array.isArray(list)) throw new Error("not a list");
  return list;
}

/** What is stored, newest first, without entries that cannot be opened. */
export function saved() {
  try {
    return stored().filter(opens);
  } catch {
    return []; // Storage is disabled, or its text is broken.
  }
}

/** The list to write back. Text that is no list is put aside, not lost. */
function list() {
  try {
    return stored();
  } catch {
    const text = localStorage.getItem(key);
    if (text) localStorage.setItem(key + ".broken", text);
    return [];
  }
}

/** Stores a sound in place of the one with its id. Throws when there is no room. */
export function keep(sound) {
  const all = list(); // Read again: another tab may have saved one.
  const at = all.findIndex((s) => s?.id === sound.id);
  if (at < 0) all.unshift(sound);
  else all[at] = sound;
  localStorage.setItem(key, JSON.stringify(all));
}

export function forget(id) {
  localStorage.setItem(key, JSON.stringify(list().filter((s) => s?.id !== id)));
}
