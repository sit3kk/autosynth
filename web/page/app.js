import { agent } from "./agent.js";
import { builder, targetName } from "./builder.js";
import { creator } from "./create.js";
import { edits, matches } from "./draft.js";
import { presetFile, unpack } from "./preset.js";
import { MOST_TEXT, Replaced, modules, presets, render, save, showIssues } from "./engine.js";
import { open, pack } from "./link.js";
import { Player } from "./player.js";
import { bars, peaks, spectrum } from "./wave.js";
import { seek } from "./seek.js";
import { adopt, customize, recall, remember, shapes } from "./shape.js";
import { forget, keep, saved } from "./sounds.js";
import { examples } from "./track.js";

const tracks = [
  {
    name: "Breathtaking space",
    about: "A low pulse and far bells grow into drums, strings and a choir.",
    seconds: (136 * 60) / 116,
    // How loud it is from start to end. A test compares it and says what to put here.
    shape: "111111111112222222222222233333333333333433444444455666776679999cedgb11efgmgdhgdocgkedlehegdndfjccldfjckqggcdlighdemgfb4577899ac22kinsjookitprkktukmjkosjmorytjooozwxypmrnmlnjjijgfgedbb86666666765422211",
    file: "track.json",
  },
];

const $ = (id) => document.getElementById(id);
const player = new Player();
const still = matchMedia("(prefers-reduced-motion: reduce)");
let all = [];
let builtin = new Set(); // The ids of the presets that come with the page.
let chosen;
const CUSTOM = "custom";
let showBuilder;
let exampleList;
let pasted; // What checks the sounds in a pasted text.
let sound; // {buffer, wav, seconds}
let newPreset = false;
let wanted = false; // It is to play once there is a sound.
let held = 0; // Where it was paused, in seconds.
let drag; // Where the pointer holds the playhead.
const SHARED = "shared"; // The id of the patch that a link brought.
const MOST_MACROS = 16; // Over that the engine refuses the patch.

const current = () => ({
  text: $("patch").value,
  name: $("instrument-name").value,
  about: $("description").value,
});

/** A sound from New synth, a file or a chat that is nowhere else yet. */
const loose = () => all.find((p) => p.id === CUSTOM && p.loose);
/** What Reset goes back to. */
const opened = ({ original, patch, about }) => original ?? { name: instrumentName(patch), about, text: pretty(patch) };

const { recover, checkpoint, suspect, changed, leave, beforeUnload, unsaved } = edits(
  current,
  () => ({ ...original, loose: chosen === CUSTOM && Boolean(loose()) }),
  () => {
    const source = loose();
    return source && { ...opened(source), original: { ...opened(source), loose: true } };
  },
);
addEventListener("beforeunload", beforeUnload);

/** Whether another sound may take the place of what is not saved. */
function replace() {
  const lost = loose();
  if (lost?.id !== chosen && !leave()) return false;
  return !lost || confirm(`“${lost.id === chosen ? $("name").textContent : titled(CUSTOM)}” is not saved. Replace it?`);
}

let original = current(); // Saving a variation does not change what Reset restores.
let past = []; // What Undo goes back to, the newest last.
let last; // The state after the last finished change.
let gesture; // The slider that is held, so that a drag is one step of Undo.
const MOST_STEPS = 50;

const SAVED = "Saved in My sounds";

function identify() {
  $("downloaded").textContent = $("json-copied").textContent = "";
  const fields = current();
  $("name").textContent = fields.name || "Untitled";
  if (unsaved() || chosen !== CUSTOM) tell();
  $("edited").hidden = !(chosen === CUSTOM && loose()) && !unsaved();
  if (!$("edited").hidden && $("status").textContent === SAVED) $("status").textContent = "Ready";
  $("reset").disabled = matches(fields, original);
  $("undo").disabled = !past.length && (!last || matches(fields, last));
}

const snapshot = () => ({ ...current(), shape: remember() });

/** Ends a change: from here on, Undo goes back to before it. */
function record() {
  if (gesture) return;
  const now = snapshot();
  if (last && !matches(now, last)) past = [...past, last].slice(-MOST_STEPS);
  last = now;
  identify();
}

/** Puts a former state in the editor. */
function put({ text, name, about, shape }) {
  typed = false;
  $("patch").value = text;
  $("instrument-name").value = name;
  $("description").value = about;
  describe(about);
  const patch = read();
  if (shape) recall(shape);
  else adopt(patch, true);
  showSliders(patch);
  $("changed").hidden = true;
  lock(true); // Until it renders.
  changed();
  $("copied").textContent = "";
}

const describe = (about) => ($("about").textContent = about.replaceAll("`", "").replace(/^./, (c) => c.toUpperCase()));
const lock = (on) => ($("builder").inert = $("identity").inert = $("rename").disabled = on);

