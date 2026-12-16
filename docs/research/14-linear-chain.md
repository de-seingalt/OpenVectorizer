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
`--noise-after`, `relevance --pre-clean-auto`) and one accessor of the engine's clean-up
(`clean_up`, which the engine itself does not call). The note ends with an implementation plan for approval (§6) and the decisions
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
  91, but 6 of the 340 uncompressed ones flagged; not adopted (decision 6 of §7).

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

**Is the palette's smoothing still needed once the image is prepared?** The cases the rule cleans,
run once more with the palette's smoothing off (`--pre-clean auto --denoise 0`): the palette then
reads the prepared image only, one filter at 0.7, the same filter it applies today. Change of mean
ΔE and nodes against today:

| Cleaned cases | n | rule, palette smoothing on (the design) | rule, palette smoothing off |
|---|---|---|---|
| graphics JPEG q35 | 49 | −0.0060 · −12.2 % | −0.0004 · +0.6 % |
| graphics JPEG q75 | 42 | +0.0155 · −4.1 % | −0.0005 · −0.4 % |
| graphics noise | 74 | −0.0075 · −26.4 % | −0.0002 · +0.9 % |
| photos JPEG q35 | 26 | +0.0063 · −15.8 % | +0.0144 · +0.3 % |
| photos JPEG q75 | 26 | −0.0246 · −16.6 % | +0.0024 · +0.1 % |
| photos noise | 26 | −0.0506 · −19.3 % | −0.0065 · 0.0 % |

With one filter the output is today's within 0.015 ΔE and 1 % of the nodes: **the edges reading the
prepared image are neutral on the benchmark** (as UI §9.3 item 3 found), and the benchmark gains of
§3.3–§3.4 come from the palette reading a doubly smoothed image on JPEG and noisy inputs. The
edges' gain is elsewhere: false points and detector recall (§3.2), and the relevance on JPEG
textures (§4.1). So the palette keeps its Detail-driven smoothing on top of the prepared image;
its strength could later be retuned for prepared images (the q75 graphics, +0.0155, would prefer
less), a Detail-table question for research 08's protocol, not a Preparation one.

## 4. What must be recalibrated, and what the chain costs interactively

### 4.1 Recalibration

The rule has **two strengths** (0 and 0.7). Everything calibrated on raw images stays valid for the
images it leaves at 0 (sharp, blurred, reduced, textured, pixel art: their output is today's, bit
for bit). What must be measured again concerns only the cleaned images, at one strength:

| What | Where | Today calibrated on | What changes | How |
|---|---|---|---|---|
| Devernay bias, blur map, σ_sys, curvature residuals, correlation lengths, variance ratio (`calib::Tables`) | `calib/generate.rs`, `calibrate --write` | Gaussian-blurred steps, raw, with noise | a cleaned profile is sharper at the center and flatter on the sides (bilateral); the localizers' bias and spread change (§3.2: sharp RMS 0.0057 → 0.0442 at 0.7) | a second table set, **"after the clean-up at 0.7"**, generated from the same scenes passed through the filter; the localizer reads the set of the strength the chain applied |
| σ_sys of JPEG | same, `sigma_sys_jpeg` | JPEG q50, raw | every recognized JPEG is cleaned at 0.7 | regenerate it on q50 cleaned at 0.7 (it replaces the raw one: a recognized JPEG is always cleaned) |
| Steger σ and width tables, ridge maximum width | same | raw strokes | thin strokes of cleaned images (stroke 4 px: false ridge points 15 → 171 at 0.7) | in the "after clean-up" set |
| Residual noise attenuation g(s, σ/σ_c) | new table, §3.5 | — | replaces the source noise model for the thresholds of a cleaned image | simulation of white and JPEG noise through the filter, M2 statistic of λ− at σ₀ |
| Local JPEG thresholds (P7) and the M2 factor | `edges/thresholds.rs` | raw JPEG | they keep measuring their own input | measure their effect again with g (§3.6) |
| Relevance constants (weights, minimum 0.35, guard) | `relevance.rs`, research 13 §5 | edges of raw images | the chains of cleaned images | `openvectorizer relevance --pre-clean-auto` (below); constants kept unless a target is missed |
| Palette Detail table (`Driven::denoise`, research 08) | `options.rs`, `slider.ts` | one clean-up | cleaned images get two filters | §3.7 and the measurement below; the anchors re-measured only if the palette's smoothing changes |
| The memory estimate | `lib.rs`, §14.5 | — | the prepared image is held next to the source while the raster stages run (one more RGBA image, 4 B/px, for the cleaned images only) | `perf --memory` on large photos; recalibrate if the peak moves |
| Golden hashes, `testdata/baseline.json` | `scripts/golden-wasm.sh`, `testdata/` | — | every cleaned case changes | new baseline in a dedicated commit |

**Relevance on the new chain** (`relevance --pre-clean-auto`, the protocol of research 13 §3; the
input cleaned by the rule, nothing recalibrated). Graphics: recall outside the lowest class
unchanged (clean 99.74 %, JPEG q35 99.86 %, noise 99.68 → 99.67 %); the chains of JPEG graphics
fewer (105 → 101) and more precise (86.7 → 87.9 %). Photos: chains −17 % on the clean photos
(JPEG sources; 8,766 → 7,279), length kept at R ≥ 0.35 60.7 % (was 57.4), class 83.8 → 85.7 %.
Subject over texture: the **JPEG** cases gain the most (dense sharp texture precision 12.1 →
42.4 %, sparse blurred 48.9 → 90.5 %, all texture 33.7 → 68.4 %), the **noisy** ones lose a little
(dense blurred background 65.3 → 55.1 %, chains 238 → 562; texture noise 54.3 → 49.2 %): the
clean-up turns white noise into blobs a few pixels wide, the correlated-texture case of §3.2, and
the noise model of the image before the clean-up no longer bounds them. Rankings hold (82–99.9 %),
so the score's constants need no change for JPEG; the noisy texture case is the first check of
the residual noise model (it lowers the thresholds: it could make this worse) and of a gentler
strength for noise (§7, decision 3).

### 4.2 Interactive cost: Detail and the clean-up

The session caches the raster stages (analysis, edges, detection) under a key; a move of a
vector-side setting reruns only the palette and what follows. Under `edges_on_cleaned` the key
holds the clean-up's strength, and Detail sets it, so **every move of Detail reruns the raster
chain**. `perf` (best of 1, 2 MP scenes, and one benchmark photo of 0.61 MP), with the stages a
Detail move reruns:

| Image | whole run | Detail move today (clean-up + palette … tracing) | Detail move if Detail drives the edges' clean-up | |
|---|---|---|---|---|
| sharp 2 MP | 777 ms | 388 ms | 777 ms | ×2.0 |
| blur + noise 2 MP | 1,078 ms | 604 ms | 1,078 ms | ×1.8 |
| JPEG q60 2 MP | 846 ms | 445 ms | 846 ms | ×1.9 |
| blurred, noisy, JPEG q50 2 MP | 1,208 ms | 612 ms | 1,208 ms | ×2.0 |
| photo 0.61 MP (137k edge points) | 2,412 ms | 1,707 ms | 2,412 ms | ×1.4 |

**Decoupling** (§3.7) removes the cost: the Preparation clean-up depends only on the image (its
strength comes from the rule), so it belongs to the raster key and is computed once; Detail moves
the palette's own smoothing, which is where today's clean-up already sits (the `denoise` stage of
the table, 29–204 ms). A Detail move then costs what it costs today. A manual override of the
Preparation strength (Expert) reruns the raster chain, as a change of Size does today.

