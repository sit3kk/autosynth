import { MOST_TEXT, requests, Replaced } from "./engine.js";
import { listener } from "./listen.js";
import { presetFile, unpack } from "./preset.js";
import { fields, opening, prompt } from "./prompt.js";

const $ = (id) => document.getElementById(id);
const encoder = new TextEncoder();
const MOST_FILES = 20;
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

/** Goes back to the button of a dialog that closed, unless a sound was opened. */
function refocus(id) {
  if (document.activeElement !== $("play")) $(id).focus();
}

/** The dialogs behind Prompt template and Paste. `start` opens a sound,
    and `wake` lets the page play it: a browser wants that during a press. */
export function agent(presets, catalog, current, formattedPatch, start, wake) {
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
    status.textContent = "Copied. Send it to your chat and copy the whole reply. Then press Paste reply.";
  };

  const { listen, hush } = listener("agent");

  // Check in order, without keeping the audio buffers for every version.
  const checks = requests();
  const checking = $("checking");
  const paster = $("paster");
  const reply = $("reply");
  let revision = 0;
  let resting;
  let from = "paste"; // The button to go back to.
  function clear() {
    revision++;
    checks.stop();
    hush();
    $("results").replaceChildren();
    checking.textContent = "";
    $("paste-label").textContent = "Paste";
    clearTimeout(resting);
  }

  /** Shows the field to paste into, with what is wrong or to choose from. */
  function show(message) {
    checking.textContent = message;
    if (paster.open) return;
    from = panel.open ? "ask" : "paste";
    if (panel.open) panel.close();
    paster.showModal();
  }

  /** Opens the sound in a pasted text, or lists them when there are more. */
  async function take(text) {
    clear();
    const version = revision;
    const open = (json) => start(new Blob([json]), undefined, () => version === revision);
    if (encoder.encode(text).length > MOST_TEXT) {
      return show("Paste up to 1 MiB at a time.");
    }
    if (reply.value !== text) reply.value = text;
    if (text.trimStart().startsWith(opening)) {
      return show("This is the prompt. Send it to your chat, then copy the whole reply.");
    }
    const files = blocks(text);
    if (!files.length) {
      return show("There is no sound in this text. Copy the whole reply of the chat.");
    }
    if (files.length > MOST_FILES) {
      return show(`Paste up to ${MOST_FILES} sounds at a time.`);
    }
    let right = 0;
    $("paste-label").textContent = "Checking…";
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
        $("paste-label").textContent = "Paste";
        if (!paster.open) reply.value = "";
        return open(json);
      }
      if (!error) right++;
      result(name, error, (button, name, status) => listen(button, name, patch, status), () => {
        wake();
        return open(json);
      });
    }
    checks.stop();
    $("paste-label").textContent = "Paste";
    show(files.length === 1
      ? "This sound does not work yet, so the open one is unchanged."
      : `${right} of ${files.length} sounds work.`);
    checking.scrollIntoView({ block: "nearest" });
  }

  /** Takes what is on the clipboard, or shows where to paste it by hand. */
  async function fetchReply() {
    wake();
    clear();
    const version = revision;
    let text;
    try {
      text = await navigator.clipboard.readText();
    } catch {
      if (version !== revision) return;
      show("The browser did not let the page read the clipboard. Paste into the field instead.");
      reply.focus();
      return;
    }
    if (version === revision) return take(text);
  }

  for (const id of ["paste", "paste-reply", "paste-again"]) $(id).onclick = fetchReply;
  $("paste").disabled = false;
  reply.onpaste = (e) => {
    e.preventDefault(); // It takes the place of a former reply.
    wake();
    return take(e.clipboardData.getData("text/plain"));
  };
  // The keyboard of a phone can put in the clipboard without a paste.
  reply.oninput = () => {
    clearTimeout(resting);
    resting = setTimeout(() => take(reply.value), 700);
  };
  $("close-paster").onclick = () => paster.close();
  paster.onclose = () => {
    clear();
    reply.value = "";
    refocus(from);
  };

  $("close-agent").onclick = () => panel.close();
  panel.onclose = () => refocus("ask");
  $("ask").disabled = false;
  $("ask").onclick = async () => {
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
  return { take, clear };
}
