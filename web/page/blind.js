import { RATE, loudness, presets, render, save, showIssues } from "./engine.js";
import { Player } from "./player.js";

const MOST_PAIRS = 16;
const MOST_FILE = 50e6; // bytes
const MOST_ONE = 120; // seconds of one sound
const MOST_ALL = 600; // seconds of all of them: 230 MB
const KEY = "autosynth-blind";
const QUESTION = "Which one do you prefer?";

const $ = (id) => document.getElementById(id);
const player = new Player();
let test;
let unsaved = false;

/** What stops a test before it starts. */
class Refused extends Error {
  constructor(message, issues) {
    super(message);
    this.issues = issues;
  }
}

function random(n) {
  return Math.floor((crypto.getRandomValues(new Uint32Array(1))[0] / 2 ** 32) * n);
}

function shuffled(items) {
  const all = [...items];
  for (let i = all.length - 1; i > 0; i--) {
    const j = random(i + 1);
    [all[i], all[j]] = [all[j], all[i]];
  }
  return all;
}

/** Each pair once and a third of them twice, not twice in a row. */
function trials(count) {
  const pairs = [...Array(count).keys()];
  const all = [...pairs, ...shuffled(pairs).slice(0, Math.ceil(count / 3))];
  let order;
  do order = shuffled(all);
  while (count > 1 && order.some((pair, k) => pair === order[k - 1]));
  return order.map((pair, k) => ({ pair, a: random(2) ? "one" : "two", repeat: order.indexOf(pair) < k }));
}

/** The length of a file, read from its head: a short file can hold hours. */
async function secondsOf(file) {
  const audio = new Audio();
  audio.preload = "metadata";
  audio.src = URL.createObjectURL(file);
  try {
    await new Promise((resolve, reject) => {
      audio.onloadedmetadata = resolve;
      audio.onerror = reject;
    });
    return audio.duration;
  } finally {
    URL.revokeObjectURL(audio.src);
  }
}

async function fromFile(file) {
  if (file.size > MOST_FILE) throw new Refused(`${file.name} is over ${MOST_FILE / 1e6} MB.`);
  const unread = new Refused(`This browser cannot read ${file.name} as audio.`);
  const seconds = await secondsOf(file).catch(() => Promise.reject(unread));
  // Also when it does not say: Infinity.
  if (!(seconds <= MOST_ONE)) throw new Refused(`${file.name} is over ${MOST_ONE} s, or does not say how long it is.`);
  try {
    const context = new OfflineAudioContext(2, 1, RATE);
    return { name: file.name, buffer: await context.decodeAudioData(await file.arrayBuffer()) };
  } catch {
    throw unread;
  }
}

async function fromPatch(source, where, known) {
  const patch = typeof source === "string" ? known.find((p) => p.id === source)?.patch : source;
  if (!patch) throw new Refused(`${where}: there is no preset ${JSON.stringify(source)}.`);
  const x = await render(JSON.stringify(patch));
  if (x.issues) throw new Refused(`${where} was refused`, x.issues);
  return { name: typeof source === "string" ? source : "patch", buffer: Player.buffer(x) };
}

/** Makes the sounds, matches each pair and starts. */
async function begin(question, names, make) {
  if (names.length > MOST_PAIRS) throw new Refused(`${names.length} pairs are over ${MOST_PAIRS}.`);
  const pairs = [];
  let seconds = 0;
  for (const [k, name] of names.entries()) {
    const pair = { name };
    for (const side of ["one", "two"]) {
      $("status").textContent = `Getting ready: pair ${k + 1} of ${names.length}`;
      const x = await make(k, side);
      const length = x.buffer.duration;
      seconds += length;
      if (length > MOST_ONE) throw new Refused(`${name}, ${side}: ${length.toFixed(0)} s are over ${MOST_ONE}.`);
      if (seconds > MOST_ALL) throw new Refused(`The sounds are over ${MOST_ALL} s together.`);
      if (x.buffer.numberOfChannels > 2) throw new Refused(`${name}, ${side}: more than two channels.`);
      x.lufs = await loudness(x.buffer);
      if (x.lufs === null) {
        throw new Refused(`${name}, ${side}: silent or under 0.4 s, so its loudness cannot be matched.`);
      }
      pair[side] = x;
    }
    const level = Math.min(pair.one.lufs, pair.two.lufs);
    for (const side of ["one", "two"]) pair[side].gain_db = level - pair[side].lufs;
    pairs.push(pair);
  }
  test = { question, pairs, started: new Date().toISOString(), trials: trials(pairs.length), answers: [] };
  $("asked").textContent = question;
  $("setup").hidden = true;
  $("trial").hidden = false;
  next();
}

function next() {
  const k = test.answers.length;
  player.stop();
  if (k === test.trials.length) return finish(record());
  test.heard = new Set();
  test.since = performance.now();
  $("trial-title").textContent = `Comparison ${k + 1} of ${test.trials.length}`;
  show();
  $("trial-title").focus();
}

const other = (side) => (side === "one" ? "two" : "one");
const sideOf = (letter) => {
  const { a } = test.trials[test.answers.length];
  return letter === "A" ? a : other(a);
};

function show(now) {
  for (const letter of ["A", "B"]) {
    $(`play-${letter.toLowerCase()}`).setAttribute("aria-pressed", String(letter === now));
  }
  const ready = test.heard.size === 2;
  for (const b of $("answers").children) b.disabled = !ready;
  $("hint").textContent = ready ? "Listen as often as you like." : "Hear both, then answer.";
}

