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
two heavy processes at once (≤ 6 GB in all). An out-of-memory kill is an expected outcome: the
load is lowered, the caps are never raised.

| # | Goal | Files | Tests | Acceptance |
|---|---|---|---|---|
| 1 | **Safety harness.** `scripts/safe-run.sh CMD…` runs CMD in a `systemd-run --user --scope` with `MemoryMax=3G`, `MemorySwapMax=0`, `nice -n 19`, `ionice -c3`, and one of two slots (operator decision after review; fallback `prlimit --as` when systemd-run is missing). The cap can be lowered by `SAFE_RUN_MEMORY`, not raised above 3G. `eval --jobs N` (default min(2, cores/4)) runs the cases on N threads, with the same report. | `scripts/safe-run.sh`, `crates/cli/src/bench.rs`, `crates/cli/src/main.rs`, `scripts/check.sh`, `CLAUDE.md` | a 100 MB cap kills a 300 MB allocation; a third concurrent run waits for a slot; `eval --jobs 4` writes the same report.json (metrics) as `--jobs 1` | harness used by every heavy command from here on; check.sh runs its heavy steps through it |
| 2 | **Measure before touching.** A counting global allocator in the CLI only (core stays pure): current and peak heap bytes, the peak of each stage and what each stage leaves held; a sampling heap profiler (one backtrace per ~1 MB allocated, live bytes by allocation site) for the data structures. `perf --memory` on the four large photos (butterfly, iguana, door, pomegranate) under 2/4/8 Mi px caps and the 2 MP scenes; WASM peak (`scripts/perf-wasm.mjs --memory`). | `crates/cli/src/memory.rs`, `crates/cli/src/perfbench.rs`, `scripts/perf-wasm.mjs`, this note §2 | allocator counts match the process's resident peak within the allocator's overhead | table of the top consumers by stage and by data structure (§2); **stop for review** |
| 3a | **Stream the tracing**: free each boundary's points, variances, attachments and per-span state once it is fitted; keep only the emitted segments. | `crates/core/src/trace/mod.rs`, `planar.rs` | benchmark +0.000, golden identical, `eval --retrace` identical | fitting-loop growth gone from the §2 table |
| 3b | **Bound the span memo by bytes** (64 MB \[budget]) with a deterministic eviction rule and compact entries; it only caches exact costs, so results do not change. | `crates/core/src/trace/memo.rs` | unit test of the eviction order; retrace bit-identical | memo ≤ 64 MB on every photo |
| 3c | **Analysis and topology**: free intermediate planes (tensors, pyramids, buffers) once consumed; the session keeps only what reuse needs (documented, §14.6). | `crates/core/src/lib.rs`, `analysis.rs`, `edges/`, `planar.rs` | session reuse tests; benchmark +0.000 | per-stage peaks lowered in the §2 table |
| 3d | **App**: after a very large image, recreate the Web Worker to give the WASM linear memory back, keeping the session for normal images. | `app/src/lib/engine/` | unit test of the recycle rule; e2e | worker recycled above a memory threshold only |
| 4 | **Targets** (approved): worst large photo ≤ 600 MB at the 4 Mi px cap and ≤ 1 GB at 8 Mi px, native and WASM; 2 MP scenes ≤ 300 MB. A missed target is explained, with the cost of going further. | this note | `perf --memory`, `perf-wasm.mjs --memory` | table before/after |
| 5 | **Safety net**: before tracing, estimate the memory needed from the earlier stages (boundary points, expected nodes); above 1 GB \[budget], lower the processed resolution deterministically instead of crashing, report it in `Stats` and in a one-line UI message (locales en/fr). | `crates/core/src/lib.rs`, `options.rs`, app locales | estimate against the measured peak; a forced-low budget reduces; benchmark unaffected (list any case) | no benchmark case affected |
| 6 | **HQ cap** recomputed with the operator's rule: the largest cap whose peak stays ≤ 1 GB for the worst image and is not worse in quality than the next smaller cap. Reported, not wired. | this note | — | cap and its table |
| 7 | **Verification**: `eval --baseline` bit-identical (through the harness, `--jobs` ≤ 4), `scripts/golden-wasm.sh`, memory and time before/after per photo and cap (time: best of 3 at `nice 19`, ratios only), `scripts/check.sh`; update docs/ALGORITHM.md §12.7, §14.5 and CLAUDE.md. | docs | all gates | all pass |

