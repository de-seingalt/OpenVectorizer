# 14 — The linear chain: dependencies, order and an adaptive clean-up

A study of the operator rules of docs/UI.md §1 (2026-12-15): the pipeline is one ordered chain,
the pre-processing (size, pixel art, clean-up) runs first and every later stage reads its output,
a module may use what every earlier module produced and nothing later, the interface follows the
chain's order, turning a module off removes its influence downstream, and the clean-up's strength
adapts to the image from signals measured before it, decided once (no feedback loop). It follows
the measurement of `edges_on_cleaned` in docs/UI.md §9.3 item 3 (neutral on the benchmark, but
localization 5–8× worse and the raster detectors failing on sharp drawings) and stops research 13
at its items 5–7 (research/13-relevance.md §7.1).

**Nothing in the engine or the app changed.** The measurements come from dev-only code in
`crates/cli` (the `chain` command, `eval --pre-clean`, `edges`/`detect --strength`,
`--noise-after`) and one accessor of the engine's clean-up (`clean_up`, which the engine itself
does not call). The note ends with an implementation plan for approval (§6) and the decisions
needed from the operator (§7).

## 1. Dependency audit

What each module reads today, what it should read under the rules, what it takes from a later
module (a **violation**), and whether turning it off removes its influence downstream. "Source" is
the analyzed image: the input, or its reduction to the pixel cap, **before** the clean-up;
"prepared" is the image after the clean-up. Code references are to `crates/core/src`.

### 1.1 Preparation (raster, stage A)

| Module (UI section) | Reads today | Should read | Uses from later modules (violations) | Off: influence downstream |
|---|---|---|---|---|
| Input classification (Source image) — `raster/classify.rs` | the input at full size (before the reduction) | same: it is the first measurement | none | `preprocessing.jpeg = false` removes the JPEG floor, the local thresholds, the echo rules and σ_sys of JPEG downstream: **clean** |
| JPEG block map (its view) | the input | same | none | display only |
| Pixel art — `pixel/` | the input at full size (`raster_stages` runs it **before** the reduction) | same | none. **Order**: the UI shows it after Size, the engine runs it before (the size choice is ignored for pixel art) | off: the normal chain runs; **clean** |
| Size — `raster/resample.rs`, `Options.sizeRatio` | the input | same | none | not optional |
| Noise model (Grain) — `raster/noise.rs` | the **reduced** image (`analyze`), shown **above** Size | the reduced image, before the clean-up (it is a signal of the strength rule) | **order**: shown before Size, which it depends on. **Meaning**: every threshold reads it as the noise of the image the edges read; once the edges read the prepared image it must describe the noise **left after** the clean-up (§3.5) | `noiseScale` scales it; not optional |
| Clean-up — `denoise.rs` | the reduced image, at a strength set by **Detail** (Simple: 1.0 below 40 %, 0.7 from 60 to 80 %, 0.5 at 100 %) | the reduced image, at a strength decided from the signals above it (§3) | **Detail** (a palette and tracing setting, `Driven::denoise`) sets a Preparation output | off (`denoise = 0`): the palette, repair, coverage points and zones read the source; **clean**. But its output is read only by the vector side today (next tables) |

### 1.2 Raster guides (stages B–E)

| Module (UI section) | Reads today | Should read | Uses from later modules (violations) | Off: influence downstream |
|---|---|---|---|---|
| Oklab planes and σ₀ smoothing — `analysis.rs` | source | prepared | — | not optional |
| JPEG noise tolerance (Edges, first) — `edges/thresholds.rs` `LocalScale` | λ+ per 32 px tile of the source tensor, JPEG only | the prepared tensor; its need is to be measured again after a strong clean-up (§3.6) | none | `localThresholds = false`: the edges only; **clean** |
| Edges — `edges/` (tensor, M2 noise factor on λ−, thresholds, NMS, chaining, hysteresis, echo and block rules) | source planes; noise model of the source | prepared planes; the **residual** noise model (§3.5) | **reads the source**: the defect of UI §1 | not optional |
| Per-point blur, localization and variance — `edges/local.rs` | windows of **raw source pixels** (gamma sRGB), σ_sys and bias tables calibrated on raw renders (`calib/`), the JPEG σ_sys at q50 | windows of the prepared image; tables valid for what the clean-up leaves (§4) | reads the source | — |
| Edge flags shown in Edges › Technical details | `FLAG_STROKE` set by the thin strokes (Steger, a Shapes analysis) inside `edges::detect` | the flank count belongs to Shapes › Thin strokes | a **later section's** result shown in an earlier one (display only; no stage reads the flag) | — |
| Texture (busyness) — `edges/busy.rs` | edge points | same | none | inspection (`busy` experiment off) |
| ¼ level and relevance cues — `edges/coarse.rs`, `relevance/cues.rs` | the planes the edges read | same (follows the edges) | none | display only |
| Lines and curves — `detect/lines.rs`, `arcs.rs`, `arena.rs` | edge chains; orientations of the a contrario tests on the edge input smoothed at 0.6 | prepared | none | `shapes.enabled = false`: removed from the arena, the tracing and the junctions; **clean** |
| Thin strokes — `edges/steger.rs` | L of the edge input at σ₀; edge points (false blending ridge) | prepared | computed only when `experimental.repair && strokes`: the **repair (Regions) switch turns a Shapes analysis off** | `strokes = false`: no ridges, no spots, no stroke repair; **clean** |
| Spots — `detect/blobs.rs` | halvings of L of the edge input; edge points (one-side and echo tests) | prepared | none | with the thin strokes |
| Relevance (Edges, Shapes, Overview) — `relevance/` | chains, cues, shapes | same | none (research 13 §7.1 checked it) | display only (`relevant_guides` off) |
| Pixel-art grid (Shapes) | the cells | same | none | — |
| Similar-color zones (Zones) — `zones.rs` | **prepared** (default `InputImage::Preprocessed`) | same | none | inspection |
| Salient zones, smooth areas (Zones) — `perception.rs` via `inspect.rs` | **source** (`self.image`) | prepared | reads the source | inspection; nothing reads them |

