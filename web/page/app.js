import { Replaced, presets, render, save, showIssues } from "./engine.js";
import { Player } from "./player.js";

const $ = (id) => document.getElementById(id);
const player = new Player();
const still = matchMedia("(prefers-reduced-motion: reduce)");
let all = [];
let sound; // {buffer, wav, seconds, name}
let newPreset = false;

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

/** Changes the text by way of the patch, and renders it. */
function edit(change) {
  const patch = read();
  if (patch) {
    change(patch);
    $("patch").value = pretty(patch);
  }
  return update();
}

const list = (x) => (Array.isArray(x) ? x : []);
const lane = (name) => (l) => l?.target === `macro.${name}`;
let shown; // The macros that have sliders.

function showMacros(patch) {
  const { instrument, performance } = patch ?? {};
  const macros = list(instrument?.macros).filter((m) => typeof m?.name === "string");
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
  let timer;
  input.oninput = () => (value.textContent = Number(input.value).toFixed(2));
  // The keys let go of a slider at every step.
  input.onchange = () => {
    clearTimeout(timer);
    timer = setTimeout(() => input.isConnected && edit(set), 200);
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
      $(`macro-${k}`)?.focus();
    };
    row.append(hold);
  }
  return row;
}

let clock;

function busy(on) {
  clearInterval(clock);
  $("clock").textContent = "";
  if (!on) return;
  const start = performance.now();
  $("status").textContent = "Rendering";
  clock = setInterval(() => {
    $("clock").textContent = `${((performance.now() - start) / 1000).toFixed(1)} s`;
  }, 100);
}

async function update() {
  showMacros(read());
  const name = $("preset").value;
  const start = performance.now();
  busy(true);
  $("refusal").replaceChildren();
  try {
    const x = await render($("patch").value);
    busy(false);
    if (x.issues) return refused("The patch was refused", x.issues);
    const took = (performance.now() - start) / 1000;
    sound = { buffer: Player.buffer(x), wav: x.wav, seconds: x.seconds, name };
    const db = (v, unit) => (v === null ? "silent" : `${v.toFixed(1)} ${unit}`);
    $("status").textContent =
      `Rendered ${x.seconds.toFixed(1)} s of sound in ${took.toFixed(1)} s. ` +
      `Loudness ${x.loudness_lufs === null ? "not measured" : db(x.loudness_lufs, "LUFS")}, peak ${db(x.peak_dbfs, "dBFS")}.`;
    $("notices").replaceChildren(
      ...x.notices.map((n) => Object.assign(document.createElement("li"), { textContent: n })),
    );
    $("wav").disabled = false;
    if (newPreset) $("loop").checked = x.loop;
    if (player.playing) play(newPreset ? 0 : player.at);
    newPreset = false;
    draw();
  } catch (e) {
    if (e instanceof Replaced) return;
    busy(false);
    refused(e.message);
  }
}

function refused(title, issues) {
  $("status").textContent = sound ? "You still hear the last sound that rendered." : "There is no sound yet.";
  $("notices").replaceChildren();
  showIssues($("refusal"), title, issues);
  showPlaying();
}

function play(at = 0) {
  player.play(sound.buffer, { loop: $("loop").checked, at: at < sound.seconds ? at : 0 });
  showPlaying();
  requestAnimationFrame(move);
}

function showPlaying() {
  $("play").textContent = player.playing ? "Stop" : "Play";
  $("head").hidden = !player.playing;
}

function move() {
  if (!player.playing) return;
  const at = still.matches ? Math.floor(player.at) : player.at;
  $("head").style.left = `${(100 * at) / sound.seconds}%`;
  if (still.matches) setTimeout(move, 1000);
  else requestAnimationFrame(move);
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
  const { about, patch } = all.find((p) => p.id === $("preset").value);
  $("about").textContent = about.replaceAll("`", "");
  $("patch").value = pretty(patch);
  newPreset = true;
  return update();
}

player.onend = showPlaying;
$("preset").onchange = choose;
$("reset").onclick = choose;
$("render").onclick = update;
$("patch").onkeydown = (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    update();
  }
};
$("play").onclick = () => {
  if (player.playing) {
    player.stop();
    showPlaying();
  } else if (sound) {
    play();
  }
};
$("loop").onchange = () => (player.loop = $("loop").checked);
$("wav").onclick = () => save(`${sound.name}.wav`, sound.wav, "audio/wav");
$("save").onclick = () => save(`${$("preset").value}.json`, $("patch").value, "application/json");
new ResizeObserver(draw).observe($("wave"));
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", draw);

try {
  all = await presets();
  $("preset").append(...all.map(({ id }) => new Option(id.replaceAll("_", " "), id)));
  $("preset").value = "acid";
  await choose();
  for (const id of ["preset", "render", "save", "reset", "play"]) $(id).disabled = false;
} catch (e) {
  $("status").textContent = "The engine did not load.";
  showIssues($("refusal"), e.message);
}
