// The track at the foot of the page: each layer is a patch of its own, rendered
// here by several workers and played together.
import { RATE, module } from "./engine.js";
import { newContext } from "./player.js";
import { seek } from "./seek.js";
import { bars, peaks } from "./wave.js";

const $ = (id) => document.getElementById(id);
const still = matchMedia("(prefers-reduced-motion: reduce)");
const FADE = 0.02;
const FIRST = 10; // It plays once the layers of the next seconds are there.
// From the first lane to the last, along the colours of the banner.
const [FROM, TO] = [[98, 217, 230], [183, 214, 92]];
let layers; // [{id, name, gain_db, patch, enters, sound, level, on}]
let duration;
let context;
let playing; // {out, press, start, sources, end}
let wanted = false; // It is to play once it is rendered.
let from = 0; // Where it is to go on, in seconds.
let drag; // Where the pointer holds the playhead.
let run; // The rendering, which goes on once.

const factor = (db) => 10 ** (db / 20);
const say = (text) => ($("track-status").textContent = text);

let loading;
const load = () => (loading ??= fetchTrack().catch((e) => ((loading = undefined), Promise.reject(e))));

async function fetchTrack() {
  const r = await fetch("track.json");
  if (!r.ok) throw new Error(`track.json: ${r.status}`);
  const all = await r.json();
  const { beats, bpm } = all[0].patch.performance;
  duration = (beats * 60) / bpm;
  layers = all.map((l, i) => ({
    ...l,
    on: true,
    color: `rgb(${FROM.map((c, k) => Math.round(c + ((TO[k] - c) * i) / (all.length - 1))).join(" ")})`,
    enters: (Math.min(...l.patch.performance.notes.map((n) => 4 * n.bar + n.beat)) * 60) / bpm,
  }));
  $("layers").replaceChildren(...layers.map(lane));
  $("track-seek").setAttribute("aria-disabled", false);
}

/** What of a render sounds, as a buffer, and where in the track it begins. */
function heard({ left, right }) {
  const silent = (i) => Math.abs(left[i]) < 1e-5 && Math.abs(right[i]) < 1e-5;
  let from = 0;
  let to = left.length;
  while (from < to - 1 && silent(from)) from++;
  while (to > from + 1 && silent(to - 1)) to--;
  const sides = left.every((x, i) => x === right[i]) ? [left] : [left, right];
  const buffer = new AudioBuffer({ numberOfChannels: sides.length, length: to - from, sampleRate: RATE });
  sides.forEach((side, c) => buffer.copyToChannel(side.subarray(from, to), c));
  return { buffer, at: from / RATE };
}

/** Renders one layer after the other until none is left. */
async function work(rest, done) {
  const m = await module;
  const worker = new Worker("worker.js");
  try {
    for (let layer; (layer = rest.shift()); ) {
      const answer = await new Promise((resolve, reject) => {
        worker.onmessage = ({ data }) => (data.error ? reject(new Error(data.error)) : resolve(data.answer));
        worker.onerror = () => reject(new Error("The engine did not start."));
        const input = new TextEncoder().encode(JSON.stringify(layer.patch));
        worker.postMessage({ module: m, call: "render", input });
      });
      if (answer.issues) throw new Error(`${layer.name}: ${answer.issues[0].problem}`);
      done(layer, heard(answer));
    }
  } catch (e) {
    rest.length = 0;
    throw e;
  } finally {
    worker.terminate();
  }
}

/** Renders the track, once. */
function make() {
  run ??= (async () => {
    const begun = performance.now();
    await load();
    const rest = layers.filter((l) => !l.sound);
    let failed = false;
    say("Rendering");
    const done = (layer, sound) => {
      if (failed) return;
      layer.sound = sound;
      $(`layer-${layer.id}`).disabled = false;
      draw(layer);
      say(`Rendered ${layers.filter((l) => l.sound).length} of ${layers.length} layers`);
      if (playing) join(layer);
      else if (wanted && ready()) play();
    };
    // One core is left for the page.
    const workers = Math.min(4, Math.max(1, (navigator.hardwareConcurrency || 2) - 1));
    try {
      await Promise.all(Array.from({ length: workers }, () => work(rest, done)));
    } catch (e) {
      failed = true;
      throw e;
    }
    say(`Rendered ${layers.length} layers in ${((performance.now() - begun) / 1000).toFixed(1)} s`);
  })().catch((e) => {
    run = undefined;
    pause();
    say(`The track did not render. ${e.message}`);
  });
}

const ready = () => layers?.every((l) => l.sound || l.enters > from + FIRST);

/** Draws a layer in its lane, all to one scale. */
function draw(layer) {
  const canvas = $(`lane-${layer.id}`);
  const wide = canvas.clientWidth;
  if (!layer.sound || !wide) return;
  if (layer.wide !== wide) {
    const { buffer, at } = layer.sound;
    layer.peaks = peaks(buffer, wide, 2 * factor(layer.gain_db), at / duration, buffer.duration / duration);
    layer.wide = wide;
  }
  bars(canvas, layer.peaks, layer.color);
}