### 1.3 Vector (stages F–J)

| Module (UI section) | Reads today | Should read | Uses from later modules (violations) | Off: influence downstream |
|---|---|---|---|---|
| Palette (Palette) — `palette.rs` | prepared; Detail parts (k₀, merge); **minimum area**; palette edits | the prepared image; its own color smoothing if kept (§3.7) | the minimum area is set in **Regions › Smallest shape**, a later tab: it removes small sources and the specks (components under it) inside the palette | — |
| Repair F′ (Regions › Repair) — `repair.rs` | prepared; labels; ridges, spots, base shapes (all detected, or the relevant ones under `relevant_guides`) | same | shown **after** Tracing although it runs before the association and the tracing | `experimental.repair = false` (dev) also removes the thin strokes (above). Guide edits remove single overlays; **clean** |
| Small regions (part of Scale) — `repair::SmallZones` | repaired labels, ridges, spots; **Scale** | same | Scale lives in Tracing › Geometry, below Boundaries, yet its merges rebuild the topology that Boundaries shows | — |
| Junctions — `Arena::add_junctions` | labels, edges | same | switched by Shapes (earlier): fine | with the base shapes |
| Association F″ (Tracing › Boundaries) — `assoc.rs` | **source** colors on both sides of each boundary, noise of the source, edge points | prepared colors, residual noise | reads the source | not optional |
| Coverage points (topology) — `planar.rs` | prepared | same | none | — |
| Tracing G–H (Tracing › Geometry) | topology, guides, Geometry, Smoothness, Scale, Detail's tolerance | same | none | Geometry 0: Béziers only |
| Corners (Finishing) — `planar::decide_corners` | runs after the segmentation, reads Smoothness | same | none | mode and radius are its own |
| Symmetries and repeats (Finishing) — `regular/` | after the corners | same | none | `symmetries`, `repeats` (HQ off on large images) |
| Cut-outs and seams (Regions) — stacking, `fillGaps` | the output (stage J) | same | **placed in Regions**, before Finishing, though it is the last stage | output form only |

### 1.4 What the audit finds

1. **The source is read after the clean-up** by the edges, per-point localization, the ¼ level and
   cues, the lines and curves, the thin strokes, the spots, the association F″ and the salient
   zones and smooth areas. The prepared image is read only by the palette, the repair, the coverage
   points and the similar-color zones.
2. **The noise model describes the source.** Every threshold (tensor, M2 factor, ridges, spots,
   association covariances) and every position variance uses it. Under the rules it must describe
   what the edges read: the noise left after the clean-up, predicted from the strength (§3.5).
3. **σ_sys, the blur table, the Devernay bias, the curvature residuals, the correlation lengths,
   the variance ratio and the Steger tables** are calibrated on raw synthetic renders (Gaussian
   blur of a step, then noise or JPEG). They hold for a cleaned image only where the clean-up leaves
   the profile intact (§4).
4. **Detail drives the clean-up.** A Simple-tab setting whose other parts are palette and tracing
   settings sets a Preparation output; under `edges_on_cleaned` every move of Detail reruns the
   whole raster chain (§4.2).
5. **Switches in a later module change an earlier one**: the repair switch removes the thin
   strokes; the minimum area (Regions) acts inside the palette; Scale (Tracing › Geometry) changes
   the topology that Boundaries shows above it.
6. **UI order against engine order**: pixel art runs before Size; the noise model reads the
   reduced image but is shown above Size; the repair and the small-region merges run before the
   association and the tracing but are shown after them; cut-outs and seams are the output stage
   but sit in Regions.
7. **Turning a module off** removes its influence in every case but the repair switch (above):
   clean-up, pixel art, JPEG tolerance, base shapes, thin strokes and spots, relevance filter.

## 2. The target order

The order follows from the dependencies of §1, the rules applied as written: a module reads the
outputs of all the modules above it, a setting acts only below it, and nothing after the clean-up
reads the source.

### 2.1 Engine order

1. **Input classification** on the full-size input (JPEG score and significance, transparency,
   small image). It reads nothing else.
2. **Pixel art** on the full-size input: when a grid is found, the rest of the chain runs on the
   image of one pixel per cell, without clean-up (as today).
3. **Size**: the reduction to the cap or the chosen ratio (not for pixel art).
4. **Noise model** on the reduced image, before the clean-up: the grain as it is.
5. **Clean-up strength**, decided once from 1–4 and the cheap statistics of the reduced image (§3);
   then the **clean-up** itself, and the **residual noise model** predicted from the measured noise
   and the strength (§3.5). Its output is the **prepared image**; nothing below reads the source.
