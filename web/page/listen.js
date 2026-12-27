import { requests } from "./engine.js";
import { Player } from "./player.js";

const encoder = new TextEncoder();

/** Hears a sound in a dialog or a list without replacing the one in the editor.
    `id` tells its sounds from those of other players, which stop when it starts. */
export function listener(id) {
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
  addEventListener("sounds", (e) => e.detail !== id && hush());
  addEventListener("hashchange", hush); // To the other view.

  /** Renders and plays, or stops if this button already does. */
  async function listen(button, name, text, status) {
    const again = heard?.button === button;
    hush();
    status.textContent = "";
    if (again) return;
    const mine = (heard = { button, name });
    dispatchEvent(new CustomEvent("sounds", { detail: id }));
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

  return { listen, hush, get on() { return Boolean(heard); } };
}
