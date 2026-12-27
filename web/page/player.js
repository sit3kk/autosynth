import { RATE } from "./engine.js";

const FADE = 0.01;

const LOOK = 1000; // Milliseconds between two looks at the clock.
const START = 3000; // The time that it gets when it was started again.

/** The way out for the sound. Safari on an iPhone can come back from another
    app or a locked screen with a context that says "running" and stands still. */
export class Output {
  context;
  #onbreak;
  #old = false; // The page was left, or the sound broke, since the context was made.
  #timer;
  #mending = false; // It is stopped only to be started again.

  /** `onbreak` is called when the system stops the sound, as for a call. */
  constructor(onbreak) {
    this.#onbreak = onbreak;
    document.addEventListener("visibilitychange", () => {
      this.#old = true;
      if (!document.hidden && this.#timer) this.watch();
    });
  }

  /** Call it from a press: a browser gives no sound before one.
      `idle` says that nothing plays, so that the context can be replaced. */
  wake(idle) {
    if (this.context && this.#old && idle && globalThis.navigator?.userActivation?.isActive) {
      this.rest();
      this.context.onstatechange = null;
      this.context.close();
      this.context = undefined;
    }
    if (!this.context) {
      // An iPhone does not mute this kind with its silent switch.
      if (globalThis.navigator?.audioSession) navigator.audioSession.type = "playback";
      this.context = new AudioContext({ sampleRate: RATE });
      this.context.onstatechange = () => !this.#mending && this.context.state !== "running" && this.#break();
      this.#old = false;
    }
    this.context.resume();
  }

  /** Sees that the clock moves, until `rest`. */
  watch(again = true) {
    clearTimeout(this.#timer);
    const { context } = this;
    const at = context.currentTime;
    this.#timer = setTimeout(() => {
      if (context.currentTime - at > 0.1 || document.hidden) return this.watch();
      if (!again) return this.#break();
      // This is what starts such a clock. Neither promise is sure to settle.
      this.#mending = true;
      context.suspend();
      this.#timer = setTimeout(() => {
        this.#mending = false;
        context.resume();
        this.watch(false);
      }, 200);
    }, again ? LOOK : START);
  }

  rest() {
    clearTimeout(this.#timer);
    this.#timer = undefined;
    this.#mending = false;
  }

  #break() {
    this.#old = true;
    this.rest();
    this.#onbreak();
  }
}

/** Plays one buffer at a time; the next one fades in over it. */
export class Player {
  #out = new Output(() => this.onbreak());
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

  get #context() {
    return this.#out.context;
  }

  /** Call it from a press: a browser gives no sound before one. */
  wake() {
    this.#out.wake(!this.#playing);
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
    this.#out.watch();
    source.onended = () => {
      if (this.#playing !== playing) return;
      this.#playing = undefined;
      this.#out.rest();
      this.onend();
    };
  }

  stop() {
    if (!this.#playing) return;
    const { source, level } = this.#playing;
    this.#playing = undefined;
    this.#out.rest();
    const now = this.#context.currentTime;
    level.gain.cancelScheduledValues(now);
    level.gain.setTargetAtTime(0, now, FADE / 4);
    source.stop(now + 2 * FADE);
  }
}
