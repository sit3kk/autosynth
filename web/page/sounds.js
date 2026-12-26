// The sounds that the reader saved. They stay in this browser.
const key = "autosynth.sounds";
const fields = (v) => [v?.text, v?.name, v?.about].every((x) => typeof x === "string");

/** What is stored, newest first, without entries that cannot be opened. */
export function saved() {
  try {
    return JSON.parse(localStorage.getItem(key)).filter((s) => {
      try {
        return typeof s.id === "string" && fields(s) && fields(s.original) && Boolean(JSON.parse(s.text)?.instrument);
      } catch {
        return false;
      }
    });
  } catch {
    return []; // Nothing is stored, or storage is disabled.
  }
}

/** Stores a sound in place of the one with its id. Throws when there is no room. */
export function keep(sound) {
  const list = saved(); // Read again: another tab may have saved one.
  const at = list.findIndex((s) => s.id === sound.id);
  if (at < 0) list.unshift(sound);
  else list[at] = sound;
  localStorage.setItem(key, JSON.stringify(list));
}

export function forget(id) {
  localStorage.setItem(key, JSON.stringify(saved().filter((s) => s.id !== id)));
}