/** JSON with what is short on one line. */
function pretty(v, indent = "") {
  const flat = JSON.stringify(v, null, 1).replace(/\n\s*/g, " ");
  if (v === null || typeof v !== "object" || indent.length + flat.length < 84) return flat;
  const deeper = `${indent}  `;
  const list = Array.isArray(v);
  const lines = Object.entries(v).map(
    ([k, x]) => deeper + (list ? "" : `${JSON.stringify(k)}: `) + pretty(x, deeper),
  );
  return `${list ? "[" : "{"}\n${lines.join(",\n")}\n${indent}${list ? "]" : "}"}`;
}

/** The patch in the editor, or nothing when it is not JSON. */
function read() {
  try {
    return JSON.parse($("patch").value);
  } catch {
    return undefined;
  }
}

/** Changes the text by way of the patch. */
function edit(change, rename = false) {
  typed = false;
  const patch = read();
  if (!patch) return;
  try {
    change(patch);
  } catch {
    return ($("status").textContent = "The patch has nothing there that a slider can change.");
  }
  const { scrollTop, scrollLeft } = $("patch");
  const before = $("patch").value;
  $("patch").value = pretty(patch);
  identify();
  changed();
  $("file-error").textContent = "";
  if (!rename) {
    unvalidated();
    showSliders(patch);
  }
  Object.assign($("patch"), { scrollTop, scrollLeft });
  point(before);
  $("copied").textContent = "";
}

/** Lights the line of the text that a control has just changed. */
function point(before) {
  const area = $("patch");
  const lines = area.value.split("\n");
  const old = before.split("\n");
  // From the end: a new line counts as the change, not all that it moved.
  let row = lines.length - 1;
  for (let i = old.length - 1; row >= 0 && lines[row] === old[i]; i--) row--;
  if (row < 0) return;
  const high = area.scrollHeight / lines.length;
  const at = row * high;
  if (at < area.scrollTop || at > area.scrollTop + area.clientHeight - 2 * high) {
    area.scrollTop = Math.max(0, at - area.clientHeight / 2);
  }
  $("changed").style.setProperty("--row", row);
  $("changed").hidden = false;
  follows();
}
const follows = () => $("changed").style.setProperty("--scroll", $("patch").scrollTop);

const list = (x) => (Array.isArray(x) ? x : []);
const number = (x) => (typeof x === "number" ? x : 0);
const lane = (name) => (l) => l?.target === `macro.${name}`;
let shown; // The macros that have sliders.

/** A macro as a slider. Moving one that the phrase moves takes it over. */
const macro = ({ name, help, maps }) => ({
  name,
  help: typeof help === "string" ? help : "",
  min: 0,
  max: 1,
  step: "any",
  digits: 3,
  text: String,
  hint(p) {
    const lanes = list(p.performance?.automation);
    const targets = list(maps).map((m) => m?.to).filter((to) => typeof to === "string");
    const active = targets.filter((to) => !lanes.some((l) => l?.target === to));
    if (!active.length) return { disabled: true, note: "Overridden by automation." };
    const takeover = lanes.some(lane(name)) ? "Automated · moving overrides this." : "";
    const which = active.length < targets.length ? "Only " : targets.length > 1 ? "Changes " : "";
    const words = [...new Set(active.map((to) => targetName(p, to)))].join(", ");
    return { note: [takeover, which && which + words].filter(Boolean).join(" ") };
  },
  get: (p) => number(p.performance?.macros?.[name] ?? list(p.instrument.macros).find((m) => m.name === name).default),
  set: ({ performance }, x) => {
    performance.macros = { ...performance.macros, [name]: x };
    if (performance.automation) performance.automation = performance.automation.filter((l) => !lane(name)(l));
  },
});

/** Sets the sliders to what the patch says. */
function showSliders(patch) {
  const named = list(patch?.instrument?.macros).filter((m) => typeof m?.name === "string").slice(0, MOST_MACROS);
  const key = JSON.stringify(named);
  if (key !== shown) {
    shown = key;
    $("macros").replaceChildren(...named.map((m) => slider(macro(m))));
    $("no-macros").hidden = named.length !== 0;
    if (patch?.instrument) $("extra").open = !named.length; // There is always something to move.
  }
  for (const row of document.querySelectorAll(".slider")) row.show(patch);
}

let next = 0;