function listen(letter) {
  const pair = test.pairs[test.trials[test.answers.length].pair];
  const { buffer, gain_db } = pair[sideOf(letter)];
  // Of the same length, one goes on where the other was.
  const same = Math.abs(pair.one.buffer.duration - pair.two.buffer.duration) < 0.01;
  const at = same ? Math.min(player.at, buffer.duration) : 0;
  player.play(buffer, { loop: true, gain: 10 ** (gain_db / 20), at });
  test.heard.add(letter);
  show(letter);
}

function answer(value) {
  const { pair, a, repeat } = test.trials[test.answers.length];
  test.answers.push({
    pair,
    repeat,
    a,
    answer: value,
    chosen: value === "none" ? null : sideOf(value),
    seconds: Math.round((performance.now() - test.since) / 100) / 10,
  });
  unsaved = true;
  kept(JSON.stringify(record()));
  next();
}

/** What is saved; it stays over a reload, which the sounds do not. */
function record() {
  const round = (x) => Math.round(x * 100) / 100;
  const side = ({ name, lufs, gain_db }) => ({ name, lufs: round(lufs), gain_db: round(gain_db) });
  const { question, started, pairs, trials, answers } = test;
  return {
    question,
    started,
    comparisons: trials.length,
    pairs: pairs.map(({ name, one, two }) => ({ name, one: side(one), two: side(two) })),
    answers,
  };
}

/** Keeps a text for this tab, or gives it back; a browser may forbid both. */
function kept(text) {
  try {
    if (text === undefined) return sessionStorage.getItem(KEY);
    sessionStorage.setItem(KEY, text);
  } catch {
    // The answers are still in the page.
  }
  return null;
}

function finish(file) {
  for (const id of ["setup", "trial"]) $(id).hidden = true;
  $("done").hidden = false;
  const { answers, comparisons, started } = file;
  $("done-title").textContent =
    answers.length === comparisons ? "Done" : `Stopped after ${answers.length} of ${comparisons}`;
  const said = (x) => (x ? (x.chosen ? `version ${x.chosen}` : "no difference") : "not asked");
  const rows = file.pairs.map(({ name }, k) => {
    const of = answers.filter((x) => x.pair === k);
    const row = document.createElement("tr");
    const head = Object.assign(document.createElement("th"), { scope: "row", textContent: name });
    row.append(head, ...[0, 1].map((i) => Object.assign(document.createElement("td"), { textContent: said(of[i]) })));
    return row;
  });
  $("results").replaceChildren(...rows);
  $("save").onclick = () => {
    const text = JSON.stringify({ ...file, answers: answers.map((x) => ({ ...x, pair: file.pairs[x.pair].name })) }, null, 2);
    save(`blind-${started.replace(/[:.]/g, "-")}.json`, `${text}\n`, "application/json");
    unsaved = false;
  };
  $("done-title").focus();
}

const picked = (id) =>
  [...$(id).files].sort((x, y) => x.name.localeCompare(y.name, "en", { numeric: true }));

function showPairs() {
  const [one, two] = [picked("one"), picked("two")];
  const rows = Array.from({ length: Math.max(one.length, two.length) }, (_, k) =>
    Object.assign(document.createElement("li"), {
      textContent: `${one[k]?.name ?? "nothing"} and ${two[k]?.name ?? "nothing"}`,
    }),
  );
  $("pairs").replaceChildren(...rows);
}

function useFiles() {
  const files = { one: picked("one"), two: picked("two") };
  if (files.one.length !== files.two.length) {
    throw new Refused(`${files.one.length} files against ${files.two.length}: each needs its other version.`);
  }
  const names = files.one.map((f, k) => `${f.name} / ${files.two[k].name}`);
  return begin($("question").value.trim() || QUESTION, names, (k, side) => fromFile(files[side][k]));
}

async function useList() {
  let list;
  try {
    list = JSON.parse(await $("patches").files[0].text());
  } catch (e) {
    throw new Refused(`The list is not JSON: ${e.message}`);
  }
  const { question = QUESTION, pairs } = list ?? {};
  if (typeof question !== "string") throw new Refused("`question` is not a text.");
  if (!Array.isArray(pairs) || !pairs.length) throw new Refused("The list needs `pairs`, with at least one.");
  for (const [k, p] of pairs.entries()) {
    if (!p?.one || !p?.two) throw new Refused(`pairs[${k}] needs \`one\` and \`two\`.`);
  }
  const known = await presets();
  const names = pairs.map((p, k) => String(p.name ?? `pair ${k + 1}`));
  return begin(question, names, (k, side) => fromPatch(pairs[k][side], `pairs[${k}].${side}`, known));
}

for (const [form, use] of [[$("files"), useFiles], [$("list"), useList]]) {
  form.onsubmit = async (e) => {
    e.preventDefault();
    const buttons = document.querySelectorAll("form button");
    for (const b of buttons) b.disabled = true;
    $("refusal").replaceChildren();
    try {
      await use();
    } catch (x) {
      showIssues($("refusal"), x.message, x.issues);
    }
    $("status").textContent = "";
    for (const b of buttons) b.disabled = false;
  };
}
$("question").value = QUESTION;
$("one").onchange = $("two").onchange = showPairs;
$("play-a").onclick = () => listen("A");
$("play-b").onclick = () => listen("B");
$("stop").onclick = () => {
  player.stop();
  show();
};
$("answers").onclick = (e) => e.target.value && answer(e.target.value);
$("again").onclick = () => {
  kept("");
  unsaved = false;
  location.reload();
};
onbeforeunload = (e) => {
  if (unsaved) e.preventDefault();
};
const before = kept();
if (before) {
  unsaved = true;
  finish(JSON.parse(before));
}