## 5. Research 13 items 5–7 on the new chain

Items 5–7 of research 13 (the relevance of boundary pieces, the tracing that spends precision by
class, the Minimum relevance driven by Detail) were stopped because the relevance would have been
fitted on edges that read the source. On the chain of §2 they read the prepared image: for the
images the rule leaves at 0 nothing changes (the graphics, where items 6–7 must leave the output
identical, are almost all among them), and for the cleaned ones the chains are fewer and the
relevance holds its targets (§4.1). The noisy texture case is the one to watch: the clean-up makes
more texture chains there (§4.1), exactly what items 6–7 are meant to simplify. They are re-run as
written (research 13 §7, sweeps of k_s, k_a, R_min), last in the plan below, on the chain once its
tables are recalibrated, so that their constants are fitted only once.

## 6. Implementation plan (for approval; not started)

Each item: goal · files · tests · acceptance. Engine items through `eval --baseline` (`--jobs 1`,
by category, `scripts/safe-run.sh`), `cargo test`, clippy and the golden test; a new baseline only
in its own commit when an item is accepted. Items 1–3 leave every SVG bit-identical; item 4 is
behind an experiment switch until item 8 adopts it.

1. **Interface order (no engine change).** Goal: the tabs follow the chain (§2.2). Pixel art above
   Size, Grain below Size; Smallest shape moves from Regions to Palette; Cut-outs and seams from
   Regions to Finishing; the Regions tab before Tracing; the stroke-flank count from Edges ›
   Technical details to Shapes › Thin strokes. · `app/src/lib/` (inspector tabs and sections),
   locales, docs/UI.md · tests: `pnpm check`, `pnpm test`, e2e of the tab order (screenshots for
   the operator) · acceptance: SVG unchanged; every setting reachable where §2.2 places it.
2. **Thin strokes independent of the repair switch.** Goal: turning Regions › Repair off no longer
   removes a Shapes analysis (§1.4 item 5). · `lib.rs` (`experimental.repair && strokes`
   condition), docs/ALGORITHM.md · tests: with `repair=false` the ridges are still in the inspect
   output; determinism · acceptance: default SVG bit-identical (repair is on by default).
3. **Pre-clean signals and the strength rule as an engine module.** Goal: `Preprocessing` computes
   the signals of §3.4 (JPEG flag, noise at mid gray; the others as display only) and the strength
   (pixel art 0; JPEG or noise ≥ 3 codes: 0.7; else 0), shown in Preparation › Clean-up with its
   reason; an Expert override (`preprocessing.cleanStrength`, auto by default). Nothing reads it
   yet. · `crates/core/src/denoise.rs` or a new `raster/cleanup.rs`, `options.rs`, `inspect.rs`,
   generated TS, `DEFAULT_OPTIONS`, locales, docs/ALGORITHM.md §4 · tests: a sharp logo → 0, its
   JPEG q35 → 0.7, its noisy version → 0.7, pixel art → 0; deterministic; constants tagged
   `[calibration]` · acceptance: SVG unchanged; the strengths equal those of
   `chainbench::auto_strength` on every benchmark case (`chain` output).
4. **The prepared image feeds the whole chain** (experiment `linear_chain`, off). Goal: §2.1: the
   Preparation clean-up at the rule's strength runs before the edges; edges, per-point windows,
   ¼ level and cues, shapes, strokes, spots, association F″, salient zones and smooth areas read
   the prepared image; the noise model stays that of the image before the clean-up (§3.5, until
   item 6); the palette applies its Detail-driven smoothing to the prepared image (§3.7); the
   raster key holds the rule's strength, not Detail (§4.2). Retire `edges_on_cleaned`. · `lib.rs`
   (`raster_stages`, `RasterKey`, `InputImage`), `assoc.rs`, `inspect.rs`, `palette.rs`,
   `options.rs`, docs/ALGORITHM.md §4–§8 · tests: with the switch on, a sharp logo's SVG equals
   the default (strength 0); a noisy disc's edges have no false chain; a Detail change does not
   rebuild the raster stages (session test counting raster runs) · acceptance: `eval` with the
   switch on reproduces the `--pre-clean auto` run of §3.4 within ±0.002 ΔE per family (all
   −0.0018, nodes −14 %, bytes −13 %); `edges`/`detect` reproduce §3.4's synthetic table;
   `perf`: a Detail move costs what it costs today (§4.2); `perf --memory` on the large photos
   within the §14.5 estimate (recalibrate if not).
5. **Tables after the clean-up.** Goal: the localizers and Steger of cleaned images use tables
   generated on cleaned scenes (§4.1). · `calib/generate.rs` (scenes passed through the filter at
   0.7; second table set; `sigma_sys_jpeg` on cleaned q50), `calib/tables.rs` (`calibrate
   --write`), `edges/local.rs`, `edges/steger.rs` · tests: the calibration test (predicted vs
   measured σ within its bound) for both sets · acceptance: `edges` on the cleaned conditions:
   predicted RMS within 25 % of measured (today 0.0082 predicted vs 0.0442 measured on sharp at
   0.7); stroke 4 px false ridge points back near 15; `eval` with the switch: no family worse than
   item 4 by more than 0.005 ΔE.
6. **Residual noise model.** Goal: §3.5: the thresholds of a cleaned image read σ_res(v) = σ(v) ·
   g(s, σ(v)/σ_c), g tabulated by simulation; Grain shows the noise left. · `raster/noise.rs`
   (residual function), `calib/` (g table), `edges/thresholds.rs`, `assoc.rs` · tests: white noise
   of 10 codes cleaned at 0.7: no false point; a faint edge of 3σ_res found · acceptance: `edges`:
   false points on white noise and JPEG stay at their item-4 level, recall of faint edges up;
   `relevance --pre-clean-auto`-equivalent: noisy texture precision not worse than item 4;
   `eval`: within 0.005 ΔE of item 4 per family. If false points rise, keep the model of the image
   before the clean-up (decision 2).
7. **JPEG tolerance and relevance constants on the chain.** Goal: §3.6, §4.1. Re-run UI §9.3 item 4
   (local thresholds on/off) and `openvectorizer relevance` on the chain; keep or retune. ·
   `edges/thresholds.rs`, `relevance.rs` constants only if a target is missed · acceptance:
   research 13's targets (graphics recall ≥ 99.5 % outside the lowest class, dense-texture ranking
   ≥ 74 %).