function slider(of) {
  const { name, help, step, text, get, set, hint, reset } = of;
  const row = Object.assign(document.createElement("div"), { className: "slider" });
  const id = `slider-${next++}`;
  const label = Object.assign(document.createElement("label"), { htmlFor: id, textContent: name });
  const value = Object.assign(document.createElement("output"), { htmlFor: id });
  value.setAttribute("aria-live", "off");
  const input = Object.assign(document.createElement("input"), { id, type: "range", step });
  const about = Object.assign(document.createElement("p"), { id: `${id}-help`, textContent: help });
  input.setAttribute("aria-describedby", about.id);
  const say = (words) => {
    const { min, max } = of;
    value.textContent = words;
    input.setAttribute("aria-valuetext", words);
    // The part of its line that is lit: from the middle, where there is one.
    const at = (input.value - min) / (max - min);
    const zero = min < 0 ? 0.5 : 0;
    input.style.setProperty("--from", Math.min(at, zero));
    input.style.setProperty("--to", Math.max(at, zero));
  };
  const simple = reset && Object.assign(document.createElement("button"), {
    type: "button", textContent: "Reset " + name, hidden: true, onclick: () => change(reset),
  });
  row.show = (patch) => {
    if (simple) simple.hidden = true;
    if (!patch?.instrument || !patch.performance) {
      input.disabled = true;
      return;
    }
    try {
      const clash = reset && list(patch.instrument.macros).some((m) => m?.name === name);
      label.textContent = clash ? "Extra " + name.toLowerCase() : name;
      const { note, disabled } = hint?.(patch) ?? {};
      about.textContent = [help, note].filter(Boolean).join(" · ");
      Object.assign(input, { min: of.min, max: of.max });
      const x = get(patch);
      if (x === null) {
        input.disabled = true;
        say("Custom");
        simple.hidden = false;
        return;
      }
      input.value = x;
      say(text(x));
      input.disabled = Boolean(disabled);
    } catch {
      input.disabled = true; // The text holds no such patch.
    }
  };
  input.oninput = () => {
    if (input.disabled) return;
    gesture = input;
    // Keep imported fractions exact and round only deliberate movements.
    const x = Number(Number(input.value).toFixed(of.digits ?? 2));
    edit((patch) => {
      patch.performance ??= {};
      set(patch, x);
    });
    clearTimeout(soon);
    soon = setTimeout(update, 400);
  };
  // The keys let go of a slider at every step. A drag that ends where it
  // began brings no change event, so the pointer counts as well.
  input.onchange = () => {
    gesture = undefined;
    clearTimeout(soon);
    soon = setTimeout(update, 200);
  };
  input.onpointerup = input.onpointercancel = input.onblur = () => gesture === input && input.onchange();
  row.append(label, value, input, about);
  if (simple) row.append(simple);
  return row;
}

let clock;
let soon; // A render that waits for the sliders to rest.

function validated(ready) {
  for (const id of ["keep", "export", "wav", "link"]) $(id).disabled = !ready;
  showPlaying();
}

function unvalidated() {
  validated(false);
  $("status").textContent = "Updating…";
}

function busy(on) {
  clearInterval(clock);
  $("clock").textContent = "";
  $("wav").disabled = on || !sound || $("export").disabled;
  $("play").disabled = !on && !sound;
  if (!on) return;
  const start = performance.now();
  $("status").textContent = "Rendering";
  clock = setInterval(() => {
    $("clock").textContent = `${((performance.now() - start) / 1000).toFixed(1)} s`;
  }, 100);
}

let typed = false; // The last change was made in the JSON.
let working; // The render of the editor, until it ends. One that a file took over stays here.

/** Renders the text. `wrong` is what to say of the link that led here. */
async function update(wrong, rendered) {
  clearTimeout(soon);
  soon = undefined;
  const patch = read();
  record();
  validated(false);
  busy(true);
  for (const id of ["refusal", "json-error"]) $(id).replaceChildren();
  $("link-error").textContent = wrong ?? "";
  const text = $("patch").value;
  const mine = (working = {});
  const ended = () => working === mine && (working = undefined);
  try {
    const x = rendered ?? (await render(text));
    ended();
    if ($("patch").value !== text) return busy(false);
    if (x.issues) return refused(patch === undefined ? "This is not valid JSON" : "Check these settings", x.issues);
    showBuilder(patch);
    lock(false);
    sound = { buffer: Player.buffer(x), wav: x.wav, seconds: x.seconds };
    validated(true);
    busy(false);
    const fact = (id, v, unit, none) => ($(id).textContent = v === null ? none : `${v.toFixed(1)} ${unit}`);
    fact("length", x.seconds, "s");
    fact("loudness", x.loudness_lufs, "LUFS", "–");
    fact("peak", x.peak_dbfs, "dBFS", "silent");
    $("status").textContent = "Ready";
    $("notices").replaceChildren(
      ...x.notices.map((n) => Object.assign(document.createElement("li"), { textContent: n })),
    );
    if (newPreset) $("loop").checked = x.loop;
    if (player.playing || wanted) play(newPreset ? 0 : here());
    newPreset = false;
    draw();
  } catch (e) {
    if (e instanceof Replaced) return;
    ended();
    if ($("patch").value !== text) return busy(false);
    refused(patch === undefined ? "This is not valid JSON" : e.message, patch === undefined ? [{ path: "JSON", problem: e.message }] : []);
  }
}

function refused(title, issues) {
  if (!sound) for (const id of ["length", "loudness", "peak"]) $(id).textContent = "–";
  wanted = false;
  busy(false);
  $("status").textContent = "Error";
  $("notices").replaceChildren();
  // The reason stands where the mistake was made.
  showIssues($(typed ? "json-error" : "refusal"), title, issues);
  showPlaying();
}

