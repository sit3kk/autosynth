import { agent } from "./agent.js";
import { builder } from "./builder.js";
import { edits, matches } from "./draft.js";
import { presetFile, starter, unpack } from "./preset.js";
import { MOST_TEXT, Replaced, modules, presets, render, save, showIssues } from "./engine.js";
import { open, pack } from "./link.js";
import { Player } from "./player.js";
import { bars, peaks } from "./wave.js";
import { seek } from "./seek.js";
import { adopt, customize, shapes } from "./shape.js";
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
let chosen;
const CUSTOM = "custom";
let showBuilder;
let exampleList;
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
const { recover, checkpoint, changed, leave, beforeUnload } = edits(current, () => original);
addEventListener("beforeunload", beforeUnload);

let original = current(); // Saving a variation does not change what Revert restores.
function identify() {
  const fields = current();
  $("name").textContent = fields.name || "Untitled";
  $("edited").hidden = matches(fields, original);
}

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
  const patch = read();
  if (!patch) return;
  try {
    change(patch);
  } catch {
    return ($("status").textContent = "The patch has nothing there that a slider can change.");
  }
  const { scrollTop, scrollLeft } = $("patch");
  $("patch").value = pretty(patch);
  identify();
  changed();
  $("file-error").textContent = "";
  if (!rename) {
    unvalidated();
    showSliders(patch);
  }
  Object.assign($("patch"), { scrollTop, scrollLeft });
  $("copied").textContent = "";
}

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
    return { note: [takeover, which && which + active.join(", ")].filter(Boolean).join(" ") };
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
    // Keep imported fractions exact and round only deliberate movements.
    const x = Number(Number(input.value).toFixed(of.digits ?? 2));
    edit((patch) => {
      patch.performance ??= {};
      set(patch, x);
    });
  };
  // The keys let go of a slider at every step.
  input.onchange = () => {
    clearTimeout(soon);
    soon = setTimeout(update, 200);
  };
  row.append(label, value, input, about);
  if (simple) row.append(simple);
  return row;
}

let clock;
let soon; // A render that waits for the sliders to rest.

function validated(ready) {
  $("export").disabled = $("wav").disabled = $("link").disabled = !ready;
  showPlaying();
}

