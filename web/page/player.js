import { RATE } from "./engine.js";

const FADE = 0.01;

/** A context whose sound an iPhone does not mute with its silent switch.
    `onbreak` is called when the system stops it, as for a call. */
export function newContext(onbreak) {
  if (globalThis.navigator?.audioSession) navigator.audioSession.type = "playback";
  const context = new AudioContext({ sampleRate: RATE });
  context.onstatechange = () => context.state !== "running" && onbreak();
  return context;
}

/** Plays one buffer at a time; the next one fades in over it. */
export class Player {
  #context;
  #playing;

  /** Called when a sound that is not looped comes to its end. */
  onend = () => {};

  /** Called when the system stops the sound. */
  onbreak = () => {};

  static buffer({ left, right }) {
    const b = new AudioBuffer({ numberOfChannels: 2, length: left.length, sampleRate: RATE });
    b.copyToChannel(left, 0);
    b.copyToChannel(right, 1);
    return b;
  }

  get playing() {
    return Boolean(this.#playing);
  }

  /** Where it is in the buffer, in seconds. */
  get at() {
    if (!this.#playing) return 0;
    const { source, start } = this.#playing;
    const t = Math.max(0, this.#context.currentTime - start);
    const length = source.buffer.duration;
    return source.loop ? t % length : Math.min(t, length);
  }

  set loop(on) {
    if (!this.#playing) return;
    const at = this.at;
    this.#playing.source.loop = on;
    this.#playing.start = this.#context.currentTime - at;
  }

  /** Call it from a press: a browser gives no sound before one. */
  wake() {
    this.#context ??= newContext(() => this.onbreak());
    this.#context.resume();
  }

  play(buffer, { loop = false, at = 0 } = {}) {
    this.wake();
    this.stop();
    const now = this.#context.currentTime;
    const source = new AudioBufferSourceNode(this.#context, { buffer, loop });
    const level = new GainNode(this.#context, { gain: at ? 0 : 1 });
    if (at) level.gain.setValueAtTime(0, now).linearRampToValueAtTime(1, now + FADE);
    source.connect(level).connect(this.#context.destination);
    source.start(now, at);
    const playing = { source, level, start: now - at };
    this.#playing = playing;
    source.onended = () => {
      if (this.#playing !== playing) return;
      this.#playing = undefined;
      this.onend();
    };
  }

  stop() {
    if (!this.#playing) return;
    const { source, level } = this.#playing;
    this.#playing = undefined;
    const now = this.#context.currentTime;
    level.gain.cancelScheduledValues(now);
    level.gain.setTargetAtTime(0, now, FADE / 4);
    source.stop(now + 2 * FADE);
  }
}