/** Where it plays or is paused. */
const here = () => (player.playing ? player.at : held);

function pause() {
  held = here();
  wanted = false;
  player.stop();
  showPlaying();
}

function play(at = held) {
  wanted = false;
  dispatchEvent(new CustomEvent("sounds", { detail: "preset" }));
  held = 0;
  player.play(sound.buffer, { loop: $("loop").checked, at: at < sound.seconds ? at : 0 });
  showPlaying();
  cancelAnimationFrame(frame);
  clearTimeout(tick);
  move();
}

function showPlaying() {
  const on = player.playing || wanted;
  const last = sound && $("export").disabled;
  $("last").hidden = !last;
  $("play").setAttribute("aria-label", (on ? "Pause" : "Play") + (last ? " last successful render" : ""));
  $("play").querySelector("use").setAttribute("href", on ? "#i-pause" : "#i-play");
  showHead();
  mark();
}

function showHead() {
  const at = drag ?? here();
  $("head").hidden = !sound || !(player.playing || at);
  if (sound) tellPosition(at);
  if (sound) $("head").style.left = `${100 * Math.min(1, (still.matches && drag === undefined ? Math.floor(at) : at) / sound.seconds)}%`;
}

let frame;
let tick;

function move() {
  if (!player.playing) return;
  showHead();
  if (still.matches) tick = setTimeout(move, 1000);
  else frame = requestAnimationFrame(move);
}

/** The peaks of the sound over its time, in bars. Without a sound the last one stays, dimmed. */
function draw() {
  const canvas = $("wave");
  for (const x of [canvas, $("facts")]) x.classList.toggle("old", !sound);
  $("seek").setAttribute("aria-disabled", !sound);
  showHead();
  if (!sound || !canvas.clientWidth) return;
  bars(canvas, peaks(sound.buffer, canvas.clientWidth), ...spectrum);
}

/** With a capital, for a text that stands alone. */
const capital = (text) => text[0].toUpperCase() + text.slice(1);

