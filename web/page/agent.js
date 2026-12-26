import { MOST_TEXT, requests, Replaced } from "./engine.js";
import { Player } from "./player.js";
import { presetFile, unpack } from "./preset.js";
import { fields, prompt } from "./prompt.js";

const $ = (id) => document.getElementById(id);
const encoder = new TextEncoder();
const examples = {
  change: "The filter opens over two bars",
  context: "110 BPM, F minor, low notes",
  avoid: "Long echoes",
  knobs: "Brightness, Grit",
};

// A broken file must not swallow the next one. Accept unlabelled fences too.
function blocks(text) {
  const files = [];
  let start;
  let json;
  for (const fence of text.matchAll(/^[ \t]*```([^`\r\n]*)\r?$/gm)) {
    const language = fence[1].trim().toLowerCase();
    if (start !== undefined) {
      if (json) files.push(text.slice(start, fence.index));
      start = undefined;
      if (!language) continue;
    }
    json = !language || language === "json";
    start = fence.index + fence[0].length + 1;
  }
  if (start !== undefined && json) files.push(text.slice(start));
  if (files.length) return files;
  // A chat may answer without fences, with words around the file.
  const from = text.indexOf("{");
  if (from < 0) return [];
  const to = text.lastIndexOf("}") + 1;
  return [to > from ? text.slice(from, to) : text.slice(from)];
}

async function copyError(text, status) {
  try {
    await navigator.clipboard.writeText(text);
    status.textContent = "Copied. Paste it into the same chat.";
  } catch {
    status.textContent = "Could not copy. Select the message and copy it manually.";
  }
}

function button(text, label, press) {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = text;
  if (label) b.setAttribute("aria-label", label);
  b.onclick = press;
  return b;
}

function result(name, error, listen, open) {
  const row = document.createElement("li");
  row.className = error ? "bad" : "good";
  const title = document.createElement("strong");
  title.textContent = name;
  const status = document.createElement("span");
  status.setAttribute("role", "status");
  row.append(title);
  if (error) {
    const message = document.createElement("p");
    message.textContent = error;
    const text = `Please correct ${name} and return the complete JSON file. autosynth reported:\n${error}`;
    row.append(message, button("Copy the error for the agent", "", () => copyError(text, status)), status);
  } else {
    const hear = button("Listen", "Listen to " + name, () => listen(hear, name, status));
    row.append(hear, button("Open", "Open " + name, open), status);
  }
  $("results").append(row);
}