function unvalidated() {
  validated(false);
  $("status").textContent = "Unapplied";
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

/** Renders the text. `wrong` is what to say of the link that led here. */
async function update(wrong, rendered) {
  clearTimeout(soon);
  const patch = read();
  validated(false);
  busy(true);
  $("refusal").replaceChildren();
  $("link-error").textContent = wrong ?? "";
  const text = $("patch").value;
  try {
    const x = rendered ?? (await render(text));
    if ($("patch").value !== text) return busy(false);
    if (x.issues) return refused("Check these settings", x.issues);
    showBuilder(patch);
    $("builder").inert = false;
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
    if ($("patch").value !== text) return busy(false);
    refused(e.message);
  }
}

function refused(title, issues) {
  if (!sound) for (const id of ["length", "loudness", "peak"]) $(id).textContent = "–";
  wanted = false;
  busy(false);
  $("status").textContent = "Error";
  $("notices").replaceChildren();
  showIssues($("refusal"), title, issues);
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
  bars(canvas, peaks(sound.buffer, canvas.clientWidth), "#62d9e6", "#7fe0a4", "#b7d65c");
}

/** With a capital, for a text that stands alone. */
const capital = (text) => text[0].toUpperCase() + text.slice(1);

/** Room for the longest text about a preset, so that a choice moves nothing. */
function reserve() {
  const about = $("about");
  if (!about.clientWidth) return;
  const probe = Object.assign(document.createElement("p"), { className: "about" });
  Object.assign(probe.style, { position: "absolute", visibility: "hidden", width: `${about.clientWidth}px` });
  about.after(probe);
  const heights = all.filter((p) => p.id !== CUSTOM).map((p) => {
    probe.textContent = p.about;
    return probe.offsetHeight;
  });
  probe.remove();
  about.style.minHeight = `${Math.max(0, ...heights)}px`;
}

function choose(wrong, rendered, draft) {
  $("copied").textContent = "";
  const source = all.find((p) => p.id === chosen);
  const { patch } = source;
  original = source.original ?? { name: instrumentName(patch), about: source.about, text: pretty(patch) };
  $("intro").hidden = true;
  const fields = draft ?? original;
  $("description").value = fields.about;
  $("instrument-name").value = fields.name;
  $("patch").value = fields.text;
  $("about").textContent = fields.about.replaceAll("`", "").replace(/^./, (c) => c.toUpperCase());
  identify();
  $("file-error").textContent = "";
  // Built-in presets and checked files are ready before the sound renders.
  const check = Boolean(source.original) || chosen === SHARED;
  showBuilder(check ? null : patch, true);
  $("builder").inert = check;
  $("export").disabled = true;
  if (!draft) checkpoint();
  const loadedPatch = read();
  adopt(loadedPatch, true);
  showSliders(loadedPatch);
  newPreset = true;
  // What is there belongs to the preset before.
  wanted ||= player.playing;
  player.stop();
  sound = undefined;
  held = 0;
  browse();
  draw();
  showPlaying();
  for (const id of ["previous", "next", "render", "save", "reset", "new", "import"]) $(id).disabled = false;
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

/** Puts a link to the patch in the address and on the clipboard. */
async function copyLink() {
  $("copied").textContent = "";
  const before = location.hash;
  const text = $("patch").value;
  const id = chosen;
  const patch = read();
  if (patch === undefined) return ($("copied").textContent = "There is no link: the text is not JSON.");
  try {
    const preset = id !== SHARED && id !== CUSTOM && same(patch, all.find((p) => p.id === id).patch);
    const hash = preset ? `#preset=${id}` : `#patch=${await pack(patch)}`;
    if ($("patch").value !== text || location.hash !== before) return; // Another patch came meanwhile.
    address(hash);
  } catch (e) {
    return ($("copied").textContent = `There is no link: ${e.message}.`);
  }
  try {
    await navigator.clipboard.writeText(location.href);
    $("copied").textContent = "Link copied.";
  } catch {
    $("copied").textContent = "The link is in the address bar.";
  }
}

/** Chooses what the address names, or `acid`. */
async function follow() {
  const { hash } = location;
  const [, kind, value] = hash.match(/^#(preset|patch)=(.*)$/) ?? [];
  let id = "acid";
  let wrong;
  let patch;
  if (kind === "preset") {
    if (all.some((p) => p.id === value && p.id !== SHARED && p.id !== CUSTOM)) id = value;
    else wrong = "The link names a preset that is not here.";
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

async function openLayer(patch) {
  const hash = `#patch=${await pack(patch)}`;
  if (location.hash !== "#track" || !leave()) return;
  // Keep Examples on the Back stack. Even the same link must reload the
  // original layer if the user just agreed to discard edits to it.
  history.pushState(null, "", hash);
  return navigate(patch);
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
  return id === SHARED ? "From the link" : capital(id.replaceAll("_", " "));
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
  const every = kinds();
  const [name, ids] = every.find(([k, x]) => (kind ? k === kind : x.includes(chosen)));
  const button = (textContent, onclick) => Object.assign(document.createElement("button"), { type: "button", textContent, onclick });
  $("groups").replaceChildren(
    ...every.map(([k]) => {
      const b = button(k, () => {
        browse(k);
        $("groups").querySelector("[aria-pressed=true]").focus();
      });
      b.setAttribute("aria-pressed", k === name);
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
  const selected = presets.querySelector("[aria-current=true]");
  presets.scrollTop = selected ? selected.offsetTop - (presets.clientHeight - selected.offsetHeight) / 2 : 0;
  if (focused) selected?.focus({ preventScroll: true });
}

/** Shows in the list what is chosen, and whether it plays. */
function mark() {
  for (const b of $("presets").children) {
    const on = b.dataset.id === chosen;
    b.setAttribute("aria-current", on);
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
  all = [{ ...source, id: CUSTOM, kind: "local", hash: "" }, ...all.filter((p) => p.id !== CUSTOM)];
  chosen = CUSTOM;
  address("");
  return choose(undefined, rendered, draft);
}

function formattedPatch(source) {
  const formatted = pretty(source.patch);
  if (new TextEncoder().encode(formatted).length > MOST_TEXT) throw new Error("The formatted patch exceeds 1 MiB.");
  return formatted;
}

async function start(file, pasted) {
  const before = current();
  const unchanged = () => matches(current(), before);
  if (!leave()) return;
  $("file-error").textContent = "";
  try {
    if (file?.size > MOST_TEXT) throw new Error("Choose a JSON file up to 1 MiB.");
    const source = file ? unpack(await file.text()) : starter();
    const formatted = formattedPatch(source);
    if (!unchanged()) return;
    busy(true);
    const result = await render(formatted);
    busy(false);
    if (!unchanged()) {
      $("file-error").textContent = "The file was not opened because the patch changed.";
      $("status").textContent = $("export").disabled ? "Unapplied" : "Ready";
      return;
    }
    if (result.issues) {
      $("status").textContent = "Error";
      showIssues($("file-error"), "Could not open this file", result.issues);
      return;
    }
    await local(source, result);
    $("intro").hidden = Boolean(file);
    if ($("synth").hidden) return;
    if (pasted) return $("play").focus({ preventScroll: true });
    $("identity").open = true;
    $("instrument-name").focus();
    $("instrument-name").select();
  } catch (e) {
    if (e instanceof Replaced) return;
    busy(false);
    $("status").textContent = "Error";
    $("file-error").textContent = e.message;
  }
}

$("new").onclick = () => start();
$("edit-notes").onclick = () => {
  $("json").open = true;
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
  if ($("export").disabled) update();
};
$("description").oninput = () => {
  $("about").textContent = $("description").value;
  identify();
  changed();
};
$("export").onclick = () => {
  const file = presetFile(read(), $("description").value);
  const text = pretty(file) + "\n";
  if (new TextEncoder().encode(text).length > MOST_TEXT) {
    $("file-error").textContent = "The preset exceeds 1 MiB. Shorten the description or the patch.";
    return;
  }
  $("file-error").textContent = "";
  save(`${filename()}.json`, text, "application/json");
  checkpoint();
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
$("groups").onkeydown = $("presets").onkeydown = moveFocus;
$("reset").onclick = () => {
  if (!leave()) return;
  $("play").focus({ preventScroll: true }); // The button goes away.
  anew();
};
$("patch").oninput = () => {
  changed();
  $("copied").textContent = "";
  $("builder").inert = true;
  unvalidated();
  clearTimeout(soon);
  const patch = read();
  if (patch !== undefined) {
    $("instrument-name").value = instrumentName(patch);
    adopt(patch);
  }
  if (patch) showSliders(patch);
  else for (const row of document.querySelectorAll(".slider")) row.show();
  identify();
};
$("render").onclick = () => update();
$("patch").onkeydown = (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    update();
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
$("save").onclick = () => {
  save(`${filename()}.patch.json`, $("patch").value, "application/json");
};
new ResizeObserver(() => {
  draw();
  reserve();
}).observe($("wave"));

function view() {
  const example = location.hash === "#track";
  const active = example ? $("example-link") : $("synth-link");
  const other = example ? $("synth-link") : $("example-link");
  active.setAttribute("aria-current", "page");
  other.removeAttribute("aria-current");
  document.title = `${example ? "Examples" : "Synth"} · autosynth`;
  if (example) pause();
  else exampleList?.pause();
  $("synth").hidden = example;
  $("track").hidden = !example;
  if (example) exampleList?.show();
  (example ? $("track") : $("synth")).focus({ preventScroll: true });
}

function navigate(layer) {
  if ($("synth").hidden !== (location.hash === "#track")) view();
  if ($("synth").hidden || !showBuilder) return;
  if (layer) $("synth").scrollIntoView();
  if (!chosen) {
    const draft = recover();
    if (draft) {
      $("json").open = true;
      return local({ original: draft.original }, undefined, draft);
    }
  }
  if (layer) return shared(layer, location.hash);
  // Back and Forward revisit the workspace, even if a later visit changed
  // its instrument. Only a fresh preset or patch link replaces the editor.
  if (chosen && (history.state?.synth || location.hash === loaded || !/^#(preset|patch)=/.test(location.hash))) {
    return address(loaded);
  }
  return follow();
}

view();
window.onhashchange = () => navigate();
$("shape").append(...shapes.map(slider));
try {
  all = await presets();
  const catalog = new Map((await modules()).map((m) => [m.type, m]));
  showBuilder = builder(catalog, change, macro);
  agent(all, catalog, current, formattedPatch, start);
  exampleList = examples($("examples"), tracks, catalog, openLayer);
  if (location.hash === "#track") exampleList.show();
  reserve();
  await navigate();
} catch (e) {
  $("status").textContent = "Error";
  $("examples-error").textContent = "The engine did not load.";
  showIssues($("refusal"), e.message);
}
