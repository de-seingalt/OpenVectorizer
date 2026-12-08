// Time the WASM engine (simd128) on the 2 MP scenes of `openvectorizer perf`, best of N runs, and
// check that it writes the same SVG as the native build (docs/ALGORITHME.md §13.6, §16 P7).
//
//   cargo run --release -p openvectorizer-cli -- perf --dump target/perf-scenes
//   cargo build -p openvectorizer-wasm --target wasm32-unknown-unknown --release
//   wasm-bindgen target/wasm32-unknown-unknown/release/openvectorizer_wasm.wasm \
//     --target nodejs --out-dir target/wasm-node
//   node scripts/perf-wasm.mjs target/perf-scenes [runs] [options-json]
//
// With `--hash`, prints the FNV-1a hash of the SVG of each image for the Logo, Illustration and
// Photo presets instead of timing (the golden test, scripts/golden-wasm.sh).
import { readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';

const require = createRequire(import.meta.url);
const engine = require(resolve('target/wasm-node/openvectorizer_wasm.js'));

const args = process.argv.slice(2);
const hash = args.includes('--hash');
const [dir, runsArg, optionsArg] = args.filter((a) => a !== '--hash');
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
  if (hash) {
    for (const preset of ['logo', 'illustration', 'photo']) {
      const out = engine.vectorize(rgba, Number(w), Number(h), { ...options, preset });
      console.log(`${file} ${preset} ${fnv1a(out.svg)}`);
    }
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