8. **Adopt the chain.** Goal: `linear_chain` on by default; remove the old paths; Detail no
   longer moves the Preparation clean-up; Preparation › Clean-up shows "automatic: 0.7, JPEG
   compression" or "automatic: off, sharp image". · `options.rs`, `lib.rs`, generated TS,
   `DEFAULT_OPTIONS`, `slider.ts` (Detail's denoise column now the palette smoothing), docs/UI.md,
   docs/ALGORITHM.md, golden hashes · acceptance: `eval --baseline` passes; mean ΔE not worse
   than today (−0.0018 measured), nodes −14 %, no family worse than +0.05; new baseline in its own
   commit; golden native = WASM.
9. **Research 13 items 5–7 on the new chain.** Goal: §5: the relevance of boundary pieces
   (experiment `relevance_trace`), the tracing that spends precision by class (sweeps of k_s, k_a,
   R_min, `--report-only`, one process), the Minimum relevance driven by Detail; as written in
   research 13 §7 items 5–7, with their acceptance (graphics within ±0.01 ΔE and nodes unchanged;
   photos −20 % nodes target; the +0.25 gate; salient zones not worse).

Order rationale: 1–3 change no output and can land at once; 4 is the move the rules ask for,
measured against the study; 5–7 recalibrate what 4 invalidates, each measurable alone; 8 adopts;
9 builds the relevance on the final chain.

## 7. Decisions for the operator

1. **Detail no longer moves the Preparation clean-up.** Its strength comes from the image (§3.4);
   Detail moves the palette's own smoothing, applied to the prepared image (§3.7). Without it a
   Detail move costs ×1.4–2.0 (§4.2), and the clean-up would depend on a vector setting.
2. **The noise model of a cleaned image**: predicted from the strength (§3.5, item 6), or kept
   as the image's before the clean-up (simpler, conservative, measured). Re-measuring it on the
   cleaned image is ruled out (wrong by a factor 3–9, false points ×30).
3. **One strength (0.7) or a strength graded by the noise.** 0.7 is best on the benchmark; on
   synthetic noise near the threshold (3 codes) it loses raster circles and ellipses (§3.4) and
   on noisy texture it adds chains (§4.1). A graded strength (about 0.1–0.2 at 3 codes, 0.7 from 8)
   would follow §3.2 but needs a benchmark family between 2 and 7 codes, which the benchmark lacks.
   Proposal: 0.7 now, a graded rule as a later measured item.
4. **Zones' place.** The zones read the prepared image and nothing reads them; they can stay
   after Shapes (proposed) or move before Edges.
5. **The small-region merges of Scale in Regions.** Scale (Tracing › Geometry) also merges small
   regions before the tracing; the proposal gives the merges their place in Regions, with Scale
   still driving them, so that Boundaries shows the topology it is given.
6. **A looser JPEG test** (score ≥ 1.05, 2 SE): 108 / 170 compressed graphics recognized instead
   of 91, 6 / 340 false. Not proposed now: those six would be cleaned at 0.7 and lose their
   circles; a second look at the test belongs to the JPEG classification, not to this chain.
7. **The noise model's blind spot on two-level images**: uniform noise on black-and-white drawings
   reads 0.5–2.4 codes (no mid-gray level), so 11 of 85 noisy graphics are not cleaned. A fix
   (noise measured at the levels present, clipped noise modeled) is a noise-model item of its own.
8. **An Expert override of the Preparation strength** (auto, off, or a value): proposed, with the
   raster rerun it implies.

### 7.1 Operator's answers (2026-12-16)

1. **Detail keeps acting on the clean-up.** The single slider must stay meaningful by acting at every
   level of the chain; speed is not a reason to take the clean-up away from it. Instead, with High
   quality off (fast mode), Detail acts on the smoothing only by steps: its range is cut into three
   bands, and the clean-up strength changes only when the slider crosses a band boundary, so small
   adjustments never rerun the raster chain; with High quality on, Detail acts continuously. The
   adaptive rule (§3.4) gives the base strength from the image's signature (0 for sharp drawings and
   pixel art); Detail modulates it within each signature, never turning a 0 into a cleaning of sharp
   drawings. To be measured and calibrated on the benchmark like the other driven settings.
2. **An Expert override of the clean-up strength** in Preparation, Automatic by default (the rule
   and Detail), with the usual Auto/reset control.
3. **Scale's small-region merges move into Regions**, before Tracing, so nothing downstream rebuilds
   what Tracing shows above it.
4. **Order of work:** this linear chain first; then the colors work (the colors count driven by
   Detail but never bounded by it once set by hand, extraction re-run to reach the requested count;
   and the compensation of the duller colors on photos), calibrated on the final chain.

The other decisions of §7 keep the note's recommendations (predict the residual noise from the
strength; one strength per signature until a measurable family exists between 2 and 7 codes; Zones
where §2 places them; JPEG test unchanged; two-level noise model as a separate item).

## 8. Implementation (the plan of §6 with the answers of §7.1)

The items of §6 in their order, amended. Items 1–3 and every experiment switch leave the
benchmark bit-identical (checked against `testdata/baseline.json` on every field but the times);
the output changes only at item 8 (adoption, with its own baseline commit) and after.

**The clean-up's strength (amendment 1).** `strength = override ?? base(signature) × f(Detail)`.
The base is the rule of §3.4 (pixel art 0; JPEG flag or noise at mid gray ≥ 3 codes: 0.7; else
0): a 0 stays 0 at every Detail, so sharp drawings and pixel art are never cleaned. `f` is the
Detail factor, 1 at the default: with HQ off the slider is cut into three bands (light below 1/3,
middle, detailed from 2/3) and `f` takes one value per band, so the strength, and the raster
chain, change only when the slider crosses a band boundary; with HQ on `f` is continuous, piecewise
linear through the three band values placed at 1/6, the default (0.6) and 5/6, so the default is
the same with HQ on or off. The band values are calibrated in item 8 on the benchmark's
size/fidelity front of the cleaned cases (training sources, then the held-out third scored once,
research 08 §1). The palette keeps its own Detail-driven smoothing (`Options.denoise`, §3.7) on top
of the prepared image. The raster stages are reused across a Detail move whenever the resolved
strength is unchanged (always for an image whose base is 0).

1. **Interface order.** Goal: §2.2. Preparation: Source image · Pixel art · Size · Grain ·
   Clean-up; the tabs Palette · Regions · Tracing · Finishing; Smallest shape in Palette; Cut-outs
   and seams in Finishing; Regions holds Repair (and Small regions from item 4 of the engine
   move, below); the stroke-flank count from Edges › Technical details to Shapes › Thin strokes.
   · `app/src/lib/{filters.ts,vector.ts}`, panels, locales, docs/UI.md · tests: `pnpm check`,
   `pnpm test` (order of the filters and sections), e2e of the tab and section order with
   screenshots · acceptance: SVG unchanged (no engine change).
2. **Thin strokes independent of the repair switch.** · `lib.rs` (`EdgeConfig.ridges` reads
   `detection.strokes` only) · test: with `repair=false` the ridges are still found · acceptance:
   default SVG bit-identical.
3. **Signature, rule and override as an engine module.** · new `crates/core/src/raster/cleanup.rs`
   (signature from the classification and the noise model of the analyzed image, the rule, the
   Detail factor by bands or continuous, constants tagged), `options.rs`
   (`preprocessing.cleanStrength: Option<f32>`, automatic by default), `inspect.rs`
   (`CleanupReport`: the automatic strength, its reason, the noise at mid gray), generated TS,
   `DEFAULT_OPTIONS`, `chain --signals-only` (the engine's strength beside the study's) · tests:
   sharp logo → 0 at every Detail, its JPEG q35 and its noisy version → 0.7 at the default, pixel
   art → 0, the bands (a move inside a band keeps the strength, HQ continuous), the override
   wins · acceptance: SVG unchanged; the engine's strength equals `auto_strength` on every
   benchmark case at the default Detail.
