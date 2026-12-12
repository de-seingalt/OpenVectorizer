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
| 7 | **Verification**: `eval --baseline` bit-identical (through the harness, `--jobs` ≤ 2), `scripts/golden-wasm.sh`, memory and time before/after per photo and cap (time: best of 3 at `nice 19`, ratios only), `scripts/check.sh`; update docs/ALGORITHM.md §12.7, §14.5 and CLAUDE.md. | docs | all gates | all pass |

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

## 3. Results (items 3–7)

Native heap above the input (MB) / process peak resident set (MiB), WASM linear memory (MiB); all
runs through the harness, one at a time. "Before" is §2.1.

### 3.1 Peak memory against the pixel cap

| Photo | 2 Mi px before → after | 4 Mi px before → after | 8 Mi px before → after |
|---|---|---|---|
| butterfly | 212 → **133** / 156, WASM 214 → 149 | 290 → **178** / 202, WASM 280 → 183 | = 4 Mi px |
| iguana | 554 → **297** / 354, WASM 537 → 304 | 1088 → **544** / 607, WASM 1025 → 529 | 1579 → **787** / 866, WASM 1512 → 779 |
| door | 821 → **513** / 578, WASM 752 → 518 | 1861 → **924** / 983, WASM 1646 → 894 | killed at 3 GB → **1030 / 1014, WASM 1060**, processed at 4.31 MP (safety net) |
| pomegranate | 283 → **199** / 231, WASM 287 → 211 | 598 → **354** / 377, WASM 582 → 368 | 717 → **427** / 469, WASM 709 → 509 |

Without the safety net the door would peak at 1315 MB at 6 Mi px and 1565 MB at 8 Mi px. The 2 MP
scenes are unchanged (101–119 MB, process 213 MiB, WASM 136–153 MiB): their peak is the raster
stages, which item 3 did not touch.

**Time** (best of 3 at `nice 19`, after / before): 0.99–1.01 on every photo and cap, the door at
8 Mi px aside (its first, abandoned attempt at 8 Mi px doubles the time of a direct 4 Mi px run).
Benchmark `eval --retrace`: +6.2 % against the baseline file, +6.5 % for the old binary in the same
session (machine noise).

**Bit-identity.** All 651 benchmark SVGs (`eval --retrace`, `--jobs 2`) byte-identical to those of
the binary before the changes; ΔE, p95, nodes, size +0.000; the golden test (native = WASM)
unchanged; the four photos at 2/4/8 Mi px give the same SVG hashes before and after (without the
safety net, which only acts on the door at 6–8 Mi px). No benchmark case is reduced by the safety net.

### 3.2 What was done (door, 4 Mi px, sampled allocation sites at the peak, MB)

| Data structure | before | after | Fix |
|---|---|---|---|
| Boundaries of the topology | 596 (two copies) | 245 | 3c: one topology, keyed by what it was built from (repairs, Scale merges, crack log): a tracing with other merges drops the session's before building its own; per-point vectors at exact size |
| Working copy in `trace_topology` | 166 | 26 | 3a: per-point data in `Rc<Vec<_>>`, shared with the topology; only the corners are copied |
| Plans of every run | 330 | 179 | 3a: exact-size items, pieces and span points; a run's plan freed once drawn |
| Span memo | 289 | 72 | 3b: Bézier costs without a model, a byte budget of 64 MB (estimated; the oldest spans of the older generation are evicted first) |
| Stage I, transient | 210 | 114 | 32-bit pair indices, pairs at exact size, unstable sort (the keys are unique) |
| Raster stages kept by the session | 234 | 234 | 3c: kept (re-association, overlays, renewal read them) |
| **Peak** | **1861** | **924** | |

**3a, streaming.** Stage I reads every run's plan, and drawing (H) needs the span points after
stage I, so a run's points can only be freed once it is drawn; freeing them earlier is the
change of structure planned in §4.
**3c, the session.** The Oklab planes, edge points, cleaned image, base labels and raw detections
are all read again by a re-association (any change of Geometry or Scale), by the inspection
overlays or by a renewal; dropping them would make those slower, so they stay (ALGORITHM.md §14.6).
**3d, the app.** The engine replaces its Web Worker when a request carries a new image and the
worker's WASM memory, reported with every answer, is above 512 MiB \[budget]
(`app/src/lib/engine/recycle.ts`, unit-tested); the same image keeps its session whatever its size.