function choose(wrong, rendered, draft) {
  typed = false;
  $("copied").textContent = "";
  const source = all.find((p) => p.id === chosen);
  const { patch } = source;
  original = opened(source);
  $("intro").hidden = true;
  tell();
  deletable(!builtin.has(chosen));
  const fields = draft ?? source.saved ?? original;
  $("description").value = fields.about;
  $("instrument-name").value = fields.name;
  $("patch").value = fields.text;
  $("patch").scrollTop = 0;
  $("changed").hidden = true;
  pasted?.clear();
  describe(fields.about);
  $("file-error").textContent = "";
  // Built-in presets and checked files are ready before the sound renders.
  const check = Boolean(source.original || draft) || chosen === SHARED;
  showBuilder(check ? null : patch, true);
  lock(check);
  $("keep").disabled = $("export").disabled = true;
  if (!draft) checkpoint();
  const loadedPatch = read();
  adopt(loadedPatch, true);
  showSliders(loadedPatch);
  gesture = undefined;
  past = [];
  last = snapshot();
  identify();
  newPreset = true;
  // What is there belongs to the preset before.
  wanted ||= player.playing;
  player.stop();
  sound = undefined;
  held = 0;
  browse();
  draw();
  showPlaying();
  for (const id of ["previous", "next", "new", "import"]) $(id).disabled = false;
  return update(wrong, rendered);
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

let loaded; // The address of what is in the editor.

function address(hash) {
  loaded = hash;
  $("synth-link").href = loaded || "#synth";
  // A file can finish opening while the example is visible.
  if (!$("synth").hidden) history.replaceState({ synth: true }, "", hash || location.pathname + location.search);
}

/** Puts a link to the patch on the clipboard. The address stays that of the open sound. */
async function copyLink() {
  $("copied").textContent = "";
  const before = location.hash;
  const text = $("patch").value;
  const id = chosen;
  const patch = read();
  let hash;
  if (patch === undefined) return ($("copied").textContent = "There is no link: the text is not JSON.");
  try {
    const preset = builtin.has(id) && same(patch, all.find((p) => p.id === id).patch);
    hash = preset ? `#preset=${id}` : `#patch=${await pack(patch)}`;
    if ($("patch").value !== text || location.hash !== before) return; // Another patch came meanwhile.
  } catch (e) {
    return ($("copied").textContent = `There is no link: ${e.message}.`);
  }
  try {
    await navigator.clipboard.writeText(new URL(hash, location).href);
    $("copied").textContent = "Link copied.";
  } catch {
    address(hash);
    $("copied").textContent = "The link is in the address bar.";
  }
}

/** Chooses what the address names, or `acid`. */
async function follow() {
  const { hash } = location;
  const [, kind, value] = hash.match(/^#(preset|patch|mine)=(.*)$/) ?? [];
  let id = "acid";
  let wrong;
  let patch;
  if (kind === "preset") {
    if (builtin.has(value)) id = value;
    else wrong = "The link names a preset that is not here.";
  } else if (kind === "mine") {
    if (all.some((p) => p.hash === hash && p.saved)) id = MINE + value;
    else wrong = "That sound is not saved in this browser.";
  } else if (kind === "patch") {
    try {
      patch = await open(value);
    } catch {
      wrong = "The link holds no patch that can be opened.";
    }
    if (location.hash !== hash) return; // Another choice came meanwhile.
  }
  if (!leave()) return address(loaded);
  if (patch) return shared(patch, hash);
  chosen = id;
  address(hash);
  await choose(wrong);
}

function shared(patch, hash) {
  all = [{ id: SHARED, kind: "link", about: "From a shared link.", patch, hash }, ...all.filter((p) => p.id !== SHARED)];
  chosen = SHARED;
  address(hash);
  return choose();
}

/** Starts what is chosen from its beginning, with the address that belongs to it. */
function anew() {
  const { id, hash } = all.find((p) => p.id === chosen);
  address(hash ?? `#preset=${id}`);
  choose();
}

function step(by) {
  if (!leave()) return;
  const at = all.findIndex((p) => p.id === chosen);
  chosen = all[(at + by + all.length) % all.length].id;
  anew();
}

function titled(id) {
  if (id === CUSTOM) {
    const source = all.find((p) => p.id === id);
    return (source.original?.name ?? instrumentName(source.patch)) || "Untitled";
  }
  if (builtin.has(id)) return capital(id.replaceAll("_", " "));
  return instrumentName(all.find((p) => p.id === id).patch) || (id === SHARED ? "From the link" : "Untitled");
}

/** The kinds with the ids of each, in the order of the presets. */
function kinds() {
  const of = {};
  for (const { id, kind } of all) (of[capital(kind)] ??= []).push(id);
  return Object.entries(of);
}

/** Fills the list of presets with one kind, or with that of the chosen one. */
function browse(kind) {
  const presets = $("presets");
  const focused = presets.contains(document.activeElement);
  const keyboard = focused && document.activeElement.matches(":focus-visible");
  const every = kinds();
  const [name, ids] = every.find(([k, x]) => (kind ? k === kind : x.includes(chosen)));
  const button = (textContent, onclick) => Object.assign(document.createElement("button"), { type: "button", textContent, onclick });
  $("preset-count").textContent = ids.length;
  $("kind").textContent = name;
  $("groups").replaceChildren(
    ...every.map(([k]) => {
      const b = button(k, () => {
        browse(k);
        $("groups").querySelector("[aria-pressed=true]").focus();
      });
      b.setAttribute("aria-pressed", k === name);
      b.tabIndex = k === name ? 0 : -1; // The arrow keys reach the others.
      return b;
    }),
  );
  presets.replaceChildren(
    ...ids.map((id) => {
      const b = button(titled(id), () => hear(id));
      b.dataset.id = id;
      return b;
    }),
  );
  mark();
  const selected = revealPreset();
  if (focused) selected?.focus({ preventScroll: true });
  // A longer description above the list can push the focused row off screen.
  if (keyboard) selected?.scrollIntoView({ block: "nearest" });
}

function revealPreset() {
  const presets = $("presets");
  const selected = presets.querySelector("[aria-current=true]");
  presets.scrollTop = selected ? selected.offsetTop - (presets.clientHeight - selected.offsetHeight) / 2 : 0;
  return selected;
}

/** Shows in the list what is chosen, and whether it plays. */
function mark() {
  const listed = [...$("presets").children];
  const entry = listed.find((b) => b.dataset.id === chosen) ?? listed[0];
  for (const b of $("presets").children) {
    const on = b.dataset.id === chosen;
    b.setAttribute("aria-current", on);
    b.tabIndex = b === entry ? 0 : -1;
    const plays = on && (player.playing || wanted);
    b.classList.toggle("on", plays);
    b.setAttribute("aria-label", b.textContent + (plays ? ", playing" : ""));
  }
}

/** Load and play the preset, including a fresh copy of the current one. */
function hear(id) {
  if (!leave()) return;
  chosen = id;
  player.wake();
  wanted = true;
  anew();
}

function change(set, nodeId) {
  if (nodeId) customize(nodeId);
  edit(set);
  clearTimeout(soon);
  soon = setTimeout(update, 160);
}

function instrumentName(patch) {
  return typeof patch?.instrument?.name === "string" ? patch.instrument.name : "";
}

function filename() {
  const name = $("instrument-name").value;
  return name.trim().toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "_") || "untitled";
}

function local(source, rendered, draft) {
  // A draft can also hold changes to a preset, which is not lost without them.
  all = [{ ...source, id: CUSTOM, kind: "not saved", hash: "", loose: !draft || Boolean(draft.original.loose) }, ...all.filter((p) => p.id !== CUSTOM)];
  chosen = CUSTOM;
  address("");
  return choose(undefined, rendered, draft);
}

function formattedPatch(source) {
  const formatted = pretty(source.patch);
  if (new TextEncoder().encode(formatted).length > MOST_TEXT) throw new Error("The formatted patch exceeds 1 MiB.");
  return formatted;
}

let back; // The way back from a sound that was pasted.

/** Says what a paste opened, with a way back. Without a name, takes that away. */
function tell(name) {
  $("back").hidden = !name;
  $("opened-name").textContent = name ? `Opened “${name}”.` : "";
  $("back").setAttribute("aria-label", `Undo opening “${name}”`);
}

/** Opens a file, a sound that New synth made or one that was pasted.
    `latest` says whether nothing took the place of that paste. */
async function start(file, made, latest) {
  const before = current();
  const unchanged = () => matches(current(), before);
  if (!made && !replace()) return; // New synth has asked.
  let status;
  let rendering = false;
  const fail = (issues) => {
    showIssues($("file-error"), made ? "Could not create this sound" : "Could not open this file", issues);
    if (!rendering) return;
    busy(false);
    $("status").textContent = status;
    if (working) update(); // This one took its place.
  };
  $("file-error").textContent = "";
  try {
    if (file?.size > MOST_TEXT) throw new Error("Choose a JSON file up to 1 MiB.");
    const source = made ?? unpack(await file.text());
    const formatted = formattedPatch(source);
    if (!unchanged()) return;
    status = $("status").textContent;
    if (soon) { // The text waits until this one is refused.
      clearTimeout(soon);
      soon = undefined;
      working ??= {};
    }
    busy(rendering = true);
    const result = await render(formatted);
    busy(false);
    if (!unchanged()) {
      $("file-error").textContent = "The file was not opened because the patch changed.";
      $("status").textContent = $("export").disabled ? "Unapplied" : "Ready";
      return;
    }
    if (latest && !latest()) {
      $("status").textContent = status;
      if (working) update(); // This one took its place.
      return;
    }
    if (result.issues) return fail(result.issues);
    working = undefined;
    if (made || latest) wanted = true; // It is heard at once, like a preset.
    record();
    back = { all, chosen, past, hash: loaded, draft: before, clean: !unsaved() };
    await local(source, result);
    $("intro").hidden = !made;
    if (latest) {
      for (const id of ["agent", "paster"]) if ($(id).open) $(id).close();
      tell($("name").textContent);
    }
    if ($("synth").hidden) return;
    $(latest ? "opened" : "save-bar").scrollIntoView({ block: "nearest" });
    $("play").focus({ preventScroll: true });
  } catch (e) {
    if (!(e instanceof Replaced)) fail([{ path: file?.name ?? "JSON", problem: e.message }]);
  }
}

$("back").onclick = () => {
  ({ all, chosen } = back);
  wanted = false;
  pause();
  address(back.hash);
  choose(undefined, undefined, back.draft);
  past = back.past;
  if (back.clean) checkpoint();
  else suspect(); // The draft in the browser is still of the sound that leaves.
  identify();
  $("play").focus({ preventScroll: true });
};

creator((made) => {
  player.wake();
  return start(undefined, made);
}, replace);
$("edit-notes").onclick = () => {
  $("patch").focus();
};
$("show-modules").onclick = () => {
  $("studio").open = true;
  $("nodes").querySelector("[aria-pressed=true]")?.focus();
};
$("import").onclick = () => $("file").click();
$("file").onchange = () => {
  const [file] = $("file").files;
  $("file").value = "";
  if (file) start(file);
};
$("instrument-name").oninput = () => {
  const name = $("instrument-name").value;
  edit((p) => (p.instrument.name = name), true);
};
$("instrument-name").onchange = () => {
  const input = $("instrument-name");
  if (input.value !== input.value.trim()) {
    input.value = input.value.trim();
    input.oninput();
  }
  record();
  if ($("export").disabled) update();
};
$("description").onchange = record;
$("description").oninput = () => {
  describe($("description").value);
  identify();
  changed();
};
$("export").onclick = () => {
  const file = presetFile(read(), $("description").value);
  const text = pretty(file) + "\n";
  if (new TextEncoder().encode(text).length > MOST_TEXT) {
    showIssues($("json-error"), "The file would exceed 1 MiB. Shorten the description or the JSON.");
    return;
  }
  $("json-error").replaceChildren();
  save(`${filename()}.json`, text, "application/json");
  if (chosen === CUSTOM) all.find((p) => p.id === CUSTOM).loose = false;
  checkpoint();
  identify();
  $("downloaded").textContent = `Downloaded ${filename()}.json`;
};

const MINE = "mine-";

/** A saved sound as an entry of the list. */
const mine = ({ id, original, ...fields }) => ({
  id: MINE + id,
  kind: "my sounds",
  hash: `#mine=${id}`,
  about: fields.about,
  patch: JSON.parse(fields.text),
  saved: fields,
  original: { ...original, mine: MINE + id }, // A draft finds its sound by this.
});

$("keep").onclick = () => {
  record();
  const source = all.find((p) => p.id === chosen);
  const id = source.saved ? chosen.slice(MINE.length) : Date.now().toString(36);
  const taken = all.filter((p) => p.saved && p.id !== MINE + id).map((p) => titled(p.id));
  const field = $("instrument-name");
  const wish = field.value.trim() || "Untitled";
  let name = wish;
  for (let n = 2; taken.includes(name); n++) name = `${wish.slice(0, 58)} ${n}`;
  if (name !== field.value) {
    field.value = name;
    edit((p) => (p.instrument.name = name), true);
    record();
  }
  const { text, about } = original;
  const sound = { id, ...current(), original: { name: original.name, about, text } };
  try {
    keep(sound);
  } catch {
    $("link-error").textContent = "This browser has no room to save the sound. Use Download JSON instead.";
    return;
  }
  const entry = mine(sound);
  // A sound from a file, a chat or a link moves to My sounds; a preset stays.
  if (source.saved) all = all.map((p) => (p === source ? entry : p));
  else all = [entry, ...all.filter((p) => p !== source || builtin.has(p.id))];
  chosen = entry.id;
  original = entry.original;
  checkpoint();
  address(entry.hash);
  identify();
  browse();
  deletable(true);
  $("link-error").textContent = "";
  $("status").textContent = SAVED;
};
const deletable = (yes) => ($("delete").hidden = !yes);

$("rename").onclick = () => {
  const open = $("identity").hidden;
  $("identity").hidden = !open;
  $("rename").setAttribute("aria-expanded", open);
  if (!open) return;
  $("instrument-name").focus();
  $("instrument-name").select();
};

$("delete").onclick = () => {
  if (!confirm(`Delete “${$("name").textContent}”? This cannot be undone.`)) return;
  try {
    if (chosen.startsWith(MINE)) forget(chosen.slice(MINE.length));
  } catch {
    $("link-error").textContent = "This browser did not let the page delete the sound.";
    return;
  }
  all = all.filter((p) => p.id !== chosen);
  chosen = all.find((p) => builtin.has(p.id)).id;
  $("play").focus({ preventScroll: true }); // The button goes away.
  anew();
};

player.onend = showPlaying;
player.onbreak = () => player.playing && pause();
addEventListener("sounds", (e) => e.detail !== "preset" && pause());
const tellPosition = seek($("seek"), {
  length: () => sound?.seconds ?? 0,
  at: here,
  go: (at) => sound && play(Math.min(at, sound.seconds - 0.05)),
  show: (at) => {
    drag = at;
    if (sound) showHead();
  },
});
$("previous").onclick = () => step(-1);
$("next").onclick = () => step(1);
function moveFocus(e) {
  if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
  e.preventDefault();
  const buttons = [...e.target.parentElement.children];
  const { offsetTop, offsetLeft, offsetWidth } = e.target;
  const rows = [...new Set(buttons.map((b) => b.offsetTop))];
  const step = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : -1;
  const next = (list, x) => list[(list.indexOf(x) + step + list.length) % list.length];
  const row = (top) => buttons.filter((b) => b.offsetTop === top);
  if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
    next(row(offsetTop), e.target).focus();
  } else {
    const distance = (b) => Math.abs(b.offsetLeft + b.offsetWidth / 2 - offsetLeft - offsetWidth / 2);
    row(next(rows, offsetTop)).sort((a, b) => distance(a) - distance(b))[0].focus();
  }
}
$("browse").onclick = () => {
  const button = $("browse");
  const open = button.getAttribute("aria-expanded") !== "true";
  button.setAttribute("aria-expanded", open);
  if (open) revealPreset();
};
// A collapsed list can also become a sidebar without a click.
let presetsVisible = false;
new ResizeObserver(([entry]) => {
  const visible = entry.contentRect.height > 0;
  if (visible && !presetsVisible) revealPreset();
  presetsVisible = visible;
}).observe($("presets"));
$("groups").onkeydown = $("presets").onkeydown = moveFocus;
$("undo").onclick = () => {
  gesture = undefined;
  const to = matches(current(), last) ? past.pop() : last;
  if (!to) return;
  put(to);
  last = to;
  update();
  if ($("undo").disabled) $("play").focus({ preventScroll: true });
};
$("reset").onclick = () => {
  gesture = undefined;
  record();
  put(original);
  // Nothing is lost by leaving what can be opened again as it was.
  if (!all.find((p) => p.id === chosen).saved) checkpoint();
  update(); // Undo takes it back, so it does not ask.
  $("undo").focus({ preventScroll: true });
};
$("patch").oninput = () => {
  typed = true;
  $("json-error").replaceChildren();
  changed();
  $("copied").textContent = "";
  lock(true);
  unvalidated();
  clearTimeout(soon);
  const patch = read();
  if (patch !== undefined) {
    $("instrument-name").value = instrumentName(patch);
    adopt(patch);
  }
  $("changed").hidden = true;
  // A text that is whole is heard once the typing rests. Another is given longer, then says what is wrong.
  soon = setTimeout(update, patch?.instrument ? 700 : 1500);
  if (patch) showSliders(patch);
  else for (const row of document.querySelectorAll(".slider")) row.show();
  identify();
};
// WebKit can leave only the first line in view when arriving by Tab.
$("patch").onfocus = () => {
  if (!$("patch").matches(":active")) $("patch").scrollIntoView({ block: "nearest" });
};
$("patch").onscroll = follows;
// A whole sound takes the place of the text. Anything less is an edit of it.
$("patch").onpaste = (e) => {
  const text = e.clipboardData.getData("text/plain");
  if (!text.includes('"instrument"')) return;
  e.preventDefault();
  player.wake();
  pasted?.take(text);
};
const typing = ({ tagName, type }) => tagName === "TEXTAREA"
  || (tagName === "INPUT" && !["range", "checkbox", "radio"].includes(type));