4. **The prepared image feeds the whole chain** (experiment `linear_chain`, off). The clean-up at
   the strength of item 3 runs in the raster stages; the edges (and the ¼ level, cues, shapes,
   strokes, spots), the association F″, the similar-color zones, the salient zones and smooth
   areas read the prepared image with the noise model of the image before it; the palette
   smooths the prepared image at `denoise`; the Preparation views (cleaned, removed) show the
   prepared image. Retires `edges_on_cleaned`. Scale's small-region merges get their place in
   Regions (amendment 3): the engine already computes them there (stage F′, before the topology);
   the interface moves their count and the Scale control's effect description from Tracing ›
   Geometry to Regions › Small regions. · `lib.rs`, `assoc.rs` callers, `inspect.rs`,
   `options.rs`, docs/ALGORITHM.md · tests: sharp logo, switch on = default SVG; a noisy disc has
   fewer false chains; a Detail move inside a band reuses the raster stages; renew = fresh ·
   acceptance: `eval` with the switch close to `--pre-clean auto` (§3.4; the harness scales the
   noise of the cleaned image back by one factor at mid gray, the engine keeps the model itself,
   so small differences are expected and reported); `perf`: a Detail move inside a band costs
   what it costs today; `perf --memory` within the §14.5 estimate.
5. **Tables after the clean-up.** A second calibration set generated on the scenes passed
   through the filter at 0.7, read by the localizers and Steger when the chain cleaned the image.
   · `calib/` (`generate.rs`, `tables.rs`, `mod.rs`), `edges/local.rs`, `edges/steger.rs`,
   `calibrate --write` · tests: the calibration tests on both sets · acceptance: `edges --cleaned
   --strength 0.7` predicted RMS within 25 % of measured; `eval` no family worse than item 4 by
   more than 0.005 ΔE.
6. **Residual noise model** (decision 2: predicted from the strength). g(s) tabulated by
   simulation (white and JPEG noise through the filter, M2 statistic of λ− at σ₀). · `raster/noise.rs`,
   `calib/`, the edge thresholds and the association read it · acceptance as §6 item 6; if false
   points rise, keep the model of the image before the clean-up and record it.
7. **JPEG tolerance and relevance on the chain.** Re-run UI §9.3 item 4 and `relevance` with the
   switch; constants kept unless a target of research 13 is missed.
8. **Detail factor and adoption.** Calibrate the band values (training sources: light band at
   Detail 0.2, detailed at 0.9, middle at the default; candidates 0.5–1.0 for the light band,
   0.35–0.7 for the detailed one, the middle fixed at 1 × 0.7 unless 0.5 is better; J_k of
   research 08 at the slope of the front there; held-out scored once), then `linear_chain` on by
   default: the old paths removed, `detection.edges.input.image` removed (the edges read the
   prepared image), Preparation › Clean-up shows "Automatic: 0.7, JPEG compression" or
   "Automatic: off, sharp image" with the Expert override (Auto/reset), the palette's smoothing
   shown in Palette; `slider.ts` mirrors the factor. · acceptance: `eval --baseline` passes, mean
   ΔE not worse than today, no family worse than +0.05; per family ΔE, p95, nodes, bytes,
   SVG/PNG, time, triage metrics; `perf` timings of Detail moves (HQ on/off); new baseline and
   goldens in their own commit; golden native = WASM; e2e with screenshots in
   `/mnt/data/dev-out/vectorizer/screens/linear-chain/`.
9. **Research 13 items 5–7 on the chain**, as written there, if the session allows; otherwise
   left as the next item. Done for items 5–6 behind `--experiment relevance_trace` (research 13
   §7.1, "Items 5–6 on the linear chain"): photos −11.6 % nodes for +0.031 ΔE (dJ −0.009), but the
   engravings regress and more salient zones are lost: not adopted, item 7 not started.

Not done here (§7.1): a strength graded by the noise (needs a family of 2–7 codes); a looser JPEG
test; the noise model of two-level images (uniform noise on black-and-white drawings reads 0.5–2.4
codes, §3.4): a noise-model item of its own.

### 8.1 Measurements

Benchmark: 687 cases, `eval --jobs 1` by category; ΔE and p95 are differences, nodes and bytes
relative changes, against the run named in each table.

**Items 1–4, switches off**: identical to `testdata/baseline.json` on every field but the times,
on all 687 cases.

**Item 4, `linear_chain` on, against the default** (401 cases identical; §3.4 `--pre-clean auto`
gave ΔE −0.0018, nodes −14.4 %, bytes −13 %):

| Set | n | ΔE | p95 | nodes | bytes | SVG/PNG | time | salient ΔE | salient lost (pt) |
|---|---|---|---|---|---|---|---|---|---|
| all | 687 | −0.0019 | −0.066 | −14.5 % | −13.2 % | 0.434 → 0.423 | −2.4 % | +0.0125 | +0.20 |
| drawings | 3 | −0.0184 | −0.520 | −5.8 % | −5.4 % | 3.065 → 3.107 | +2.5 % | +0.510 | +34.9 |
| graphics clean | 85 | −0.0106 | −0.045 | −0.0 % | −0.0 % | 0.553 → 0.556 | +0.5 % | +0.046 | 0 |
| graphics jpeg75 | 85 | +0.0075 | 0.000 | −3.8 % | −2.1 % | 0.163 → 0.165 | +3.7 % | +0.074 | +0.73 |
| graphics jpeg35 | 85 | −0.0037 | −0.016 | −11.4 % | −10.6 % | 0.184 → 0.182 | +5.5 % | −0.071 | −0.30 |
| graphics noise | 85 | −0.0086 | −0.076 | −26.5 % | −22.3 % | 0.032 → 0.031 | +7.2 % | +0.003 | −0.23 |
| photos clean | 26 | +0.0253 | −0.279 | −14.6 % | −13.6 % | 2.917 → 2.868 | −6.2 % | +0.185 | +1.54 |
| photos half | 26 | +0.0430 | +0.005 | −13.2 % | −11.8 % | 3.316 → 2.740 | −4.7 % | −0.036 | +0.27 |
| photos jpeg75 | 26 | −0.0231 | −0.340 | −16.7 % | −15.7 % | 2.732 → 2.383 | −3.2 % | +0.051 | +2.05 |
| photos jpeg35 | 26 | +0.0066 | −0.227 | −15.8 % | −14.7 % | 3.347 → 2.901 | −0.6 % | −0.014 | −0.96 |
| photos noise | 26 | −0.0507 | −0.408 | −19.4 % | −17.8 % | 2.896 → 2.359 | −5.5 % | −0.099 | −2.85 |

Graphics blur and half, photos blur and pixel art: unchanged (strength 0). The chain reproduces
the study's rule within 0.0001 ΔE and 0.1 point of nodes.

**Item 4, interactive cost** (`perf --detail-moves`, ms, best of 3: a session at Detail 0.6
renewed to the new Detail and traced; the first run for reference). 2 MP scenes, chain off → on:

| Scene | first run | → 0.65 (same band) | → 0.7 (next band) | → 0.3 (light band) |
|---|---|---|---|---|
| sharp | 768 → 769 | 392 → 390 | 385 → 382 | 404 → 402 |
| blur 0.7 + noise 3 % | 1073 → 1276 | 605 → 575 | 600 → 1292 | 702 → 1488 |
| JPEG q60 | 812 → 934 | 455 → 438 | 445 → 946 | 461 → 968 |
| blurred, noisy, JPEG q50 | 1175 → 1282 | 618 → 576 | 613 → 1292 | 726 → 1481 |

