import { Replaced, presets, render, save, showIssues } from "./engine.js";
import { open, pack } from "./link.js";
import { Player } from "./player.js";

const $ = (id) => document.getElementById(id);
const player = new Player();
const still = matchMedia("(prefers-reduced-motion: reduce)");
let all = [];
let sound; // {buffer, wav, seconds, name}
let newPreset = false;
let wanted = false; // It is to play once there is a sound.
const SHARED = "shared"; // The id of the patch that a link brought.
const MOST_MACROS = 16; // Over that the engine refuses the patch.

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
function edit(change) {
  const patch = read();
  if (!patch) return;
  change(patch);
  const { scrollTop, scrollLeft } = $("patch");
  $("patch").value = pretty(patch);
  Object.assign($("patch"), { scrollTop, scrollLeft });
  $("copied").textContent = "";
}

const list = (x) => (Array.isArray(x) ? x : []);
const number = (x) => (typeof x === "number" ? x : 0);
const lane = (name) => (l) => l?.target === `macro.${name}`;
let shown; // The macros that have sliders.

function showMacros(patch) {
  const { instrument, performance } = patch ?? {};
  const macros = list(instrument?.macros).filter((m) => typeof m?.name === "string").slice(0, MOST_MACROS);
  const rows = macros.map((m) => ({
    name: m.name,
    help: typeof m.help === "string" ? m.help : "",
    value: number(performance?.macros?.[m.name] ?? m.default),
    moved: list(performance?.automation).some(lane(m.name)),
  }));
  const key = JSON.stringify(rows.map(({ name, help, moved }) => [name, help, moved]));
  if (key !== shown) {
    shown = key;
    $("macros").replaceChildren(...rows.map(slider));
  }
  rows.forEach(({ value, moved }, k) => {
    fill($(`macro-${k}`), value);
    $(`value-${k}`).textContent = moved ? "" : value.toFixed(2);
  });
}

/** Sets a slider and the part of its line that is lit. */
function fill(input, value = input.value) {
  input.value = value;
  input.style.setProperty("--at", input.value);
}

function slider({ name, help, moved }, k) {
  const row = document.createElement("div");
  row.className = "macro";
  const label = Object.assign(document.createElement("label"), { htmlFor: `macro-${k}`, textContent: name });
  const value = Object.assign(document.createElement("output"), { id: `value-${k}` });
  value.htmlFor = `macro-${k}`;
  value.setAttribute("aria-live", "off");
  const input = Object.assign(document.createElement("input"), {
    id: `macro-${k}`,
    type: "range",
    min: 0,
    max: 1,
    step: 0.01,
    disabled: moved,
  });
  const about = Object.assign(document.createElement("p"), { id: `help-${k}` });
  about.textContent = [help, moved && "the phrase moves it"].filter(Boolean).join("; ");
  input.setAttribute("aria-describedby", about.id);
  const set = (patch) => {
    patch.performance ??= {};
    patch.performance.macros = { ...patch.performance.macros, [name]: Number(input.value) };
  };
  input.oninput = () => {
    value.textContent = Number(input.value).toFixed(2);
    fill(input);
    edit(set);
  };
  // The keys let go of a slider at every step.
  input.onchange = () => {
    clearTimeout(soon);
    soon = setTimeout(update, 200);
  };
  row.append(label, value, input, about);
  if (moved) {
    const hold = Object.assign(document.createElement("button"), { type: "button", textContent: "Set by hand" });
    hold.setAttribute("aria-label", `Set ${name} by hand`);
    hold.onclick = () => {
      edit((patch) => {
        set(patch);
        patch.performance.automation = patch.performance.automation.filter((l) => !lane(name)(l));
      });
      update();
      $(`macro-${k}`)?.focus();
    };
    row.append(hold);
  }
  return row;
}

let clock;
let soon; // A render that waits for the sliders to rest.

function busy(on) {
  clearInterval(clock);
  $("clock").textContent = "";
  $("wav").disabled = on || !sound;
  $("play").disabled = !on && !sound;
  if (!on) return;
  const start = performance.now();
  $("status").textContent = "Rendering";
  clock = setInterval(() => {
    $("clock").textContent = `${((performance.now() - start) / 1000).toFixed(1)} s`;
  }, 100);
}