### 3.3 Safety net (item 5)

After stage F the session estimates the peak from the pixels processed, the boundary points of the
topology and the runs mostly on a real edge: 40 + 210 + 3700 bytes each, fitted on the four photos
at caps 1, 2, 4, 6 and 8 Mi px (least squares, rounded up). The estimate is within −14 % to +14 %
of the measured peak, and 0 to +14 % from 4 Mi px (a model on pixels and crack edges alone, known
before the topology, was off by −40 % to +23 %: the door's runs on real edges cost more than the
iguana's posterization runs). Above 1 GiB the stages run again at the cap that brings the estimate
to 85 % of the budget (at least 1 Mi px, at most four times). The door at 6 Mi px is processed at
4.0 MP, at 8 Mi px at 4.3 MP. `Stats.memoryPixels` reports it; the interface adds "image reduced to
N MP to fit in memory" to the status line.

**Miss.** WASM peaks at 1060 MiB for the door at 8 Mi px (native 1014 MiB resident): the first
attempt builds the session at 8 Mi px before the estimate can be made, and WASM memory keeps that
peak. An estimate before the topology (from the crack edges, a lower bound) would avoid it at the
cost of a looser model.

### 3.4 HQ cap (item 6, reported, not wired)

| Cap | door peak (MB) | door ΔE / p95 | iguana ΔE / p95 | pomegranate ΔE / p95 | butterfly ΔE / p95 |
|---|---|---|---|---|---|
| 1 Mi px | 287 | 5.50 / 15.6 | 4.89 / 12.7 | 3.70 / 7.6 | 3.99 / 8.1 |
| 2 Mi px | 513 | 4.80 / 12.7 | 4.47 / 10.4 | 3.46 / 7.1 | 3.83 / 7.5 |
| 4 Mi px | 924 | 4.25 / 10.2 | 3.72 / 8.2 | 3.36 / 6.7 | 3.86 / 7.7 (full size) |
| 6 Mi px | 1315 | — | | | |

The worst image is the door; the largest cap whose peak is ≤ 1 GB is 4 Mi px, and its quality is
better than at 2 Mi px. **HQ cap: 4 Mi px**, the same as Balanced: with the present engine, the
Precise cap of 8 Mi px only runs within 1 GB through the safety net. (Precise differs from
Balanced only by its cap, so the peaks are those of §3.1.)

## 4. Plan of the next step: stage I on compact summaries (not started)

**Goal.** Item 3 left two structures that grow with the output and live through the whole fitting
loop (door at 4 Mi px, §3.2): the **plans of every run** (179 MB), which keep each span's points,
variances and attachments until drawing, and **stage I's transient** (114 MB). Stage I
(regularization, §11) needs every run's plan at once, so the plans cannot be dropped as each run is
planned; but what stage I reads from the points is small, and what drawing (H) reads from them can
be computed again from the topology, which the session keeps anyway. This plan makes the plans
compact. It is the only change of structure in the tracing; it needs the operator's approval
before any code.

**What reads the span points today.**
- Stage I, step 1 (`relations::regularize`): for every free line, free arc and guide piece, the
  inlier points and their variances, summed into weighted moments (`Sums`, `CircleSums`) per owner
  (a free piece is its own owner; a guide owns all its pieces, across runs).
- Stage H (`RunPlan::emit`, `corner_moves`): refits each piece through its (possibly moved) ends
  and draws it, from the span's points and variances; the attachments are read again.
- Stage H (`junction_moves`): only the run's boundary end points (`Prepared::pts`, kept by the
  topology) and the plans' primitives, not the span points.

The span points themselves are a pure function of the run's boundary (`Prepared`, in the
topology), its layout (anchors, hidden points, posterization status), the smoothing of
`span_points` and, for a closed run without anchors, the rotation chosen in `plan_segmented`.

