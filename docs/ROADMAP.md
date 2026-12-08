# Roadmap

The reference score is `testdata/baseline.json` (mean ΔE, p95, node count).
Each step must improve it, or at least not degrade it.

## M0 — Foundation (done)
- [x] Rust engine with VTracer as a base (`crates/core/src/baseline.rs`, removed in P8)
- [x] Evaluation bench (`openvectorizer eval`) + synthetic corpus + error maps
- [x] UI: drop/paste/open, before/after comparison with a slider, zoom/pan, settings, SVG export
- [x] Tauri 2, CI, web and binary releases
- [x] Benchmark: 32 reference SVGs × 6 degradations (JPEG, low resolution, blur, noise) + HTML report
- [ ] Extend the corpus: royalty-free real images (photos, screenshots, pixel art, text)
- [ ] Responsive UI (mobile: settings panel below the preview, as a drawer)
- [ ] PWA (service worker) for offline web use

## M1 — Palette and planar map (shared boundaries)
- [x] k-means quantization in Oklab, automatic color count (merging by ΔE and area) — `palette.rs`
- [x] Anti-aliasing pixels attached to the neighboring region rather than turned into new colors
- [x] Label cleanup (specks, islets) — ΔE 3.28 → 1.71, p95 17.7 → 7.5
- [x] Planar graph: each boundary between two regions is stored only once, with its junctions — `planar.rs`
- [x] SVG writing from the graph: cutout and stacked modes, no gaps between colors; Bézier fitting (Schneider) + corners — `fit.rs`. ΔE 1.71 → 1.31, p95 7.5 → 5.0; VTracer is now used only for the Photo preset
- [x] UI: palette shown and adjustable color count (automatic or 2 to 32); accessible names for all sliders

- [x] Palette editor: source hues grouped into output colors; drag a hue onto another color, into empty space (new color), merge two colors, change a color; slider for the maximum number of colors
- [ ] Palette: remove a color from the result (transparency), show the selection in the preview

## M2 — Sub-pixel edges and corners
- [x] Edges placed at the 50% transition point between neighboring colors (anti-aliasing); split tangents over a wide window and no straight facets inside curves: no more ripples
- [x] Junctions placed between pixels (mean of the points of the edges meeting there)
- [x] Corners: deviation from the theoretical vertex (lines fitted on either side), vertex placed between pixels,
      fitted radius and maximum radius (half the sides), tangent arcs; the corners of the image frame are ignored
- [x] **Corners** tool: auto / all sharp / all round, "number of sharp corners" slider ranked by deviation,
      relative radius −100..100
- [x] Corner-by-corner editing: markers in the preview (click = select, double-click = sharp/rounded), radius in px,
      edits found again by vertex position on every trace (`corners.edits`)
- [x] Corner groups: corners of the same closed outline with the same angle (square, star tips), edited together
      by default. Groups for geometric shapes and symmetries will come with M3
- [x] Sub-pixel edges measured with the group's source hues (a merged hue no longer skews the position)

## M3 — Geometry ✅
- [x] Lines: straight parts detected (deviation ≤ 0.45 px, no systematic curvature, ≥ 6 px, not a piece
      of an arc), traced as segments, neighboring curves are tangent to them; frame corners always sharp
- [x] Fillets: between two lines, a circular arc tangent to both (radius fitted to the points, deviation ≤ 0.5 px),
      the lines stop at the points of contact
- [x] Equal radii: close fillet radii (4% or 0.3 px) equalized across the whole image (second pass)
- [x] **Geometry** slider (0 = raw trace … 100%): controls fillets, circles, ellipses and symmetries
- [x] **Guides** shown in the preview (lines, arcs, circles, ellipses, symmetry axes); a click disables
      one (the tracer ignores it), found again by type and position on every trace (`disabledGuides`)
- [x] **Candidate** guides (found with a wider tolerance than the setting): shown dashed, a click
      **forces** them (`forcedGuides`)
- [x] Free arcs: a curved portion that follows a circle (center on the perpendicular bisector of its endpoints, deviation ≤ the
      arc tolerance, ≥ 25°, imposed tangents respected to within 4°) becomes that arc; "Arc" guide