// The same anywhere on the page, but not in a field with text.
addEventListener("paste", (e) => {
  if (e.defaultPrevented || $("synth").hidden || $("create").open || typing(e.target)) return;
  $("patch").onpaste(e);
});
const files = (e) => chosen && !$("synth").hidden && !document.querySelector("dialog[open]") && e.dataTransfer?.types.includes("Files");
addEventListener("dragover", (e) => files(e) && e.preventDefault());
addEventListener("drop", (e) => {
  if (!files(e)) return;
  e.preventDefault();
  start(e.dataTransfer.files[0]);
});
$("copy-json").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("patch").value);
    $("json-copied").textContent = "Copied";
  } catch {
    $("patch").focus();
    $("patch").select();
    $("json-copied").textContent = "Copy the selected text";
  }
};
$("patch").onkeydown = (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    return update();
  }
};
$("play").onclick = () => {
  if (player.playing || wanted) {
    pause();
  } else if (sound) {
    play();
  } else {
    player.wake();
    wanted = true;
    showPlaying();
  }
};
$("loop").onchange = () => (player.loop = $("loop").checked);
$("wav").onclick = () => save(`${filename()}.wav`, sound.wav, "audio/wav");
$("link").onclick = copyLink;
$("copy-mcp").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("mcp-url").textContent);
    $("mcp-copied").textContent = "Copied";
  } catch {
    $("mcp-copied").textContent = "Select the URL and copy it manually.";
  }
};
new ResizeObserver(draw).observe($("wave"));

