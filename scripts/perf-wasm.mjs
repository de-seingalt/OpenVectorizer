// Time the WASM engine (simd128) on the 2 MP scenes of `openvectorizer perf`, best of N runs, and
// check that it writes the same SVG as the native build (docs/ALGORITHM.md §13.6, §16 P7).
//
//   cargo run --release -p openvectorizer-cli -- perf --dump target/perf-scenes
//   cargo build -p openvectorizer-wasm --target wasm32-unknown-unknown --release
//   wasm-bindgen target/wasm32-unknown-unknown/release/openvectorizer_wasm.wasm \
//     --target nodejs --out-dir target/wasm-node
//   node scripts/perf-wasm.mjs target/perf-scenes [runs] [options-json]
//
// With `--hash`, prints the FNV-1a hash of the SVG of each image instead of timing (the golden
// test, scripts/golden-wasm.sh). With `--memory`, vectorizes each image once and prints the size of
// the WASM linear memory after it, which never shrinks: the peak of the engine since the process
// started (run one image per process, through scripts/safe-run.sh; docs/research/09-memory.md).
import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';

const args = process.argv.slice(2);
// The bindings do not export the WASM instance: keep it as it is made, to read its memory.
let instance;
const Instance = WebAssembly.Instance;
WebAssembly.Instance = function (module, imports) {
  instance = new Instance(module, imports);
  return instance;
};
const require = createRequire(import.meta.url);
const engine = require(resolve('target/wasm-node/openvectorizer_wasm.js'));
WebAssembly.Instance = Instance;

const hash = args.includes('--hash');
const memory = args.includes('--memory');
const [dir, runsArg, optionsArg] = args.filter((a) => a !== '--hash' && a !== '--memory');
const runs = Number(runsArg ?? 3);
const options = optionsArg ? JSON.parse(optionsArg) : undefined;

function fnv1a(text) {
  let h = 0xcbf29ce484222325n;
  for (const b of Buffer.from(text, 'utf8')) {
    h ^= BigInt(b);
    h = (h * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return h.toString(16).padStart(16, '0');
}

for (const file of readdirSync(dir).filter((f) => f.endsWith('.rgba')).sort()) {
  const [, w, h] = /(\d+)x(\d+)\.rgba$/.exec(file);
  const rgba = readFileSync(join(dir, file));
  if (memory) {
    const start = performance.now();
    const out = engine.vectorize(rgba, Number(w), Number(h), options);
    const ms = performance.now() - start;
    const linear = instance.exports.memory.buffer.byteLength;
    const mib = (b) => (b / 2 ** 20).toFixed(0);
    console.log(
      `${file}: ${ms.toFixed(0)} ms, SVG ${(out.svg.length / 1e6).toFixed(1)} MB, linear memory ${mib(linear)} MiB, process ${mib(process.memoryUsage().rss)} MiB`,
    );
    continue;
  }
  if (hash) {
    const out = engine.vectorize(rgba, Number(w), Number(h), options);
    console.log(`${file} ${fnv1a(out.svg)}`);
    continue;
  }
  let best = Infinity;
  for (let k = 0; k < runs; k++) {
    const start = performance.now();
    engine.vectorize(rgba, Number(w), Number(h), options);
    best = Math.min(best, performance.now() - start);
  }
  console.log(`${file}: ${best.toFixed(0)} ms (best of ${runs})`);
}