6. **Edges** on the prepared image: Oklab planes, the JPEG noise tolerance (local thresholds), the
   tensor and its thresholds from the residual noise model, chaining, per-point blur, localization
   and variance on windows of the prepared image, the ¼ level and the relevance cues, busyness.
7. **Shapes**: lines and curves from the chains; thin strokes (they also flag the edge points on
   their flanks) and spots; the pixel-art grid.
8. **Zones**: similar-color zones, salient zones and smooth areas, all on the prepared image. They
   read nothing from 6–7 and nothing reads them; their place after the shapes is free (§7, decision 4).
9. **Overview** and the relevance of every guide (display).
10. **Palette** on the prepared image (with its own color smoothing, §3.7), its specks under the
    minimum area.
11. **Regions**: the repair F′ (strokes, spots, blend bands) and the small-region merges.
12. **Tracing**: junctions, the association F″ (boundary status, local colors of the prepared
    image, residual noise), segmentation and fitting with the followed guides.
13. **Finishing**: corners, symmetries and repeats, then the output (cut-outs, seams).

The only engine moves are the clean-up before the edges (with its strength from signals, not from
Detail), the residual noise model, and the association, the salient zones and the smooth areas
reading the prepared image. The thin strokes no longer depend on the repair switch. Everything
else already runs in this order.

### 2.2 Interface order and the moves it needs

| Tab (left to right) | Sections (top to bottom) | Moves from today |
|---|---|---|
| Preparation | Source image · **Pixel art** · Size · **Grain** · Clean-up | Pixel art goes above Size, Grain below Size (it is measured on the reduced image). Clean-up shows its automatic strength and why (the signature of §3), and the noise left after it |
| Edges | JPEG noise tolerance · Edges · Texture | the "reads the image before the clean-up" notes of UI §9.3 item 3 go: every section reads the prepared image. The count of stroke flanks leaves Edges › Technical details for Shapes › Thin strokes and spots |
| Shapes | Lines and curves · Thin strokes and spots · Pixel-art grid | — |
| Zones | Similar-color zones · Salient zones · Smooth areas | salient zones and smooth areas read the prepared image |
| Overview | All guides, one map at a time | — |
| Palette | Palette · **Smallest shape** | Smallest shape (the minimum area) comes from Regions: the palette applies it |
| **Regions** (now before Tracing) | Repair · Small regions | the tab moves before Tracing; the small-region merges of Scale get their own place here (§7, decision 5) |
| Tracing | Boundaries · Geometry | — |
| Finishing | Corners · Symmetries and repeats · **Cut-outs and seams** | Cut-outs and seams come from Regions: they are the output stage |

The Simple tab keeps Detail, the colors, HQ and pixel art. Detail no longer moves the Preparation
clean-up (§3.7, §4.2): it moves the palette's color smoothing, the palette, the minimum area, the
tracing tolerance, Scale and Smoothness, all in the vector tabs.

## 3. Adaptive clean-up strength

### 3.1 What the strength does

The clean-up is the bilateral filter of `denoise.rs`: radius 1 + round(2s) px (1 below 0.25, 2 up to
0.75, 3 above) and color scale σ_c = 0.015 + 0.05 s in Oklab. Today its strength comes from Detail
(0.7 at the default) and only the colors read it. Under the chain the edges read it too, so its
strength has two costs: on a clean edge it bends the anti-aliased profile that the localizers and
the a contrario tests were calibrated on; on a noisy or compressed edge it removes what would become
false points. The question is which images need it and how much.

### 3.2 Edge-level target, on synthetic ground truth

`edges --cleaned --strength s` and `detect --cleaned --strength s` (12 scenes of 256 px per
condition; the edges read the clean-up at s with the noise model of the image before it). RMS
localization error (px) / false points per MP; recall is 100 % everywhere:

| Condition | s = 0 (today) | 0.1 | 0.2 | 0.35 | 0.5 | 0.7 | 1.0 |
|---|---|---|---|---|---|---|---|
| sharp | **0.0057** / 0 | 0.0093 / 0 | 0.0108 / 0 | 0.0314 / 0 | 0.0375 / 0 | 0.0442 / 0 | 0.0686 / 0 |
| sharp, 40 dB | **0.0092** / 0 | 0.0110 / 0 | 0.0123 / 0 | 0.0318 / 0 | 0.0379 / 0 | 0.0449 / 0 | 0.0677 / 0 |
| sharp, 30 dB | 0.0231 / 10.2 | **0.0220 / 0** | 0.0223 / 0 | 0.0366 / 0 | 0.0426 / 0 | 0.0500 / 0 | 0.0729 / 0 |
| sharp, 20 dB | 0.0617 / 50.9 | 0.0563 / 43.2 | 0.0537 / 10.2 | **0.0508 / 0** | 0.0533 / 0 | 0.0575 / 0 | 0.0727 / 0 |
| blur 0.5 | **0.0056** / 0 | 0.0091 / 0 | 0.0095 / 0 | 0.0228 / 0 | 0.0277 / 0 | 0.0337 / 0 | 0.0547 / 0 |
| blur 1 | **0.0070** / 0 | 0.0150 / 0 | 0.0164 / 0 | 0.0382 / 0 | 0.0392 / 0 | 0.0398 / 0 | 0.0592 / 0 |
| blur 2 | **0.0220** / 0 | 0.0377 / 0 | 0.0384 / 0 | 0.0698 / 1.3 | 0.0702 / 1.3 | 0.0673 / 1.3 | 0.0978 / 2.5 |
| blur 1, 30 dB | 0.0336 / 8.9 | **0.0340 / 0** | 0.0341 / 0 | 0.0422 / 0 | 0.0428 / 0 | 0.0447 / 0 | 0.0627 / 0 |
| JPEG q90 | 0.0454 / 3.8 | **0.0460 / 0** | 0.0461 / 0 | 0.0543 / 0 | 0.0572 / 0 | 0.0614 / 0 | 0.0781 / 0 |
| JPEG q50 | 0.1209 / 366 | 0.1173 / 219 | 0.1168 / 183 | 0.1192 / 21.6 | 0.1187 / 10.2 | 0.1174 / 5.1 | **0.1222 / 0** |
| JPEG q50, blur 1 | 0.1191 / 333 | 0.1151 / 156 | 0.1134 / 139 | 0.1110 / 5.1 | 0.1095 / 5.1 | **0.1083 / 0** | 0.1145 / 0 |
| JPEG q30, blur 1 | 0.1819 / 876 | 0.1756 / 598 | 0.1740 / 546 | 0.1636 / 83.9 | 0.1593 / 54.7 | 0.1548 / 31.8 | **0.1545 / 1.3** |
| JPEG q50 4:2:0 | 0.1430 / 224 | 0.1445 / 141 | 0.1441 / 123 | 0.1513 / 15.3 | 0.1521 / 11.4 | 0.1526 / 7.6 | 0.1634 / 0 |
| JPEG q50 4:2:0, blur 1 | 0.1305 / 226 | 0.1255 / 80.1 | 0.1255 / 71.2 | 0.1229 / 3.8 | 0.1215 / 1.3 | **0.1191 / 1.3** | 0.1270 / 1.3 |

Images without edges (false points per MP) and thin strokes (recall of the ridges):

| Case | s = 0 | 0.1 | 0.2 | 0.35 | 0.5 | 0.7 | 1.0 |
|---|---|---|---|---|---|---|---|
| white noise, 10 codes | 55 | 24 | 15 | 0 | 0 | 0 | 0 |
| noise upscaled ×2 | **38** | 137 | 107 | 952 | 592 | 336 | 630 |
| texture (noise blurred 1.2 px) | **109** | 275 | 240 | 689 | 493 | 345 | 491 |
| noise 10 codes + JPEG q50 | 5,087 | 6,887 | 6,124 | 5,479 | 3,408 | 2,075 | **342** |
| stroke 0.75 px, recall | **88.6 %** | 88.3 % | 88.1 % | 86.4 % | 83.9 % | 82.2 % | 75.3 % |
| stroke 4 px, false ridge points | **15** | 48 | 66 | 167 | 180 | 171 | 116 |

Raster detectors (`detect`), segments / circles / ellipses found on 113 / 12 / 12, with the false
segments and arcs of the JPEG q30 condition:

| Condition | s = 0 | 0.1 | 0.2 | 0.35 | 0.7 | 1.0 |
|---|---|---|---|---|---|---|
| sharp | **113 / 12 / 12** | 113 / 10 / 11 | 110 / 8 / 10 | 70 / 1 / 0 | 44 / 0 / 0 | 35 / 0 / 0 |
| sharp, 30 dB | 112 / 12 / 12 | **113 / 12 / 12** | 113 / 12 / 12 | 109 / 6 / 5 | 100 / 0 / 1 | 75 / 1 / 0 |
| sharp, 20 dB | 111 / 12 / 10 | 111 / 12 / 10 | 111 / 12 / 10 | 112 / 10 / 10 | 112 / 11 / 9 | 112 / 10 / 7 |
| blur 1 | **113 / 12 / 12** | 112 / 12 / 12 | 112 / 12 / 12 | 111 / 11 / 12 | 109 / 12 / 12 | 108 / 11 / 12 |
| JPEG q90 | 111 / 12 / 12 | **113 / 12 / 12** | 113 / 12 / 12 | 112 / 12 / 12 | 112 / 12 / 12 | 113 / 12 / 12 |
| JPEG q50 | 111 / 12 / 11 | 110 / 12 / 10 | 109 / 12 / 10 | 108 / 12 / 10 | 110 / 12 / 10 | 111 / 12 / 10 |
| JPEG q30, blur 1 (false s / a) | 107 / 12 / 9 (39 / 21) | 108 / 12 / 9 (46 / 25) | 108 / 12 / 10 (48 / 23) | 109 / 12 / 10 (37 / 16) | 112 / 12 / 10 (32 / 13) | **111 / 12 / 12 (16 / 18)** |

Traced shapes (targets G, the palette reading the same clean-up): sharp 100 % for s ≤ 0.35, 99.5 %
above; sharp 20 dB 90.3 % at 0, **39.5–67 % at 0.1–0.35** (the palette, cleaned less than today's
0.7, posterizes the noise), 89.7 % at 0.7, 99.0 % at 1.0; JPEG 96–98.5 % at every strength.