| # | Goal | Files | Bit-identity | Tests | Acceptance |
|---|---|---|---|---|---|
| 1 | **Piece moments at planning.** When a span is planned, compute for each free line or arc piece of at least `MIN_POINTS` points its stage-I moments (inlier test, weights, `Sums` / circle normal matrix) exactly as step 1 of `regularize` does, and store them in the `SpanPlan` (about 100 bytes per piece instead of its points). Step 1 reads the stored moments for free pieces. | `trace/relations.rs`, `trace/mod.rs` | **Identical** for free pieces: the moments of a free owner are summed from zero over the same points in the same order, by the same code (moved into a function both paths call). | unit test: on random scenes and the benchmark's synthetic sources, the moments stored at planning equal (bits) those of the current step 1; `cargo test` | benchmark +0.000 everywhere, `eval --retrace` identical, golden identical |
| 2 | **Guide pieces.** A guide's moments add the pieces of several runs in run order. Floating-point addition is not associative, so per-piece partial sums added afterwards would change the last bits. Keep, for guide pieces only, the inlier points and variances (`Vec<(P, f64)>`, exact size) in the plan, and accumulate them in run order as now. | `trace/relations.rs` | **Identical** (same additions in the same order). Guide pieces are a few percent of the pieces on photos (to be counted on the door before coding). | same as 1 | same as 1 |
| 3 | **Span points recomputed at drawing.** The `SpanPlan` keeps the anchors of its span (indices and points, end tangents, the rotation of an anchor-less closed run) instead of `pts`, `var` and `attached`; stage H calls the same `span_points` + smoothing + variance + `attachments` code on the run's `Prepared` (owned by the topology, alive through the tracing) just before `emit`, then drops them. Planning drops them as soon as the span is segmented. | `fit.rs` (`plan_segmented`, `span_points`, a new `SpanAnchors`), `trace/mod.rs` (`SpanPlan`, `emit`, `piece_points`), `planar.rs` (`fit_runs`) | **Identical by construction** (a pure function called twice on the same inputs); the risk is an input missed in the recomputation (the working copy `pts` of `plan_segmented` is smoothed and rotated before `span_points`; the variance closure reads `edge_var` for measured points). Guarded by an equality check in debug builds and by the tests. | debug assertion: the recomputed points, variances and attachments equal the planned ones (bits) on every span of the benchmark (`cargo test` builds and a debug `eval --filter synthetic`); unit test on random scenes; benchmark +0.000, retrace identical, golden identical | same as 1, and plans of the door at 4 Mi px ≤ 90 MB |
| 4 | **Stage I's transient.** Free the elements and classes of each family (orientations, offsets, radii, centers) before the next one, and build the candidate pairs of one family at a time (already exact-size since item 3). | `trace/relations.rs` | **Identical** (same pairs, same order, same greedy). | `cargo test`; benchmark +0.000 | stage I transient of the door ≤ 70 MB |
| 5 | **Measure.** `perf --memory` and `perf-wasm.mjs --memory` on the four photos at 2/4/8 Mi px, timings best of 3; update §3 and ALGORITHM.md §14.5. | this note | — | — | table before/after |

**Expected savings** (door, 4 Mi px, heap above the input; from the allocation sites of §3.2):
plans 179 MB → ~70–90 MB (the pieces, items and anchors stay; points, variances and attachments
go), stage I 114 MB → ~60–70 MB. **Peak 924 MB → about 800–830 MB.** The iguana at 4 Mi px
(544 MB) would move to ~480 MB. The cost in time: the span points, variances and attachments are
computed twice (planning and drawing), about 2–4 % of the tracing (to be measured; `span_points`
and the smoothing are linear, `attachments` is the larger part).

**Risk to bit-identity and how it is measured.** Items 1, 3 and 4 are designed to be strictly
bit-identical; item 2 exists to keep guide pieces identical. If a step turns out not to be
(an input missed), it shows as a difference in the byte comparison of every benchmark SVG against
the SVGs of the commit before (all 651 cases, including `--retrace`), in the golden test, and in
the hashes of the four photos at 2/4/8 Mi px. Such a step is fixed, not baselined: this plan has no
step that is allowed to change outputs, so `testdata/baseline.json` is not touched.

**What this does not reach.** The door at 4 Mi px would still be ~0.8 GB, above the 600 MB target.
The rest of its peak is the session (topology 245 MB, raster stages 234 MB) and the transient
working state of the fitting loop. Going lower needs steps that change outputs or time, each to be
decided separately: per-point data of the topology in `f32` (output-changing, measured by the
benchmark), the Oklab planes and edge points dropped after the topology and recomputed when a
re-association needs them (bit-identical, slower retrace), or the safety net's budget lowered
(output-changing on the largest photos only).
