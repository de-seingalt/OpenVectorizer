# 09 — Memory: measure, stream, bound

The engine's peak memory follows the output, not the pixels: about 1.4–1.8 kB of peak per output
node (research/08 §8.4). A 3.7 MP photo peaks at 1.26 GB (docs/ALGORITHM.md §12.7), the door photo
(11.7 MP) at 850 MB under a 2 Mi px cap, 1.8 GB under 4 Mi px and 3.1 GB under 8 Mi px, and the
browser needs about as much as the native build (WASM memory never shrinks). The objective of
§14.5 (≤ 300 MB at 4 MP) is not met on photos. This note is the plan of the memory round and its
measurements.

## 1. Plan

Every item keeps the outputs **bit-identical**: the benchmark moves by +0.000 everywhere and the
golden test (native = WASM) is unchanged, except item 5, which only acts on images that would
exceed the memory budget.

**Machine safety.** The measurements run on a daily workstation (24 cores, 31 GB). Every heavy
command (eval, perf, convert of a large image, heavy tests, sweeps) runs through
`scripts/safe-run.sh`: hard cap of 3 GB per process, no swap, `nice 19`, idle I/O class, and at most
four heavy processes at once (≤ 12 GB in all). An out-of-memory kill is an expected outcome: the
load is lowered, the caps are never raised.

| # | Goal | Files | Tests | Acceptance |
|---|---|---|---|---|
| 1 | **Safety harness.** `scripts/safe-run.sh CMD…` runs CMD in a `systemd-run --user --scope` with `MemoryMax=3G`, `MemorySwapMax=0`, `nice -n 19`, `ionice -c3`, and one of four slots (fallback `prlimit --as` when systemd-run is missing). The cap can be lowered by `SAFE_RUN_MEMORY`, not raised above 3G. `eval --jobs N` (default min(4, cores/4)) runs the cases on N threads, with the same report. | `scripts/safe-run.sh`, `crates/cli/src/bench.rs`, `crates/cli/src/main.rs`, `scripts/check.sh`, `CLAUDE.md` | a 100 MB cap kills a 300 MB allocation; a fifth concurrent run waits for a slot; `eval --jobs 4` writes the same report.json (metrics) as `--jobs 1` | harness used by every heavy command from here on; check.sh runs its heavy steps through it |
| 2 | **Measure before touching.** A counting global allocator in the CLI only (core stays pure): current and peak heap bytes, the peak of each stage and what each stage leaves held; a sampling heap profiler (one backtrace per ~1 MB allocated, live bytes by allocation site) for the data structures. `perf --memory` on the four large photos (butterfly, iguana, door, pomegranate) under 2/4/8 Mi px caps and the 2 MP scenes; WASM peak (`scripts/perf-wasm.mjs --memory`). | `crates/cli/src/memory.rs`, `crates/cli/src/perfbench.rs`, `scripts/perf-wasm.mjs`, this note §2 | allocator counts match the process's resident peak within the allocator's overhead | table of the top consumers by stage and by data structure (§2); **stop for review** |
| 3a | **Stream the tracing**: free each boundary's points, variances, attachments and per-span state once it is fitted; keep only the emitted segments. | `crates/core/src/trace/mod.rs`, `planar.rs` | benchmark +0.000, golden identical, `eval --retrace` identical | fitting-loop growth gone from the §2 table |
| 3b | **Bound the span memo by bytes** (64 MB \[budget]) with a deterministic eviction rule and compact entries; it only caches exact costs, so results do not change. | `crates/core/src/trace/memo.rs` | unit test of the eviction order; retrace bit-identical | memo ≤ 64 MB on every photo |
| 3c | **Analysis and topology**: free intermediate planes (tensors, pyramids, buffers) once consumed; the session keeps only what reuse needs (documented, §14.6). | `crates/core/src/lib.rs`, `analysis.rs`, `edges/`, `planar.rs` | session reuse tests; benchmark +0.000 | per-stage peaks lowered in the §2 table |
| 3d | **App**: after a very large image, recreate the Web Worker to give the WASM linear memory back, keeping the session for normal images. | `app/src/lib/engine/` | unit test of the recycle rule; e2e | worker recycled above a memory threshold only |
| 4 | **Targets** (approved): worst large photo ≤ 600 MB at the 4 Mi px cap and ≤ 1 GB at 8 Mi px, native and WASM; 2 MP scenes ≤ 300 MB. A missed target is explained, with the cost of going further. | this note | `perf --memory`, `perf-wasm.mjs --memory` | table before/after |
| 5 | **Safety net**: before tracing, estimate the memory needed from the earlier stages (boundary points, expected nodes); above 1 GB \[budget], lower the processed resolution deterministically instead of crashing, report it in `Stats` and in a one-line UI message (locales en/fr). | `crates/core/src/lib.rs`, `options.rs`, app locales | estimate against the measured peak; a forced-low budget reduces; benchmark unaffected (list any case) | no benchmark case affected |
| 6 | **HQ cap** recomputed with the operator's rule: the largest cap whose peak stays ≤ 1 GB for the worst image and is not worse in quality than the next smaller cap. Reported, not wired. | this note | — | cap and its table |
| 7 | **Verification**: `eval --baseline` bit-identical (through the harness, `--jobs` ≤ 4), `scripts/golden-wasm.sh`, memory and time before/after per photo and cap (time: best of 3 at `nice 19`, ratios only), `scripts/check.sh`; update docs/ALGORITHM.md §12.7, §14.5 and CLAUDE.md. | docs | all gates | all pass |

## 2. Measurements

To be filled by item 2.
