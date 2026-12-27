// A slider over a waveform: press or drag to go to a place, as do the arrow keys.
const STEPS = 20; // The keys cross the sound in so many.

const clamp = (x) => Math.min(1, Math.max(0, x));

/** `length()` and `at()` are in seconds, `show(at)` moves the playhead while it is
    dragged, or gives it back with nothing, and `go(at)` plays from there. */
export function seek(el, { length, at, show, go }) {
  let held = false;
  const place = (e) => {
    const { left, width } = el.getBoundingClientRect();
    return clamp((e.clientX - left) / width);
  };
  const tell = (seconds) => {
    el.setAttribute("aria-valuenow", Math.round((100 * seconds) / length()) || 0);
    el.setAttribute("aria-valuetext", `${seconds.toFixed(1)} s`);
  };
  const jump = (seconds) => {
    tell(seconds);
    go(seconds);
  };
  const off = () => el.getAttribute("aria-disabled") === "true";
  el.onpointerdown = (e) => {
    if (off() || e.button !== 0) return;
    held = true;
    el.setPointerCapture(e.pointerId);
    show(place(e) * length());
  };
  el.onpointermove = (e) => {
    el.style.setProperty("--x", `${place(e) * el.clientWidth}px`);
    if (held) show(place(e) * length());
  };
  el.onpointerup = (e) => {
    if (!held) return;
    held = false;
    show();
    jump(place(e) * length());
  };
  el.onpointercancel = () => {
    held = false;
    show();
  };
  el.onfocus = () => off() || tell(at());
  el.onkeydown = (e) => {
    const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, Home: -STEPS, End: STEPS }[e.key];
    if (!by || off()) return;
    e.preventDefault();
    jump(clamp((at() / length() || 0) + by / STEPS) * length());
  };
  // Synth calls this from its playhead update. Only refresh on focus,
  // and at most once per half-second of playback.
  let last;
  return (seconds) => {
    if (document.activeElement !== el || held) return;
    if (last !== undefined && Math.abs(seconds - last) < 0.5) return;
    tell(seconds);
    last = seconds;
  };
}