**What the edges want.** Sharp and blurred edges: **0**; even 0.1 doubles the error of a sharp edge
and loses circles, because a bilateral weight of σ_c ≥ 0.015 still pulls the partly covered pixels
of an anti-aliased edge toward their nearer side. Gaussian noise: a strength that grows with the
noise (30 dB: 0.1; 20 dB: 0.35–0.5). JPEG: grows with the compression (q90: 0.1; q50: 0.7–1.0;
q30: 1.0). Correlated noise and texture (upscaled noise, blurred noise): **0**, the clean-up makes
them worse (38 → 336–952 false points per MP): it flattens the isotropic part that the M2 factor
measures (31 → 11), so the thresholds drop while structure is left. The bilateral filter does not
cut the edges of photos' texture: on the benchmark photos the clean-up at 1.0 removes 13–31 % of the
chains (the old door 41,251 → 28,470); these are visible edges, the relevance's work (research 13),
not the clean-up's.

### 3.3 Benchmark target: a sweep of fixed strengths

`eval testdata --jobs 1 --report-only --pre-clean s`, through `scripts/safe-run.sh`, one category at
a time: the input is cleaned at s before the engine reads it, so that **everything** (edges, shapes,
association, palette) reads the prepared image; the classification is that of the input and the
noise level is scaled back to the input's (`noiseScale`, the noise model of the image before the
clean-up, as `edges_on_cleaned` does). The palette keeps its own Detail-driven smoothing on top of
the prepared image (the decoupled design of §3.7). Pixel art is never cleaned. Reference: a default
run of the same day, identical to `testdata/baseline.json` on all 687 cases (every field but the
times). Cells: mean ΔE · p95 · nodes for s = 0, then the change at s:

| Set | cases | s = 0 (today) | 0.35 | 0.7 | 1.0 |
|---|---|---|---|---|---|
| all | 687 | 1.5895 · 4.88 · 29,540k | +0.0071 · −0.02 · −9 % | +0.0102 · −0.06 · −17 % | +0.0351 · −0.02 · −27 % |
| graphics clean | 85 | 0.3625 · 1.14 · 91k | −0.0063 · −0.03 · −3 % | −0.0024 · −0.01 · −5 % | +0.0142 · +0.03 · −14 % |
| graphics blur | 85 | 0.8176 · 2.93 · 109k | +0.0155 · +0.02 · −9 % | +0.0223 · +0.03 · −8 % | +0.0579 · +0.08 · −20 % |
| graphics half | 85 | 1.0142 · 4.01 · 52k | +0.0254 · +0.05 · −7 % | +0.0267 · −0.02 · −11 % | +0.0346 · +0.01 · −15 % |
| graphics jpeg75 | 85 | 0.5627 · 1.57 · 98k | +0.0015 · −0.01 · −1 % | +0.0083 · −0.01 · −4 % | +0.0247 · +0.02 · −13 % |
| graphics jpeg35 | 85 | 0.6946 · 1.88 · 115k | +0.0123 · +0.09 · −2 % | **−0.0003 · −0.05 · −12 %** | +0.0094 · −0.08 · −20 % |
| graphics noise | 85 | 0.7533 · 1.79 · 135k | −0.0096 · −0.06 · −19 % | **−0.0070 · −0.08 · −26 %** | +0.0106 · −0.03 · −35 % |
| photos clean (JPEG sources) | 26 | 4.1964 · 12.59 · 5,677k | +0.0039 · −0.18 · −8 % | +0.0328 · −0.30 · −16 % | +0.0830 · −0.25 · −23 % |
| photos blur | 26 | 4.7140 · 14.08 · 3,295k | +0.0436 · +0.11 · −10 % | +0.0952 · +0.26 · −20 % | +0.1854 · +0.52 · −33 % |
| photos half | 26 | 5.1047 · 15.84 · 1,335k | +0.0201 · −0.05 · −10 % | +0.0596 · −0.02 · −18 % | +0.1336 · +0.10 · −30 % |
| photos jpeg75 | 26 | 4.4028 · 13.19 · 5,979k | −0.0019 · −0.18 · −10 % | **−0.0246 · −0.34 · −17 %** | −0.0072 · −0.38 · −24 % |
| photos jpeg35 | 26 | 4.3812 · 12.75 · 5,711k | +0.0109 · −0.12 · −8 % | **+0.0063 · −0.23 · −16 %** | +0.0466 · −0.18 · −25 % |
| photos noise | 26 | 4.3667 · 12.79 · 6,654k | −0.0109 · −0.16 · −11 % | **−0.0506 · −0.40 · −19 %** | −0.0034 · −0.43 · −30 % |
| drawings (engravings) | 3 | 9.1660 · 34.72 · 286k | −0.0456 · −0.12 · −4 % | −0.0444 · −0.59 · −5 % | −0.0432 · −0.53 · −11 % |

SVG bytes 571 → 522 / 481 / 430 MB; SVG/PNG median 0.434 → 0.413 / 0.409 / 0.402; total time
261 → 258 / 247 / 239 s (the clean-up costs 85–170 ms per MP, the lighter tracing more than pays
for it). Pixel art is unchanged (never cleaned).