## 2. Measurements (item 2, before any engine change)

**Tools.** The CLI's global allocator counts the live heap bytes and their peak
(`crates/cli/src/memory.rs`; the engine is untouched). `perf --memory [images…]` vectorizes each
image once and prints, per stage, the peak heap during the stage and the heap held at its end, read
at each lap of the engine's clock (the readings are allocated beforehand so they are not counted).
Built with `--features heap-sites` (and `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, in its own
target directory), `--sites N` adds a sampling heap profile: one allocation sampled per MB
allocated, with its stack; the live samples estimate the bytes of each allocation site, listed for
each stage at its highest point, for what the session holds, and at the global peak. WASM:
`node scripts/perf-wasm.mjs DIR 1 OPTIONS --memory` prints the linear memory after one
vectorization (it never shrinks, so it is the peak); `perf --dump DIR images…` writes the inputs as
RGBA decoded by the CLI, so that WASM and native read the same pixels. Every run went through
`scripts/safe-run.sh` (3 GB cap), one at a time. Check: the counted heap plus the input matches
the process's peak resident set (door at 4 Mi px: 1908 MB counted, 1897 MB resident).

**Corpus.** The four large photos of research/08 §8.4 (Wikimedia Commons, public domain / CC0, not
in the repository): butterfly (*Chlosyne lacinia*, 2000 × 1356, 2.71 MP), iguana (3840 × 2550,
9.79 MP), door (Chania, 2759 × 4246, 11.71 MP), pomegranate (3011 × 2004, 6.03 MP); default settings
(Balanced) with `--max-pixels` 2, 4 and 8 Mi px; and the four 2 MP scenes of `perf`.

### 2.1 Peak memory against the pixel cap

Native: peak heap above the input image (MB) / peak resident set of the process (MiB). WASM: linear
memory after the vectorization (MiB). Segments of the output in the last column of each cell.

| Photo (MP) | 2 Mi px | 4 Mi px | 8 Mi px |
|---|---|---|---|
| butterfly (2.71) | 212 / 233, WASM 214, 80 k | 290 / 303, WASM 280, 110 k | = 4 Mi px (below the cap) |
| iguana (9.79) | 554 / 599, WASM 537, 240 k | 1088 / 1126, WASM 1025, 507 k | 1579 / 1642, WASM 1512, 647 k |
| door (11.71) | **821 / 857, WASM 752**, 518 k | **1861 / 1809, WASM 1646**, 971 k | **killed at the 3 GB cap** (3.1 GB in research/08), WASM not run |
| pomegranate (6.03) | 283 / 311, WASM 287, 128 k | 598 / 607, WASM 582, 200 k | 717 / 736, WASM 709, 222 k |

2 MP scenes (sharp, blurred noisy, JPEG q60, noisy JPEG q50): peak heap 101 / 101 / 101 / 119 MB
above the input; the process (holding the four scenes) peaks at 213 MiB; WASM linear memory 136 /
138 / 138 / 153 MiB (process 203–226 MiB). **The 2 MP objective (≤ 300 MB) is already met.**

WASM needs about 10 % less than native (32-bit pointers and `usize`). The peak follows the output:
1.9–3.0 kB of heap per output segment at 4 Mi px (door 1.9, iguana 2.1, butterfly 2.6,
pomegranate 3.0).

### 2.2 By stage (door, 4 Mi px; MB above the input)

| Stage | ms | peak during | held at the end |
|---|---|---|---|
| analysis (A) | 366 | 155 | 117 |
| edges (B, C) | 3745 | **525** (ridges: Steger candidates 134 MB) | 211 |
| detect (D) | 626 | 342 | 213 |
| denoise, palette (E) | 827 | 265 | 188 |
| repair (F′), junctions | 1410 | 302 | 237 |
| topology (F, F″) | 2408 | 565 | **536 = the session** |
| tracing: up to the end of "trace: corners" | 216 | 1031 | 1031 (+495: the topology built again, its working copy) |
| tracing: isolated shapes, outlines, region shapes | 610 | 1042 | 1036 |
| tracing: fit (G, H, I) | 2911 | **1861** | 1418 |
| tracing: write (J) | 431 | 1258 | 1258 |

The same shape on every photo: the session (stages A–F″) holds 30–40 % of the peak, the tracing
multiplies it by 1.6–2 before fitting, and the fitting loop adds the last third to 45 %.

### 2.3 By data structure (sampled allocation sites, MB)

| Data structure | door 4 Mi px, session | door, peak | iguana 4 Mi px, peak | Where |
|---|---|---|---|---|
| Boundaries of the topology: points, per-point variance, edge position and variance, matched edge point, corners (`fit::Prepared`), component map | 302 | **596** (two copies) | 396 | `planar::lookup_run`, `fit::prepare`, `fit::find_corners` |
| Plans of every run until stage I: segmentation pieces, items, span points | — | 330 | 215 | `fit::plan_segmented`, `segment.rs:718`, `fit::span_points` |
| Span memo (R7): one `BTreeMap` entry per (span, nodes, model kind), with a whole `Model` even for Béziers | — | **289** | 180 | `segment.rs:645`, `memo.rs` |
| Raster stages kept by the session: Oklab planes 50, edge points ~75, junction guides 32, cleaned and reduced images 17 + 17, label maps 17 | 234 | 234 | 128 | `oklab_planes`, `edges::detect`, `add_junctions` |
| Stage I regularization, transient: all candidate pairs sorted (`pairs_1d` 101 MB), greedy and line elements | — | 210 | 49 | `trace/relations.rs` |
| Working copy of the boundaries in `trace_topology` (`topology.prepared.clone()`, fillet corners, frame corners) | — | 166 | 115 | `planar.rs:598`, `split_frame_corners` |
| Rest of the rebuilt topology (relabeled map) | — | 27 | 14 | `lib.rs:576` |
| **Total sampled** | 536 | **1856** | 1100 | |

**Findings.**
1. **The boundaries exist three times during the tracing.** Default settings merge small regions
   by Scale (§3.5), so `Session::trace` builds the whole topology again on a relabeled map
   (`lib.rs:573`) while the session keeps its own, unused by that tracing; `trace_topology` then
   clones the runs to add the fillet corners. That is ~460 MB of the door's 1.86 GB.
2. **The span memo is the largest single structure** (289 MB on the door, 180 MB on the iguana):
   a `BTreeMap` node per cost, each carrying a full `Model` (sized for an ellipse) even for a
   Bézier cost. After a tracing, the session keeps it (in the app, as long as the image is open).
3. **Every run's plan is kept until stage I**, which regularizes across runs (parallel and
   orthogonal relations, equal radii): streaming cannot drop the plans themselves before stage I,
   only what planning alone reads (span points, attachments, the per-span state).
4. **Slack capacity**: the open runs' per-point vectors (`var`, `edge`, `edge_var`, `matched`,
   `measured`) are built at their exact length, then grown by an `insert(0, …)` and a `push`,
   which doubles their capacity: up to half of an open run's per-point bytes are unused.
5. **Stage I's sorted candidate pairs** take 101 MB on the door (24 bytes per pair).
6. Before the tracing, the peak is the edge stage's ridge detection (525 MB on the door), whose
   candidates are freed at its end.

### 2.4 What the fixes of item 3 can reach (estimate, door at 4 Mi px)

| Fix (all bit-identical) | Saving |
|---|---|
| One topology: the tracing takes the session's (or the session keeps the one of the last merges) instead of building a second one beside it | ~300 MB |
| No working copy: fillet corners added to an owned topology | ~165 MB |
| Span memo bounded at 64 MB, compact entries | ~225 MB |
| Exact capacity of the per-point vectors | ~60 MB |
| Plans: drop span points, attachments and per-span state once planned | ~60–100 MB |
| Stage I pairs as (f64, u32, u32) | ~35 MB |
| Session: drop what reuse does not need (to be checked plane by plane) | ~50 MB |
| **Door at 4 Mi px** | **1.86 GB → about 0.9–1.0 GB** |

**Risk for the targets.** At this estimate the iguana at 4 Mi px (1.09 GB) would land near 0.55 GB,
but the **door would stay well above the 600 MB target at 4 Mi px** and above 1 GB at 8 Mi px
(today > 3 GB): its output alone (971 k segments, 28 MB of SVG) keeps ~0.5 GB of plans and
boundaries alive until stage I. Going further needs a change of structure: stage I on a compact
summary of each run (its pieces and models, not its points), so that the points could be freed as
each run is planned, or the safety net of item 5 (a lower resolution above the budget, which changes
the output of such images). To be decided at review.