/** Renders the text. `wrong` is what to say of the link that led here. */
async function update(wrong) {
  clearTimeout(soon);
  const patch = read();
  if (patch !== undefined) showMacros(patch);
  const name = $("preset").value;
  const start = performance.now();
  busy(true);
  $("refusal").replaceChildren();
  if (wrong) $("status").textContent = wrong;
  try {
    const x = await render($("patch").value);
    if (x.issues) return refused("The patch was refused", x.issues);
    const took = (performance.now() - start) / 1000;
    sound = { buffer: Player.buffer(x), wav: x.wav, seconds: x.seconds, name };
    busy(false);
    const fact = (id, v, unit, none) => ($(id).textContent = v === null ? none : `${v.toFixed(1)} ${unit}`);
    fact("length", x.seconds, "s");
    fact("loudness", x.loudness_lufs, "LUFS", "–");
    fact("peak", x.peak_dbfs, "dBFS", "silent");
    $("status").textContent = wrong ?? `Rendered in ${took.toFixed(1)} s`;
    $("notices").replaceChildren(
      ...x.notices.map((n) => Object.assign(document.createElement("li"), { textContent: n })),
    );
    if (newPreset) $("loop").checked = x.loop;
    if (player.playing || wanted) play(newPreset ? 0 : player.at);
    newPreset = false;
    draw();
  } catch (e) {
    if (e instanceof Replaced) return;
    refused(e.message);
  }
}

function refused(title, issues) {
  if (!sound) for (const id of ["length", "loudness", "peak"]) $(id).textContent = "–";
  wanted = false;
  busy(false);
  $("status").textContent = sound ? "You still hear the last sound that rendered." : "There is no sound yet.";
  $("notices").replaceChildren();
  showIssues($("refusal"), title, issues);
  showPlaying();
}

function play(at = 0) {
  wanted = false;
  player.play(sound.buffer, { loop: $("loop").checked, at: at < sound.seconds ? at : 0 });
  showPlaying();
  cancelAnimationFrame(frame);
  clearTimeout(tick);
  move();
}

function showPlaying() {
  $("play").textContent = player.playing || wanted ? "Stop" : "Play";
  $("head").hidden = !player.playing;
}

let frame;
let tick;

function move() {
  if (!player.playing) return;
  const at = still.matches ? Math.floor(player.at) : player.at;
  $("head").style.left = `${(100 * at) / sound.seconds}%`;
  if (still.matches) tick = setTimeout(move, 1000);
  else frame = requestAnimationFrame(move);
}

/** The peaks of the sound over its time, in bars. Without a sound the last one stays, dimmed. */
function draw() {
  const canvas = $("wave");
  for (const x of [canvas, $("facts")]) x.classList.toggle("old", !sound);
  if (!sound || !canvas.clientWidth) return;
  const width = (canvas.width = canvas.clientWidth * devicePixelRatio);
  const height = (canvas.height = canvas.clientHeight * devicePixelRatio);
  const g = canvas.getContext("2d");
  g.fillStyle = g.createLinearGradient(0, 0, width, 0);
  ["#62d9e6", "#7fe0a4", "#b7d65c"].forEach((c, i) => g.fillStyle.addColorStop(i / 2, c));
  const sides = [sound.buffer.getChannelData(0), sound.buffer.getChannelData(1)];
  const bars = Math.floor(canvas.clientWidth / 6);
  const step = sides[0].length / bars;
  const thick = 3 * devicePixelRatio;
  for (let k = 0; k < bars; k++) {
    let most = 0;
    for (const side of sides) {
      for (let i = Math.floor(k * step); i < (k + 1) * step && i < side.length; i++) {
        most = Math.max(most, Math.abs(side[i]));
      }
    }
    const tall = Math.max(Math.min(most, 1) * height, thick);
    g.fillRect((k * width) / bars, (height - tall) / 2, thick, tall);
  }
}

