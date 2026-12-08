// Every tuning constant of the engine carries its nature (docs/ALGORITHME.md §12.1): a tag
// `\[nature]` (escaped for rustdoc) in the comment above it, or above the group of consts it
// belongs to. Exits with an error listing the constants without one. Usage: node scripts/check-constants.mjs [--list]
//
// Natures: image, theory, probability, perception, calibration, taste, budget, numeric,
// technique, definition. Not checked: the port of libm (num/math), the synthetic scenes (synth),
// the generated calibration tables, the measurement harnesses (eval.rs, tests.rs) and test modules.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

const ROOT = "crates/core/src";
const NATURES = [
  "image",
  "theory",
  "probability",
  "perception",
  "calibration",
  "taste",
  "budget",
  "numeric",
  "technique",
  "definition",
];
const SKIP = [
  /^num\/math\//,
  /^synth\//,
  /^calib\/tables\.rs$/,
  /(^|\/)eval\.rs$/,
  /(^|\/)tests\.rs$/,
];
// A const declaration (not one written inside a string, as in the generator of the tables).
const CONST = /^\s*(pub(\([a-z]+\))? )?const [A-Z][A-Z0-9_]*\s*:(?!.*\\n)/;
const TAG = new RegExp(`\\[(${NATURES.join("|")})\\]`);

function* files(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* files(p);
    else if (e.name.endsWith(".rs")) yield p;
  }
}

const list = process.argv.includes("--list");
const missing = [];
const counts = Object.fromEntries(NATURES.map((n) => [n, 0]));
for (const path of files(ROOT)) {
  const rel = relative(ROOT, path).replaceAll("\\", "/");
  if (SKIP.some((r) => r.test(rel))) continue;
  const lines = readFileSync(path, "utf8").split("\n");
  const end = lines.findIndex((l) => /^\s*#\[cfg\(test\)\]/.test(l));
  const stop = end < 0 ? lines.length : end;
  // Lines that belong to a const declaration (its first line and, for a multi-line value, the
  // following ones up to the `;`).
  const inConst = new Array(stop).fill(false);
  for (let i = 0; i < stop; i++) {
    if (!CONST.test(lines[i])) continue;
    let j = i;
    while (j < stop && !lines[j].trimEnd().endsWith(";")) inConst[j++] = true;
    if (j < stop) inConst[j] = true;
  }
  for (let i = 0; i < stop; i++) {
    if (!CONST.test(lines[i])) continue;
    // Up through the comments, attributes and the other consts of the group.
    let k = i - 1;
    let tag = null;
    while (k >= 0) {
      const t = lines[k].trim();
      if (t.startsWith("//")) {
        const m = TAG.exec(t);
        if (m && !tag) tag = m[1];
      } else if (!(t.startsWith("#[") || inConst[k])) break;
      k--;
    }
    const name = /const ([A-Z0-9_]+)/.exec(lines[i])[1];
    if (tag) counts[tag]++;
    else missing.push(`${path}:${i + 1}: ${name}`);
    if (list) console.log(`${rel}\t${name}\t${tag ?? "-"}`);
  }
}
if (missing.length > 0) {
  console.error(
    `Constants without their nature (docs/ALGORITHME.md §12.1):\n${missing.join("\n")}`,
  );
  process.exit(1);
}
if (!list) {
  const total = Object.values(counts).reduce((a, b) => a + b, 0);
  console.log(
    `Constants: ${total}, all labelled (${NATURES.map((n) => `${n} ${counts[n]}`).join(", ")})`,
  );
}