**Per-family target.** On the benchmark the clean-up is a fidelity/size trade everywhere except
where it removes damage: **JPEG and noise** gain or keep ΔE with 12–26 % fewer nodes at 0.7 (q75
photos −0.025, noisy photos −0.051, noisy graphics −0.007, q35 graphics −0.0003 for −12 % nodes);
**sharp, blurred and reduced images** only lose ΔE (blur +0.02 to +0.10, half +0.03 to +0.06) for
their fewer nodes. Clean graphics are indifferent on the benchmark (−0.006 to +0.014) but the
edges of §3.2 forbid any strength there. Per case the best strength (lowest ΔE within 0.01, then
fewest nodes) is noisy (the differences are a few hundredths), so the rule is fitted on the family
means, and the two levels agree: **0 for sharp, blurred, reduced and textured images; about 0.7
for JPEG and noisy ones.** 1.0 is better only for the false points of the heaviest JPEG (q30) and
costs ΔE everywhere on the benchmark.

### 3.4 The signature and the rule

**Candidate signals**, all measured on the reduced image before the clean-up (the `chain` command
writes them per case, `crates/cli/src/chainbench.rs`), at a cost of a few ms per MP:

| Signal (median per family) | What it reads | Graphics clean | blur / half | JPEG q75 / q35 | noise ±16 | Photos clean (JPEG sources) | Photos noise |
|---|---|---|---|---|---|---|---|
| JPEG flag (`preprocessing.jpeg`, share of cases) | 8×8 block-boundary excess, score ≥ 1.10 and 4 SE | 0 % | 1 % / 1 % | 49 % / 58 % | 0 % | 62 % | 0 % |
| noise at mid gray (Immerkær, codes; floor 0.5, JPEG floor 2) | grain | 0.5 | 0.5 / 0.5 | 0.5 / 2 | **10.3** | 2.3 | **11.0** |
| crisp steps (share of strong luma steps flat on both sides) | sharp anti-aliased drawing | **0.92** | 0.0002 / 0.54 | 0.23 / 0.12 | 0.25 | 0.03 | 0.02 |
| ringing (extrema 2–5 px from strong steps, per step) | compression echoes | **0.001** | 0.002 / 0.003 | **0.31 / 0.29** | 0.48 | 0.49 | 0.51 |
| flat 8×8 tiles (share) | flat color | 0.68 | 0.56 / 0.43 | 0.68 / 0.70 | **0** | 0.001 | 0 |
| colors per MP; top-16 share | palette size | 1.1k; 0.99 | 22k; 0.86 / 34k; 0.89 | 61k; 0.78 / 65k; 0.78 | 320k; 0.16 | 122k; 0.03 | 514k; 0.003 |
| megapixels, transparency, pixel art | input class | | | | | | |

The two signals that separate the families the benchmark of §3.3 rewards from those it punishes
are the **JPEG flag** (already computed by the classification) and the **noise at mid gray**. The
others either duplicate them (ringing follows the JPEG flag and the noise; crisp steps fall with
both) or describe what the clean-up must *not* act on (texture, flat tiles, palette size): blur and
reduction leave no signal the clean-up can use, and their best strength is 0 anyway.

**The rule** (decided once, before the clean-up; `chainbench::auto_strength`):

```
pixel art                       → 0 (never cleaned)
JPEG flag, or noise_mid ≥ 3 codes → 0.7
otherwise                       → 0
```

Both constants are `[calibration]`. It was chosen by simulation (per case, the result of the
fixed-strength run that the rule picks) and then **run as such** (`eval --pre-clean auto`,
"measured" below). Variants that were simulated and rejected:

- **Noise threshold** 2.5 to 8 codes: the same result within 0.001 ΔE (a plateau: the noisy
  families sit at 10–11 codes, the clean ones at 0–2.3). 3 is kept as the lowest value above the
  JPEG floor of 2.
- **Strength** 0.5 or 1.0 for the selected images: 0.7 is the best on every selected family but the
  heaviest JPEG (§3.3).
- **A strength graded by the JPEG score** (stronger compression, stronger clean-up): worse than the
  constant 0.7 (the score saturates and is noisy on small images).
- **Ringing as a second JPEG test**, to catch the compressed images the JPEG flag misses: graphics
  q35 −0.0003 ΔE instead of −0.0035; the ringing of sharp drawings and of noise is not that of
  compression.
- **A looser JPEG flag** (score ≥ 1.05 and 2 SE): 108 of the 170 compressed graphics instead of
  about 92, but 6 of the 340 uncompressed ones flagged; not adopted (decision 6 of §7).

**What it selects** (cases cleaned at 0.7 / cases): graphics clean 7 / 85 (flat-shaded renders
with a measured grain of 3–5 codes), blur 1 / 85, half 0 / 85, JPEG q75 42 / 85 and q35 49 / 85
(the ones the JPEG test recognizes), noise 74 / 85; photos clean 24 / 26 (JPEG sources), half
11 / 26, blur 0 / 26, JPEG and noise 26 / 26; engravings 3 / 3; pixel art 0. The eleven noisy
graphics it misses are black-and-white drawings (pictograms, signatures, one logo, thin lines):
uniform noise on pure black and white is clipped to one side, and the noise model has no mid-gray
level to read it at (0.5–2.4 codes). Their loss is small (noise family −0.0066 ΔE measured,
−0.0070 for cleaning all), but the noise model's blind spot on two-level images is a finding of its
own (§7, decision 7).

