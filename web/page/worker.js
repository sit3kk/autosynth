// Runs the engine: one request in, one answer out.
let engine;

const bytes = (at, length) => new Uint8Array(engine.memory.buffer, at, length);

onmessage = ({ data: { module, call, input, checkOnly } }) => {
  try {
    engine ??= new WebAssembly.Instance(module).exports;
    if (input) bytes(engine.input(input.length), input.length).set(input);
    engine[call]();
    const answer = JSON.parse(new TextDecoder().decode(bytes(engine.text(), engine.text_len())));
    if (checkOnly || call !== "render" || answer.issues) return postMessage({ answer });

    const wav = bytes(engine.sound(), engine.sound_len()).slice();
    const samples = new Float32Array(wav.slice(58).buffer);
    const left = new Float32Array(samples.length / 2);
    const right = new Float32Array(samples.length / 2);
    for (let i = 0; i < left.length; i++) {
      left[i] = samples[2 * i];
      right[i] = samples[2 * i + 1];
    }
    postMessage({ answer: { ...answer, wav, left, right } }, [wav.buffer, left.buffer, right.buffer]);
  } catch (e) {
    postMessage({ error: `The engine stopped: ${e.message}` });
    // What it left in its memory cannot be trusted.
    engine = undefined;
  }
};
