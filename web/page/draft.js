const key = "autosynth.preset-draft";

export function matches(a, b) {
  return a.text === b.text && a.name === b.name && a.about === b.about;
}

/** Read the fields directly, even before an edit loses focus or renders.
    `spare` gives a sound without edits that is held nowhere else, if there is one. */
export function edits(current, original = () => undefined, spare = () => undefined) {
  let saved = current();
  let timer;
  let stored;

  const dirty = (draft) => !saved || !matches(draft, saved);

  function drop() {
    clearTimeout(timer);
    if (!stored) return;
    try {
      // A different tab may have written a newer draft.
      if (localStorage.getItem(key) === stored) localStorage.removeItem(key);
      stored = undefined;
    } catch {
      // Storage may be disabled.
    }
  }

  /** Check the stored fields. The patch itself can be unfinished text. */
  function recover() {
    let draft;
    try {
      stored = localStorage.getItem(key);
      draft = JSON.parse(stored);
    } catch {
      return;
    }
    const fields = (v) => [v?.text, v?.name, v?.about].every((x) => typeof x === "string");
    if (!fields(draft)) return;
    if (!fields(draft.original)) {
      const { name, about, text } = draft;
      draft.original = { name, about, text };
    }
    if (!confirm("Restore your unsaved sound? Cancel discards the draft and opens the page as requested.")) {
      return drop();
    }
    saved = undefined;
    return draft;
  }

  function checkpoint() {
    saved = current();
    flush();
  }

  /** Counts what is there as not saved, whatever it equals. */
  function suspect() {
    saved = undefined;
    flush();
  }

  function flush(draft = current()) {
    clearTimeout(timer);
    const kept = dirty(draft) ? { ...draft, original: original() } : spare();
    if (!kept) return drop();
    try {
      const text = JSON.stringify(kept);
      if (text === stored) return;
      localStorage.setItem(key, text);
      stored = text;
    } catch {
      // A full or private store must not interfere with editing.
    }
  }

  function changed() {
    clearTimeout(timer);
    timer = setTimeout(flush, 300);
  }

  function leave() {
    return !dirty(current()) || confirm("Discard changes to this sound?");
  }

  function beforeUnload(event) {
    const draft = current();
    flush(draft);
    if (!dirty(draft) && !spare()) return;
    event.preventDefault();
    event.returnValue = true;
  }

  return { recover, checkpoint, suspect, changed, leave, beforeUnload, unsaved: () => dirty(current()) };
}
