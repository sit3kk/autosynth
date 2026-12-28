import { listener } from "./listen.js";
import { effects, questions, recipe } from "./recipe.js";

const $ = (id) => document.getElementById(id);

function group(title) {
  const set = document.createElement("fieldset");
  const legend = document.createElement("legend");
  legend.textContent = title;
  const options = document.createElement("div");
  options.className = "options";
  set.append(legend, options);
  $("questions").append(set);
  return options;
}

function option(type, name, value, text, help, change) {
  const label = document.createElement("label");
  const input = document.createElement("input");
  Object.assign(input, { type, name, value });
  input.onchange = () => change(input);
  const title = document.createElement("strong");
  title.textContent = text;
  label.append(input, title);
  if (help) {
    const small = document.createElement("small");
    small.textContent = help;
    label.append(small);
  }
  return { label, input };
}

/** The dialog behind New synth. `open` puts the finished sound in the editor,
    if `ask` allows it to replace what is there. */
export function creator(open, ask) {
  const panel = $("create");
  const answers = {};
  const sounds = listener("create");
  const made = () => recipe({ ...answers, name: $("create-name").value });
  const hear = () => sounds.listen($("create-listen"), "this synth", JSON.stringify(made().patch), $("create-status"));

  function set(id, value) {
    answers[id] = value;
    if (!sounds.on) return;
    sounds.hush(); // What plays follows the answers.
    hear();
  }

  for (const { id, title, options } of questions) {
    const row = group(title);
    answers[id] = options[0][0];
    for (const [value, text, help] of options) {
      const { label, input } = option("radio", id, value, text, help, () => set(id, value));
      input.checked = value === answers[id];
      row.append(label);
    }
  }
  const row = group("Effects, as many as you like");
  for (const [id, text] of effects) {
    row.append(option("checkbox", id, "on", text, "", (input) => set(id, input.checked)).label);
  }

  $("create-listen").onclick = hear;
  $("close-create").onclick = () => panel.close();
  panel.onclose = () => sounds.hush();
  $("create-open").onclick = () => {
    if (!ask()) return;
    const sound = made();
    $("create-name").value = "";
    panel.close();
    return open(sound);
  };
  $("create-name").onkeydown = (e) => {
    if (e.key === "Enter" && !e.isComposing) return $("create-open").onclick();
  };
  $("new").onclick = () => panel.showModal();
}