With HQ on (continuous factor) every move of a cleaned image reruns the raster stages: 1312–1532
ms on the noisy scenes; the sharp scene is unchanged (400 ms). A 1.4 MP JPEG photo (chain off →
on): 1901 → 1840 inside the band, 2035 → 2871 across, 1095 → 2059 to the light band; HQ on 2651
inside the band. A move inside a band costs what it costs today; a band crossing costs one raster
run (0.7–1 s at 2 MP), as §4.2 predicted.

**Item 4, memory** (`perf --memory`, chain off → on): old-door-chania (1.42 MP) peak 500 → 475 MB,
estimate 500 → 460 MB; very-rusty-chain (1.27 MP) 546 → 514 MB, estimate 571 → 533 MB. The peaks
follow the output (−9 % segments); the estimate stays within 3 % of the peak: not recalibrated.

**Item 5, the tables of cleaned images.** `calibrate --write` now generates two sets; the second
runs the same scenes through the clean-up at 0.7 with the noise model of the scene before it
(50 s for both). Regenerating also moved the JPEG systematic error of the first set by up to 0.009
px (drift of the generator since its last run, not of this change: its code path is unchanged);
the committed first set is kept so that the output with the switch off stays bit-identical.
`edges --cleaned --strength 0.7`, predicted RMS over measured, first set → second set:

| Condition | RMS (px) | predicted / measured |
|---|---|---|
| sharp | 0.0442 → 0.0307 | 0.19 → 0.97 |
| sharp, 30 dB | 0.0500 → 0.0357 | 0.49 → 0.99 |
| sharp, 20 dB | 0.0575 → 0.0618 | 0.86 → 0.91 |
| blur 0.5 | 0.0337 → 0.0301 | 0.26 → 1.04 |
| blur 1 | 0.0398 → 0.0291 | 0.34 → 1.31 |
| blur 2 | 0.0673 → 0.0419 | 0.62 → 1.57 |
| blur 1, 30 dB | 0.0447 → 0.0466 | 0.69 → 0.95 |
| JPEG q90 | 0.0614 → 0.0616 | 1.84 → 1.85 |
| JPEG q50 | 0.1174 → 0.1138 | 0.98 → 1.01 |
| JPEG q30, blur 1 | 0.1548 → 0.1512 | 0.82 → 0.82 |
| JPEG q50 4:2:0 | 0.1526 → 0.1447 | 0.78 → 0.81 |

The first set underestimates the error on a cleaned image up to five times; the second is within
25 % on 11 of 14 conditions, conservative on blur 1 and 2, and JPEG q90 is unchanged (the first set
already overestimates it). The blur estimates of cleaned sharp and blurred scenes lose their bias
(blur 1: 0.93 → 1.03, blur 2: 1.87 → 2.02); those of blurred JPEG gain one (true 1: 1.06 → 1.18).
False edges unchanged. At the engine's strength (`--strength -1`) the clean scenes are not cleaned
and the noisy ones move the same way (30 dB: 0.54 → 1.09); the ridges of noise σ = 10 compressed
at q50 rise (86 → 106 per MP). Benchmark, chain with the second set against the chain with the
first: ΔE −0.0006, p95 −0.003, nodes −0.2 %, bytes 0.0 %, every family within ±0.002 but drawings
(+0.0098 on 3 cases: one drawing +0.03 at ΔE 9.2) and photos jpeg35 (−0.013). Kept, on under the
chain (`--experiment cleaned_tables=false` turns it off).

**Item 6, the residual noise model.** `raster::cleanup::residual_noise` predicts it from the
strength: each measured class of the model scaled by the attenuation of the σ₀ gradient of a flat
64 px patch with that noise, quantized, through the clean-up (deterministic simulation, a few ms).
`edges --cleaned --strength -1 --residual`: false edges rise, 20 dB from 0 to 404 per MP, white
noise σ = 10 from 0 to 546 points per MP (130 ridges per MP); the clean-up flattens the noise below
the color scale but leaves its outliers, whose gradients then pass the lowered thresholds. Per the
plan, the model of the image before the clean-up is kept; the prediction stays behind
`--experiment residual_noise` (off) for a later noise-model item.

**Item 7, the JPEG tolerance and the relevance on the chain.** Local JPEG thresholds off, chain on,
JPEG variants (228 cases, against the chain with them): ΔE −0.0053, p95 −0.026, nodes +4.2 %,
bytes +4.5 % (graphics +3.3 / +2.9 %, photos +5.0 / +3.4 %): they still trade nodes for little
error, as UI §9.3 item 4 measured on the cleaned edges: **kept**.
`relevance --linear-chain` (the engine's chain: the same strengths as the study's rule on all 132
texture scenes) against `relevance --pre-clean-auto` (the study's harness): graphics recall outside
the lowest class 99.86 % (JPEG q35) and 99.70 % (noise; was 99.67), the dense-texture ranking 83.4–87.1
%: the targets of research 13 (≥ 99.5 %, ≥ 74 %) hold, the constants are kept. Noisy cases gain
(graphics noise chains 164 → 135, precision 90.4 → 94.0 %; photos noise 8,327 → 7,039 chains,
precision 69.8 → 74.9 %; texture noise precision 49.2 → 73.4 %, chains 646 → 320): the noise model
of the image before the clean-up bounds the blobs the filter leaves, which the harness's rescaled
model did not (§3.5). JPEG textures lose what the harness had gained (texture q35 precision 68.4 →
42.1 %, chains 311 → 684; dense sharp 42.4 → 14.9 %, near the uncleaned 12 %); not the second
table set (the same without it: 42.4 %). The harness re-measures the noise on the cleaned image,
whose JPEG classification and tile noise (the local thresholds) differ from those of the image
before; which of them bounds the cleaned JPEG texture is left to the noise-model item (§7.1).

**Item 8, the Detail factor.** Measured with `--experiment clean_factor=…` (the factor in place of
Detail's: an image whose base is 0 is never cleaned) on the cases the clean-up can touch (graphics
JPEG and noise variants, photos but blur, drawings: 388 cases); training = two thirds of the
sources by an md5 of the source path (224 cases), held out = the rest (164), scored once. J_k =
mean ΔE + k · mean ln(nodes), k the slope of research 08's front in the band (light, A1–A3: 2.0;
middle, M56–M67: 0.43; detailed, A8–A9: 0.17). Strength = 0.7 × factor.

| Band (Detail) | strength | train ΔE | train ln(nodes) | train J | held-out ΔE | held-out J | MB (train) |
|---|---|---|---|---|---|---|---|
| light (0.2), k = 2 | 0.5 | 2.9907 | 6.8490 | 16.6886 | 3.0969 | 16.0660 | 60.7 |
| | 0.7 | 3.0042 | 6.8334 | 16.6710 | 3.1098 | 16.0479 | 57.6 |
| | 0.85 | 2.9955 | 6.8278 | 16.6512 | 3.1258 | 16.0262 | 56.2 |
| | **1.0** | 3.0050 | 6.8195 | **16.6440** | 3.1248 | **16.0068** | 55.9 |
| middle (0.6), k = 0.43 | 0.5 | 1.9963 | 7.6268 | 5.2758 | 2.0328 | 5.1742 | 249.0 |
| | **0.7** | 1.9992 | 7.6079 | **5.2707** | 2.0333 | **5.1705** | 236.6 |
| detailed (0.9), k = 0.17 | 0.35 | 1.6788 | 8.4667 | 3.1181 | 1.8006 | 3.2033 | 957.3 |
| | **0.5** | 1.6873 | 8.4176 | 3.1182 | 1.7390 | **3.1320** | 896.1 |
| | 0.7 | 1.7037 | 8.3297 | 3.1197 | 1.7563 | 3.1401 | 825.2 |