**Results.** Measured with the rule run as such, against the default run (cells: change of mean ΔE
· p95 · nodes):

| Set | cases | today | rule (measured) | all at 0.7 (§3.3) |
|---|---|---|---|---|
| all | 687 | 1.5895 · 4.88 · 29,540k | **−0.0018 · −0.07 · −14.4 %** | +0.0102 · −0.06 · −17 % |
| graphics clean | 85 | 0.3625 · 1.14 · 91k | −0.0105 · −0.05 · 0.0 % | −0.0024 · −0.01 · −5 % |
| graphics blur | 85 | 0.8176 · 2.93 · 109k | +0.0002 · 0.00 · 0.0 % | +0.0223 · +0.03 · −8 % |
| graphics half | 85 | 1.0142 · 4.01 · 52k | 0 (unchanged) | +0.0267 · −0.02 · −11 % |
| graphics jpeg75 | 85 | 0.5627 · 1.57 · 98k | +0.0077 · 0.00 · −3.8 % | +0.0083 · −0.01 · −4 % |
| graphics jpeg35 | 85 | 0.6946 · 1.88 · 115k | −0.0035 · −0.02 · −11.3 % | −0.0003 · −0.05 · −12 % |
| graphics noise | 85 | 0.7533 · 1.79 · 135k | −0.0066 · −0.07 · −25.9 % | −0.0070 · −0.08 · −26 % |
| photos clean | 26 | 4.1964 · 12.59 · 5,677k | +0.0255 · −0.28 · −14.7 % | +0.0328 · −0.30 · −16 % |
| photos blur | 26 | 4.7140 · 14.08 · 3,295k | 0 (unchanged) | +0.0952 · +0.26 · −20 % |
| photos half | 26 | 5.1047 · 15.84 · 1,335k | +0.0431 · +0.01 · −13.2 % | +0.0596 · −0.02 · −18 % |
| photos jpeg75 | 26 | 4.4028 · 13.19 · 5,979k | −0.0246 · −0.34 · −16.6 % | −0.0246 · −0.34 · −17 % |
| photos jpeg35 | 26 | 4.3812 · 12.75 · 5,711k | +0.0063 · −0.23 · −15.8 % | +0.0063 · −0.23 · −16 % |
| photos noise | 26 | 4.3667 · 12.79 · 6,654k | −0.0506 · −0.40 · −19.3 % | −0.0506 · −0.40 · −19 % |
| drawings (engravings) | 3 | 9.1660 · 34.72 · 286k | −0.0444 · −0.59 · −5.5 % | −0.0444 · −0.59 · −5 % |
| pixel art | 18 | 0.0429 · 0.23 · 3k | 0 (never cleaned) | 0 |

SVG bytes 571 → **496 MB** (−13 %); median SVG/PNG ratio 0.434 → **0.423**; total time 261 → **251 s**
(the clean-up included). The rule keeps the gains of 0.7 on JPEG and noise and gives back the
losses of 0.7 on blurred and reduced images. Its two costs: the **clean photos** (+0.026 ΔE for
−15 % nodes; they are JPEG sources, recognized as such) and the **reduced photos** (+0.043 for −13 %;
11 of 26 keep a JPEG signature or a grain of 3–8 codes after the halving). Both are fidelity/size
trades of the same kind as Detail's, inside the "never regress" bound (0.25) by a factor of six;
the overall mean improves.

On the edges of §3.2, the rule gives the left column (0) for the sharp, blurred, textured and
upscaled-noise cases, so their localization, false points, stroke recall and raster detectors are
those of today. It gives 0.7 for every JPEG case: false points 366 → 5 per MP at q50, 876 → 32 at
q30 + blur; localization equal or better; detectors equal or better (q30: false segments 39 → 32).
Gaussian noise of 30 dB (about 3 codes at mid gray) sits at the rule's threshold: 0.7 removes its 10
false points per MP and costs 0.027 px of localization; 20 dB is selected: 51 false points → 0.

Measured with the rule run as such on the synthetic ground truth (`edges --cleaned --strength=-1`,
`detect --cleaned --strength=-1`; the traced targets read the input cleaned by the rule, as
`eval --pre-clean auto`):

| Condition | RMS px / false per MP (today → rule) | segments / circles / ellipses (today → rule) | G targets (today → rule) |
|---|---|---|---|
| sharp, 40 dB, blur 0.5–2 | unchanged (not cleaned) | unchanged | unchanged |
| sharp, 30 dB | 0.0231 / 10.2 → 0.0413 / 2.5 | 112 / 12 / 12 → **109 / 4 / 5** | 100 % → 97.9 % |
| sharp, 20 dB | 0.0617 / 50.9 → 0.0575 / 0 | 111 / 12 / 10 → 112 / 11 / 9 | 90.3 % → **96.9 %** |
| blur 1, 30 dB | 0.0336 / 8.9 → 0.0393 / 6.4 | — | — |
| JPEG q90 | 0.0454 / 3.8 → 0.0614 / 0 | 111 / 12 / 12 → 112 / 12 / 12 | 97.4 % → 97.9 % |
| JPEG q50 | 0.1209 / 366 → 0.1174 / **5.1** | 111 / 12 / 11 → 110 / 12 / 10 | 96.4 % → 96.4 % |
| JPEG q50, blur 1 | 0.1191 / 333 → 0.1083 / **0** | 109 / 12 / 11 → 112 / 12 / 12 | 98.5 % → 97.4 % |
| JPEG q30, blur 1 | 0.1819 / 876 → 0.1548 / **31.8** | 107 / 12 / 9 (false 39 / 21) → 112 / 12 / 10 (32 / 13) | 97.9 % → 95.9 % |
| white noise 10 codes; upscaled noise; texture | 55 / 38 / 109 → **0 / 38 / 109** false per MP | — | — |
| noise 10 codes + JPEG q50 | 5,087 → 2,075 false per MP | — | — |
| gradient, JPEG q30 | 641 → 641 false per MP (not recognized as JPEG; 0.7 would give 0) | — | — |
| stroke 0.75 px recall | 88.6 % (not cleaned) | — | — |

