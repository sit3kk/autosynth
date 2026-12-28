// The WebAssembly of src/lib.rs. One instance is used again and again, so that
// its memory is there once; one that broke down is replaced.
export function engine(module) {
  let e;

  function call(name, context, body) {
    e ??= new WebAssembly.Instance(module, {}).exports;
    const bytes = (at, n) => new Uint8Array(e.memory.buffer, at, n);
    try {
      const head = new TextEncoder().encode(`${JSON.stringify(context)}\n`);
      const at = e.input(head.length + body.length);
      bytes(at, head.length).set(head);
      bytes(at + head.length, body.length).set(body);
      e[name]();
      const text = new TextDecoder().decode(bytes(e.text(), e.text_len()));
      const done = { text };
      if (name === "run" && e.mp3_len()) {
        done.mp3 = bytes(e.mp3_at(), e.mp3_len()).slice();
        done.wav = bytes(e.wav_at(), e.wav_len()).slice();
      }
      e.clear();
      return done;
    } catch (error) {
      // Memory that ran out is the fault of the patch, anything else is ours.
      error.short = error instanceof WebAssembly.RuntimeError && !!e.short();
      e = undefined;
      throw error;
    }
  }

  return {
    memory: () => e?.memory.buffer.byteLength,
    look: (context, body) => JSON.parse(call("look", context, body).text),
    run: (context, body) => call("run", context, body),
  };
}