The choices are the provisional values (1.0, 0.7, 0.5): the light band at the top of its
candidates (the stronger clean-up simplifies for free at that slope), the middle at 0.7 (0.5 not
better), the detailed band at 0.5 (0.35 ties on the training sources within 0.0001 and loses on the
held-out ones: 3.2033 against 3.1320). The held-out sources rank every band the same way.

**Item 8, adoption.** The linear chain is the engine: `experimental.linear_chain`,
`detection.edges.input.image` and the edges-on-cleaned path are removed (the edges read the
prepared image, their input keeps its blur), the harnesses that read the image as it is set
`preprocessing.cleanStrength = 0` (`relevance --raw`, `detect` without `--cleaned`, `eval
--pre-clean`). Output identical to the item 5 run (all 687 cases on every field but the times).
Against the previous baseline (the default before research 14), per family:

| Set | n | ΔE | p95 | nodes | bytes | SVG/PNG | time | salient ΔE | salient lost (pt) |
|---|---|---|---|---|---|---|---|---|---|
| all | 687 | 1.5895 → −0.0025 | −0.069 | −14.6 % | −13.2 % | 0.434 → 0.423 | −1.4 % | +0.011 | +0.20 |
| drawings | 3 | −0.0086 | −0.490 | −5.8 % | −5.3 % | 3.065 → 3.107 | +4.7 % | +0.554 | +42.1 |
| graphics blur | 85 | +0.0001 | +0.001 | 0.0 % | 0.0 % | 0.326 → 0.326 | +0.2 % | 0 | 0 |
| graphics clean | 85 | −0.0107 | −0.045 | 0.0 % | 0.0 % | 0.553 → 0.556 | +1.0 % | +0.044 | 0 |
| graphics half | 85 | 0.0000 | 0.000 | 0.0 % | 0.0 % | 0.519 → 0.519 | +0.1 % | 0 | 0 |
| graphics jpeg35 | 85 | −0.0039 | −0.016 | −11.5 % | −10.6 % | 0.184 → 0.182 | +6.2 % | −0.070 | −0.30 |
| graphics jpeg75 | 85 | +0.0074 | +0.001 | −3.9 % | −2.2 % | 0.163 → 0.165 | +4.8 % | +0.070 | +0.73 |
| graphics noise | 85 | −0.0075 | −0.076 | −26.8 % | −22.5 % | 0.032 → 0.031 | +8.3 % | −0.001 | −0.23 |
| photos blur | 26 | 0.0000 | 0.000 | 0.0 % | 0.0 % | 2.651 → 2.651 | +0.6 % | 0 | 0 |
| photos clean | 26 | +0.0237 | −0.286 | −14.8 % | −13.5 % | 2.917 → 2.868 | −4.8 % | +0.181 | +1.38 |
| photos half | 26 | +0.0425 | +0.004 | −13.3 % | −11.6 % | 3.316 → 2.754 | −3.3 % | −0.042 | +0.22 |
| photos jpeg35 | 26 | −0.0065 | −0.275 | −15.9 % | −14.7 % | 3.347 → 2.899 | +0.3 % | −0.026 | −1.34 |
| photos jpeg75 | 26 | −0.0249 | −0.348 | −16.9 % | −15.8 % | 2.732 → 2.383 | −2.2 % | +0.070 | +1.93 |
| photos noise | 26 | −0.0532 | −0.418 | −19.6 % | −17.7 % | 2.896 → 2.363 | −4.2 % | −0.120 | −2.84 |
| pixel art | 18 | 0.0000 | 0.000 | 0.0 % | 0.0 % | 0.293 → 0.293 | −2.4 % | 0 | 0 |

Acceptance: mean ΔE better (−0.0025), no family worse than +0.05 (photos half +0.0425 the
largest), p95 better everywhere but noise level, nodes −14.6 %. Worst cases: the oyster-shell
texture photo (clean +1.08 ΔE, jpeg75 +0.27), the great seal noise (+0.26), the coral-reef photo
half (+0.24), the Hokusai noise (+0.24). To watch: the drawings' salient zones (the three
engravings are cleaned at 0.7, their noise at mid gray reading 9–54 codes: salient zones lost 2 →
3, 0 → 1 and 1 → 3, +42 points on 3 cases); and seven clean graphics (thin-line icons, a badge,
handwriting) cleaned because their antialiasing reads as noise of 3.4–10 codes, the two-level
noise model of §7.1: ΔE −0.011 on the family, mostly one icon (phosphor rocket 1.25 → 0.33).


## 9. Where the automatic clean-up harms, and a graded strength for noisy images

The operator's request of 2026-12-16: improve the existing automatic rule (§3.4, §8) so that it
stops harming the kinds of images it harms most, before adding anything. **Operator rule:** a change
acts only on the signature type of groups of images, from signals measured before the clean-up; no
per-image thresholds, names or lists; the worst cases are diagnostics, not targets; calibrated on
the training sources and validated once on the held-out ones. The split is research 08's (one
source in three held out by the md5 of its path, all variants together: 434 training cases, 253
held out; research 15 §9.3 uses the same).

**Result: not adopted.** A strength graded by the noise for images cleaned for their noise alone
improves the default (ΔE −0.0011 / −0.0012 on training / held-out sources, nodes +0.2 / +0.4 %)
but the light and detailed bands are mixed on the held-out sources (§9.5); it stays an experiment
(`--experiment graded_noise`, off) for the operator (§9.6).

### 9.1 Harm map

`eval --jobs 1 --report-only` by category through `scripts/safe-run.sh`, at the default Detail,
with the strength forced (`preprocessing.cleanStrength`) to 0, 0.35, 0.5, 0.7 and 1.0, beside
the automatic choice (identical to `testdata/baseline.json` on all 687 cases; forced 0.7 and 0
reproduce it on the 289 cleaned and 398 uncleaned cases bit for bit). Signals: `chain
--signals-only` (the study's signals and the engine's two-level noise). J = ΔE + 0.43 · ln(nodes),
the slope of the size/fidelity front at the default (§8.1 item 8).

A case is **over-cleaned** when a lower strength lowers its ΔE by at least 0.02 without a worse J
(the gain is not only paid in nodes), **under-cleaned** the same with a higher strength:

| Family | n | cleaned | over-cleaned | ΔE gap (mean, worst) | under-cleaned | ΔE gap (mean, worst) |
|---|---|---|---|---|---|---|
| drawings | 3 | 3 | 1 | 0.171, 0.171 | 1 | 0.056, 0.056 |
| graphics blur | 85 | 1 | 0 | — | 14 | 0.106, 0.426 |
| graphics clean | 84 | 7 | 1 | 0.062, 0.062 | 1 | 0.028, 0.028 |
| graphics half | 83 | 0 | 0 | — | 21 | 0.154, 0.601 |
| graphics jpeg35 | 85 | 49 | 11 | 0.059, 0.178 | 11 | 0.121, 0.529 |
| graphics jpeg75 | 85 | 42 | 12 | 0.055, 0.098 | 13 | 0.097, 0.286 |
| graphics noise | 85 | 74 | 16 | 0.080, 0.502 | 2 | 0.032, 0.038 |
| photos blur | 26 | 0 | 0 | — | 2 | 0.065, 0.110 |
| photos clean | 26 | 24 | 1 | 1.078, 1.078 | 2 | 0.214, 0.259 |
| photos half | 26 | 11 | 6 | 0.104, 0.242 | 5 | 0.074, 0.128 |
| photos jpeg35 | 26 | 26 | 7 | 0.064, 0.157 | 4 | 0.133, 0.233 |
| photos jpeg75 | 26 | 26 | 4 | 0.152, 0.268 | 5 | 0.043, 0.084 |
| photos noise | 26 | 26 | 3 | 0.169, 0.243 | 3 | 0.090, 0.147 |