function show() {
  const on = playing || wanted;
  $("track-play").setAttribute("aria-label", on ? "Pause the track" : "Play the track");
  $("track-play").querySelector("use").setAttribute("href", on ? "#i-pause" : "#i-play");
  showHead();
}

const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

/** Where it plays or is paused. */
const here = () => (playing ? Math.min(duration, Math.max(from, context.currentTime - playing.start)) : from);

function showHead() {
  const at = drag ?? here();
  $("track-head").hidden = !playing && !at;
  if (!duration) return;
  $("track-head").style.left = `${(100 * (still.matches && drag === undefined ? Math.floor(at) : at)) / duration}%`;
  $("track-time").textContent = `${clock(at)} / ${clock(duration)}`;
}

function wake() {
  context ??= newContext(() => playing && pause());
  context.resume();
}

function play() {
  wanted = false;
  dispatchEvent(new CustomEvent("sounds", { detail: "track" }));
  wake();
  // Holds the sum of the layers under full scale.
  const press = new DynamicsCompressorNode(context, { threshold: -9, knee: 6, ratio: 12, attack: 0.002, release: 0.12 });
  const out = new GainNode(context, { gain: factor(-0.5) });
  if (from) out.gain.setValueAtTime(0, context.currentTime + 0.05).linearRampToValueAtTime(factor(-0.5), context.currentTime + 0.05 + FADE);
  press.connect(out).connect(context.destination);
  const end = setTimeout(() => {
    stop();
    from = 0;
    show();
  }, (duration - from) * 1000 + 100);
  playing = { out, press, start: context.currentTime + 0.05 - from, sources: [], end };
  for (const layer of layers) if (layer.sound) join(layer);
  show();
  move();
}

/** Adds a layer to what plays, at the place where it is by now. */
function join(layer) {
  const { buffer, at } = layer.sound;
  const now = context.currentTime + 0.03;
  const starts = playing.start + at;
  const source = new AudioBufferSourceNode(context, { buffer });
  layer.level = new GainNode(context, { gain: layer.on ? factor(layer.gain_db) : 0 });
  source.connect(layer.level).connect(playing.press);
  if (starts >= now) {
    source.start(starts);
  } else if (now - starts < buffer.duration) {
    const { gain } = layer.level;
    gain.setValueAtTime(0, now).linearRampToValueAtTime(layer.on ? factor(layer.gain_db) : 0, now + FADE);
    source.start(now, now - starts);
  } else {
    return;
  }
  playing.sources.push(source);
}

function stop() {
  wanted = false;
  if (playing) {
    const { sources, out, end } = playing;
    playing = undefined;
    clearTimeout(end);
    clearTimeout(tick);
    cancelAnimationFrame(frame);
    out.gain.cancelScheduledValues(context.currentTime);
    out.gain.setTargetAtTime(0, context.currentTime, FADE / 4);
    for (const s of sources) s.stop(context.currentTime + 2 * FADE);
  }
  show();
}

/** Stops, and keeps the place. */
function pause() {
  from = here();
  stop();
}

/** Plays from where it is, once what is heard there is rendered. */
function begin() {
  wake();
  wanted = !ready();
  if (wanted) show();
  else play();
  make();
}

let frame;
let tick;

function move() {
  if (!playing) return;
  showHead();
  if (still.matches) tick = setTimeout(move, 1000);
  else frame = requestAnimationFrame(move);
}

function lane(layer) {
  const row = document.createElement("li");
  const mute = Object.assign(document.createElement("button"), {
    id: `layer-${layer.id}`,
    type: "button",
    className: "mute",
    textContent: layer.name,
    disabled: true,
  });
  mute.setAttribute("role", "switch");
  mute.setAttribute("aria-checked", "true");
  mute.onclick = () => {
    layer.on = !layer.on;
    mute.setAttribute("aria-checked", layer.on);
    if (playing) layer.level?.gain.setTargetAtTime(layer.on ? factor(layer.gain_db) : 0, context.currentTime, FADE);
  };
  const canvas = Object.assign(document.createElement("canvas"), { id: `lane-${layer.id}` });
  canvas.setAttribute("aria-hidden", "true");
  row.append(mute, canvas);
  return row;
}

$("track-play").onclick = () => (playing || wanted ? pause() : begin());
addEventListener("sounds", (e) => e.detail !== "track" && pause());
seek($("track-seek"), {
  length: () => duration,
  at: here,
  go: (at) => {
    stop();
    from = at;
    begin();
  },
  show: (at) => {
    drag = at;
    showHead();
  },
});

let resized;
new ResizeObserver(() => {
  clearTimeout(resized);
  resized = setTimeout(() => layers?.forEach(draw), 150);
}).observe($("layers"));

load()
  .then(() => {
    // Not before someone sees it: it takes some seconds of every core.
    const seen = new IntersectionObserver(([x]) => {
      if (!x.isIntersecting) return;
      seen.disconnect();
      make();
    });
    seen.observe($("track-play"));
  })
  .catch((e) => say(`The track did not load. ${e.message}`));