Two limits show. **Noise near the threshold** (30 dB, about 3 codes): the scenes the rule cleans
lose most of their raster circles and ellipses (12 → 4, 12 → 5), as every strength ≥ 0.35 does on
a sharp edge (§3.2); the traced targets hold (97.9 %), because the tracing fits the arcs from the
boundaries, but the base shapes the tracing follows are fewer. A strength that grows with the noise
(0.1–0.2 at 3 codes, 0.35–0.7 at 8–10) would fit §3.2 better than one step; the benchmark has no
family between 2 and 7 codes to measure it (§7, decision 3). **Compression the JPEG test misses**
(the q30 gradient, half the compressed graphics of the benchmark): it keeps today's false points.

### 3.5 The noise left after the clean-up

Every threshold reads the noise model. Two ways to give the edges the noise of the prepared image
were measured on synthetic ground truth (`edges --cleaned --strength s`, with and without
`--noise-after`):

- **Measure it again on the prepared image** (the Immerkær estimator of §4.3 on the cleaned
  image): it reads 0.28 / 0.15 / 0.11 of the noise before the clean-up at s = 0.35 / 0.7 / 1.0 on
  the noisy graphics, 0.40 / 0.27 / 0.26 on the photos. Far too low: the filter leaves its residual
  spatially correlated, which a high-pass estimator does not see. False points per MP: white noise
  of 10 codes 0 → **1,943** (0.35), **1,105** (0.7); sharp 20 dB 0 → **1,569** (0.35); the M2 factor
  measured on λ− then climbs to 3.9–10.4 but does not make up for it. It is also a measurement after
  the clean-up feeding the thresholds, which the operator's rule 4 forbids for the strength and
  which, here, is simply wrong.
- **Keep the model of the image before the clean-up** (what `edges_on_cleaned` and the
  `--pre-clean` runs above do): no false point on white noise at any strength, recall 100 % on the
  scenes, and the M2 factor measured on the prepared image stays at its floor of 1. It is
  **conservative**: the residual is smaller than the model says, so faint real edges of a cleaned
  image need more contrast than they would.

**Proposal.** A residual model **predicted from the strength**: σ_res(v) = σ(v) · g(s, σ(v)/σ_c(s)),
where g is the attenuation of the noise *in the gradient domain the tensor reads* (the median of λ−
at σ₀, the M2 statistic), tabulated by simulation like the localizer tables (`calibrate`): white
and JPEG noise at several levels through the bilateral filter at each strength. Rough estimate from
these runs (the Immerkær ratio times the square root of the M2 factor measured after the clean-up):
g ≈ 0.5 at 0.35–0.7, 0.33 at 1.0. The M2 factor (and the P7 local factor) stay as they are: they are
measurements the edge stage makes on its own input, not a feedback to the clean-up's strength, which
is decided before.

### 3.6 The JPEG noise tolerance after a clean-up

UI §9.3 item 4 measured the local thresholds with the edges on the image cleaned at 0.7: they still
remove nodes (+3.2 % without them) for 0.005 ΔE. Under the rule every recognized JPEG is cleaned at
0.7, so that measurement is the one that applies: **keep them**, to be measured again with the
residual noise model (§3.5), which lowers the global thresholds and may give the local factor more
to do.

### 3.7 The palette's own smoothing: decoupling it from the Preparation clean-up

Today the one clean-up has two jobs: removing damage (JPEG, noise) and **simplifying the colors**
for the palette, driven by Detail (1.0 at the light end, 0.5 at the detailed end; research 08 §4,
§8.2: it merges anti-aliasing and soft shading into flat colors, about −20 % nodes on clean graphics,
M11 in ALGORITHM §12.6). The first job belongs to the Preparation and must be decided from the image
alone; the second is the palette's, a vector-side setting that Detail must keep moving. Under the
rules both can hold if they are two modules:

- **Preparation › Clean-up**: strength from the rule of §3.4, independent of Detail; everything
  reads its output.
- **Palette › Color smoothing**: the same bilateral filter applied by the palette to the prepared
  image, strength from Detail as today (`Driven::denoise`). Only the palette (and the coverage points
  and the repair, which read the palette's colors) see it. It is a step of the palette module, not
  a second pre-processing: nothing upstream reads it.

All the `--pre-clean` measurements of §3.3–§3.4 are this design: the palette smooths the prepared
image at the Detail strength. For sharp, blurred and reduced images the rule gives 0 and the output
is today's, bit for bit; for JPEG and noisy images the palette sees two filters in a row.
