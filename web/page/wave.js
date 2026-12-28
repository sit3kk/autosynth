// The picture of a sound, in bars.
// The AutoSynth banner, from cyan through mint to lime.
export const spectrum = ["#3fe0f2", "#7cf5c4", "#c6f94a"];

const APART = 6;
const THICK = 3;

/** The highest level in each bar of a picture that is `wide` pixels wide. The buffer takes `part` of it, `from` there on. */
export function peaks(buffer, wide, gain = 1, from = 0, part = 1) {
  const all = new Float32Array(Math.floor(wide / APART));
  const step = buffer.length / (all.length * part);
  const first = from * all.length * step;
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const side = buffer.getChannelData(c);
    for (let k = 0; k < all.length; k++) {
      const end = Math.min((k + 1) * step - first, side.length);
      for (let i = Math.max(0, Math.floor(k * step - first)); i < end; i++) {
        all[k] = Math.max(all[k], gain * Math.abs(side[i]));
      }
    }
  }
  return all;
}

/** Draws them; 1 is the full height. The colours go from left to right. */
export function bars(canvas, all, ...colors) {
  const scale = devicePixelRatio;
  const width = (canvas.width = canvas.clientWidth * scale);
  const height = (canvas.height = canvas.clientHeight * scale);
  const g = canvas.getContext("2d");
  const fill = g.createLinearGradient(0, 0, width, 0);
  colors.forEach((c, i) => fill.addColorStop(i / Math.max(1, colors.length - 1), c));
  g.fillStyle = fill;
  all.forEach((x, k) => {
    const tall = Math.max(Math.min(x, 1) * height, scale);
    g.fillRect((k * width) / all.length, (height - tall) / 2, THICK * scale, tall);
  });
}