(Pixel art, 18 cases, is never cleaned.) 62 over-cleaned cases (best lower strength: 0 for 32, 0.35
for 21, 0.5 for 9) and 84 under-cleaned: **per case, the response to the strength is mostly noise**
of the tracing (a case's ΔE is often not monotone in the strength: the great seal noise reads 2.716
/ 2.471 / 2.698 / 2.973 at 0 / 0.35 / 0.5 / 0.7), so only what a family shares is a target. By
family, mean change from 0.7 (ΔE · nodes · J):

| Cleaned cases (auto 0.7) | n | 0 | 0.35 | 0.5 | 1.0 |
|---|---|---|---|---|---|
| drawings | 3 | +0.009 · +6 % · +0.019 | −0.008 · +2 % · −0.001 | +0.006 · +12 % · +0.025 | +0.012 · −6 % · +0.001 |
| graphics clean | 7 | +0.130 · +0 % · +0.119 | −0.012 · −3 % · −0.030 | +0.002 · −2 % · −0.012 | +0.004 · +3 % · +0.006 |
| graphics jpeg35 | 49 | +0.007 · +14 % · +0.026 | −0.003 · +9 % · +0.019 | −0.010 · +3 % · +0.001 | +0.018 · −10 % · −0.013 |
| graphics jpeg75 | 42 | −0.015 · +4 % · −0.027 | −0.005 · +3 % · −0.002 | −0.007 · +0 % · −0.013 | +0.024 · −11 % · +0.011 |
| graphics noise | 74 | +0.009 · +38 % · +0.065 | −0.001 · +10 % · −0.003 | −0.009 · +5 % · −0.013 | +0.012 · −11 % · −0.015 |
| photos clean | 24 | −0.026 · +19 % · +0.053 | −0.017 · +9 % · +0.019 | −0.001 · +5 % · +0.019 | +0.063 · −9 % · +0.014 |
| photos half | 11 | −0.100 · +27 % · +0.014 | −0.064 · +15 % · −0.004 | −0.027 · +7 % · +0.002 | +0.105 · −19 % · +0.011 |
| photos jpeg35 | 26 | +0.006 · +19 % · +0.077 | +0.020 · +10 % · +0.052 | +0.005 · +4 % · +0.018 | +0.045 · −11 % · −0.012 |
| photos jpeg75 | 26 | +0.025 · +20 % · +0.103 | +0.023 · +8 % · +0.045 | +0.016 · +5 % · +0.033 | +0.015 · −9 % · −0.033 |
| photos noise | 26 | +0.053 · +24 % · +0.198 | +0.040 · +10 % · +0.101 | +0.017 · +6 % · +0.052 | +0.051 · −14 % · −0.026 |

Most of the "harm" at 0.7 is the fidelity/size trade the rule was calibrated on: a lower strength
lowers ΔE by paying nodes, and J is flat or worse. The one family harmed in both ΔE and J is
**photos half** (the reduced photos cleaned as noisy: 9 of its 11 cleaned cases read 3.1–8.2 codes,
and their ΔE falls monotonically from 0.7 to 0, by 0.03–0.24). On the uncleaned side, graphics
jpeg35 that the JPEG test misses would gain at 0.7 (J −0.046 on 36 cases): adding a clean-up is not
in this item's scope (decision 6 of §7).

### 9.2 What the over-cleaned cases share

Separability of the over-cleaned cases from the cases the clean-up helps (a lower strength worse by
0.02 in J), case-weighted AUC (> 0.5: the over-cleaned read higher), by the reason of the clean-up
and by side of the split; J at k = 0.43 unless "ΔE":

| Signal | all cleaned | JPEG train | JPEG held out | noisy train | noisy held out | noisy train, ΔE | noisy held out, ΔE |
|---|---|---|---|---|---|---|---|
| over-cleaned / helped | 93 / 61 | 38 / 15 | 15 / 12 | 21 / 23 | 19 / 11 | 19 / 9 | 21 / 3 |
| noise at mid gray | 0.34 | 0.37 | 0.34 | 0.33 | 0.34 | 0.14 | 0.06 |
| far | 0.31 | 0.23 | 0.42 | 0.25 | 0.30 | 0.41 | 0.08 |
| clip | 0.34 | 0.23 | 0.29 | 0.49 | 0.29 | 0.59 | 0.08 |
| top-16 share | 0.83 | 0.93 | 0.71 | 0.82 | 0.87 | 0.58 | 0.76 |
| crisp steps | 0.83 | 0.92 | 0.72 | 0.85 | 0.80 | 0.74 | 0.84 |
| flat tiles | 0.69 | 0.89 | 0.71 | 0.55 | 0.57 | 0.46 | 0.57 |
| ringing | 0.20 | 0.20 | 0.23 | 0.18 | 0.24 | 0.18 | 0.08 |
| strong steps / MP | 0.33 | 0.22 | 0.29 | 0.44 | 0.39 | 0.29 | 0.25 |
| megapixels | 0.16 | 0.09 | 0.31 | 0.13 | 0.17 | 0.24 | 0.10 |
| JPEG score | 0.51 | 0.52 | 0.43 | 0.23 | 0.40 | 0.31 | 0.59 |

- Over all cleaned cases the structure signals (top-16 share, crisp steps: 0.83) mostly tell
  graphics from photos; within a reason they weaken on the held-out side (JPEG: 0.93 → 0.71).
