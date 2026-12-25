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
  $("patch").value = pretty(patch);
}

const list = (x) => (Array.isArray(x) ? x : []);
const lane = (name) => (l) => l?.target === `macro.${name}`;
let shown; // The macros that have sliders.

function showMacros(patch) {
  const { instrument, performance } = patch ?? {};
  const macros = list(instrument?.macros).filter((m) => typeof m?.name === "string").slice(0, MOST_MACROS);
  const rows = macros.map((m) => ({
    name: m.name,
    help: m.help,
    value: Number(performance?.macros?.[m.name] ?? m.default),
    moved: list(performance?.automation).some(lane(m.name)),
  }));
  const key = JSON.stringify(rows.map(({ name, help, moved }) => [name, help, moved]));
  if (key !== shown) {
    shown = key;
    const legend = $("macros").firstElementChild;
    $("macros").replaceChildren(legend, ...rows.map(slider));
    $("macros").hidden = !rows.length;
  }
  rows.forEach(({ value, moved }, k) => {
    $(`macro-${k}`).value = value;
    $(`value-${k}`).textContent = moved ? "moves" : value.toFixed(2);
  });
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

async function update() {
  clearTimeout(soon);
  showMacros(read());
  const name = $("preset").value;
  const start = performance.now();
  busy(true);
  $("refusal").replaceChildren();
  try {
    const x = await render($("patch").value);
    if (x.issues) return refused("The patch was refused", x.issues);
    const took = (performance.now() - start) / 1000;
    sound = { buffer: Player.buffer(x), wav: x.wav, seconds: x.seconds, name };
    busy(false);
    const db = (v, unit) => (v === null ? "silent" : `${v.toFixed(1)} ${unit}`);
    $("status").textContent =
      `Rendered ${x.seconds.toFixed(1)} s of sound in ${took.toFixed(1)} s. ` +
      `Loudness ${x.loudness_lufs === null ? "not measured" : db(x.loudness_lufs, "LUFS")}, peak ${db(x.peak_dbfs, "dBFS")}.`;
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

/** The peaks of the sound over its time. */
function draw() {
  const canvas = $("wave");
  const width = (canvas.width = canvas.clientWidth * devicePixelRatio);
  const height = (canvas.height = canvas.clientHeight * devicePixelRatio);
  if (!sound || !width) return;
  const g = canvas.getContext("2d");
  g.fillStyle = getComputedStyle(canvas).color;
  const sides = [sound.buffer.getChannelData(0), sound.buffer.getChannelData(1)];
  const step = sides[0].length / width;
  for (let x = 0; x < width; x++) {
    let low = 0;
    let high = 0;
    for (const side of sides) {
      for (let i = Math.floor(x * step); i < (x + 1) * step && i < side.length; i++) {
        if (side[i] < low) low = side[i];
        if (side[i] > high) high = side[i];
      }
    }
    const top = ((1 - Math.min(high, 1)) * height) / 2;
    const bottom = ((1 - Math.max(low, -1)) * height) / 2;
    g.fillRect(x, top, 1, Math.max(bottom - top, 1));
  }
}

function choose() {
  $("copied").textContent = "";
  const { about, patch } = all.find((p) => p.id === $("preset").value);
  $("about").textContent = about.replaceAll("`", "");
  $("patch").value = pretty(patch);
  newPreset = true;
  // What is there belongs to the preset before.
  wanted ||= player.playing;
  player.stop();
  sound = undefined;
  draw();
  showPlaying();
  return update();
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Puts a link to the patch in the address and on the clipboard. */
async function copyLink() {
  const patch = read();
  if (!patch) return ($("copied").textContent = "The text is not JSON, so there is nothing to link to.");
  const id = $("preset").value;
  const preset = id !== SHARED && same(patch, all.find((p) => p.id === id).patch);
  history.replaceState(null, "", preset ? `#preset=${id}` : `#patch=${await pack(patch)}`);
  try {
    await navigator.clipboard.writeText(location.href);
    $("copied").textContent = "Link copied.";
  } catch {
    $("copied").textContent = "The link is in the address bar.";
  }
}

/** Chooses what the address names, or the first sound. */
async function follow() {
  const [, kind, value] = location.hash.match(/^#(preset|patch)=(.+)$/) ?? [];
  let id = "acid";
  let wrong;
  if (kind === "preset") {
    if (all.some((p) => p.id === value && p.id !== SHARED)) id = value;
    else wrong = "The link names a preset that is not here.";
  } else if (kind === "patch") {
    try {
      const patch = await open(value);
      all = [...all.filter((p) => p.id !== SHARED), { id: SHARED, about: "The patch of the link.", patch }];
      if (!$("preset").namedItem(SHARED)) {
        const option = new Option("from the link", SHARED);
        option.id = SHARED;
        $("preset").prepend(option);
      }
      id = SHARED;
    } catch {
      wrong = "The link is damaged: it holds no patch.";
    }
  }
  $("preset").value = id;
  await choose();
  if (wrong) showIssues($("refusal"), wrong);
}

player.onend = showPlaying;
$("preset").onchange = () => {
  history.replaceState(null, "", location.pathname + location.search);
  choose();
};
$("reset").onclick = choose;
$("render").onclick = update;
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
new ResizeObserver(draw).observe($("wave"));
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", draw);

try {
  all = await presets();
  $("preset").append(...all.map(({ id }) => new Option(id.replaceAll("_", " "), id)));
  await follow();
  window.onhashchange = follow;
  for (const id of ["preset", "render", "save", "link", "reset"]) $(id).disabled = false;
} catch (e) {
  $("status").textContent = "The engine did not load.";
  showIssues($("refusal"), e.message);
}
