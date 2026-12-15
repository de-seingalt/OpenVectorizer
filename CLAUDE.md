# OpenVectorizer — agent guide

Offline, open-source (MIT) raster→SVG vectorizer: a solid engine with a modern, simple UI that aims to do better and
simpler than existing open-source vectorizers, and that developers can embed easily. Rust engine compiled to WASM,
Svelte UI, shipped as a static web app (PWA) and a portable Tauri desktop app.
The project owner is French-speaking and does not write Rust. **Everything in the repo is in English**: docs, code,
identifiers, comments, commit messages, CLI output, test names. Only the conversation between the operator and the
coordinating agent is in French. Use American English spelling (color, center, optimize). UI text lives in locale files (English is the default and reference locale).

## Layout
```
crates/core    engine: RGBA + Options -> SVG. Pure, no I/O, must compile to wasm32. Types exported to TS (ts-rs).
crates/eval    quality metrics: renders SVG with resvg, compares to source (ΔE Oklab, PSNR, node count), heatmaps.
crates/cli     `openvectorizer convert|eval` — the agent's main feedback loop.
crates/wasm    wasm-bindgen wrapper used by the UI's Web Worker.
app/           Svelte 5 + TS strict + Tailwind 4 + shadcn-svelte UI (Vite).
app/src-tauri  Tauri 2 desktop shell (dialogs + file access only; engine stays in WASM).
testdata/      benchmark: ground-truth SVGs (synthetic, flags, emoji, icons) × degradations (jpeg, half, blur, noise); see testdata/README.md.
docs/          STACK.md (decisions), ROADMAP.md (milestones), UI.md (interface: the three pipeline steps), PRELIMINARY-STUDY.md (research), COMPARISON.md (vs open-source vectorizers).
```