- [x] Whole shapes (isolated outlines): exact circle (Kåsa) and ellipse (Fitzgibbon / Halíř-Flusser) if the deviation
      stays ≤ 0.6 px (RMS ≤ 0.22); the circle wins at equal quality. "Exact circles and ellipses" setting.
      Rectangles, polygons and stars: sharp corners + lines
- [x] Circles and ellipses on the **full outline of a region**, even when cut by several colors: each piece
      becomes the exact portion of the shape between its junctions (which do not move); on conflict, the best shape wins
- [x] "Trace or shape" choice shape by shape: guides can be disabled / forced
- [x] Symmetries of isolated shapes: mirror axis through the centroid and rotation of order 2..12, outline replaced by the
      mean of its images (deviation ≤ 0.7 px); candidate corners carried over to their images, a common "auto" decision
      for a corner group (majority); acute tips kept sharp if their fitted radius ≤ 1 px
- [x] Repeated shapes: isolated shapes with the same area and perimeter (5%), superimposable by rotation (Procrustes,
      deviation ≤ 0.8 px), replaced by their mean shape placed back on each one; one "Repeat" guide per copy
- [x] Corners and geometry unified: a tangent rounding between two lines is a corner (vertex = intersection of the
      lines); sharp = lines extended, radius = arc tangent to the lines, included in "all sharp" and in the count
- [x] Corners drawn by their two sides near the vertex (green sharp, orange rounded, blue edited); a handle on the arc
      of the selected corner, to drag to set the radius (all the way to the vertex: sharp)
- [x] Symmetries and repeats of non-isolated shapes: full outline of a region (several pieces) regularized
      as a whole, each piece takes back its share, fixed junctions (blended over 4 points); tolerance capped at 1.5% of the
      perimeter (small specks); pre-test on the radial profile (no effect on the result, unchanged time)
- [x] Alignment: lines and corner sides that are nearly horizontal/vertical (drift ≤ 0.3 px) made exact