const views = [
  { id: "synth", link: "synth-link", title: "Synth" },
  { id: "track", link: "example-link", title: "Example" },
  { id: "mcp", link: "mcp-link", title: "MCP" },
];
let active;

function view() {
  const next = views.find(({ id }) => location.hash === "#" + id) ?? views[0];
  if (active === next) return;
  active = next;
  if (active.id !== "synth") {
    pause();
    pasted?.clear();
  }
  if (active.id !== "track") exampleList?.pause();
  // An open dialog would keep the new view out of reach.
  for (const id of ["create", "agent", "paster"]) if ($(id).open) $(id).close();
  for (const item of views) {
    $(item.id).hidden = item !== active;
    if (item === active) $(item.link).setAttribute("aria-current", "page");
    else $(item.link).removeAttribute("aria-current");
  }
  document.title = `${active.title} · autosynth`;
  if (active.id === "track") exampleList?.show();
  if (active.id === "mcp") $("mcp-copied").textContent = "";
  $(active.id).focus({ preventScroll: true });
}

function navigate() {
  view();
  if ($("synth").hidden || !showBuilder) return;
  if (!chosen) {
    const draft = recover();
    if (draft) {
      if (all.some((p) => p.saved && p.id === draft.original.mine)) {
        chosen = draft.original.mine;
        address(all.find((p) => p.id === chosen).hash);
        return choose(undefined, undefined, draft);
      }
      return local({ original: draft.original }, undefined, draft);
    }
  }
  // Back and Forward revisit the workspace, even if a later visit changed
  // its instrument. Only a fresh preset or patch link replaces the editor.
  if (chosen && (history.state?.synth || location.hash === loaded || !/^#(preset|patch|mine)=/.test(location.hash))) {
    return address(loaded);
  }
  return follow();
}

view();
window.onhashchange = () => navigate();
$("shape").append(...shapes.map(slider));
try {
  const list = await presets();
  builtin = new Set(list.map((p) => p.id));
  all = [...saved().map(mine), ...list];
  const catalog = new Map((await modules()).map((m) => [m.type, m]));
  showBuilder = builder(catalog, change, macro);
  pasted = agent(list, catalog, current, formattedPatch, start, () => player.wake());
  exampleList = examples($("examples"), tracks);
  if (location.hash === "#track") exampleList.show();
  await navigate();
} catch (e) {
  $("status").textContent = "Error";
  $("examples-error").textContent = "The engine did not load.";
  showIssues($("refusal"), e.message);
}