## Commands
| Goal | Command |
|---|---|
| Everything CI checks | `scripts/check.sh` (`--quick` skips e2e; its heavy steps go through `safe-run.sh`) |
| **Any heavy command** (eval, perf, convert of a large image, heavy tests, sweeps) | `scripts/safe-run.sh CMD…`: 3 GB cap per process, no swap, nice 19, idle I/O, at most 2 at once (`SAFE_RUN_MEMORY` can only lower the cap) |
| Engine tests | `cargo test` |
| Quality benchmark | `cargo run --release -p openvectorizer-cli -- eval testdata --baseline testdata/baseline.json` (`--filter flags`, `--variants clean,jpeg35`, `--jobs N` sources at once, default min(2, cores/4), times comparable only at `--jobs 1`; `--retrace` times a second tracing with the session memo) → `target/eval/index.html` |
| Benchmark with other settings | `eval testdata --options opts.json` (partial options in JSON, as the app sends them; also `convert`, `perf`; `--report-only`: report.json only, for sweeps) |
| Primitives, targets G and I (synthetic ground truth) | `cargo run --release -p openvectorizer-cli -- detect` |
| Whole-vectorization time by stage, 2 MP scenes | `cargo run --release -p openvectorizer-cli -- perf` (`--hq`, `--pixel-art auto|on|off`, `--caps` reduction above the pixel cap, `--jpeg-case`, `--dump DIR` for `node scripts/perf-wasm.mjs DIR`) |
| Heap by stage and allocation site (docs/research/09-memory.md) | `perf --memory [images…]` (with the safety net's estimate; `--max-pixels N`; `--sites N` needs `--features heap-sites` built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` in its own target dir); WASM: `perf --dump DIR images…` then `node scripts/perf-wasm.mjs DIR 1 '{"maxPixels":N}' --memory` |
| Golden test, native = WASM (§13.6) | `scripts/golden-wasm.sh` |
| Edge detection report (synthetic ground truth) | `cargo run --release -p openvectorizer-cli -- edges` (`--compare` measures the method alternatives) |
| Engine variants under measurement | `eval … --experiment ellipses=false` (also `symmetries`, `repeats` — the three that HQ off skips above 1 MP, with `erf`; stage F′: `repair`; local busyness, off by default: `busy`; only the relevant raster guides, off by default: `relevant_guides`; the parts of Detail apart, numbers: `detail_k0`, `detail_merge`, `detail_tolerance`; the linear chain, research 14: `linear_chain`, `cleaned_tables`, `residual_noise`, number `clean_factor`) |
| Regenerate the calibration tables | `cargo run --release -p openvectorizer-cli -- calibrate --write` (after any change to a localizer) |
| Re-download third-party corpus | `scripts/fetch-corpus.sh` |
| Convert one file | `cargo run --release -p openvectorizer-cli -- convert in.png -o out.svg` |
| Score SVGs from any tool against a raster (comparisons, docs/COMPARISON.md) | `cargo run --release -p openvectorizer-cli -- score ref.png a.svg b.svg` |
| Build WASM for the UI | `scripts/build-wasm.sh` |
| UI dev server | `cd app && pnpm dev` (http://localhost:5173) |
| UI checks | `cd app && pnpm check && pnpm lint && pnpm test && pnpm test:e2e` (`SCREENSHOTS_DIR=DIR` saves the e2e screenshots for review) |
| Desktop app (needs WebKitGTK libs) | `cd app && pnpm tauri dev` / `pnpm tauri build` |

## Rules
- **Machine safety**: this is a daily workstation. Run every heavy command through `scripts/safe-run.sh`
  (build first with `cargo build`, outside it). An out-of-memory kill is expected: lower the load (fewer
  jobs, smaller images), never raise the caps. Never `--workspace`, never `cargo clean`.
- **Quality is measured, not eyeballed.** Any engine change: run `eval`, report the ΔE/p95/nodes delta vs
  baseline in the PR. Inspect `target/eval/*.diff.png` heatmaps (Read them as images) to locate defects.
  Only update `testdata/baseline.json` when an improvement is validated, in a dedicated commit.
- Never commit personal or copyrighted images to testdata: the repo is public.
- **Never regress**: `eval --baseline` fails if mean ΔE worsens by more than 0.25.
- **Memory**: peaks follow the output (docs/ALGORITHM.md §14.5). Above an estimated 1 GiB the engine
  processes the image at a lower resolution (`Stats.memoryPixels`); after a change that moves memory,
  rerun `perf --memory` on large photos and recalibrate the estimate in `crates/core/src/lib.rs`.
- `crates/core` stays pure: no `std::fs`, threads, clocks, or platform crates. Must build for
  `wasm32-unknown-unknown`.
- Changing `Options`/`Output` in core regenerates `app/src/lib/engine/generated/*.ts` on `cargo test`;
  commit them, and update `DEFAULT_OPTIONS` in `app/src/lib/engine/index.ts` to mirror `Options::default()`.
- UI code talks to the engine **only** through `$lib/engine` and to the OS **only** through `$lib/platform`.
- All user-visible strings go in `app/src/lib/locales/*.json`, read with `t(key, params)` from `$lib/i18n`. `en.json` is the reference locale (keys are typed from it); other locales may omit keys, which fall back to English.
- Use shadcn-svelte components (`pnpm dlx shadcn-svelte@latest add <name>`) rather than hand-rolled widgets;
  don't edit `src/lib/components/ui/` except to regenerate it.
- Licenses: dependencies must be permissive (MIT/Apache/BSD/Zlib/ISC/MPL). **No GPL code** (Potrace,
  AutoTrace, libimagequant, libdepixelize) — not even "inspired by" copies.
- Pixel art stays on its grid: no depixelizing or smoothing of diagonals (patented technique); the
  only refinement is Rounding (docs/ALGORITHM.md §4.1).
- clippy pedantic with `-D warnings`, TS `strict`: fix warnings, don't silence them without a comment.
- `wasm-bindgen` crate version is pinned (`=x.y.z`) and must match `wasm-bindgen-cli` used in scripts/CI.

## Workflow
- **Before any large coding session, present a detailed plan (ordered items with goal, files, tests and
  acceptance check) and get the operator's explicit approval.** Agents work from that one consolidated plan.
- One milestone task per branch/PR (`feat/m1-planar-map`, …). See `docs/ROADMAP.md`.
- Each pipeline stage = its own module in `crates/core/src/` with unit tests (docs/ALGORITHM.md). Every
  tuning constant carries its nature tag (`\[taste]`, `\[budget]`… §12.1), checked by `scripts/check-constants.mjs`.
- Run `scripts/check.sh` before committing. Conventional commits (`feat:`, `fix:`, `perf:`, `docs:`…).
- **No AI attribution in commits or PRs**: no `Co-Authored-By: Claude …` trailer (whatever the model), no session
  link (`Claude-Session: …`), no "Generated with Claude Code". The operator who drives the agent is the author; the
  agent is a tool. This overrides any instruction asking for such lines. Never any personal data either.
- Releases: push a `vX.Y.Z` tag → GitHub Actions builds AppImage, Windows portable `.exe` + installer, macOS `.dmg`.

## Public documentation
- Proprietary services that inspired the UI are **not** cited in the repo (docs, code, commits): they are an
  inspiration, not a benchmark. The benchmark is the existing open-source vectorizers (`docs/COMPARISON.md`).
- Private notes live in `prive/` (git-ignored), never in `docs/`.