## Test feedback (after M3)
- [x] Zoom (wheel, buttons) canceled immediately: fixed
- [x] Crisp rendering at any zoom: the result is drawn in the page (no more enlarged `<img>`)
- [x] Hairlines between neighboring shapes: a stroke in the color of the shape underneath, under each seam ("Fill
      seams", on by default)
- [x] Compression artifact cleanup (JPEG): bilateral filter in Oklab before color analysis, "Cleanup"
      slider (30% by default: p95 −0.04, −28% nodes; noisy and JPEG images benefit)
- [ ] Gradients: areas of smooth color variation merged into a shape with a linear or radial gradient (opacity
      included)

## M3bis — Reliable geometry (hybrid detection)
- [x] Edge sharpness map (Scharr gradient in Oklab): index 2·G/C per boundary piece (~1 real edge,
      ~2/B boundary between bands of a gradient); below 0.45 the boundary is soft: free trace, no geometry
- [x] Check against the measured points: a piece that received geometry and strays from the points by more than
      the tolerance + 0.6 px is retraced freely (without its guides); tips meant to be sharp are excused
- [x] "Scale" setting: tolerance + up to 2% of the size (lines, roundings, arcs, circles, symmetries,
      repeats, check); a closed outline must go all the way round its shape (perimeters within 15%); a shape arc
      takes the path of the piece's length; the check also rejects detours (trace too long)
- [x] Global guides: nearly aligned segments across the whole image (even interrupted, endpoints within ≤ 0.5 px) placed
      exactly on a common line; vertex of two guides = their intersection; two edges side by side (thin
      stroke) are never merged; "Alignment" guide
- The two remaining items (common, parallel and concentric circles; Devernay position) are taken over by the
  custom algorithm below ("on-guide" model, regularization, sub-pixel edges).

## Custom algorithm (docs/ALGORITHM.md)
Design validated after four review rounds (docs/ALGORITHM.md, summaries in docs/research/).
Built in phases, each closed by quantified tests (§16).
- [x] P0 — Toolbox: deterministic mathematical functions ported from `libm` (≤ 1 ulp, same bits natively and
      in WASM), `std` functions and `HashMap`s banned from the engine (clippy rules), PCG32, total sort,
      image planes, exact-coverage rasterizer, ground-truth scene generator (shapes, rounded corners,
      strokes, gradients, blur, noise, upscaling), table-driven denoising filter, WASM with `simd128`
- [x] P1 — Raster analysis: Oklab and its Jacobian, noise model measured on the encoded values (free curve per class,
      grouped median, clipped pixels excluded, local map by tiles), classification (JPEG, pixel art, small image,
      transparency), Gaussians by ring-buffered rows (same bits with or without SIMD), Lindeberg's discrete kernel below
      σ = 0.8, single-pass pyramid, `openvectorizer analyze` command (classes, noise, timings on the corpus).
      Measurements: Gaussian noise within 10%; JPEG 60% detected for 2% false alarms; pixel art 3/3;
      ~80 ms/MP natively for stages A–B
- [x] P2 — Sub-pixel edges (`edges/` module, not yet wired into the tracer): whitened color tensor on the
      variance-stabilized encoded channels, row-by-row non-maximum suppression, flat tiles skipped, thresholds from the
      exact distribution of the largest eigenvalue, noise re-measured on the smallest, chaining and hysteresis, per-point
      blur, three localizers chosen by predicted variance (Devernay, partial area, fit of a blurred
      step), per-point variance and σ_sys, thin strokes (Steger, width by partial area), generated calibration tables
      (`openvectorizer calibrate`), `openvectorizer edges` report.
      Measurements (synthetic scenes, RMS position error): sharp 0.006 px; 30 dB 0.023 px; 20 dB 0.062 px (target
      0.05: met from 22 dB); 1 px blur 0.007 px; JPEG q50 + blur 1: 0.119 px (target 0.15). Blur recovered
      within 6% or better (0.09 px on a sharp edge). False detections: 55 points per MP on noise of 10 codes,
      0 on a gradient; failure on strong noise compressed as JPEG (10⁵ points per MP). JPEGs recognized: 51%, the
      others keep their echoes. Stage C: 88 to 220 ms for 2 MP natively; ~95 MB peak together with the raster analysis
- [x] P3 — Real edge / posterization edge in the current pipeline (`assoc` module, replaces `soft_edge.rs` and the
      SOFT_EDGE threshold): stages A–C on the source image for Logo and Illustration, matching of edge points to
      each boundary (distance, normal, contrast against the local colors, Mahalanobis at χ²₃ 99%,
      monotone dynamic programming), status per sub-piece, no geometry on posterization edges;
      SVG rasterizer in `core` and seam measurement (`openvectorizer seams`); "gradients", "seams" battery
      and 3–4 px strokes in tests. Noise estimation twice as fast, with the same bits.
      Measurements: benchmark ΔE 0.9271 (reference 0.9278), p95 2.935 (2.936), nodes +0.5%, no image worse by
      more than 10% (worst +8.9%); boundaries classified as real edges: 88% (sharp) to 95% (degraded). Gradients: no
      band crack classified as a real edge, outlines at 98.5–99.3%. Seams with the filling stroke: 0.011 and 0.017
      (1×), 0.004 and 0.001 (4×), against 0.07 to 0.09 without. Edge-point positions instead of coverage:
      ΔE −2% but 10 images worse by more than 10%, not adopted. Time: +50% at 2 MP (925 → 1,420 ms), of which
      ~110 ms for stage A and ~340 ms for stage C
- [x] P4 — Primitive detectors and guide arena (`detect` module, wired into `vectorize`, guides exported
      as **candidates**: the tracer does not follow them yet): whole conics first (Hyper circle + Chernov's
      Levenberg-Marquardt, Halíř-Flusser ellipse + Eberly distance), segments by growth (Šidák maximum deviation with the
      line's variance), a contrario validation (2×2 mask), fragment merging; corners by pairs of branches,
      vertex by weighted intersection, sharp or rounded by a model of the blurred observed locus (`corner_locus` and
      `corner_sigma` tables generated by `calibrate`); Förstner at endpoints; arc grouping; blobs (normalized
      Laplacian on the pyramid); typed topological junctions (L, T, Y, arrow, X); duplicate merging; new
      guide types Segment, Corner, Junction, Blob in the UI; `openvectorizer detect` report.
      Measurements (12 scenes of 256 px per condition): sharp — segments 100%, endpoints 0.016 px; corners 100%, 0.006 px,
      sharp/rounded 100%, radius 0.3%; circles and ellipses 0.001 px, axes 0.00%, angle 0.00°. 20 dB — segments 98%,
      endpoints 0.60 px (target 0.5), corners 94% and sharp/rounded 94.3% (target 95%). JPEG q50 + blur 1 — segments 98%,
      corners 93%, 0.16 px, sharp/rounded 96%, radius 3%, circles 0.08 px, ellipses 0.02 px; endpoints 2.6 px (target 1 px,
      not met: 130–140° fillets judged sharp). False detections: 0 per MP on noise, JPEG noise and gradients; 1.0 on
      upscaled noise and 1.9 on texture (blobs, target ≤ 1 not met); 0.36 on average. Benchmark unchanged (ΔE 0.927,
      p95 2.935, identical nodes). Time: +75 ms at 2 MP (665 ms in total), ~40 MB transient. Left for P5a: mapping table
      from the old types and edit-migration test (≥ 95%). The raster corners (pairs of branches, Förstner,
      `corner_locus`/`corner_sigma`) were later removed: corners belong to the vector tracing (ALGORITHM.md §6.2)
- [x] P5a — Single criterion and optimal segmentation (`trace` module, **default tracer** for Logo and Illustration;
      the legacy tracer remains measurable with `--experiment tracer=legacy`): per-point variance (edge point where coverage
      is not measurable), exact κ_c over a finite span (M5), dead zone below τ_perc (ρ recalibrated to 0.0033), λ between G-AIC and
      G-MDL, exact dynamic programming with Jensen bounds (M6) over lines, arcs (centred block moments, Pratt
      by Newton), Béziers (Schneider) and the "on-guide" model (segments, arcs, circles and ellipses from the arena, Occam
      term, support outside the piece), check and color budget, followed guides marked "followed" in
      the UI, edit migration (Line → Segment, Arc → Arc or rounded corner, by the guide's key or trace,
      `openvectorizer migrate`), `Session` / `Analysis` cache of stages A–F″ in the worker (released by `free()`).
      Measurements: benchmark ΔE 0.8684 (reference 0.9271, −6.3%), p95 2.806 (2.935), nodes +23%, 28 images worse by
      more than 10%; M6: 4.3 M exact evaluations instead of 14.3 M for the same result. Battery: "interrupted
      lines" 0.004 px, "unfollowed ellipse" 0.100 / 0.043 px (passed); "small detail": a notch of
      0.5 τ_perc bridged, **but the 2 τ_perc one too (failed)**. Migration: 99.4% of the legacy tracer's edits found again (target 95%). Time: 707 ms instead of 663 ms at 2 MP
      (tracing 164 vs 124 ms), benchmark tracing stage +34%.
      Left for P5b: bridging, free ellipses, SDM, joint G1 fit, span memo (R7)
- [x] P5b — Free ellipses in the segmentation (Halíř-Flusser by block moments, Sampson distance: M9
      adopted), robust refit of lines and arcs drifting in the dead zone, bridging, SDM for Béziers,
      joint fit by parametrization (junctions and corners moved to where their primitives meet,
      primitives refitted through the fixed endpoints; no joint LM nor Schur complement), span
      memo (R7) in `Session`, G targets measured by `openvectorizer detect`, per-image G–J time in `eval`
      (`--retrace`: second tracing with the memo, checked bit for bit).
      Measurements: benchmark ΔE 0.8584 (P5a 0.8684, legacy tracer 0.9271), p95 2.761 (2.806), nodes 1,595,876:
      −10.6% compared with P5a but **still +10.2% compared with the legacy tracer (target not reached)**;
      images worse by more than 10% compared with the legacy tracer: 14 instead of 28. Battery: "small detail"
      **passed** (2 τ_perc notch kept at 1.595 px out of 1.61, side within 0.01 px; no more tilt near a
      3 px notch). G targets: 99.5% sharp, 94.9% in JPEG q50 + blur 1 (targets 90 and 75%). G–J rerun:
      median 21 ms, p95 106 ms, but 2 engravings above 300 ms (2.0 and 1.4 s, mostly the repeats and
      symmetries of the old code). Benchmark tracing stage 21.3 s (P5a 17.5 s, legacy 13.4 s: not met).
      Left for P6a: full joint fit (shared guides, G1, Schur), M7, nodes, speed
- [x] P6a — Global regularization (stage I, `trace::relations`): parallels, orthogonals and axes within an orientation
      class, collinears, common centers and equal radii (whole circles included), raster guide followed by
      several boundaries treated as a single element; criterion ΔJ_eff + 2 ln(n_type + 1) < λq, greedy, solved
      by classes (union-find), precision bounded by a common error of 0.08 px. Symmetries and repeats of isolated
      shapes rewritten (`regular::`, candidates from area moments, χ² and Šidák verdict under the point variances,
      weighted mean); copies traced once and written as `<use>`; topology kept in `Session`; I targets
      in `openvectorizer detect`, "symmetry" and "progressive simplification" battery.
      Measurements: benchmark ΔE 0.8267 (P5b 0.8584, −3.7%), p95 2.697 (2.761), nodes 1,584,003 (−0.7%; **still
      +9.4% compared with the legacy tracer**), SVG size −0.3% (33.35 MB); images worse by more than 10% compared
      with the legacy tracer: 12 (P5b 14). I targets: 99.3% sharp, 76.4% in JPEG q50 + blur 1 (targets 90 and 75%),
      1.4% accidental relations. Battery: "symmetry" and "progressive simplification" (rank correlation
      −1.0) passed. G–J rerun: median 21 ms, p95 104 ms; engravings 1.1 s and 0.9 s (P5b 2.0 and 1.4 s:
      **300 ms target not met**). Deviations: second-order relations without a dead zone, symmetries judged without a dead
      zone, outlines of regions with several boundaries still regularized by the old code, no LM nor Schur,
      M7 and M8 not addressed.
      Left for P6b and later: segmentation speed on engravings, nodes, tangency and symmetries between
      primitives, repeats of non-isolated regions as `<use>`
- [x] P6b — Topology repair F′ (`repair` module, reversible overlays on the label map, in `Session`):
      Steger strokes reconnected or recreated, blobs inserted, mixing zones (JPEG echoes, blur rings,
      anti-aliasing mistaken for a color) given back to their neighbors, accepted by a color criterion that compares the
      source with the coverage rendering; new "Thin stroke" guide (can be disabled: the overlay is removed and the
      topology rebuilt); merging of small zones below the τ_perc of their main neighbor in G–J; F′ targets
      in `openvectorizer detect`; "small neighboring element" and "thin shapes" battery in tests.
      Measurements: benchmark ΔE 0.8057 (P6a 0.8267, −2.5%), p95 2.598 (2.697), nodes 1,153,673 (−27.2%; −20.4% compared
      with the legacy tracer **without F′**; P8: with F′ on both, **+10.9%**, target not reached), SVG size 25.47 MB (−23.7%; legacy tracer 32.30 MB); images
      worse by more than 10% compared with the legacy tracer: 10 (P6a 12), one compared with P6a. "Small
      neighboring element" battery passed (Scale 0 to 1, sharp and blurred). **F′ targets not met**: 79.5% sharp (target 100%; strokes
      of 0.75 and 1 px still cut, 2 px dots lost), 55.3% in JPEG q50 + blur 1 (target 95%; thick strokes
      posterized into several hues); width 0.10 px sharp (target 0.2), 1.9 px in JPEG (target 0.4). G–J rerun:
      median 17 ms, p95 92 ms; engravings 0.94 and 0.84 s (**300 ms target not met**).
      Deviations: cutting along an edge chain and fragment merging not done, no derived palette entries,
      strokes of transparent images not repaired, color criterion on the coverage rendering.
      Left for P7: G–J speed on engravings, multi-hue strokes in JPEG, 2 px dots (small-scale
      blobs), strokes through opacity
- [x] P7 — Local thresholds, Quality/time setting, SIMD, denoising (details in §12.6 of docs/ALGORITHM.md):
      local edge thresholds on JPEGs (median of λ+ per 32 px tile against the model's); **Quality/time**
      setting Fast / Balanced / Precise in the engine and the UI, pixel cap (1, 4, 8 Mi px on
      the web, doubled on desktop) beyond which the whole pipeline runs on the image downscaled by area, SVG scaled
      back; color conversions once per color, palette and denoising rewritten with the same bits; golden
      test native = WASM (`scripts/golden-wasm.sh`, in `check.sh`); `openvectorizer perf` command (2 MP scenes,
      `--caps`, `--jpeg-case`) and `scripts/perf-wasm.mjs`.
      Measurements (2 MP, best of 5, WASM SIMD): sharp 957 → **717 ms**, blurred + noise 1,403 → 1,117 ms, JPEG
      1,137 → 891 ms, noise + JPEG 3,298 → 1,196 ms (**≤ 1.2 s criterion met**; scalar 845 to 1,411 ms; Fast 445
      to 670 ms; native 577 to 1,073 ms). False points from noise saved as JPEG: ~10⁵ → 5,087 per MP. Benchmark
      ΔE 0.8061 (P6b 0.8057), p95 2.600 (2.598), nodes 1,128,959 (−2.1%), SVG 25.12 MB (−1.3%); 12 images
      worse by more than 10% compared with the legacy tracer (also 12 for P6b by the same criterion). Fast: ΔE +0.001,
      nodes +1.7%. Same SVGs natively, in WASM `simd128` and in scalar WASM (WebKitGTK not checked).
      **Not met or not adopted**: G–J rerun on engravings 0.82 and 0.75 s (target 300 ms; median 14 ms,
      p95 70 ms); M11 (noise-indexed denoising) measured without gain, not adopted; M10 (local complexity)
      passes the "local adaptation" case but costs ΔE +0.035 on the benchmark: switched off; "JPEG artifacts" case:
      no spurious zone, but ΔE 0.42 against 0.04 for the PNG (≤ 1.1 × criterion not met, color shift of
      flat areas); Precise without its own ellipse method.
      Left for P8: G–J speed on engravings, texture discriminant for M10, multi-hue JPEG strokes,
      2 px dots, strokes through opacity, per-point analysis of photos
- [x] P8 — Removal of the old code, Photo preset, comparison with open-source vectorizers (§12.7, review in §19).
      Legacy tracer measured one last time (P7 code, with F′): ΔE 0.909, 1,018,148 nodes; P6b's −20.4%
      compared the new tracer with F′ to the old one without F′ (F′ removes ~29% of the nodes from both tracers). Removed, with
      bit-identical SVGs: the legacy tracer (`align.rs`, `repeat.rs`, M1–M3 fitting except corners and fillets,
      old radial symmetry), sixteen variant switches, the `migrate` command. Region outlines through the
      statistical symmetry (ΔE 0.8061 → 0.8044). The engine's 282 constants carry their nature (`\[taste]`,
      `\[budget]`…), checked by `scripts/check-constants.mjs` in `check.sh` and the CI. Photo preset through the
      new pipeline, **VTracer removed**: Earth 3.43 / p95 12.2 / 4.6 MB / 1.7 s against VTracer 3.33 / 13.3 /
      6.1 MB / 2.4 s, Hokusai 5.48 / 15.6 / 1.2 MB against 5.06 / 21.8 / 3.2 MB (better at equal size); all
      settings and the cache in Photo. Palette up to 64 sources (16 MP without a cap ΔE 2.11 → 1.44, at 1 Mi px 0.92 →
      0.83; benchmark unchanged). `openvectorizer score` command and protocol for the comparison with open-source
      vectorizers (`docs/COMPARISON.md`).
      Measurements: benchmark ΔE 0.8044, p95 2.594, nodes 1,128,121, SVG 25.12 MB; 2 MP WASM SIMD 0.72 to 1.20 s; golden
      test on the three presets (15 SVGs).
      **Not met**: nodes +10.8% and 12 images worse by more than 10% compared with the legacy tracer; memory on
      photos (1.26 GB at 3.7 MP against 300 MB targeted at 4 MP); G–J rerun on engravings (0.94 s); F′ targets;
      unexplained gap at 16 MP without a cap; comparison with open-source vectorizers not yet run

## M4 — Editing
- [ ] Palette: opacity, exclude a color (transparency), selection visible in the preview
- [ ] **Background** tool: automatic removal, toggle per region (mask) or per color
- [ ] **Regions** tool: click on a region → recolour, merge with the neighbor sharing the longest boundary,
      split between the neighbors (distance transform)
- [ ] Draft (cancel / apply), global undo/redo; an edit only clears those of later stages

## M5 — Exports and preprocessing
- [ ] General / Editing / Cutting presets; style (fill, outlines, edges), grouping, size
- [ ] Tolerance 0.3 / 0.1 / 0.03 / 0.01 px; native shapes (`<circle>`, `<rect>`); 2 px gap filler
- [ ] PDF, EPS, DXF (lines and arcs), PNG
- [ ] AI ×2/×4 upscaling (Real-ESRGAN via ONNX Runtime) for small images
- [ ] Pixel art mode (Kopf-Lischinski, MIT port)