export function agent(presets, catalog, current, formattedPatch, start) {
  const panel = $("agent");
  const status = $("prompt-status");
  const copying = $("copy-prompt");
  const preview = $("prompt");
  let format;

  $("role").add(new Option("Any", ""));
  for (const kind of new Set(presets.map((p) => p.kind))) {
    $("role").add(new Option(kind[0].toUpperCase() + kind.slice(1), kind));
  }
  for (const [id, example] of Object.entries(examples)) {
    const field = document.createElement("label");
    const control = document.createElement("input");
    control.id = id;
    control.maxLength = 160;
    control.autocomplete = "off";
    control.placeholder = example;
    field.append(fields[id], control);
    $("wish").append(field);
  }

  function refresh() {
    // An open sound has its role. What is asked for is a change of it.
    const change = $("starting-point").value === "current";
    $("start-current").textContent = `Change “${$("name").textContent}”`;
    $("role-field").hidden = change;
    $("wish-label").textContent = change ? "What should change?" : "What should it sound like?";
    $("description-wish").placeholder = change
      ? "Darker, with a longer tail" : "A dark pad that opens slowly, like fog over water";
    copying.disabled = true;
    preview.value = "";
    if (!format) return;
    try {
      const wish = Object.fromEntries(Object.keys(examples).map((id) => [id, $(id).value]));
      wish.sound = $("description-wish").value;
      wish.role = change ? "" : $("role").value;
      let file;
      if (change) {
        const { text, about } = current();
        file = presetFile(unpack(text).patch, about);
      }
      preview.value = prompt(wish, file, presets, catalog, format);
      status.textContent = "";
      copying.disabled = false;
    } catch (e) {
      status.textContent = e.message;
    }
  }

  $("wish").oninput = refresh;
  let copied = false;
  copying.onclick = async () => {
    try {
      await navigator.clipboard.writeText(preview.value);
    } catch {
      status.textContent = "Select the text and copy it manually.";
      $("preview").open = true;
      preview.focus();
      preview.select();
      return;
    }
    copied = true;
    panel.close();
  };

  // Hears a result without replacing the sound in the editor.
  const sounds = requests();
  const player = new Player();
  let heard; // {button, name}
  function hush() {
    if (!heard) return;
    const { button, name } = heard;
    heard = undefined;
    sounds.stop();
    player.stop();
    button.textContent = "Listen";
    button.setAttribute("aria-label", "Listen to " + name);
  }
  player.onend = player.onbreak = hush;
  addEventListener("sounds", (e) => e.detail !== "agent" && hush());
  addEventListener("hashchange", hush); // To the other view.

  async function listen(button, name, text, status) {
    const again = heard?.button === button;
    hush();
    status.textContent = "";
    if (again) return;
    const mine = (heard = { button, name });
    dispatchEvent(new CustomEvent("sounds", { detail: "agent" }));
    player.wake();
    button.textContent = "Rendering…";
    button.setAttribute("aria-label", "Stop " + name);
    try {
      const sound = await sounds.ask("render", encoder.encode(text));
      if (heard !== mine) return;
      player.play(Player.buffer(sound));
      button.textContent = "Stop";
    } catch (e) {
      if (heard !== mine) return;
      hush();
      status.textContent = e.message;
    }
  }

  // Check in order, without keeping the audio buffers for every version.
  const checks = requests();
  const checking = $("checking");
  let revision = 0;
  function clear() {
    revision++;
    checks.stop();
    hush();
    $("results").replaceChildren();
    checking.textContent = "";
  }

  /** Opens the sound in a pasted text, or lists them when there are more. */
  async function take(text) {
    clear();
    const version = revision;
    if (encoder.encode(text).length > MOST_TEXT) {
      checking.textContent = "Paste up to 1 MiB at a time.";
      return;
    }
    const files = blocks(text);
    let right = 0;
    for (const [i, json] of files.entries()) {
      checking.textContent = `Checking file ${i + 1} of ${files.length}…`;
      let name = `File ${i + 1}`;
      let error;
      let patch;
      try {
        const source = unpack(json);
        const title = source.patch.instrument?.name;
        if (typeof title === "string" && title.trim()) name = title;
        patch = formattedPatch(source);
        const { issues } = await checks.ask("render", encoder.encode(patch), true);
        if (issues) error = issues.map(({ path, problem, allowed }) =>
          `${path}: ${problem}` + (allowed ? ` (allowed: ${allowed})` : "")).join("\n") || "The patch was refused.";
      } catch (e) {
        if (e instanceof Replaced) return;
        error = e.message;
      }
      if (version !== revision) return;
      if (!error && files.length === 1) {
        checking.textContent = "";
        return start(new Blob([json]));
      }
      if (!error) right++;
      result(name, error, (button, name, status) => listen(button, name, patch, status), () => start(new Blob([json])));
    }
    checks.stop();
    checking.textContent = files.length === 1
      ? "This sound does not work yet, so the one above is unchanged."
      : `${right} of ${files.length} sounds work.`;
    $("results").scrollIntoView({ block: "nearest" });
  }

  $("close-agent").onclick = () => panel.close();
  panel.onclose = () => {
    if (!copied) return opener.focus();
    copied = false;
    checking.textContent = "Prompt copied. Send it to your chat, then paste the answer into the JSON.";
    $("patch").focus();
  };
  let opener;
  const ask = async (button) => {
    opener = button;
    panel.showModal();
    if (!format) {
      status.textContent = "Loading the patch format…";
      try {
        const response = await fetch("format.md");
        if (!response.ok) throw new Error(`format.md: ${response.status}`);
        format = await response.text();
      } catch (e) {
        status.textContent = e.message;
        return;
      }
    }
    refresh();
  };
  for (const id of ["ask", "ask-top"]) {
    $(id).disabled = false;
    $(id).onclick = () => ask($(id));
  }
  return { take, clear };
}
