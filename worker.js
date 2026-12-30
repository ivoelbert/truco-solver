// Runs the solver off the main thread.
const text = new TextEncoder(), decode = new TextDecoder();
let wasm, book = '', job = 0;

const put = bytes => {
  const at = wasm.reserve(bytes.length);
  new Uint8Array(wasm.memory.buffer, at, bytes.length).set(bytes);
  return [at, bytes.length];
};
const result = () =>
  JSON.parse(decode.decode(new Uint8Array(wasm.memory.buffer, wasm.result(), wasm.result_len())));

async function get(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`Could not load ${url} (${r.status}).`);
  return r;
}

const ready = (async () => {
  const [code, equity] = await Promise.all([get('solver.wasm'), get('data/equity.bin')]);
  wasm = (await WebAssembly.instantiate(await code.arrayBuffer(), {})).instance.exports;
  wasm.set_equity(...put(new Uint8Array(await equity.arrayBuffer())));
})();

async function open(name) {
  if (book === name) return;
  const r = await get(`data/${name}.bin.gz`);
  const plain = r.body.pipeThrough(new DecompressionStream('gzip'));
  const bytes = new Uint8Array(await new Response(plain).arrayBuffer());
  book = '';
  if (!wasm.set_book(...put(bytes))) throw new Error('The stored strategy is damaged.');
  book = name;
}

const pause = () => new Promise(done => { const c = new MessageChannel(); c.port1.onmessage = done; c.port2.postMessage(0); });

onmessage = async ({ data: { id, kind, question, name, judge } }) => {
  if (kind === 'ask' || kind === 'stop') job = id;
  if (kind === 'stop') return;
  const reply = (type, value) => postMessage({ id, type, value });
  try {
    await ready;
    if (kind === 'look') {
      wasm.look(...put(text.encode(question)));
      return reply('done', result());
    }
    await open(name);
    if (job !== id) return;
    // Loading another score in the meantime would have replaced this one.
    if (book !== name) await open(name);
    if (!wasm.ask(...put(text.encode(question)), 1, judge ? 1 : 0)) return reply('done', result());
    let shown = 0, early = performance.now() + 700;
    for (;;) {
      const progress = wasm.work();
      if (progress >= 1) return reply('done', result());
      if (performance.now() - shown > 80) {
        shown = performance.now();
        reply('progress', progress);
        if (shown > early && wasm.preview()) {
          reply('early', result());
          // Looking takes a moment, so do it less and less often.
          early = performance.now() + 5 * (performance.now() - shown) + 700;
        }
        await pause();
        if (job !== id) return;
      }
    }
  } catch (e) {
    reply('done', { error: e.message });
  }
};