- Among the images cleaned for their noise alone (no JPEG flag), the **noise at mid gray** separates
  the cases a lower strength helps in ΔE (AUC 0.14 / 0.06, i.e. 0.86 / 0.94 for "lower noise,
  over-cleaned") on both sides: the cleaned cases just above the threshold (3–8 codes) are the
  over-cleaned ones. The two-level noise does no better (far 0.41 / 0.08: unstable).
- The worst cases at high noise (the oyster-shell texture photo clean, 11.6 codes; the great seal
  and the Hokusai with added noise, 11.0 and 12.4) read like the noisy families the clean-up helps
  (photos noise 9.4–21 codes, 23 of 26 best at 0.7 in J): no signal of the signature separates them
  (the oyster clean reads far 3.0 against a noise at mid gray of 11.6, a texture read as grain, but
  the rules on far are worse in J on the training sources, and those on the lower of the noise at
  mid gray and a multiple of far or of max(far, clip) lose on the held-out ones, §9.3).

### 9.3 Candidate rules (simulated, then run)

Simulated per case from the ladder (the nearest measured strength), all cases, training then
held-out sources (change of mean ΔE, of mean J, nodes, salient zones lost):

| Rule (others unchanged) | training | held out |
|---|---|---|
| JPEG and top-16 share ≥ 0.8 → 0 | −0.0002 · −0.0021 · 0.0 % | −0.0007 · **+0.0012** · 0.0 % |
| JPEG and crisp steps ≥ 0.15 → 0 | −0.0003 · −0.0032 · 0.0 % | −0.0012 · **+0.0006** · 0.0 % |
| noisy and crisp steps ≥ 0.05 → 0.35 | −0.0022 · −0.0018 · +0.4 % | **+0.0017 · +0.0021** · +0.3 % |
| noisy and megapixels < 0.3 → 0.35 | −0.0026 · −0.0021 · +0.4 % | **+0.0016 · +0.0020** · +0.3 % |
| noisy and far < 3.5 → 0.35 | −0.0004 · +0.0004 · +1.2 % | −0.0025 · −0.0005 · +2.0 % |
| noisy and noise at mid gray < 8 → 0.35 | −0.0012 · −0.0004 · +0.6 % | −0.0011 · −0.0001 · +0.8 % |
| noisy: 0.7 × min(1, noise at mid gray / 10) | −0.0011 · −0.0004 · +0.4 % | −0.0009 · −0.0002 · +0.4 % |

The rules on the structure signals and on the size win on the training sources and lose on the
held-out ones: **rejected**. The rules on the noise at mid gray hold on both sides; the continuous
one has no threshold of its own (a strength proportional to the noise, at the full 0.7 from the
noise of the noisy families) and agrees with §3.2 (0.1–0.2 at 3 codes on synthetic ground truth).
Run as such (`FULL_NOISE_CODES` = 8, 10, 12; strength = 0.7 × min(1, noise / FULL) for an image
cleaned for its noise alone; JPEG unchanged):

| FULL (codes) | training ΔE · J · nodes · salient lost | held out ΔE · J · nodes · salient lost |
|---|---|---|
| **8** | −0.0011 · **−0.0007** · +0.25 % · −1 | −0.0012 · +0.0002 · +0.36 % · −2 |
| 10 | −0.0009 · −0.0002 · +0.49 % · −7 | −0.0013 · −0.0023 · +0.62 % · −10 |
| 12 | −0.0010 · +0.0004 · +1.32 % · −5 | +0.0016 · +0.0030 · +1.00 % · −7 |

8 is the best on the training sources (J and ΔE); 12 starts to lower the noisy families and loses on
the held-out ones.

### 9.4 The graded rule at the default (FULL = 8, against `testdata/baseline.json`)

26 cases change (13 training, 13 held out); the families that do not change are identical:

| Set | n | changed | ΔE | p95 | nodes | bytes | SVG/PNG | salient lost |
|---|---|---|---|---|---|---|---|---|
| training, all | 434 | 13 | −0.0011 | −0.000 | +0.2 % | +0.2 % | 0.378 → 0.375 | 725 → 724 |
| graphics clean | 56 | 3 | −0.0015 | +0.000 | −0.0 % | −0.0 % | 0.535 → 0.545 | 6 → 6 |
| graphics noise | 56 | 5 | +0.0000 | +0.000 | −0.0 % | −0.0 % | 0.031 → 0.031 | 8 → 8 |
| photos clean | 15 | 1 | +0.0005 | +0.008 | +0.2 % | +0.2 % | 2.409 → 2.409 | 60 → 60 |
| photos half | 15 | 4 | −0.0262 | −0.021 | +4.6 % | +4.2 % | 2.742 → 2.974 | 191 → 190 |
| held out, all | 253 | 13 | −0.0012 | −0.001 | +0.4 % | +0.3 % | 0.553 → 0.529 | 530 → 528 |
| graphics clean | 29 | 3 | −0.0007 | −0.003 | −0.0 % | −0.1 % | 0.644 → 0.644 | 9 → 9 |
| graphics noise | 29 | 4 | −0.0001 | +0.000 | +0.1 % | +0.1 % | 0.031 → 0.031 | 9 → 9 |
| photos clean | 11 | 2 | +0.0004 | +0.011 | +0.2 % | +0.1 % | 3.490 → 3.490 | 48 → 46 |
| photos half | 11 | 4 | −0.0254 | −0.028 | +7.0 % | +6.3 % | 3.470 → 3.470 | 134 → 134 |

The over-cleaned group of §9.1: training (35 cases) ΔE −0.0108, nodes +1.3 %; held out (27) ΔE
−0.0044, +1.4 %; only its noisy, weakly noisy members change (photos half −0.106 / −0.040 on the
three of each side). Diagnostics: the coral-reef photo half 9.193 → 8.979 (of a gap of 0.242), the
autumn photo half 7.886 → 7.787, the Alhambra stucco half 6.099 → 5.938, the bike icon 0.333 →
0.271, the phosphor rocket 0.329 → 0.334; the oyster-shell texture photo (clean and q75), the great
seal noise and the Hokusai noise are unchanged (noise ≥ 8 codes, or JPEG). Sailboat rigging
(`finedetail --vectorize`, Detail 0.2 / 0.6 / 0.9): 0.520 / 0.717 / 0.722, unchanged (a JPEG, not
touched by the rule).

### 9.5 The light and detailed bands

The same rule at Detail 0.2 and 0.9 (the band factors multiply the graded base), against the
default rule at the same Detail; J at the band's slope (light k = 2.0, detailed k = 0.17):

| Detail | side | ΔE | nodes | salient lost | J | families that move |
|---|---|---|---|---|---|---|
| 0.2 | training | +0.0008 | +0.1 % | 1800 → 1804 | −0.0003 | photos half **+0.025** (one case +0.56), graphics noise +0.003 |
| 0.2 | held out | −0.0015 | +0.4 % | 1111 → 1110 | **+0.0063** | photos half −0.032 for +9.6 % nodes |
| 0.9 | training | −0.0012 | +0.3 % | 504 → 498 | −0.0002 | photos half −0.015, graphics clean −0.004 |
| 0.9 | held out | +0.0008 | +0.8 % | 365 → 358 | **+0.0014** | graphics clean **+0.018** (the rocket 0.384 → 1.249 at strength 0.24) |

At the light end the reduced photos trade ΔE for nodes at a slope where nodes count most (held-out
J worse); at the detailed end the phosphor rocket loses the palette effect of research 15 §4.3 once
its strength falls under about 0.3 (the thin-line icons gain: lucide settings 0.668 → 0.335, for 84
→ 234 nodes). Three large photos (> 1 MP) move at Detail 0.9 with an unchanged strength (old door
jpeg75 and noise, rusty chain clean, ±0.02 ΔE): run-to-run variation of the HQ-off budget, not of
the rule.

### 9.6 Decision for the operator

The acceptance of the request holds at the default (both sides better, no family worse beyond
+0.0005, salient zones lost 725 → 724 and 530 → 528, nodes +0.2 / +0.4 %, sailboat unchanged), but
the two other bands each have one family worse on one side, and the gain is small against the
benchmark's noise (−0.001 ΔE overall; −0.026 on the reduced photos). **Not adopted, no baseline
change**; the rule is kept as `--experiment graded_noise` (off; `FULL_NOISE_CODES` = 8). Options:

1. Adopt it as is: the default and the reduced photos gain; the detailed end of the rocket and the
   light end of the reduced photos lose.
2. Adopt it with the rocket's palette effect moved where it belongs (research 15 §9.3,
   `vetoed_smoothing`), then remeasure the detailed band.
3. Leave the rule as it is: what the benchmark calls over-cleaning is mostly the size/fidelity trade
   of §3.3, and the worst cases (a textured photo read as grainy, engravings and seals under added
   noise) share no measured signal with each other that the noisy families do not share too.
