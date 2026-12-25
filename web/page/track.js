// The track at the foot of the page: each layer is a patch of its own, rendered
// here by several workers and played together.
import { RATE, module } from "./engine.js";
import { pack } from "./link.js";
import { bars, peaks } from "./wave.js";

const $ = (id) => document.getElementById(id);
const still = matchMedia("(prefers-reduced-motion: reduce)");
const FADE = 0.02;
// From the first lane to the last, along the colours of the banner.
const COLORS = ["#62d9e6", "#66dbd9", "#6cdccb", "#73debb", "#7fe0a4", "#90de8f", "#a3da75", "#b7d65c"];
let layers; // [{id, name, gain_db, patch, buffer, level, on}]
let context;
let playing; // {sources, start}
let wanted = false; // It is to play once it is rendered.
let made;

const factor = (db) => 10 ** (db / 20);
const say = (text) => ($("track-status").textContent = text);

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
      layer.buffer = new AudioBuffer({ numberOfChannels: 2, length: answer.left.length, sampleRate: RATE });
      layer.buffer.copyToChannel(answer.left, 0);
      layer.buffer.copyToChannel(answer.right, 1);
      done(layer);
    }
  } finally {
    worker.terminate();
  }
}

/** Renders the track, once. */
function make() {
  made ??= (async () => {
    const start = performance.now();
    const rest = [...layers];
    let count = 0;
    say(`Rendering ${layers.length} layers`);
    const done = (layer) => {
      $(`layer-${layer.id}`).disabled = false;
      say(`Rendered ${++count} of ${layers.length} layers`);
      draw();
    };
    // One core is left for the page.
    const workers = Math.min(4, Math.max(1, (navigator.hardwareConcurrency || 2) - 1));
    await Promise.all(Array.from({ length: workers }, () => work(rest, done)));
    say(`Rendered ${layers.length} layers in ${((performance.now() - start) / 1000).toFixed(1)} s`);
    if (wanted) play();
  })().catch((e) => {
    made = undefined;
    wanted = false;
    show();
    say(`The track did not render. ${e.message}`);
  });
  return made;
}

/** Each layer in a lane of its own, all to one scale. */
function draw() {
  if (!layers) return;
  for (const l of layers) {
    const canvas = $(`lane-${l.id}`);
    if (l.buffer && canvas.clientWidth) bars(canvas, peaks(l.buffer, canvas.clientWidth, 2.5 * factor(l.gain_db)), l.color);
  }
}

function show() {
  const on = playing || wanted;
  $("track-play").setAttribute("aria-label", on ? "Stop the track" : "Play the track");
  $("track-play").querySelector("use").setAttribute("href", on ? "#i-stop" : "#i-play");
  $("track-head").hidden = !playing;
}

function wake() {
  context ??= new AudioContext({ sampleRate: RATE });
  context.resume();
}

function play() {
  wanted = false;
  wake();
  // Holds the sum of the layers under full scale.
  const press = new DynamicsCompressorNode(context, { threshold: -9, knee: 6, ratio: 12, attack: 0.002, release: 0.12 });
  const out = new GainNode(context, { gain: factor(-0.5) });
  press.connect(out).connect(context.destination);
  const start = context.currentTime + 0.05;
  const sources = layers.map((l) => {
    const source = new AudioBufferSourceNode(context, { buffer: l.buffer });
    l.level = new GainNode(context, { gain: l.on ? factor(l.gain_db) : 0 });
    source.connect(l.level).connect(press);
    source.start(start);
    return source;
  });
  playing = { sources, start, out };
  const mine = playing;
  sources[0].onended = () => {
    if (playing === mine) stop();
  };
  show();
  move();
}

function stop() {
  wanted = false;
  if (playing) {
    const { sources, out } = playing;
    playing = undefined;
    out.gain.setTargetAtTime(0, context.currentTime, FADE / 4);
    for (const s of sources) s.stop(context.currentTime + 2 * FADE);
  }
  show();
}

function move() {
  if (!playing) return;
  const at = Math.max(0, context.currentTime - playing.start);
  $("track-head").style.left = `${(100 * (still.matches ? Math.floor(at) : at)) / layers[0].buffer.duration}%`;
  if (still.matches) setTimeout(move, 1000);
  else requestAnimationFrame(move);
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
    if (playing) layer.level.gain.setTargetAtTime(layer.on ? factor(layer.gain_db) : 0, context.currentTime, FADE);
  };
  const canvas = Object.assign(document.createElement("canvas"), { id: `lane-${layer.id}` });
  canvas.setAttribute("aria-hidden", "true");
  const link = Object.assign(document.createElement("a"), { textContent: "Open", href: "#" });
  link.setAttribute("aria-label", `Open ${layer.name} in the synthesizer`);
  link.onclick = async (e) => {
    e.preventDefault();
    stop();
    location.hash = `#patch=${await pack(layer.patch)}`;
    $("top").scrollIntoView();
  };
  row.append(mute, canvas, link);
  return row;
}

$("track-play").onclick = () => {
  if (playing || wanted) return stop();
  wake();
  if (layers?.every((l) => l.buffer)) return play();
  wanted = true;
  show();
  ready.then(make);
};
$("play").addEventListener("click", stop);
new ResizeObserver(draw).observe($("layers"));

const ready = fetch("track.json")
  .then((r) => (r.ok ? r.json() : Promise.reject(new Error(`track.json: ${r.status}`))))
  .then((all) => {
    layers = all.map((l, i) => ({ ...l, on: true, color: COLORS[i] }));
    $("layers").append(...layers.map(lane));
    // Not before someone comes near: it takes some seconds of every core.
    new IntersectionObserver(([x], self) => {
      if (!x.isIntersecting) return;
      self.disconnect();
      make();
    }).observe($("track"));
  });
ready.catch((e) => say(`The track did not load. ${e.message}`));
