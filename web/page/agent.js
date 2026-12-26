import { MOST_TEXT, requests, Replaced } from "./engine.js";
import { presetFile, unpack } from "./preset.js";
import { fields, prompt } from "./prompt.js";

const $ = (id) => document.getElementById(id);
const encoder = new TextEncoder();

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
  return files.length ? files : [text];
}

async function copy(text, status, fallback) {
  try {
    await navigator.clipboard.writeText(text);
    status.textContent = "Copied.";
  } catch {
    status.textContent = "Select the text and copy it manually.";
    fallback?.();
  }
}

function result(name, error, open) {
  const row = document.createElement("li");
  const title = document.createElement("strong");
  title.textContent = name;
  const action = document.createElement("button");
  action.type = "button";
  row.append(title);
  if (error) {
    const message = document.createElement("p");
    message.textContent = error;
    const status = document.createElement("span");
    status.setAttribute("role", "status");
    action.textContent = "Copy the error for the agent";
    action.onclick = () => copy(`Please correct ${name} and return the complete JSON file. autosynth reported:\n${error}`, status);
    row.append(message, action, status);
  } else {
    action.textContent = "Open";
    action.setAttribute("aria-label", "Open " + name);
    action.onclick = open;
    row.append(action);
  }
  $("results").append(row);
}

export function agent(presets, catalog, current, formattedPatch, start) {
  const panel = $("agent");
  const status = $("prompt-status");
  const button = $("copy-prompt");
  const preview = $("prompt");
  let format;

  for (const [id, label] of Object.entries(fields)) {
    const field = document.createElement("label");
    const control = document.createElement(id === "role" ? "select" : "input");
    control.id = id;
    if (id === "role") {
      control.add(new Option("Let the agent choose", ""));
      for (const kind of new Set(presets.map((p) => p.kind))) {
        control.add(new Option(kind[0].toUpperCase() + kind.slice(1), kind));
      }
    } else {
      control.maxLength = 160;
      control.autocomplete = "off";
      control.spellcheck = false;
    }
    field.append(label, control);
    $("wish").append(field);
  }

  function refresh() {
    button.disabled = true;
    preview.value = "";
    if (!format) return;
    try {
      const wish = Object.fromEntries(Object.keys(fields).map((id) => [id, $(id).value]));
      let file;
      if ($("starting-point").value === "current") {
        const { text, about } = current();
        file = presetFile(unpack(text).patch, about);
      }
      preview.value = prompt(wish, file, presets, catalog, format);
      status.textContent = "";
      button.disabled = false;
    } catch (e) {
      status.textContent = e.message;
    }
  }

  $("wish").oninput = refresh;
  button.onclick = () => copy(preview.value, status, () => {
    $("preview").open = true;
    preview.focus();
    preview.select();
  });

  // Check in order, without keeping the audio buffers for every version.
  const checks = requests();
  const checking = $("checking");
  const answer = $("answer");
  let revision = 0;
  answer.oninput = async () => {
    const version = ++revision;
    checks.stop();
    $("results").replaceChildren();
    checking.textContent = "";
    const text = answer.value;
    if (!text.trim()) return;
    if (encoder.encode(text).length > MOST_TEXT) {
      checking.textContent = "Paste up to 1 MiB at a time.";
      return;
    }
    const files = blocks(text);
    for (const [i, json] of files.entries()) {
      checking.textContent = `Checking file ${i + 1} of ${files.length}…`;
      let name = `File ${i + 1}`;
      let error;
      try {
        const source = unpack(json);
        const title = source.patch.instrument?.name;
        if (typeof title === "string" && title.trim()) name = title;
        const { issues } = await checks.ask("render", encoder.encode(formattedPatch(source)), true);
        if (issues) error = issues.map(({ path, problem, allowed }) =>
          `${path}: ${problem}` + (allowed ? ` (allowed: ${allowed})` : "")).join("\n") || "The patch was refused.";
      } catch (e) {
        if (e instanceof Replaced) return;
        error = e.message;
      }
      if (version !== revision) return;
      result(name, error, () => start(new Blob([json]), panel));
    }
    checks.stop();
    checking.textContent = "Finished checking the answer.";
  };

  $("close-agent").onclick = () => panel.close();
  panel.onclose = () => $("ask").focus();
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
}