/** With a capital, for a text that stands alone. */
const capital = (text) => text[0].toUpperCase() + text.slice(1);

/** Room for the longest text about a preset, so that a choice moves nothing. */
function reserve() {
  const about = $("about");
  const probe = Object.assign(document.createElement("p"), { className: "about" });
  Object.assign(probe.style, { position: "absolute", visibility: "hidden", width: `${about.clientWidth}px` });
  about.after(probe);
  const heights = all.map((p) => {
    probe.textContent = p.about;
    return probe.offsetHeight;
  });
  probe.remove();
  about.style.minHeight = `${Math.max(0, ...heights)}px`;
}

function choose(wrong) {
  $("copied").textContent = "";
  const { about, patch } = all.find((p) => p.id === $("preset").value);
  $("about").textContent = capital(about.replaceAll("`", ""));
  $("patch").value = pretty(patch);
  newPreset = true;
  // What is there belongs to the preset before.
  wanted ||= player.playing;
  player.stop();
  sound = undefined;
  draw();
  showPlaying();
  for (const id of ["preset", "previous", "next", "render", "save", "link", "reset"]) $(id).disabled = false;
  return update(wrong);
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const address = (hash) => history.replaceState(null, "", hash);

/** Puts a link to the patch in the address and on the clipboard. */
async function copyLink() {
  $("copied").textContent = "";
  const before = location.hash;
  const text = $("patch").value;
  const id = $("preset").value;
  const patch = read();
  if (patch === undefined) return ($("copied").textContent = "There is no link: the text is not JSON.");
  try {
    const preset = id !== SHARED && same(patch, all.find((p) => p.id === id).patch);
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
  if (kind === "preset") {
    if (all.some((p) => p.id === value && p.id !== SHARED)) id = value;
    else wrong = "The link names a preset that is not here.";
  } else if (kind === "patch") {
    let patch;
    try {
      patch = await open(value);
    } catch {
      wrong = "The link holds no patch that can be opened.";
    }
    if (location.hash !== hash) return; // Another choice came meanwhile.
    if (patch) {
      all = [...all.filter((p) => p.id !== SHARED), { id: SHARED, about: "The patch of the link.", patch, hash }];
      if (!$("preset").namedItem(SHARED)) {
        const option = new Option("From the link", SHARED);
        option.id = SHARED;
        $("preset").prepend(option);
      }
      id = SHARED;
    }
  }
  $("preset").value = id;
  await choose(wrong);
}

/** Starts what is chosen from its beginning, with the address that belongs to it. */
function anew() {
  const { id, hash } = all.find((p) => p.id === $("preset").value);
  address(hash ?? `#preset=${id}`);
  choose();
}

function step(by) {
  const { options, selectedIndex } = $("preset");
  $("preset").selectedIndex = (selectedIndex + by + options.length) % options.length;
  anew();
}

player.onend = showPlaying;
$("previous").onclick = () => step(-1);
$("next").onclick = () => step(1);
$("preset").onchange = anew;
$("reset").onclick = anew;
$("patch").oninput = () => ($("copied").textContent = "");
$("render").onclick = () => update();
$("patch").onkeydown = (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    update();
  }
};
$("play").onclick = () => {
  if (player.playing || wanted) {
    wanted = false;
    player.stop();
    showPlaying();
  } else if (sound) {
    play();
  } else {
    player.wake();
    wanted = true;
    showPlaying();
  }
};
$("loop").onchange = () => (player.loop = $("loop").checked);
$("wav").onclick = () => save(`${sound.name}.wav`, sound.wav, "audio/wav");
$("link").onclick = copyLink;
$("save").onclick = () => save(`${$("preset").value}.json`, $("patch").value, "application/json");
new ResizeObserver(() => {
  draw();
  reserve();
}).observe($("wave"));

try {
  all = await presets();
  reserve();
  $("preset").append(...all.map(({ id }) => new Option(capital(id.replaceAll("_", " ")), id)));
  window.onhashchange = follow;
  await follow();
} catch (e) {
  $("status").textContent = "The engine did not load.";
  showIssues($("refusal"), e.message);
}
