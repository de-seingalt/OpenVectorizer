# Custom vectorization algorithm — design document

**Version 4.1**: incorporates four rounds of independent review (mathematical rigour, Rust/WASM feasibility, coverage of the objectives, and robustness), then the leads from the final review (§18). The research syntheses that feed this document are in [`docs/research/`](research/); a reference `[R1 §2.3]` means synthesis 01, section 2.3. A glossary (Appendix A) and a complete worked example (Appendix B) help with reading. The improvement leads proposed after the last review (mathematics and Rust optimization) are detailed in [`docs/research/06-improvement-ideas.md`](research/06-improvement-ideas.md), numbered M1–M11 and R1–R11; §18 states which are adopted and which remain to be settled by measurement.

---

## 0. Purpose and principles

### 0.1 The problem

The current engine traces the contours of a **posterized** image (k-means in Oklab) and then stacks correction layers on top: corners via RDP, circles and ellipses fitted to the contours, symmetries, alignments, verification. Nothing is measured on the raster image itself, except an edge sharpness (Scharr) and a sub-pixel position from coverage. Consequences observed during testing:

- "hallucinated" geometry on gradients (the boundaries between color bands are posterization artifacts, not real edges);
- small geometric features are found, but not the long lines or the large circles;
- collinear lines interrupted by other shapes are not unified;
- ellipse guides are found but not followed;
- JPEG artifacts fool the palette;
- light or dark seams between neighboring shapes;
- some fifty hand-tuned constants, unrelated to the actual noise of the image.

### 0.2 The guiding idea

We separate two questions that the current engine conflates:

1. **Topology**: which color regions exist, which ones touch, where the junctions are. Posterization answers this well; we keep it, and **repair** it where the raster contradicts it (thin strokes, small dots, §8.2).
2. **Geometry**: where exactly each boundary runs and which simple shape it follows (line, arc, ellipse, sharp or rounded corner). We answer this **on the raster image**, at several scales, with detectors whose thresholds follow from a measured noise model.

Raster detections become **guides**: segments, corners, junctions, arcs, circles, ellipses, blobs, thin strokes, each with a position, an uncertainty, a scale and a significance score. The tracing of each region boundary is then a smooth curve (Bézier) which, as it approaches a guide, **becomes** the guide's primitive, including when that guide crosses several boundaries. The final tracing is a sequence of lines, circular arcs, elliptical arcs and Béziers, tangent to one another except at corners.

### 0.3 Design rules

1. **A single decision criterion** (§3). "Is this a line?", "is this corner rounded?", "are these two strokes aligned?" are all settled the same way: residuals weighted by the actual uncertainty + description cost of the parameters (minimum description length, MDL). The statistical significance of a raster guide (NFA, a contrario approach) is used to **detect**, not to decide the tracing.
2. **Thresholds come from the image.** Noise is estimated on the image; detection thresholds follow from it for a fixed false-alarm probability. They vary locally.
3. **Simplicity is an explicit, adjustable preference.** Priors per primitive type and an adjustable perception scale: a detail smaller than that scale breaks neither a symmetry, nor a line, nor an ellipse (§3.5).
4. **Everything is re-implemented in Rust, with no image-processing or numerical library.** We draw on permissively licensed code (MIT, BSD, Apache) and cite it; for GPL/AGPL or unlicensed code, we implement from the paper only (§15).
5. **Deterministic, bounded, measurable.** Same input, same settings → bit-identical SVG, natively and in WASM (§14.4). Every stage has an explicit cost bound (§14.3) and a synthetic ground truth with a numerical criterion (§13).

### 0.4 What changes and what stays

**Stays**: the options and the output (`Output { svg, stats, palette, corners, guides }`), the editable Oklab k-means palette, connected components, cycles along inter-pixel edges (crack edges), shared boundaries split at junctions, the anti-seam strategy (§8.3), the 515-case benchmark.

**Changes**:
- the internals of `fit.rs`, `shape.rs`, `align.rs`, `edges.rs` and part of `planar.rs`;
- a raster detection stage is added;
- the interface gains guide types (Corner, Junction, Stroke, Blob), a Quality/time setting, and a mapping table from the old settings (§12.4);
- saved edits (corners, forced or disabled guides) are preserved by a tested migration rule (§7.3).

**Scope**: the new pipeline first targets the Logo and Illustration presets. The Photo preset keeps its current path (VTracer) until the new pipeline beats it on the photo corpus (phase P8). **P8**: done; all three presets go through the new pipeline and VTracer has been removed (§12.7). Since then the image type (preset) is no longer a setting at all: it changed no output, and per-type settings were measured not to beat a single default ([research/07](research/07-image-type-evaluation.md)); what its detector measured (main colors, soft boundaries, thin strokes) stays in the inspection report as information.

---

## 1. Overview

```
 RGBA8 image ──► input classification (pixel art? small image? JPEG? transparency?)
   │
   ├─(A) Oklab, noise model (noise level function, propagated per pixel), JPEG detection
   │
   ├─(B) Planes at σ₀ in bands + pyramid (quality/time budget)
   │       │
   │       ├─(C) Sub-pixel color edges (generalized Di Zenzo + Canny/Devernay),
   │       │     oriented chains; per point: blur, final position, variance;
   │       │     thin strokes (Steger)
   │       │
   │       └─(D) Primitives on the chains: segments, corners & junctions, roundings,
   │             arcs / circles / ellipses, blobs ──► (E) GUIDE GRAPH
   │
   ├─(F) Posterization (existing) → regions, shared boundaries, junctions
   │       └─(F′) Guide-driven topology repair (strokes, dots, merges)
   │
   ├─(F″) Boundary ↔ edge association: measured points, "real edge" or
   │      "posterization edge" status per sub-piece
   │
   │   ─ ─ ─ ─ ─ ─ (everything above is cached, §14.6) ─ ─ ─ ─ ─ ─
   │
   ├─(G) Optimal segmentation of each boundary (dynamic programming, §3),
   │     "on-guide" model shared between boundaries
   ├─(H) Joint fitting, G1 constraints at smooth junctions
   ├─(I) Global regularization: collinearities, parallels, radii, symmetries, repetitions
   └─(J) Verification, SVG output (L, A, C; anti-seam; <use> for repetitions)
```

Moving a Geometry, Scale or Smoothing slider, or editing a corner or a guide, only re-runs G–J.

---

## 2. Conventions

- **Coordinates.** Pixel (i, j) covers the square [i, i+1] × [j, j+1] of SVG space; its center is at (i + ½, j + ½). All geometry is expressed in this space. Image planes are indexed by pixel; the index → SVG conversion is a single, tested function.
- **Pyramid.** Level o + 1 is obtained by a Gaussian blur (σ = 1 px of level o) followed by 2×2 block averaging, in a single pass (§18.1, R4). The center of pixel i at level o is at x_SVG = 2^o (i + ½). The combined kernel adds a variance of σ² + ¼ = 1.25 px² of level o (discrete averaging of two pixels contributes ¼), i.e. 1.25 · 4^o px² of the original image; the pyramid records it for scale selection. A convention error would shift every coarse edge by 0.25 to 0.5 px [R1 §4.4].
- **Color.** Detection in **Oklab** (L ∈ [0, 1]; ΔE ≈ Euclidean distance; visibility threshold ≈ 0.02). Matrices in [R1 §1.3]. For the palette, color is **un-premultiplied**; alpha is handled separately (§4.4).
- **Scales.** σ in pixels of the original image; t = σ²; g_σ the normalized Gaussian.
- **Precision.** f32 for planes; f64 for geometric fits and all accumulations [R5 §3.4].
- **Notation.** B(n, k, p) = Σ_{j≥k} C(n, j) p^j (1−p)^{n−j} (binomial tail); NFA = number of tests × probability under the background model; z_q = the q-quantile of the normal distribution.

---

## 3. The single decision criterion

All decisions in stages D (sharp/rounded choice, circle/ellipse), G (segmentation), H and I (relations) use this criterion. It is expressed in χ² units, i.e. −2 × log-likelihood.

### 3.1 Variance of a point

Each boundary point p_i carries a normal variance:

  v_i = var_n,i + σ_sys²

- **var_n,i**: variance due to image noise, computed per point (§5.6).
- **σ_sys**: residual systematic error of the localizer, **measured** on the synthetic ground truth (§13.1) and tabulated per localization method and per blur σ_b. Expected order: 0.02 to 0.05 px. Without this floor, a sharp image would give var_n ≈ (0.003 px)², and the slightest bias of a few hundredths of a pixel would count for hundreds of χ² units: every line and every arc would be rejected in favor of Béziers. **Known** biases (Devernay table, curvature bias κs²/2) are subtracted from the position and not added to the variance.

### 3.2 Point correlation

Two neighboring points on a chain share noise through the derivative kernel. With normal-profile analysis (§5.1), the smoothing **along** the edge is σ₀; the autocorrelation along the edge is ρ(Δ) = exp(−Δ²/(4σ₀²)) and the inflation factor is

  κ_c = Σ_k ρ(k·Δs) ≈ 2√π · σ₀ / Δs  (≈ 3.5 at σ₀ = 1, Δs = 1 px)

where Δs is the mean point spacing, constant per boundary. Everywhere:

- effective residual **J_eff = (1/κ_c) Σ_i ρ_i(d_i)**, where ρ_i is the loss of §3.5 (ρ_i = d_i²/v_i when the perception scale is zero);
- covariances of the fitted parameters multiplied by κ_c;
- number of independent samples n_eff = n / κ_c.

For window-based localizers (partial area, erf, §5.5), κ_c is tabulated by simulation. For fallback points derived from coverage and smoothed (§9.1), a linear filter with response h correlates neighbors: κ_c = (Σh)²/Σh², computed exactly. It is tabulated together with the coverage variance, whose quantization errors are also correlated (periodic staircase steps).

### 3.3 Total cost

For a boundary split into pieces k with models m_k, at breaks b:

  E = Σ_k [ J_eff,k + λ · c(m_k) + λ · π(m_k) ] + Σ_b [ λ_b + λ · δ_corner(b) ]

- **c(m)**: number of shape degrees of freedom of a piece between two breaks, net of the tangential sliding of its endpoints. Line 2, circular arc 3, elliptical arc 5, free Bézier 6, Bézier with both tangents imposed 2, "on-guide" piece 0 (§10.2).
- **π(m)**: simplicity prior, in units of λ. Line 0, arc 0.5, ellipse 1, Bézier 1.5 by default, adjusted by Geometry (§12.4) and calibrated on the corpus.
- **λ_b = 2 ln N_c**: description cost of the position of a break chosen among N_c candidates. Without this cost, AIC-type criteria over-segment.
- **δ_corner(b)** = 1 if the break is a corner (independent tangents), 0 if the junction is smooth (G1, one shared tangent).
- **λ**: penalty per parameter, between Kanatani's geometric AIC (λ = 2) and geometric MDL (λ = 2 ln(L/σ̄), more conservative, which favors the degenerate model) [R3 §3, R4 §1.3]. Here L is the diagonal of the boundary's bounding box and σ̄ = √median(v_i), **without** the perception scale: Geometry and Scale remain independent. Example: L = 512 px, σ̄ = 0.03 px gives λ ≈ 19.5. The Geometry setting interpolates from 2 to λ_MDL.

The family is hybrid: λ ranges from AIC to MDL, while λ_b and the relation-choice cost (§11.2) are pure MDL code lengths. Accepted consequence: with Geometry = 0 (λ = 2), no relation with q = 1 can be accepted as soon as n_type ≥ 2 (2 ln 3 > 2), and breaks cost more than parameters. "Geometry = 0" therefore means "fidelity, without regularization". Both ends of the slider are tested.

### 3.4 Nested-model tests

Any comparison of a simple model (k parameters) with a richer one (k + Δk) is done via

  ΔJ_eff = J_eff,simple − J_eff,rich  compared with  λ · Δk (+ break and choice costs)

Both models are evaluated on the **same points**, with the same loss and the same excluded zones.

- line vs arc: Δk = 1;
- circle vs ellipse: Δk = 2;
- sharp vs rounded corner: Δk = 1;
- smooth junction vs corner: Δk = 1;
- relation between primitives (§11): Δk = q, the degrees of freedom removed, plus the choice cost 2 ln(n_type + 1).

There is no other rule (no "(A − B)/σ < 2", no χ² at 99% here and 95% there). The grouping windows (2–4°, 3–5%) only serve to generate candidates.

**Maximum deviation.** Let z_S = z_{1−α/(2 n_eff)} (Šidák correction, α = 10⁻²); the same value is used for bridging (§3.5). When a span is rejected because a point deviates too far, the threshold accounts for the number of points: τ_max,i = τ_perc + z_S · √v_i. This gives z ≈ 3.9 for n_eff = 100 and 4.4 for n_eff = 1000. A fixed 3σ threshold would wrongly reject 14% of correct 200-point lines (n_eff ≈ 57).

### 3.5 Preferring the simple shape: perception scale and bridging

This is the rule "cheat and prefer the simplest shape, leaving aside details that are too small". It works through three mechanisms.

1. **Dead zone below perception.** Each **shape** (color region, or guide shared between several regions) receives a perception scale τ_perc = min(ρ_scale · D, τ_abs). Here D = min(bounding-box diagonal, 20 × thickness), where thickness is 2 × area / perimeter (the radius for a disc, the width for a stroke). That way a long, thin stroke does not receive a tolerance of the order of its width. ρ_scale ∈ [0, 0.01] comes from the Scale setting and τ_abs = 4 px is an absolute cap. All pieces of the same shape share the same value; a boundary shared by two shapes takes the smaller of the two. With Scale = 0.3 by default, a 300 px shape receives τ_perc ≈ 1.3 px. The per-point loss is a **dead zone**:

   ρ_i(d) = max(0, |d| − τ_perc)² / v_i

   A deviation below τ_perc costs exactly 0, however many points are involved: only the penalty λ·Δk then separates the models, and the simplest one wins. Points in the dead zone are marked **tolerated**.

   The dead zone is used to **evaluate** a model, not to set its parameters: inside the band the loss is flat and the minimum is not unique, so a primitive could drift up to τ_perc away from the data. A model's parameters are therefore always those of ordinary weighted least squares; the dead zone then computes the cost at those parameters. Any robust refit (bridging) adds a small term η·d²/v_i (η = 10⁻³) that makes the solution unique.
2. **Bridging small details.** A more pronounced but small detail (notch, bump, protrusion) can be stepped over. The loss becomes truncated: ρ_i = min(max(0, |d| − τ_perc)²/v_i, z_S²). A contiguous run of bridged points is allowed if three conditions hold:
   - the area between the primitive and the points is ≤ (2 τ_perc)²;
   - the total bridged length is ≤ β · span length (β = 10% × Scale);
   - the detail **does not describe a distinct object**. Protected are: a blob, a thin stroke, a closed region, or any guide whose support lies mostly outside the bridged run. This is what protects the dot of an "i" placed near a large shape. On the other hand, corners, segments and arcs that describe only the detail itself (the flanks of a notch) disappear with it: otherwise, on a sharp image, no notch would ever be bridged.

   Each bridged run costs 2 λ_b (its two endpoints). The computation follows §10.1: ordinary O(1) cost first, then a bounded truncated refit, only where it matters.
3. **Small regions.** A region entirely contained in the tolerance band of a primitive (width τ_perc) is merged into its neighbor, unless it describes a distinct object in the sense of point 2. These merges depend on the Scale setting: they are done in G–J, on a copy of the topology, not in the cached stage (§14.6).

**Color budget.** Tolerated and bridged points are exempt from the point-by-point verification (§12.3), but not without limit. Per shape, the area that changes region because of these deviations must remain ≤ 2% × Scale of the shape's area. Beyond that, the shape is re-traced once with τ_perc halved; there is no loop.

With Scale = 0: τ_perc = 0, β = 0, pure fidelity. A test checks that the node count decreases as Scale goes from 0 to 1 (trend: rank correlation ≤ −0.9, without requiring a strict decrease at every step).

**Calibrated in P5a**: ρ_scale ∈ [0, 0.0033] instead of [0, 0.01] (§10.6: at the document's value, the dead zone cost 3.7% of ΔE on the benchmark without reducing the node count). The color budget is in place (§10.6); bridging has been in place since P5b (§10.7, almost inactive at this value of ρ); small-region merging has been in place since P6b (§8.2), with the τ of the main neighbor.

### 3.6 Role of the NFA

The number of false alarms (a contrario approach of Desolneux, Moisan and Morel) answers the question "does this structure really exist in the image, or is it due to chance?". It is used to **retain** a raster guide (NFA ≤ ε = 1). It **does not enter** E:

- an NFA is a probability bound, unbounded, not a likelihood;
- the edge points that produced the guide are already in J, so counting them twice would be an error.

A guide acts on the tracing through what it **offers** the segmentation: candidate breaks, a candidate model over its span ("on-guide", §10.2), and an imposed model when the user forces it.

---

## 4. Stage A — Preparation and noise model

### 4.1 Input classification

Before any computation:

- **JPEG**: ratio between the mean luminance step across 8×8 block boundaries and the mean step elsewhere, counting only steps located in varying regions (the step and its two neighbors along the line are small, and the neighbors are non-zero). JPEG decoding leaves discontinuities at block boundaries wherever the image varies (gradients, ringing around edges), whereas a drawing edge that happens to fall on the grid separates two flat areas. Threshold 1.10, measured on the benchmark (P1): 60% of JPEGs detected, 2% false alarms. In P2, the synthetic scenes showed that this ratio alone flags 27% of blurred discs as JPEGs (few varying pixels, hence a very dispersed ratio). We additionally require the difference between the two means to exceed 4 standard errors: 5% of blurred discs wrongly flagged, 0.9% false alarms on the benchmark, but only 51% of JPEGs detected. Two methods tried were discarded: the unconditional boundary step (89% detected, but 10% false alarms on icons and flags aligned to an 8 px grid), and clustering of DCT coefficients on multiples of a quantization step (unusable on logos flattened on white, whose clipping at 255 shifts the coefficients). The flag drives the noise floor, the removal of compression echoes (§5.4) and the JPEG-specific σ_sys (§5.6). An unrecognized JPEG therefore keeps its echoes: this is the main measured weakness of stage C.
- **Pixel art** (module `pixel`, a step of the pre-processing; replaces the exact-grid test of P1). Pixel art changes the whole chain:
  1. **Grid.** Per axis, the projection of the color steps (sum over the other axis of the RGBA differences across each pixel boundary), less its median, is analyzed by a comb: the normalized magnitude of its Fourier coefficient at frequency 1/c, so that c need not be an integer (resampled or generated pixel art), the peaks refined by golden section. A comb also responds at the fractions c/2, c/3 of the cell (every line of the cell is a line of the half cell): the cell is the **largest** period whose comb reaches half of the strongest response and which explains the steps. For each candidate period, each boundary is placed at the centroid of the steps within a third of a cell of where the comb expects it; a weighted least-squares line through them gives the regular grid (cell and phase; an exact grid stays exact), and the residuals the **drift** (median of a boundary and its two neighbors, at most 15 % of a cell). A grid is accepted when, on both axes, at least 85 % of the step mass is within 20 % of a cell of a line, at least 75 % of the lines between the first and last carrying steps do carry steps (a few edges of large shapes on a coarse grid leave most lines empty), at least 8 cells, and, after sampling, the cells are flat (at most 15 % of cells whose spread exceeds 3 × the median spread and 10 codes) and contrasted (upper quartile of the steps between neighbor cells ≥ 4 × the median spread inside them: a JPEG's 8 px block grid fails). The grid can also be set by hand (`preprocessing.pixelGrid`) or snapped from a rough square drawn by the user: the same comb, searched within ±25 % of the square's size, any phase.
  2. **One pixel per cell.** Each cell's color comes from its inner pixels, 20 % of the cell left out on each side (blur, bleeding), along the drifting boundaries: the most frequent color if it holds half of them, else the median per channel. Alpha under 128: transparent.
  3. **Palette.** Distinct cell colors, most frequent first, join the first more frequent leader within the tolerance (Oklab ΔE × 100; automatic: 2.5 × the median spread inside the cells, between 0.5 and 8; `preprocessing.pixelMerge` overrides it); `maxColors` then merges the two closest groups until it is met; a group's color is the weighted median of its members. The palette editor works on these groups.
  4. **Shapes.** The cells of one color are joined into polygons on the grid (4-connectivity: cells touching only at a corner are separate shapes), at the size of the source, on the regular grid. **Rounding** (0–100 %, the only refinement setting) turns right angles into quarter ellipses of radii r · cell / 2: at 100 % an isolated cell is a circle and a 2 × 1 group a stadium. A corner is rounded only at a grid vertex where one of the four cells around differs from the three others, which share a color: the odd cell has a convex arc, the three others the same arc as a concave fillet, so neighbors share their boundary exactly (no gap, no overlap; tested by sampling). Vertices where two cells of one color touch diagonally, or where three or four colors meet, stay square; the image frame counts as its edge cells extended. Diagonals are never reshaped: this uniform rounding is **not** the patented depixelization of Kopf–Lischinski (no similarity graph, no reshaping of diagonals) [R5 §2]. Stacked output draws the most frequent color as the whole frame when no cell is transparent; `shape-rendering="crispEdges"` at 0 %.

  In pixel-art mode the stages A to F″ run on the image of one pixel per cell (for the analysis views), without clean-up, base shapes, thin strokes or repair; the edge sub-pixel machinery, the tracing and the palette fine settings are not used. Measured on the benchmark: the three sprites are detected in all 6 variants (cell 20, 10 for `half`, within 0.03 px on JPEG and noise) and nothing else is (the old exact test also took a flag whose edges fall on a 9 px grid); see the baseline commit for ΔE and nodes. Synthetic tests (`pixel/tests.rs`): sprites upscaled ×5 to ×12.25, blurred, noised, drifting by ±1.5 px, through JPEG 70–80: the grid and every cell are recovered; a square drawn 15 % too large and a few px off snaps to the true grid.
- **Small image** (side < 128 px): σ₀ = 0.7 with Lindeberg's discrete Gaussian kernel (the sampled kernel is wrong below 0.8), global noise estimate. Minimum supported size: 16 px.
- **Transparency**: presence of a non-constant alpha (§4.4).
- **Large image**: beyond the mode's cap (§12.5), classification and noise estimation are done on the original image, before downscaling.

### 4.2 Conversion

8-bit sRGB → linear → LMS → cube root → Oklab, in f32, one plane per channel (L, a, b). The planes are stored separately (structure of arrays) for separable filters and SIMD [R5 §3.4].

### 4.3 Noise model

Image noise is neither uniform nor independent across channels in Oklab. The three channels mix the same LMS values, and dark areas are roughly twice as noisy after the cube root. We therefore estimate it where it is simplest, on the encoded sRGB values, and then propagate it [math review B1].

1. **Noise level function** per channel, measured on the encoded values (codes / 255), where quantization, JPEG and scanner noise live. We compute Immerkær responses r = I ∗ N, with N = [[1, −2, 1], [−2, 4, −2], [1, −2, 1]] and Σ N² = 36, which cancels smooth structures (including a linear sRGB gradient). We keep only pixels whose gradient is below its median, to exclude edges (this masking does not bias the estimate), and not those whose 3×3 neighbourhood touches 0 or 255, where noise is clipped (a white background has no measurable noise, whatever the image's noise). They are binned by local value (16 classes). Per class, the robust standard deviation is MAD/(0.6745 · 6), using a **grouped-data median**: the responses of an 8-bit image are integer numbers of codes, and their raw median moves in 30% steps for a noise of one code. The classes are then smoothed (count-weighted σ² over three neighboring classes) and linearly interpolated between their mean values. There is **no parametric model**: the law α·I + β, valid in linear light for a sensor, describes neither encoded noise (JPEG, scanner) nor the effect of a tone curve, and it underestimated the noise of the benchmark's noisy variant by a third (P1). Linear-light noise is derived via the slope of the decoding curve, exact to first order. The inter-channel correlation due to photo demosaicing is neglected (diagonal covariance); this is a deliberate approximation, measurable via the cross-products of the Immerkær responses should it prove troublesome. P1 measurements: Gaussian noise following α·I + β in linear light recovered to within 10%; uniform ±16-code noise read 8% too high (the 0.6745 factor holds for a Gaussian distribution); clean images at the floor. **P3**: the responses, 3×3 means and clipping tests are computed row by row, each source row once, with the same operations in the same order (same bits, tested): 160 → 80 ms at 2 MP.
2. **Floors**: 0.5/255 in encoded sRGB (2/255 for JPEG), mapped to linear light via the derivative of the sRGB transfer curve at the pixel's level. Without a floor, a digital flat area would yield zero noise and infinite sensitivity.
3. **Per-pixel propagation**: Σ_n(x) = J(x) · diag(σ²(I_c(x))) · J(x)ᵀ, where J(x) is the 3×3 Jacobian of the linear-light → Oklab conversion at pixel x. LMS values are clamped to ≥ 10⁻⁴ before differentiation, since the cube root has an infinite derivative at 0.
4. **Local map**: the same estimator on tiles (at least 256 flat pixels per tile, otherwise the global value), bilinearly interpolated. It captures variations that the noise level function does not describe, such as scan grain.
5. **Analyzed image**: the noise model is measured on the image before the clean-up; the edge detection (stages B to E) and every later stage read the **prepared image**, the Preparation clean-up at the strength decided from the image (§4.5: none on sharp drawings and pixel art), with that noise model and the calibration tables of cleaned images. The palette smooths the prepared image once more (Detail-driven `denoise`, §20).
6. **Two-level noise** (`raster::two_level`, research 15 §4), measured beside the model on the luma of the analyzed image: **far**, the Immerkær MAD over the pixels more than 2 px from a strong step (a luma difference of 40 codes or more between neighbors) whose 3×3 neighborhood is not clipped, the noise of the flat areas without the outlines' antialiasing or an engraving's hatching; **clip**, the median standard deviation of the 8×8 tiles at a clipped level (every value ≤ 40 or ≥ 215) with no strong step, noise clipped against black or white, which the model reads as its floor. On a flat-color drawing the model's flat, unclipped samples are the antialiased pixels of the outlines, whose response is their curvature (3–10 codes on seven clean icons, 9–54 on the engravings); max(far, clip) reads 0–1.35 codes on every clean graphic of the benchmark and 3.44–6.67 on every noisy one (85 / 85 each side). Integer arithmetic, one pass over the luma and one over the tiles.

### 4.4 Alpha

If alpha is not constant, it forms a separate channel, with its own noise and a floor of 0.5/255. A constant channel is removed from the computation, otherwise its weight would be infinite. The boundary with transparency is the 50% alpha crossing. This edge takes precedence over the color edge at the same location: semi-transparent premultiplied edge pixels otherwise create a false colored fringe. In practice (P2): the color under a transparent pixel is arbitrary (often that of the neighboring shape), so detection and localization read **premultiplied** colors, a point's Oklab contrast is weighted by opacity, the alpha step is stored separately and counts as contrast (a transparent side counts as a full step), and the normal points toward the opaque side. The transparent region is a "none" entry in the palette. Semi-transparent fills (shadows, halos) are outside the scope of this version: they are treated as opaque colors blended with the background.

### 4.5 Clean-up strength (research 14)

The strength of the Preparation clean-up is decided once, before the clean-up, from signals
measured on the image at the size analyzed (`raster::cleanup`, docs/research/14-linear-chain.md
§3.4, §8): the **base** is 0 for pixel art and for images that are neither recognized as JPEG nor
noisy (noise at mid gray, from the noise model, under 3 codes), and 0.7 otherwise. **Detail**
multiplies it by a factor of its own (a 0 stays 0, so sharp drawings are never cleaned): with High
quality off the slider is cut into three bands (light below 1/3, middle, detailed from 2/3) and
the factor takes one value per band, so the strength changes only when the slider crosses a band
boundary; with High quality on it is continuous, through the band values placed at 1/6, the
default and 5/6. The band values, strengths 1.0 (light), 0.7 (middle) and 0.5 (detailed) on a base
of 0.7, are the minima of research 08's J_k at the slope of the size/fidelity front in each band,
on the training sources and confirmed on the held-out ones (research 14 §8.1). The Expert override `preprocessing.cleanStrength` replaces the result (pixel art
is never cleaned). The inspection report gives the strength, its automatic value, its reason
(pixel art, JPEG, noisy, clean), the noise at mid gray and the two-level noise (§4.3 item 6). Measured on the benchmark: the engine
gives the strength of the study's rule on all 687 cases (289 cleaned at the default).

**The linear chain** (research 14 §2, §8; the engine since item 8). The clean-up at this strength
runs in the raster stages, right after the analysis; its output, the **prepared
image**, is what every later stage reads: the edges (Oklab planes, tensor, per-point windows, the
¼ level and the relevance cues), the base shapes, the thin strokes and spots, the association F″
(colors on both sides of a boundary), the similar-color zones, the salient zones and the smooth
areas, and the Preparation views (cleaned image, what was removed). The noise model stays that of
the image before the clean-up (the thresholds are conservative on a cleaned image; research 14
§3.5). The palette applies its own Detail-driven smoothing (`denoise`, §20) to the prepared image:
two filters in a row on a cleaned image, the analyzed image's palette unchanged otherwise. The
session's raster key holds the resolved strength, not Detail: a move of Detail that keeps the
strength (inside a band with High quality off, always for an image whose base is 0) reuses the
raster stages. A sharp drawing's prepared image is the analyzed image itself. The edges' input
keeps only its blur (`detection.edges.input.blur`); the similar-color zones keep their choice of
image (prepared or before the clean-up).

**Experiments on the noise rule** (research 15 §7 items 2–3, §9; off). `two_level_noise`: the rule reads max(far, clip) of §4.3 item 6 instead of the noise at mid gray; `two_level_veto`: the noise at mid gray, unless max(far, clip) is under 0.45 codes (an antialiased flat drawing or an engraving whose structure the model reads as grain is not cleaned); `vetoed_smoothing=k`: the palette's automatic smoothing of an image the veto rejected is raised by k. Measured: the two-level rule cleans blurred and reduced photos whose dark tiles hold texture (photos blur +0.034 ΔE) and gains nothing on the noisy black-and-white drawings; the veto with k = 0.15 gives −0.0002 ΔE overall (drawings −0.008, salient zones lost 7 → 6, the phosphor rocket 0.33 as today): kept as experiments. `graded_noise` (research 14 §9): the base strength of an image cleaned for its noise alone is 0.7 × min(1, noise at mid gray / 8 codes) instead of 0.7 (JPEG unchanged). Measured: at the default ΔE −0.0011 / −0.0012 on the training / held-out sources for nodes +0.2 / +0.4 % (the reduced photos −0.026), but at Detail 0.9 the phosphor rocket loses its palette effect (graphics clean +0.018 held out) and at Detail 0.2 the reduced photos trade ΔE for nodes (held-out J worse): kept as an experiment.

On a cleaned image the localizers, the blur estimate and Steger read a **second calibration set**
(`calib::Tables::calibrated_cleaned`, generated with the first by `calibrate --write` on the same
scenes passed through the clean-up at 0.7): on a cleaned image the first set underestimates the
position error up to five times (research 14 §8.1). The noise model stays that of the image
before the clean-up: predicting the noise it left (`raster::cleanup::residual_noise`,
`--experiment residual_noise`) lowers the thresholds below the outliers the filter keeps and
multiplies the false edges.

---

## 5. Stages B and C — Sub-pixel color edges

This is the foundation. Method: Canny/Devernay in the variant of Grompone von Gioi and Randall (IPOL 2017, AGPL code, hence implemented from the paper), applied to a generalized Di Zenzo color gradient [R1 §1–3, R5 §1.1].

### 5.1 Organization of the computation (cost and memory)

A full multi-scale derivative stack at full resolution would cost about 3 billion multiply-adds at 2 MP, i.e. several seconds in WASM [eng. review B1]. The computation is therefore organized as follows:

- **Full-resolution planes at a single scale σ₀** (1, or 0.7 for small images), computed **row by row**: the channel derivatives advance together, and the tensor lives only in a three-row ring buffer, over which the NMS runs (R3: the "band" became three rows). Only the local maxima come out (pixel, axis, λ+ and its two neighbors, tensor), 36 bytes per candidate. We **keep** at full resolution the source planes (sRGB and Oklab) and the three Oklab planes smoothed at σ₀ (without derivatives): point contrast and thin strokes need them after global chaining.
- **Pyramid** (§2) for large scales: each level costs a quarter of the previous one. It is used to detect broad, blurred or low-contrast structures: long lines, large circles, blobs, thick strokes.
- **Per-point analysis**, after global chaining: blur, final relocalization and variance are computed for each point on a **small window of raw pixels**, read along the dominant axis without interpolation (R5, adopted): k along the axis (across the edge), i along the other image axis. The localization channels are projected there onto a single scalar, the noise-weighted color difference between the two sides (matched filter): its noise is 1 and its step equals the signal-to-noise ratio. The profile is smoothed at σ₀ along i, then differentiated along k at the required scales: for a straight edge, this is exactly the 2D Gaussian derivative. An edge whose normal makes angle φ with the y axis appears 1/cos φ wider. All localizers read this window: the smoothed planes are used only for Oklab contrast and thin strokes.

### 5.2 Generalized color gradient

Separable Gaussian derivatives at σ₀: renormalized kernels (Σ g = 1, Σ x·g′(x) = −1), reflective borders, radius ⌈4σ⌉ [R1 §1.1]. **Noise-whitened** Di Zenzo tensor:

  G = ∇Sᵀ ∇S,  g_ij = Σ_c ∂_i S_c · ∂_j S_c,  S_c(v) = Σ_{u<v} 1/σ_c(u)
  λ± = ½ [ (g11 + g22) ± √((g11 − g22)² + 4 g12²) ]

**Detection space (M1, adopted in P2).** The planes S_c are the encoded sRGB channels, passed through a 256-entry **variance-stabilizing** table: σ_c(u) is the noise measured at code u (§4.3), and the noise of S is 1 wherever the noise level function describes it. The derivative tensor of S is thus whitened without any per-pixel computation. The original method (Oklab derivatives mapped back to linear light via the pixel's inverse Jacobian, then divided by the pixel's noise: G = ∇Lᵀ Σ_n⁻¹ ∇L) remains available for comparison. It has two measured flaws: the 1/σ weight, read at the pixel's raw code, is correlated with the noise itself in dark areas (1,300 false points per MP at 20 dB, versus 50); and it varies across a contrasted edge, which shifts the maximum (up to 0.6 px on an isoluminant edge blurred by 0.5 px). Figures in §18.2.

- **Active channels** C: 3; 1 if the image is gray (R = G = B everywhere: a single channel carries everything); one more if alpha is not constant (§4.4).
- **Strength** E = √λ+, in noise units.
- **Oriented normal** n: eigenvector of λ+ (stable form of §14.7, angle-free), with sign chosen so that n · ∇L_L > 0. On an isoluminant edge (|∂_n L| below 10% of the contrast), we take the stronger of a and b.
- **Junction indicator** ρ = λ−/λ+: close to 0 on a simple edge, large near a corner or a junction.
- **Per-point contrast** in unweighted Oklab, computed only at the maxima by central differences of the smoothed Oklab planes. For a blurred step edge, Δ_c = √(2π) · s · ∂_n L_c, with s² = σ₀² + ⅓ + 1⁄12 + σ_b² (the central difference and the pixel add their variance; σ_b: §5.5), corrected for the pixel's distance to the edge.
- **Gradient variance under noise** σ_g² = Σ_x k′(x)² · Σ_y k(y)², computed on the actual discrete kernels. The continuous value 1/(8πσ⁴) is off by 4% at σ = 0.8.
- The tensor is not smoothed (zero integration scale) for localization.

### 5.3 Non-maximum suppression and initial position

**NMS along the dominant axis** (IPOL variant), determined by θ:

- if |cos θ| ≥ |sin θ|, the point is a maximum if E(x−1, y) < E(x, y) ≥ E(x+1, y);
- otherwise, the equivalent vertical test.

The strict inequality on one side breaks ties on plateaus deterministically.

**Devernay correction** along this axis:

  η = ½ (a − c) / (a − 2b + c),  a = E(p − d), b = E(p), c = E(p + d)

- η = 0 if a − 2b + c = 0;
- |η| ≤ ½;
- residual bias tabulated by simulation and subtracted [R1 §3.1].

Measured in P2: on a sharp anti-aliased step aligned with the grid, the parabola on E is **exact** whatever the antisymmetric derivative kernel (a − 2b + c does not depend on the coverage α of the edge pixel, and η = ½ − α: this is the partial-area formula). The bias comes only from obliquity: at most 0.03 px, for slopes from ½ to ¾. The table is indexed by (blur, slope, |η|) and is odd in η. The variant on ln λ+ (M4) is exact for a Gaussian profile but biased by 0.04 px on these sharp steps: not retained (§18.2).

R1 is applied: dominant axis ⇔ g11 ≥ g22, comparison on λ+, nothing recorded below the low threshold, normal computed only at the maxima. R2 too, in its simplest exact form: an 8×8 tile whose bytes, as well as those of the neighboring tiles within the kernel's reach, are all identical has exactly zero derivatives and is skipped (80% of the tiles of a 2 MP logo; about −15% on stage C time; bit-identical result, tested). The general range-based bound would only add tiles whose range is below one code.

### 5.4 Thresholds and chaining

After whitening, in a flat area, trace(G)/σ_g² follows a χ² distribution with 2C degrees of freedom (C = number of active channels). For an even number of degrees,

  P(χ²_{2C} > x) = e^{−x/2} Σ_{i<C} (x/2)^i / i!

The high threshold H and low threshold L correspond to p_H = 10⁻⁵ and p_L = 10⁻² per pixel. They are computed once per (C, p), by bisection on the logarithm of the tail. The test on λ+ ≤ trace is conservative (by a factor of ≈ 2.6 at 10⁻²).

**Exact distribution of λ+ (M3, adopted).** For C = 3, the joint density of the tensor's eigenvalues, ¼ (λ₁ − λ₂) e^{−(λ₁+λ₂)/2}, integrates to

  P(λ+/σ_g² > x) = x e^{−x/2} + e^{−x}

(verified by simulation on 4·10⁵ draws, in the tests). For C = 1, the tensor has rank 1 and λ+ is the trace: e^{−x/2}. These two forms replace the simulated table. For C = 4 (alpha), there is no elementary closed form: we keep the trace bound.

**Noise scale measured on the image (M2, adopted in a different form).** The noise model of §4.3 is measured at high frequency: it underestimates correlated noise (upscaled image, texture, JPEG). We therefore measure the noise in the statistic itself, but on the **smallest** eigenvalue λ− = trace − λ+. An edge, a gradient or the foot of an edge makes all channels vary in a single direction: they add a rank-1 term to the tensor and leave λ− to the noise. For C = 3, the same joint density gives P(λ−/σ_g² > x) = e^{−x}: λ− follows an exponential distribution with mean 1 (verified by simulation). The scale factor is the median of λ− over the image (one pixel in four, exact zeros excluded), divided by ln 2; it multiplies both thresholds and the position variances (§5.6), and never goes below 1 (the noise floor is intentional). The low quantiles of trace(G), initially planned, are unsuitable: on a clean logo, the only non-zero pixels are the feet of edges, and their quantiles say nothing about noise. Measured: factor 1.01 on white noise, 31 on ×2 upscaled noise, 270 on a texture; false points drop from 83,000 to 12,700 per MP over the set of edge-free images (the remainder comes from a single case, below). For C ≠ 3, the factor stays at 1. **P7**: a local factor, read on λ+ per tile, is added to it on images recognized as JPEG (§12.6).

**Perceptual floor**: a point is kept only if |Δ| ≥ ΔE_min = 0.02 (set by Detail). This discards edges that are statistically real but invisible. Contrast depends on blur, known only after chaining: we first discard points below ΔE_min/4 assuming a sharp edge, then apply the floor with the measured blur (a discarded point cuts its chain).

**Ramps.** A steep gradient exceeds the thresholds everywhere, and quantization creates local maxima there that are not edges. Two rules discard them (P2): a point whose response does not fall back on one side (more than 70% of the maximum at 3 and at 6 px) is on a ramp; an edge whose measured blur exceeds 4 σ₀ is not an edge of this level and goes back to the pyramid. Without them, the contrast formula, which assumes a step, mistakes a ramp for a very blurred, very contrasted edge.

**JPEG artifacts** (image recognized as JPEG, §4.1). The perceptual floor is not enough against echoes: at quality 50 they exceed ΔE_min and produce 7,500 false points per MP around shapes. Two per-chain rules:
- **echo**: a point whose contrast is below a quarter of that of the strongest edge in its 16×16 macroblock (quantization only rings in blocks crossed by a strong edge); a chain made of more than half echoes is removed (370 false points per MP remaining);
- **block boundary**: a chain 80% of whose points run along a line of the 8 px grid (within 0.75 px) with a contrast below 3 ΔE_min.
The price: in a JPEG, a genuine weak edge stuck to an edge four times more contrasted is lost to stage C.

**Chaining** [R1 §7.1]:
- 5×5 neighbourhood;
- link A → B if g(A)·g(B) > 0 and AB · g(A)^⊥ > 0 (the dark side stays on the same side);
- at most one successor and one predecessor per point;
- for independence from traversal order, links are sorted by length quantized to 1/16 pixel (bucket sort, linear) then by index, and accepted greedily;
- a link B → A is refused if A → B exists (no two-point loop);
- chaining is done on the global list of points, sorted by row then column: an index of the start of each row stands in for a plane (R9).

**Hysteresis** along the chains: a chain survives if one point exceeds H; points below L cut it. Endpoints near junctions (where the gradient is undefined) keep their tangent for stage D.

**Chain validation** (optional, not done in P2: it will come with the NFAs of stage D): NFA = N_chains · H(μ)^{n_eff}, where μ is the minimum gradient along the chain and H(μ) = P(|∇| ≥ μ) the empirical distribution over the image. The points of a chain were selected by the NMS, so the background model is optimistic: ε is calibrated on noise images.

### 5.5 Per-point analysis: blur, final localization

On each point's window (§5.1), in two passes: the profile and the blur, then the position.

1. **Blur σ_b**, in closed form from two scales. For a step with blur t₀, the gradient satisfies E²(t) ∝ h²/(t₀ + t). With two scales t₁ < t₂ and R = E²(t₁)/E²(t₂):
   t₀ = (t₂ − R·t₁)/(R − 1).
   Here t₁ = σ₀², t₂ = 4σ₀², and E is the peak of the profile's derivative along the axis (peak of a parabola on ln E). Along the axis, t₀ equals (1⁄12 + σ_b²)/cos²φ + σ₀² tan²φ: the pixel contributes 1⁄12, and smoothing along i widens an oblique edge. To avoid the bias of an averaged ratio at low signal-to-noise ratio, we first average E²(t₁) and E²(t₂) over the straight portion of the chain around the point (8 points on each side, as long as the normal turns by less than 20°), then apply the formula once. Points whose window contains another edge are excluded. A table (true blur → raw estimate, per σ₀) corrects for the discrete kernels. The maximum at γ = ½ is not computed.
   Measured (P2): σ_b = 0.5, 1, 2 recovered to within 0.03, 0.02, 0.02 px. On a sharp edge, the mean estimate is 0.04 px and its RMS error 0.09 px: σ_b² is known to ±0.01 px², but the square root amplifies near zero, and a grid-aligned edge at half-pixel cannot be distinguished from a blur of 0.29 px. The scene generator used to blur with a sampled Gaussian, wrong below 0.8 px (0.46 for 0.5 requested): it now uses Lindeberg's discrete kernel.
2. **Localization scale.** In P2, the full-resolution level always localizes at σ₀ across the edge (Devernay, partial area); the erf fit follows the blur through its window and its model. σ_loc = max(σ₀, σ_b/2) would only matter beyond σ_b = 2σ₀, where the erf fit is chosen anyway. Beyond 4σ₀, the point goes back to the pyramid (§5.4).
   On a curved edge, smoothing and optical blur pull the point toward the center of curvature by κ(σ₀² + σ_b²)/2 for Devernay, and by κσ_b²/2 for the other two (which model curvature). Reading along the axis (R5) adds, for Devernay, a term of opposite sign, κ s² tan²φ: along the axis, the normal of a curved edge turns toward the axis, and the derivative maximum follows it. Both terms are subtracted; κ comes from the circle through the point and its neighbors three points away on the chain, capped at 0.3 px⁻¹. The residual, κ(r₀ + r₁σ_b²) per localizer, is tabulated on discs of radius 4 to 35 px (r₀ = 0.16, −0.06, 0.08 px² for Devernay, partial area, erf).
3. **Localizer**: the one with the smallest predicted total variance, var_n + σ_sys² (§3.1); on a tie, the cheapest. This is the criterion of §3 applied to the choice of method; the fixed thresholds on σ_b and JPEG are now only validity conditions.
   - **Devernay** on the profile derivative at σ₀ (parabola on E, bias table of §5.3). The maximum is searched within ±2 px of the detected pixel, since detection took place in a different space.
   - **Partial-area effect** (Trujillo-Pino 2013), if σ_b < 0.7 px and not JPEG: over three columns of raw pixels of 2m + 1 rows, the sum of a column gives the mean position of the edge in that column, ȳ = ((2m + 1)(A + B)/2 − S)/(A − B), and the three positions give the parabola a + b·i + c·i² (a = ȳ₀ − c/12). A and B are read on the two rows beyond the window; m follows the slope and the blur (2 to 4 for a sharp edge). The sum is insensitive to blur as long as the transition fits in the window, but it adds up the noise of all its rows: variance ≈ 8/SNR² for m = 2, versus 0.8/SNR² for Devernay. Partial area is therefore chosen only on clean images (SNR ≳ 150).
   - **Blurred-step fit** B + (A − B)·Φ((k − a − b·i − c·i²)·cos φ/s) by Gauss-Newton on (a, b, c, A, B), at most 4 iterations, on the raw pixels of 5 to 9 columns. The width s² = σ_b² + 1⁄12 is fixed by the blur of the straight portion (the pixel box replaces integrating the model over its area, exact up to the fourth moment); Φ is read from a table. The number of columns is the smallest that gives a predicted error below 0.03 px: more columns average out more noise, but round off corners and correlate neighbors. This is the best localizer as soon as the edge is blurred or noisy.
   A localizer that fails (window crossed by another edge, non-flat sides, divergence) gives way to Devernay, and the point is flagged.
4. **Localization space**: we detect in the stabilized space, and the final position is computed on the gamma sRGB channels. That is where SVG renderers anti-alias, and the 50% crossing then reproduces the raster. **Confirmed in P2** on scenes blended in gamma sRGB: 0.006 px (sharp) and 0.007 px (blur 1) in gamma sRGB, versus 0.042 and 0.142 px in Oklab. On scenes blended in linear light (optical blur), neither space is right: 0.089 and 0.088 px in gamma sRGB, 0.070 and 0.118 px in Oklab. The switch remains; linear-light localization for photos is to be measured in P8.
5. **JPEG**: the initial hypothesis (localize on L only, because of chroma subsampling) is **refuted by measurement**. On quality-50 JPEG blurred by 1 px, the three channels give 0.119 px versus 0.150 px on L alone; with 4:2:0 subsampled chroma (simulated: averaged over 2×2 blocks and repeated), 0.131 versus 0.159 px. The matched projection already weights each channel by its contrast and noise. We therefore localize on all three channels; the switch remains.

### 5.6 Per-point variance

For the Devernay estimator at σ₀, with s² = σ₀² + σ_b² + 1⁄12 [R1 §7.2, adapted; algebra checked by the review]:

  var_n = (3/8) · (1/SNR²) · (s/σ₀)⁶,  SNR² = Σ_c Δ_c² / σ_c²

The SNR is computed on the **localization** channels (gamma sRGB), with their noise measured at the colors of the two sides: it is the step of the projected scalar. For partial area, the variance is the noise propagated through the closed-form formula; for the erf fit, the position term of (JᵀJ)⁻¹, the fit being done on raw pixels with unit noise. All are multiplied by the noise scale factor measured on the image (§5.4).

**Measured in P2** (straight edges with noise at 25 dB, covariances of the same noise-free scene subtracted):

| Localizer | measured / predicted variance | correlation length ℓ (κ_c = ℓ/Δs) | σ_sys at σ_b = 0, 0.5, 1, 2 (px) |
|---|---|---|---|
| Devernay | 1.63 | 2.2 px | 0.007, 0.007, 0.011, 0.033 |
| Partial area | 0.95 | 1.4 px | 0.005, 0.013, 0.032, 0.111 |
| Erf fit | 0.81 | 5.6 px | 0.019, 0.014, 0.012, 0.054 |

- The Devernay formula underestimates the standard deviation by 28% (risk no. 3 in §17): the ratio is tabulated and applied. After correction, the measured error follows the prediction to within 1% where noise dominates (0.0231 px for 0.0233 at 30 dB; 0.0617 for 0.0614 at 20 dB).
- Devernay's correlation length is 2.2 px, not 2√π σ₀ = 3.5 px (§3.2): the measured values are tabulated per localizer and used for κ_c, stored per chain together with the mean spacing of its points.
- **JPEG**: compression shifts edges in a way that noise does not describe (0.12 px at quality 50 for 0.02 px predicted), and the quality of a decoded image is unknown. A σ_sys specific to images recognized as JPEG is therefore calibrated at quality 50 (0.11 px for the erf fit, 0.16 px for Devernay): conservative at high quality (0.11 predicted for 0.045 measured at quality 90).

Each point stores: position, oriented normal, contrast Δ (Oklab), alpha step, strength E, σ_b, σ_loc, var_n, σ_sys, ρ, chain identifier, raw blur estimate, localizer, flags (no profile, fallback, cluttered window, stroke flank). Stored as a structure of arrays in chain order, 74 bytes per point.

### 5.7 Thin strokes (Steger)

A stroke of width W ≲ 3–4 px gives two edges too close to be localized separately. It is detected as a **ridge** (center line + width) following Steger 1998. The reference code is GPL, so we start from the paper [R1 §6]. Computed on L only, at the relevant pyramid levels:

- Hessian, eigenvector n of the largest |eigenvalue|;
- t = −(r_x n_x + r_y n_y)/(r_xx n_x² + 2 r_xy n_x n_y + r_yy n_y²);
- ridge point if |t n_x| ≤ ½ and |t n_y| ≤ ½;
- scale selection by N_γ = t^{4γ}(L_pp² − L_qq²)², with γ = ¾. The form t^{2γ} in [R1 §4.3] is wrong: it selects t₀/3. The result t_sel = t₀ holds only for a Gaussian profile; the correction table absorbs the flat-bar case;
- width and offset corrected by a table (width, asymmetry) → (true width, offset), built by simulating the analytic profile.

**Choice between ridge and edge pair**: deterministic, based on the corrected width. The stroke is treated as a ridge if W < c · σ_loc, where c is tabulated by simulation: it is the width at which the two-edge localization error equals the ridge's. Comparing the two normalized responses would be meaningless, as they do not have the same unit.

**Done and measured in P2.**
- Level 0 only: Hessian by three-point differences on L smoothed at σ₀, thresholds at 2.58 and 4.42 standard deviations of the Hessian noise (two-sided p_L and p_H, noise of L propagated via the Jacobian, scale factor of §5.4), shortest-link chaining with one link on each side of the normal. The N_γ normalization is computed and tested (exponent 4γ), but selection between pyramid levels waits for blobs and wide strokes (P4).
- **Width**: Steger's table (flank separation → width) is ill-conditioned below 2σ, where the flank separation hardly depends on the width any more: 0.6 px RMS error on 1 to 3 px strokes. The width therefore comes from the **partial-area effect** on the raw pixels of L: on a column across the stroke, Σ (value − side) = width × contrast whatever the blur, and the contrast is the extreme value as soon as one pixel is fully covered. Error: 0.22 to 0.30 px for widths of 1 to 2 px. Below 1.5 px, width and contrast cannot be separated (0.37 px at 0.75 px width): the width is then an upper bound. Steger's table is now used only for the offset of the center toward the weak flank.
- **Center**: 0.05 to 0.10 px RMS error from 2 to 0.75 px width.
- **False blending ridge**: between two colors of similar lightness, the lightness of their blend (anti-aliasing in gamma sRGB) falls outside the interval of the two, and a ridge of L runs along the edge. A ridge whose L contrast is below half the Oklab contrast of an edge point less than 0.6 px away is removed.
- **Ridge / edge-pair threshold**: c = 2.4 (σ₀ = 1) and 2.9 (σ₀ = 0.7), measured: at 2 px, the flanks derived from the ridge are at 0.19 px and the two edges at 0.31 px; at 3 px, 0.18 versus 0.085 px.
- **Limitations**: computing on L alone misses strokes of the same lightness as their background (recall of 88 to 91% on randomly drawn colors, over 95% on dark strokes on a light background); a few spurious ridge points remain on 3 to 4 px strokes (2% of their length) and on noise (190 points per MP for a noise of 10 codes). Edge points located on the flanks of a retained ridge are flagged.

**Significance of a ridge chain** (research 15 §2, §7 item 4). While the candidates are searched, the line response |λ| of every interior pixel goes into a histogram (bins by the bits of |λ| as an `f32`, 64 per octave: the same on every platform). Each chain gets its a contrario significance −log₁₀ NFA = −log₁₀ N_chains − (L/2) log₁₀ H(μ), μ the 10th percentile of |λ| along the chain and H the share of the pixels at least as strong (`Ridges.significance`); at least 0 (NFA ≤ 1) is significant. It is read only by the thin-structure guard (§8.1), an experiment.

**Measured in P3 (edge pairs of thin strokes).** Where ridge recall collapses (2.5 to 4 px), both flanks are found correctly as edges: on dark vertical strokes on a light background, one point per row on each flank, at 0.06 px (3 px), 0.03 px (3.5 px) and 0.01 px (4 px) on a sharp image, 0.14, 0.07 and 0.03 px with a blur of 0.7 px and a noise of 2 codes (the error is mostly a bias: the two windows pull on each other). Thinner, the flanks are still detected but shifted and attenuated: 0.15 and 0.26 px at 2 px width (88% contrast), 0.74 and 0.33 px at 1 px (58% contrast). The association accounts for this (§9.2).

The "Stroke" guide constrains the two boundaries of the thin region to stay parallel, and can create that region if posterization lost it (§8.2). Output as an SVG stroke (`stroke`) will come later.

---

## 6. Stage D — Primitive detectors

They work on the chains from C (ordered, sub-pixel, weighted) following the principle of EDLines/EDCircles, whose authors' code is MIT-licensed [R2 §1.2, R5 §1.2]. All their model decisions follow §3.4.

### 6.1 Line segments

1. **Growth along a chain**: weighted total least squares fit (w_i = 1/v_i), then extension as long as the next point stays below τ_max (§3.4), and refit.
2. **Fit**: weighted centroid, scatter matrix, direction = eigenvector of λmax. Covariances: var(φ) = κ_c / Σ w_i t_i² and var(offset at centroid) = κ_c / W, i.e. an hourglass-shaped uncertainty [R2 §1.5].
3. **A contrario validation**: NFA = N⁴ · B(n, k, 1/8), where k counts the points whose orientation is within 22.5° of the normal. As in LSD, the orientations used here come from the 2×2 mask, which minimizes dependence between neighbors [R2 §1.1]. They are computed at the chain's points on the slightly smoothed source image (σ = 0.6, as in LSD), and **not** on the derivative plane at σ₀, whose neighbors are too correlated. The minimum length is then ≈ 12 px at 512². ε is calibrated on noise images and JPEG flat areas.
4. **Long interrupted lines**: this case ("lines cut by other shapes") goes through the collinearity relation of stage I (§11), **not** through merging in D. Merging in D only joins fragments of the same edge separated by a detection gap: Mahalanobis test on (θ, ρ), both lines being expressed at the same reference point (between the segments), with Δθ wrapped into (−π, π]. Then the gap test NFA(union) < NFA(s₁) · NFA(s₂), with the number of tested pairs explicitly counted [R2 §1.6].
5. **Hough**: only as a fallback, for very distant alignments (rulers, grids), by voting with an elliptical kernel derived from the covariances. The idea comes from KHT; we take only the paper, the code being GPL.

### 6.2 Corners and junctions

> **Removed (round 3).** Stage D no longer detects corners on the raster: the geometric corners
> (pairs of branches, sharp or rounded by the observed-locus model of §6.3, tables `corner_locus` and
> `corner_sigma`) and the Förstner corners are gone, with the guide kind `corner`. Corners only exist
> once there is a vector tracing: they belong to the Tracing and Refinement steps, where corners and
> junctions between color regions — where vectorizers usually deform shapes and lose detail — will
> get a dedicated design. The tracer's own corner handling (§10.3, the Corners tool and its edits) is
> unchanged. §6.2 (geometric part), §6.3 and the corner items of §6.6 describe the removed detector,
> kept for that design. Benchmark (515 cases): mean ΔE 0.8044 → 0.8045, p95 2.594 → 2.598,
> nodes +0.01 %, 108 cases changed (58 worse, 49 better, 2 worse by more than 10 %). On the synthetic
> scenes, segment ends no longer take the vertex (end RMS 0.02 → ≈ 3 px on sharp scenes) and the
> fillets of rounded corners are found as arcs.

- **Topological** (exact): pixel corners where at least 3 region labels meet (stage F). The order m is the number of incident boundaries.
- **Geometric** (raster): needed for L-corners, which separate only 2 regions and are therefore invisible to topology. The Förstner operator is computed **locally**, on windows around the candidates (points with high ρ, chain endpoints). Under noise, with correlated samples, the trace of M approximately follows (n_px/n_w) · σ_g² · χ²_{2C·n_w} (Satterthwaite approximation), where n_px is the number of pixels in the window (Σw for a weighted window) and n_w ≈ A/(2πσ₀²) its number of effective samples (A = (Σw)²/Σw² for a weighted window). The threshold follows from this; it is verified by simulation. Roundness must satisfy q = 4 det M / (tr M)² > 0.5. Position by
  x̂ = (Σ w_i g_i g_iᵀ)⁻¹ Σ w_i g_i g_iᵀ x_i, covariance σ̂² M⁻¹ [R2 §3.2].
  The same system with the tangents gives the **center of a rounding**.
- **Corner position**: covariance-weighted intersection of the primitives fitted on each branch, excluding points within 2σ_loc + σ_b of the vertex (the zone where anti-aliasing blends the regions). The Harris maximum is never used as a position: it is biased inward.
- **Typing** L, T, Y, arrow, X from the branch angles [R2 §3.5].

### 6.3 Sharp or rounded

**Fillet geometry** [R2 §4.1]: virtual vertex V, interior angle φ, interior bisector b, branch directions u_k:

  C(r) = V + (r / sin(φ/2)) · b,  T_k = V + (r / tan(φ/2)) · u_k,  sagitta h = r (1/sin(φ/2) − 1)

**Fit**: we minimize the distance of the points to the composite line–arc–line curve. It is continuous in r, which an assignment of points that changes with r would not be. It is not guaranteed unimodal: we bracket on a 16-value grid, then golden-section search.

**Decision**: a blurred sharp corner is not a geometrically sharp corner, because the locus of the edge points of a blurred sharp corner is itself rounded, by 0.3 to 1 px. Comparing a geometric corner with a geometric fillet would therefore make the fillet win every time. Instead we compare two **models of the observed locus**:
- sharp corner convolved with the total blur s (s² = σ_loc² + σ_b²), whose locus, up to the scale s, depends only on φ: a table in φ;
- fillet of radius r convolved with the same blur: a table in (φ, r/s).

Rounded if ΔJ_eff > λ · 1 (§3.4). The minimum detectable radius then follows from the blur, instead of being set by hand. A simpler variant, used in Fast mode, excludes from both fits the points within 2σ_loc + σ_b of the vertex.

**Multi-scale check**: for a sharp corner, κ_max · σ_eff = c(φ) is constant, the table c(φ) being built by simulation; for a rounding, κ_max ≈ 1/r. This check produces candidates and a diagnostic, not the decision. User edits (sharp imposed, radius dragged with the mouse) always take precedence.

### 6.4 Arcs, circles, ellipses

Chains are split into convex arcs, at corners and inflections. For each arc [R3 §1–3]:

- **Circle**: algebraic *Hyper* fit (Al-Sharadqah & Chernov 2009, free of second-order bias), then Levenberg-Marquardt in Chernov's parametrization (A, B, C, D, constraint B² + C² − 4AD = 1 eliminated). This parametrization handles the "line" limit (R → ∞) cleanly, where an LM in (center, radius) is ill-conditioned.
- **Ellipse**:
  - Halíř & Flusser 1998 after Hartley normalization: 3×3 eigenproblem, always an ellipse;
  - safeguards: condition number of S₃, inverse iteration if the eigenvalues are close, fallback to the circle if no vector satisfies 4ac − b² > 0;
  - in Precise mode, Kanatani's hyper-renormalization (fixed number of iterations, deterministic stop), with fallback to Halíř–Flusser if the result is a hyperbola;
  - geometric refinement by Eberly's point–ellipse distance (guaranteed bisection). If a ≈ b, φ is undefined and we switch to the circle model.
- **Extent**: this is a conditioning precaution, not a decision rule. A free circle requires an arc ≥ 25–30°, a free ellipse ≥ 120°, because below that the variance of the radius explodes (as 1/Δ⁴). A shorter arc can always follow a circle or ellipse guide established elsewhere: this is the "on-guide" model (§10.2), with no extent limit.
- **Runs test** on the sign of the residuals: long runs of the same sign reveal a wrong model (superellipse, rounded rectangle mistaken for an ellipse), even if the total residual is small.

**Arc grouping** (a circle cut by other shapes), à la Fornaciari 2014:
- compatible convexities;
- compatible centers (Mahalanobis, or parallel chords: their midpoints are aligned with the center);
- joint fit;
- NFA validation: fraction of the perimeter supported by well-oriented points;
- union-find against duplicates [R3 §2.2–2.4].

Pairs are searched via a spatial grid of the centers, with a cap per arc (§14.3).

### 6.5 Blobs

Normalized Laplacian t(L_xx + L_yy) and determinant of the Hessian t²(L_xx L_yy − L_xy²) over the pyramid levels, on L. We look for extrema in (x, y, t). For a disc of radius r, the extremum is at σ = r/√2, which gives the radius directly. Refinement by 3D quadratic interpolation [R3 §4.1]. Uses:

- Circle guides for small dots that contour fitting does not handle well;
- insertion of a region that posterization lost (§8.2).

Halftone screens (regular dots at a single scale) and MSER/MSCR will come later.

### 6.6 Done and measured in P4

Module `detect/` (`openvectorizer detect` for measurements). Wired into `vectorize` after stage C: guides are exported as **candidates**; the tracer does not read them yet. λ is everywhere the λ_MDL of §3.3 (L: extent of the primitive, σ̄: median of √v over its points), which favors the simple model.

**Order.** (1) Whole conics first: each unexplained chain piece is fitted (circle, ellipse) and, if significant, claims its points; without this, on a JPEG, tolerant growth cut circles and ellipses into chords (q50 blur 1: 1 ellipse out of 8 recovered instead of 8). (2) Segments on the remaining points. (3) Corners (removed, see §6.2). (4) Arcs on what remains (fillets excluded until the removal), then grouping of all arcs. (5) A segment lying on a found conic is absorbed ("on-guide" test with 0 parameters vs free line, 2 λ). (6) Blobs. (7) Junctions after posterization.

**Deviations from the document, imposed by measurement.**
- **Segment growth**: the next point is compared with the current line using the variance v_i **plus that of the line at its abscissa** (the hourglass κ(1/W + s²/Σws²)). Without this term, a short line extrapolated along a noisy edge stops well before its end (20 dB: endpoints at 3.1 px RMS; 0.6 px with this term and the following corrections). The ends that the final line does not explain are trimmed.
- **Canonical orientation**: on a weak, noisy edge, the normal of a chain fragment can flip with its contrast (orientation taken from a or b). Each segment is oriented by its color pair (mean contrast on a fixed axis), and the a contrario count takes the orientation of each chain piece. Without this, fragments of the same side did not merge (30 dB: endpoints at 2.9 px RMS instead of 0.54).
- **Merging**: Mahalanobis test on (θ, ρ) then the NFA gap test, without a point-by-point test of the merged line (it refused correct merges). After merging, each segment goes through the line vs arc test (Δk = 1): on a JPEG, the tolerance (σ_sys of 0.16 px) lets 15 to 20 px chords grow on circles.
- **Sharp or rounded**: observed-locus model tabulated by `calibrate` (table `corner_locus` in (φ, r/s), φ from 30° to 150°, median of 9 corners per cell, s measured on the points). The locus of a blurred sharp corner is not exactly an arc: its RMS deviation from the model (`corner_sigma`, 0.31 s at 30°, 0.08 s at 90°, 0.01 s at 150°) is added to the variance of the points in the zone, like σ_sys for a straight edge. Without it, sharp corners on crisp images were declared rounded (r ≈ 1 px): sharp/rounded correct 84% of the time instead of 100%. The zone is the set of edge points within reach of the vertex **inside the sector** of the two branches (to within 1.5 px): JPEG echoes beyond the vertex pulled the radius toward 0. An extreme sharp corner (> 150°) is not tabulated (the radius is indeterminate there).
- **Förstner**: only at pairs of nearby chain endpoints one of which already carries a primitive (the "branch too short" case); on JPEG-compressed noise, arbitrary pairs gave 1,750 false corners per MP.
- **Circles and ellipses**: as planned (Hyper, Chernov LM with analytic Jacobian, Halíř–Flusser, Eberly refinement). The runs test rejects a model only if the residual also exceeds the noise (otherwise the systematic biases of a sharp image would get it rejected everywhere). Grouping: candidates via grids of centers and endpoints (≤ 16 per arc, ≤ 10⁶ tests), fast filter (median deviation of a few points of one from the other's model ≤ max(3 px, 0.35 r)), joint fit, Δk = k₁ + k₂ − k. A circle is "whole" beyond 300° of coverage.
- **Blobs**: scales σ = 2^{k/2} on level ⌊k/2⌋ (1 or √2 pixels of the level), radius ≥ 2 px. The noise of Λ is measured on the image (1.4826 × median of |Λ|) in addition to the white model. Three tests added: isolated blob (the ring at 2r differs from the center by at least half the contrast, in all 8 directions); no edge on one side only nor along an axis (Laplacian ridges along an edge or a thin stroke); ratio tr²/det < 6.25 (ρ = 4, round blobs only: with ρ = 10, 40 false blobs on the thin strokes of a 2 MP scene); in JPEG, a blob below a quarter of the contrast of a neighboring edge = echo.
- **Topological junctions**: pixel corners where 3 or 4 labels meet, kept if there are points of at least two chains within 5 px (junctions of gradient bands have none), position by weighted intersection of the branches (segments ending or passing there), type L/T/Y/arrow/X.
- **Multi-scale**: edges exist only at level 0 (P2), so the merging of §7.2 serves for duplicates (corners, circles, blobs from two levels).

**Measurements**: §13.1. **Timing**: §14.2.

---

## 7. Stage E — The guide graph

### 7.1 Internal structure

| Field | Content |
|---|---|
| type | Segment, Corner (removed, §6.2), Junction, Arc, Circle, Ellipse, Stroke, Blob; plus the Symmetry, Repetition, Alignment relations produced in I |
| geometry | line (θ, ρ) + endpoints; circle (C, r) + extent; ellipse (C, a, b, φ) + extent; corner: vertex, branches, radius; stroke: center line + width |
| covariance | of the parameters (already multiplied by κ_c) |
| scale | detection σ (pyramid level) |
| significance | −log₁₀ NFA (detection and display only) |
| support | edge chains that support it, and boundaries it touches |

Guides are stored in an arena (`Vec` + `u32` indices) with a spatial grid. The type exported to the interface (`guide::Guide`, generated in TypeScript) remains a separate transfer object: type, key point, status, SVG path.

### 7.2 Multi-scale merging and status

Two guides of the same type are merged if the §3.4 test accepts it (Δk = number of parameters). Since two detections of the same object share some of their points, the covariance of their difference is Σ₁ + Σ₂ − 2Σ₁₂; ignoring this would make merging too easy, which is harmless for eliminating duplicates, but the cross term is computed when the supports are known. We keep the better-determined one and unite the supports. A guide that exists only at coarse scales keeps its large uncertainty: it steers the tracing without imposing a fine position.

**Status**, derived after the G–I optimization:
- **Followed**: the final tracing uses it;
- **Candidate**: significant (NFA ≤ 1) but not retained;
- **Forced**: imposed by the user;
- **Disabled**: removed from the suggestions.

### 7.3 Stability of edits

Edits are stored by type and position, as today (GUIDE_REACH, CORNER_EDIT_REACH). The new detector slightly moves key points and introduces new types. There are two migration rules:

- a search tolerance proportional to the guide's uncertainty, with a floor at the current value;
- a mapping from old types to new ones (Line → Segment, Arc → Arc or rounded Corner, etc.).

A test checks that more than 95% of the edits saved on the old pipeline still apply, across the whole benchmark and with a slightly modified setting.

**Done in P4.** The arena (`detect::arena`) holds the guides with geometry, parameters and covariance (× κ_c), scale, −log₁₀ NFA, support (point ranges) and key point. Merging uses the §3.4 test, with Σ₁₂ ≈ ½ (W_s/W₁ · Σ₂ + W_s/W₂ · Σ₁) for supports sharing a weight W_s (exact for weighted means; tested: two corners with identical supports do not merge if they differ). The export to `guide::Guide` adds the Segment, Corner, Junction and Blob types (arcs, circles and ellipses keep their types); at most 1,000 guides, the most significant ones; an arc, circle or ellipse already proposed by the legacy tracer at the same key point is not repeated. Status: Candidate, or Disabled / Forced if an edit lies within max(GUIDE_REACH, 3σ of the key point) (first migration rule); a forced guide is stored but not yet followed. **Left for P5a**: the mapping table from old types (Line → Segment, Arc → Arc or rounded Corner) and the 95% migration test on the benchmark, which only make sense once the tracer is wired to the guides.

**Done in P5a.** Mapping rule (`guide::compatible`): Line → Line, Segment or Align; Arc → Arc or Circle (and rounded Corner until its removal, §6.2); and the reverse. An edit applies to a compatible guide if its key is within GUIDE_REACH of the guide's key **or within 1 px of its path** (`guide::edit_applies`, on the guides' paths): the segmented tracer cuts lines at different places from the old one, so their midpoints move, but not their path. "Disabled" edits of line or arc type become prohibitions in the dynamic programming (a line or an arc that would pass through the key is not proposed); raster guides follow the same rule, plus the 3σ tolerance of their key. Measurement (`openvectorizer migrate`, whole benchmark, 515 cases: each guide of the legacy tracer, followed or candidate, stands in for an edit; segmented tracer at Geometry + 0.05): **99.4%** of the 303,054 edits find their guide (lines 99.8%, arcs 98.1%, alignments 98.9%, circles 99.3%, ellipses 99.0%, symmetries 99.7%, repetitions 100%): **95% target met**. The "on the path" rule is lenient in dense areas (a neighboring line within 1 px is enough). Known limitation: a disabled line is no longer proposed by the segmentation, and hence no longer drawn in gray; it is re-enabled via "Undo guide choices".

### 7.4 Relevance of the guides (display; detail triage as future work)

The guides of the Guide detection step (docs/UI.md §3.2) are listed by `Session::guide_set`
(`relevance/`): the edge chains, the base shapes of the arena (segments, arcs, circles, ellipses;
junctions are left to the tracing), the thin strokes and spots; for pixel art, the grid lines. Each
gets a relevance R in 0..1. The score of the edge chains and the base shapes answers two questions
(research/13-relevance.md §5):

- **Is the edge real?** The a contrario test of Desolneux, Moisan & Morel (2001) on each chain:
  −log₁₀ NFA = −log₁₀ N_chains − (L / 2) · log₁₀ H(μ), μ the 10th percentile of the squared
  gradient norm of the σ₀-smoothed Oklab planes (with the opacity's) along the chain, H(μ) the share
  of the image's pixels at least as strong (a histogram of 128 bins per octave on every other pixel
  of every other row), L/2 independent samples, ε = 1. A chain with NFA ≥ 1 has R = 0; a base shape
  passed its own test at its detection.
- **Is it a main line or a detail?** The weighted geometric mean (weights 2, 1, 2, 0.5, 1) of five
  factors in 0..1, each relative to the image's own distributions:
  - **length**: L_g / (L_g + L*), L_g the length of the chain's continuation group (ends within
    4 px, tangents within 35°, contrasts within ×2, nearest compatible end, union-find in a fixed
    order; doubled when the group closes; a base shape's own length), L* the image's second
    head/tail break of its chain lengths (Jiang 2013);
  - **contrast**: c / (c + c̃), c the mean visible step √(ΔE² + Δα²) (Oklab and opacity: a shape on
    a transparent background has only the latter), c̃ the image's median chain contrast, at least
    two JNDs (0.04);
  - **persistence**: the share of the points found again on the ¼ level, at least 0.05;
  - **texture**: 1 / (1 + (ρ / 1.5)²), ρ the visible steps of the other chains' points in a square
    of about 8 px around each point (a summed-area table on 2 px cells, scaled to the disc's area,
    its own chain's points within 24 along it removed), over 2 · 8 px · its own contrast, averaged
    over the chain (Grigorescu et al. 2003 with strengths);
  - **sharpness**: 1 / (1 + s), s = max(0, σ_b − q₂₅) / max(0.5 px, q₇₅ − q₂₅) on the quartiles of the
    chains' median measured blurs; 1 unless at least 15 % of the chains (and 20) have a measured blur
    whose interquartile range is at least 0.5 px, and 1 for a chain with no measured blur.

**The ¼ level.** The raster stage halves L, a, b (and the opacity of a transparent image) twice
(§5.1's halving kernel; the blob detector reads the same halvings of L instead of making its own:
same bits). On the ¼ planes, the color structure tensor (central differences, Di Zenzo), the
non-maximum suppression of λ+ along the normal (nearest of 8 directions) and the perceptual floor
δ_min on the step √λ+ · √(2π) s (s the level's blur with the central difference's) give at most one
edge per coarse pixel with its normal and step. A fine point persists when a coarse edge lies within
one coarse pixel plus 1 px, its normal within 20° and its step at least half the point's: a speck
that survives only as a smudge has dissolved. The cues are computed once per session, while the
smoothed planes are alive; it keeps per chain eight numbers, per point its persistence and surround.
Cost (2 MP scenes, `perf`): the ¼ level 13 ms and the cues 7–13 ms, the edge stage 69 → 89 ms on
the sharp scene while stage D gains 6–9 ms from the shared halvings (edges + stage D +6 to +9 %).

**The guard of the graphics** (for the tracing classes of research/13 §6): a chain is never in the
lowest class when its group is longer than 0.05 · D or its contrast above 2 c̃, and an image with
fewer than 300 edge chains has no lowest class (`GuideItem.guarded`, `GuideSet.sparse`).

Thin strokes and spots keep the first score until a study of their own: the weighted geometric mean
(weights 0.4, 0.15, 0.15, 0.15, 0.15) of **scale** min(1, L / (0.15 · D)), **contrast** c / (c + 0.05)
(1 for spots), **significance** min(1, −log₁₀ NFA / 10) (1 without a test), **persistence**
E / (E + 8 px) (E the extent: L for an open line, L/π for a closed contour) and **isolation**
1 / (1 + n / 4), n the guides of the same script within 0.1 · D at most twice as long.

The protocol that set and checks the constants is kept as `openvectorizer relevance` (recall,
precision and ranking against the graphics' clean renderings, the clean photos' chains and the
subject-over-texture scenes of `synth::texture`), to be run again whenever the edge chains change.

All are computed from the engine's own data with its deterministic maths, identical natively and in WASM.
The automatic minimum relevance shown is per script (edges and shapes 0.35, strokes and spots 0.30,
grid 0); at most 1,500 guides per script are listed, the most relevant first. **Display only**: the
tracing receives the same guides. Measured: giving the repair and the tracing only the relevant base
shapes and spots (`--experiment relevant_guides=true`, measured with the first score) changes 107
cases of 515, mean ΔE 0.7894 → 0.7892, p95 2.556 → 2.555, nodes −0.16 %, none worse by more than
10 %: not adopted.

**Future work: detail triage.** Use the relevance to decide which details the tracing keeps and which
it simplifies: a boundary that follows a relevant guide keeps its geometry, a boundary on texture
alone may be simplified or merged; the Simple tab's Detail would move the minimum relevance with the
palette. Each step to be measured on the benchmark and the round-trip corpus before adoption. Phase
B1 (no change to the output): the perceptual grounds (`research/10-perception.md`), the triage
metrics (§20.4) and the diagnosis with the plan of phases B2–B6
(`research/11-detail-triage-diagnosis.md`).

### 7.5 Salient zones and smooth areas (display)

Two perceptual analyses of the image, in `perception.rs`, shown in Expert › Raster › Zones and, one
at a time, under the guides of the Overview (`LayerKind::Salient`, `LayerKind::Smooth`). Nothing in
the vectorization reads them. They are the very functions the benchmark scores its outputs with
(§20.4): `crates/eval` calls them on its own Oklab conversion, so its metrics did not change by a
bit when they moved into the engine.

- **Salient zones**: the center–surround pop-out of §20.4 (each pixel, smoothed 3×3, against the
  mean of square surrounds of 1/64 to 1/4 of the shorter side: at least 4 JNDs and twice the
  surround's spread), 8-connected over similar colors, at least 9 px; zones with 5 similar ones
  within twice the largest surround are texture elements, set aside. Each zone's priority is its
  contrast with its surround; the zones are grouped into hue families (leader clustering by
  decreasing contrast, within the similar-color zones' tolerance of 20°; under chroma 0.04,
  neutral). Report: zones, texture elements, the share of the image, the contrast spread.
- **Smooth areas**: the pixels where the 3×3-smoothed image spreads less than one JND within 3 px
  (the smoothness test of the seams), 4-connected, at least 0.2 % of the image and 64 px. Each area
  has a slope (the mean of the central-difference gradient, ΔE per px) and a span, that of the
  uniform ramp of the same variance, √(12 σ²); it is a **gradient** at a span of 3 JNDs or more
  (a posterization of it would show bands), else flat. Report: gradients and flat areas, their
  shares, the slope and span spreads.

Both use the engine's deterministic maths; the colorfulness (§20.4) and the texture test use a
correctly rounded `hypot` (`num::math::hypot_corrected`, the corrected algorithm of Borges 2021),
which gives the same bits as the platform's correctly rounded `hypot` the benchmark was measured
with. Unit tests: a ramp is one gradient, an edge splits areas, a checker has none, a vivid spot is
salient with its hue; on the synthetic scenes 08–10 every spot is a salient zone and the backgrounds
are gradients (`crates/eval`).

---

## 8. Stage F — Topology

### 8.1 Posterization (existing)

Unchanged: adjustable bilateral denoising, Oklab k-means palette, labels, components, inter-pixel edge cycles, splitting at junctions into **shared boundaries**. Each boundary between two regions is a single object, used by both contours; this is what rules out geometric holes and overlaps. The fixed area filter is complemented by merging regions below the tolerance (§3.5).

**Thin-structure guard** (experiment `stroke_guard`, off; research 15 §7 item 4, §9). The pixels within 1 px of the center points of the significant thin strokes (§5.7: NFA ≤ 1, median width ≤ 3 px) form the guard, read by the palette (the strokes are found before it in the chain). A region holding a guarded pixel is spared by the minimum area down to the minimum area of the default Detail (4.5 px), and, where Detail merges colors more than at the default (merge part under its default value), a guarded pixel whose group's lightness differs from its own by more than 0.05 takes the group nearest to its color when that group lies on the stroke's side. From the default Detail up it changes nothing; at the light end it keeps the rigging of the sailboats (recall of the significant rigging points in the SVG at Detail 0.2: 0.52 → 0.70), for +5.5 % nodes on the benchmark at Detail 0.2 (ΔE −0.016): not adopted (research 15 §9.4).
Under `relevance_trace`, `stroke_hatching` gives the edge chains that run along the guard (half their points on it) full relevance (§9.5); measured, it recovers 0.007 of the 0.17 ΔE the engravings lose under `relevance_trace` (research 15 §9.5).

### 8.2 Guide-driven topology repair (F′)

Posterization sometimes fragments a thin stroke, loses a small dot, merges two shapes 1 px apart or fills in the counter of a letter. No geometric guide can correct this after the fact. We therefore add, between F and G, four operations proposed by the guides:

| Guide | Operation |
|---|---|
| Stroke (Steger) with no matching thin region | create or reconnect the region along the center line, at the measured width |
| Significant edge chain crossing a region | cut the region along the chain |
| Blob with no region | insert a circular region |
| Region fragmented along a single ridge | merge the fragments |
| Blending region: thin band (width < 2σ_b + 1 px) along a real edge, with a color intermediate between its two neighbors | merge it into its neighbors (JPEG echoes, anti-aliasing taken for a color), whatever the Scale setting, unless it carries a Stroke guide or is bordered by two parallel significant edges (a genuine thin rule, e.g. a 1 px gray separator between white and black) |

An operation is accepted if it reduces the color difference between the label map and the source (mean ΔE over the band concerned) by at least ΔE_min. This criterion does not depend on any G–J slider, which allows F′ to stay in the cache (§14.6).

Each operation is stored as a **reversible overlay** attached to its guide. Overlays do not commute: they are applied in a fixed order (by type, then by guide identifier) on a copy of the label map, and replayed in that order when one of them is removed. Disabling a guide removes its overlay, without recomputing posterization. In the first version, regions and boundaries are then rebuilt globally from the modified map; local rebuilding is a later optimization.

**Color of a created region**: the palette entry closest to the color measured on its pixels, if the difference is below ΔE_min; otherwise a derived entry, added to the palette and marked as such in the interface.

**Done in P6b** (module `repair`, between the palette and the junctions in `Session::new`; variant `--experiment repair=false` to measure without it). Steger strokes (§5.7) are now computed for Logo and Illustration (not for pixel art, which has no repair). Since research 14 (§8 item 2) they are a Shapes analysis of their own, switched by `detection.strokes` only: turning the repair off (a later stage) no longer removes them.

- **Color criterion**: not the difference between the label map and the source, but the difference of what the tracer will draw. The tracer places boundaries from coverage (§9.1), so a pixel half-covered by a stroke will be rendered as the blend of the two colors, not as one of them. For each changed pixel, gain = ΔE(source, current color) − ΔE(source, blend α·ink + (1 − α)·current color), α being the pixel's coverage by the model (stroke of measured width, disc of measured radius), blended in gamma sRGB like anti-aliasing; the operation is accepted if the mean gain reaches ΔE_min = 0.02. The label-map criterion rejected almost all joins (a 50% gray pixel is as far from the ink as from the paper).
- **Strokes** (Stroke guide, new "Thin stroke" guide type in the interface, followed as long as its overlay is applied): along the center line, the 4-connected path of crossed pixels (at quarter-pixel steps; a diagonal step receives the corner pixel closest to the line) and pixels whose center lies within the measured width. Two modes: **reconnect**, filling the gaps between two pixels of the stroke's color along the line, gap by gap; **create** the whole stroke when a single color occupies at least 3/4 of the center line (stroke lost or reduced to a few dots), with the palette entry that maximizes the gain. The larger gain wins. The ink width of a pale stroke is its measured width × (measured lightness contrast / lightness difference between ink and background). Strokes wider than 3 px (median) are excluded: their pixels are flat. Extending a stroke beyond its endpoints (first attempt) cost the repetitions of the stars on the US flag (186 → 240 nodes): only interior gaps are filled.
- **Blobs** (Blob guide from the arena, marked followed when its overlay is applied): disc of measured radius, inserted if the disc's pixels only have the color of the ring around it, with the palette entry of best gain. The detector does not see dots smaller than 3 px (smallest scale σ = 1): only 27 insertions across the whole benchmark.
- **Blending regions**: any thin component (every pixel touches another component: at most 2 px wide), of at most 4,096 pixels, bordered by at least two colors; each pixel goes to the color whose blend with another neighbor (within a 2 px radius) best explains the source, or to the neighbor alone; accepted if the mean gain (own color vs blend) reaches ΔE_min. A genuine thin rule (1 px gray between white and black) has exactly its own color: zero gain, it stays (tested). **Thin neighbors are not targets**: without this rule, the bands of a gradient merge with each other (ring of the Great Seal of the United States: ΔE +0.07 to +0.11); with it, mean ΔE 0.8063 instead of 0.8053, but no more losses on gradients. Three passes, for the successive rings of a blurred edge. These overlays are attached to no guide (always applied). The document's criterion (width < 2σ_b + 1, two parallel edges) is not used: the color criterion protects the thin rule and the thin-neighbor rule protects gradients.
- **Not done**: cutting a region along an edge chain; merging the fragments of a single ridge as a separate operation (tried: islands of another hue on the center line, reattached if the loss stays below ΔE_min; none passes, removed; stroke reconnection already joins fragments of the same color); derived palette entries (the color of a created region is always an existing entry); strokes drawn by the opacity of a transparent image (tried on the composite over white: neutral on the benchmark, reduced Einstein signature +0.08; removed).
- **Overlays**: ordered list (strokes, blobs, blends) of pixels and new labels, on the pre-repair map kept in `Session`. Disabling a Stroke or Blob guide replays the other overlays on a copy of that map and rebuilds the topology (globally) in `Session::trace`; test: same SVG as a fresh computation with the guide disabled.
- **Small regions** (§3.5 point 3), in G–J: components whose thickness 2 × area / perimeter is at most the τ_perc of their **main neighbor** (the one with the longest shared boundary; the τ of the region itself, tiny, would never merge anything), merged into it, on a copy of the map, then the topology is rebuilt. Protected distinct objects: a region inside a single other one, a region carrying a Stroke point or the center of a Blob. Candidates (thickness ≤ 4 px) are listed once in `Session`. Minimal effect at the default setting (452 pixels across the benchmark): τ_perc ≤ 0.5 px for a 500 px shape at Scale 0.3, and 1 px bands are already handled as blending regions.

**Measurements** (`openvectorizer eval`, 515 cases; worst = images degraded by more than 10% relative to the legacy tracer).

| Variant | mean ΔE | p95 | nodes | size | worst |
|---|---|---|---|---|---|
| Legacy tracer | 0.9271 | 2.935 | 1,448,555 | 32.30 MB | — |
| P6a (without F′, `repair=false`) | 0.8267 | 2.697 | 1,584,003 | 33.35 MB | 12 |
| strokes only (interior gaps) | 0.8259 | 2.694 | 1,573,525 | 33.09 MB | 12 |
| + blending regions, one pass | 0.8073 | 2.603 | 1,159,232 | 25.48 MB | 10 |
| + blends toward thin neighbors too | 0.8053 | 2.587 | 1,156,696 | 25.58 MB | 10 |
| **P6b (default: + stroke creation, three passes, small regions)** | **0.8057** | **2.598** | **1,153,673** | **25.47 MB** | **10** |

- **What wins**: blending regions (JPEG echoes, blur rings, anti-aliasing taken for a color): −2.2% ΔE, −26% nodes, −23% size. Strokes contribute little to the benchmark (mostly engravings and photos: Dürer's rhinoceros 7.74 → 7.35, Hokusai 5.79 → 5.48), but they are what serves the F′ targets.
- **Nodes: 1,153,673, −27.2% relative to P6a and −20.4% relative to the legacy tracer** (the P5b and P6a target finally reached); **SVG size 25.47 MB, −23.7% and −21.1%**.
- **Degraded images** (relative to the legacy tracer): 10 instead of 12. Out: the downscaled synthetic thin strokes and the IBM logo in JPEG q35. Remaining: the downscaled Washington signature (strokes drawn by opacity, not repaired), the small 48 px synthetic icon (three variants) and the Phosphor camera (two), which F′ does not touch, and four flags with a difference under 0.03 (downscaled Swiss and Canadian, Canadian, South African). Relative to P6a, only one image degrades by more than 10% (flag of Nepal in JPEG q35, 0.216 → 0.237); the worst absolute differences are the Great Seal of the United States (+0.04 to +0.05, gradient bands) and the NASA logo in JPEG q35 (+0.04).

**F′ targets** (`openvectorizer detect`, 12 scenes of 256 px: six straight strokes of 0.75, 1, 1.5, 2, 3, 4 px and five dots of 2, 3, 4, 6, 8 px diameter; an object is correct if it is drawn by a single region, over its whole length, touching no other object; width between the two flanks at the middle of the stroke, diameter from the area).

| Condition | F′ | strokes | dots | rate | width RMS | diameter RMS |
|---|---|---|---|---|---|---|
| sharp | without | 50/72 | 48/60 | 74.2% | 0.066 px | 0.32 px |
| sharp | **with** | 57/72 | 48/60 | **79.5%** | 0.104 px | 0.32 px |
| JPEG q50, blur 1 | without | 18/72 | 23/60 | 31.1% | 2.20 px | 1.14 px |
| JPEG q50, blur 1 | **with** | 27/72 | 46/60 | **55.3%** | 1.89 px | 0.87 px |

- **Sharp: 79.5% (target 100%), not met.** Strokes of 1.5 to 4 px and dots of 3 to 8 px are all correct; 0.75 px strokes go from 0 to 5 out of 12 and 1 px strokes from 2 to 4 out of 12 (the rest: cut where the Steger stroke breaks off, or drawn in two hues); 2 px dots are still lost (removed along with components smaller than 4 pixels and below the blob detector's scale). Width 0.104 px RMS (target 0.2: met).
- **JPEG q50 + blur 1: 55.3% (target 95%), not met**, versus 31.1% without F′. 0.75 px strokes 12/12 (a single light hue over the whole length), 1 px 6/12, 1.5 px 0/12, 2 to 4 px 3/12; 2 px dots 12/12 (the blur enlarges them), 3 to 8 px 6 to 10 out of 12. Thick strokes and dots are posterized into two or three ink hues (core, rings, darker islands) that are not blends in the sense of the criterion. Width 1.9 px RMS (target 0.4) for the same reason. Text not measured (no font rendering in the generator).

**Battery (§13.2)**: "small neighboring element" (dot of a 5 px "i" 2 px from a large disc, sharp then blurred and noisy, Scale 0 to 1): **passed**, a single region, area 18.7 and 16.3 px² for 19.6; "thin shapes", 1 px gray rule between white and black kept and gray band of a blurred edge merged: **passed**; 0.75 px stroke lost by posterization: drawn in one piece over 125 px for a length of 122 px (rounded ends included), removed when its guide is disabled.

**Timing** (native, single thread, best of three; noisy machine): G–J re-run median 17 ms, p95 92 ms (P6a 21 and 104 ms: fewer regions to trace); with the memo, after a Geometry change, 14 and 70 ms. **Engravings: Alice 0.94 s (P6a 1.12 s), Dürer's rhinoceros 0.84 s (0.86 s): the 300 ms target is still not met.** The cached stages get longer: Steger strokes in stage C, and repair (2.8 s across the whole benchmark, of which 1.2 s for photos, mostly components and the blending-region color criterion). A re-run that merges small regions or changes an overlay rebuilds the topology (association included), like a first tracing.

### 8.3 Seams

Light or dark fringes between two shapes that share exactly the same boundary come from rendering: each shape is anti-aliased separately, then composited, so the edge pixel is only about 75% covered. Emitting the boundary only once **is not enough**. We therefore keep an explicit anti-seam strategy:

- by default, the current gap-filling stroke (`fillGaps`);
- or stacked mode, where the lower shape extends beneath the upper one.

A measurement checks it (§13.2). The SVG is rendered at 1× and 4× by the coverage rasterizer of `core` (§14.1), reproducing browsers' shape-by-shape compositing, and also by a browser in the e2e tests. We compare the color difference along shared boundaries with that measured inside the neighboring regions, on the source upscaled the same way. A seam is a localized excess of difference on the boundary.

**Done in P3** (`synth::svg`, `openvectorizer seams`). To separate the seam from geometric error, the reference is not the source but **the same tracing without seams**: the output in cut mode, whose paths tile the plane, where each pixel takes the colors of the paths in proportion to the area they cover (exact). The "browser" rendering composites the actual output shape by shape (source-over in gamma sRGB, gap-filling stroke included, approximated by rectangles and discs). The Oklab difference is measured on pixels partially covered by at least two paths. On the two battery scenes (adjacent dark shapes; blue and gray with a fringe), mean difference / p95:

| Scene | Scale | With gap-filling stroke | Without |
|---|---|---|---|
| Adjacent dark shapes | 1× | 0.011 / 0.041 | 0.074 / 0.203 |
| | 4× | 0.004 / 0.000 | 0.067 / 0.204 |
| Blue and gray with fringe | 1× | 0.017 / 0.026 | 0.086 / 0.150 |
| | 4× | 0.001 / 0.000 | 0.087 / 0.149 |

The gap-filling stroke **is sufficient** in the sense of the criterion (mean < ΔE_min = 0.02 at both scales); at 1×, the p95 still exceeds ΔE_min on the dark shapes (junction pixels, where three shapes meet). It is kept as is.

---

## 9. Boundary ↔ edge association (F″)

This is the heart of the hybrid: topology comes from posterization, geometry from raster edges.

### 9.1 Fallback points

For each boundary (regions A | B), the coverage-based position measured between the two hues is computed as today. It is used wherever no edge is matched. These points are smoothed by Taubin's λ|μ operator (λ = 0.33, μ = −0.34, without shrinkage), piece by piece and without crossing corners [R4 §3.1]. Their variance and their κ_c are tabulated by simulation (§3.2).

### 9.2 Matching

An edge point q is matched to boundary A | B if three conditions hold:

1. its distance to the boundary is less than 2σ_loc + σ_b + 3√var_n(q);
2. its normal is compatible with the boundary's: difference less than 3 orientation standard deviations, and the same A → B direction. The orientation variance of a point is ≈ σ_g²/E² (in whitened units); that of the boundary comes from its local fit, κ_c/Σ w t²;
3. its contrast Δ(q) is compatible with the **local color difference** measured on either side of the boundary, at that location: mean of the source pixels in a 2–3 px band on side A and on side B. The mean palette colors are not used: on a logo filled with a gradient, they are far from the local colors, and the true contour would be wrongly downgraded. Compatibility is judged by a Mahalanobis test between Δ(q) and c_B,local − c_A,local, with the noise covariances, at the 99% χ²₃ threshold (11.34).

Matching is done by monotone dynamic programming along the boundary, within a band (width set by condition 1), to avoid crossings.

**Done in P3** (module `assoc`). Each crack of the boundary (an inter-pixel edge, with its coverage point) looks for its candidates among the edge points within 0.75 px along the boundary; the boundary direction is the chord over ±3 coverage points (orientation standard deviation 0.12 rad, plus 1/E² for the point). Contrast is judged with a widened covariance: noise of the two local means, plus (Δ/E)², 12% of the contrast and the perceptual floor, without which the test would be absurdly strict on a sharp image. Three additions, imposed by measurements on the corpus:

- **Thin regions** (≤ 2 px across): this may be a stroke or a **blending band** (anti-aliasing or blur turned into a palette color, §8.2). The local color on that side then has two possible values, the region itself or the region beyond; one of the two must pass the test. And the flank contrast of such a thin stroke is attenuated (measured: 58% at 1 px, 76% at 1.5 px, 88% at 2 px, §5.7): the expected difference is scaled to a·(c_B − c_A), a ∈ [0.5, 1]. Without this, every other side of an emoji's eyes and of the dark rules of a coat of arms was classified as a posterization edge.
- **Transparency**: the edge of a transparent region is never a gradient band; any point that passes the distance and normal tests explains it (direction is checked only if the point carries an opacity jump). Between two regions of different opacity (the semi-transparent fringe of a blurred shape), a point with an opacity jump in the right direction is enough: the colors say nothing.
- The dynamic programming does not search for a circular optimum on loops: no measurable effect.

### 9.3 Status of sub-pieces

The boundary is split into **sub-pieces** of homogeneous status:

- **real edge**: a run of matched points;
- **posterization edge**: the rest, typically the limit between two bands of a gradient.

Sub-pieces shorter than 2σ_loc + σ_b are absorbed by their neighbors.

A posterization edge receives **no geometric model**: the segmentation proposes only Béziers there, and its variance is that of coverage, widened. This is the principled version of the old SOFT_EDGE threshold, and the answer to hallucinations on gradients. Rendering the gradients themselves (`linearGradient`, `radialGradient`) is a later step on the roadmap.

**Done in P3.** **Unknown** status for an unmatched crack where the detector is blind: within 3σ₀ of the frame (edges there are measured on the mirrored image: rotated normals, missing points) and along a region at most 3 px thick (the tapering tip of a shape loses its points up to there). It takes the status of its known neighbors (real edge if one of them is); a boundary with no known crack at all has no edge evidence and stays a posterization edge. Short sub-pieces are absorbed up to 2 (2σ_loc + σ_b), not 1: near a junction, a corner or a crossing, the detector is blind over roughly its window, on each side.

In the current fitter (pending P5), a posterization-edge sub-piece is traced without lines, arcs or fillets; a smooth break (common tangent) separates two sub-pieces of different status. Whole-shape geometry (circles, ellipses, symmetries, repetitions, contour regularization) requires a boundary that is mostly real edge. The old criterion (ratio of the Scharr gradient to the palette contrast, SOFT_EDGE) is removed.

Measurements (515-case benchmark): 88% of boundary length classified as real edge on the sharp renders, 93 to 95% on the degraded variants (the rest: gradients, photos, hatched engravings). "Gradients" battery (gradient background + solid shapes; rectangle and circle filled with gradients), sharp then blurred and noisy: none of the 414 to 628 band cracks per image classified as real edge, 98.5 to 99.3% of the contours as real edge, no guide followed outside the contours. Mean ΔE 0.9271 versus 0.9278, p95 2.935 versus 2.936.

### 9.4 Position and attached guides

On a real edge, the boundary's points are the matched edge points, with their variance. Guides whose support touches the boundary are attached to it, with their span (start and end abscissae along the boundary).

**Measured in P3, not retained for now.** Replacing, on real edges, the coverage point with the intersection of the matched edge with the crack's axis, in the current fitter: ΔE 0.9261 but p95 2.964 (versus 2.936) and 62 images degraded by more than 10% (JPEG +4%, blur −6%). Only where coverage is not measurable: ΔE 0.9101, p95 2.887, but 14 images beyond 10%; also excluding JPEG and thin regions: ΔE 0.9068 (−2.3%), p95 2.866, still 10 images beyond 10% (tips, transparent edges of small icons; the IBM logo goes from 0.73 to 0.08). Coverage points therefore remain the position in P3; only the status is used. The question returns in P5a, where each point will have its variance in the §3 criterion.

**Measured in P5a, with each point's variance in the criterion** (segmented tracer of §10.6, 515-case benchmark): coverage points everywhere, ΔE 0.8813; matched edge point wherever there is one, 0.8743; edge point **only where coverage is not measurable** (transparency, third color), 0.8684: **retained**. The edge point there carries its variance v = var_n + σ_sys² (+ 0.05² for palette color mismatch); a measured coverage point takes min(variance of the matched edge point, 0.01) + 0.05²; an unmeasurable coverage point with no matched edge, 1/12 (uniform error over a pixel); a frame point, 0.02². The 0.01 cap is necessary: on the flanks of a 1.5 px stroke, edge points have a variance of 0.78 px², which removed all weight from exact coverage points. The guides attached to a boundary are those whose point deviation stays below τ_perc + 3σ + 0.5 px, over at least 6 consecutive points (§10.6).

### 9.5 Relevance classes (experiment `relevance_trace`, research 13 §6)

Each real-edge sub-piece takes the mean relevance R (§7.4) of the chains of its matched edge points (one crack ≈ one pixel: the length-weighted mean); a sub-piece with no matched point (the frame, a stretch absorbed next to a junction) keeps the tracing as it is. An image with fewer than 300 chains (a drawing, §7.4) is traced as it is: no class at all. With R_min the minimum relevance and the detail limit a share of it (`trace/classes.rs`):

- **kept** (R ≥ R_min): traced as before;
- **simplified** (between the detail limit and R_min), and **detail** pieces protected by the guard of the graphics (a group longer than 0.05 D or a contrast above 2 c̃ on half of the matched points): a boundary with **no kept piece** is *loose*: its tolerance and perception scale are multiplied by the loosening factor, it is offered no raster guide, and its corners stay sharp only where they turn more than 1.5 × the Smoothness angle. Whole shapes, repeats and symmetries stay (measured: removing them adds nodes, `<use>` copies of texture specks are the cheapest drawing);
- **detail** (under the limit): the points become posterization points (Béziers only, §9.3); a boundary that becomes mostly posterization gets no whole-shape geometry.

A region whose every real-edge piece is detail (at least one), off the frame, of area at most `relevance_merge` × the smallest shape, merges with its neighbor of the closest palette color, then the topology is built again (`Topology::detail_merges`). It stays when it holds a thin-stroke center point (the rigging of a boat, a hatching line) or when its color stands out from that neighbor by the salient contrast of `perception.rs` (4 JND): the per-pixel salient zones themselves cost about 160 bytes per pixel, too much for a tracing. A region that receives a merge does not merge itself. The merge is a tracing step (it reads the association F″), not one of the Regions tab.

Measurements: docs/research/13-relevance.md §7.2.

---

## 10. Stages G and H — Segmentation and fitting of boundaries

### 10.1 Dynamic programming

For each boundary, E (§3.3) is minimized by dynamic programming: F[j] = min_{i<j, m} F[i] + cost(i, j, m), with back-pointers [R4 §1.2].

**Nodes**: only the candidate breaks, not every point:
- corners and junctions (D, F), curvature extrema, guide endpoints, status changes (§9.3);
- and, on a long smooth portion without candidates, one node every 16 points, so that Béziers can join there.

The staircase steps of a digital line are never candidates: the maximal-segment criterion of Lachaud et al. eliminates them [R4 §3.2]. A boundary of N points thus has N_c ≈ N/5 to N/16 nodes.

**Allowed spans**: at most k = 8 intervals between nodes, and a window of W = 200 to 400 points. Closed boundaries are opened at the most reliable corner, with at most 2 starting points.

**Model costs over a span**, all in the same form J ≈ Σ w_i f_i² / (Σ w_i |∇f_i|² / Σ w_i) (weighted sum of squared distances, not a mean):
- line: λmin of the weighted scatter matrix;
- the "least-squares parameters" of a circle or an ellipse are those of the algebraic fits of Pratt and Taubin: this is slightly pessimistic on short arcs, but applied the same way to all models;
- circle: algebraic residual under Pratt's normalization (B² + C² − 4AD = 1), equal to the geometric residual to first order;
- ellipse: Taubin residual, **only** on spans that turn by at least 120° or that carry an ellipse guide;
- Bézier: within the dynamic programming, a single linear fit with imposed tangents (Schneider's 2×2 system, no Newton iteration). The tangents at nodes come from the adjacent guide if there is one, otherwise from the λ-MST estimator computed once per node. Full Schneider and SDM run only on the retained spans.

Line, circle and ellipse are computed in O(1) from prefix sums of moments, with two numerical precautions:
- coordinates normalized by the boundary's bounding box;
- prefix sums **in blocks** of 64 to 256 points, each with its own local origin, combined via moment translation formulas (Pébay). Raw fourth-order moments would lose 6 to 10 significant digits on short spans, precisely those where the dynamic programming decides.

A test compares the prefix-based cost with the direct cost on a span far from the origin.

**Dead zone** (§3.5): it must weigh on **all** model decisions, not only on failing spans. It has no O(1) form. We proceed in two steps:
1. **Fast ranking** in O(1) of all models of each span, with an approximate cost in which the variance is inflated, v_i + (τ_perc/3)². This cost is used only for ranking.
2. **Exact dead-zone cost** for the **two best models** of each span according to this ranking. It is evaluated at the ordinary least-squares parameters, in one pass over the span's points (O(n_span)). It is also evaluated for any line, circle or "on-guide" model whose maximum deviation stays below τ_max, even if poorly ranked. The "on-guide" model always goes through this exact cost: its dead-zone loss is not linear, so its prefix sums are used only for the fast ranking.

The dynamic-programming minimum is computed on these exact costs. Cost: 10⁴ nodes × 8 spans × 2 models × ~64 points × ~10 operations ≈ 0.1 G (§14.2).

**Bridging** (§3.5, point 2): on spans where the best simple model narrowly fails (maximum deviation above τ_max over at most two short runs), an iteratively reweighted least-squares refit with the truncated loss, in at most 3 iterations and with the η term of §3.5, provides the final cost.

**Pruning (PELT)**: i is removed from the candidates if F[i] + cost(i, j) ≥ F[j], where cost(i, j) **excludes** the penalties (λc, λπ, λ_b). This rule is valid only if cost(i, k) ≥ cost(i, j) + cost(j, k), which assumes κ_c is constant along the boundary. That does not hold with infeasible spans, bridging, or the dead-zone cost evaluated at fixed parameters. Pruning is therefore disabled as soon as τ_perc > 0 or bridging is possible, and the bounds above suffice.

**Budget in work units**: each boundary has a budget counted in cost evaluations, proportional to its length. If it is exhausted, the boundary is traced with Béziers only, and the case is counted in the statistics. The budget is not measured in time: the result must not depend on the machine's speed.

### 10.2 The "on-guide" model

This is the fix for the "ellipse guides not followed" defect. Each guide attached to a boundary (circle, ellipse, line, arc) proposes over its span a model whose **parameters are those of the guide**.

**Out-of-span parameters.** For each boundary piece lying within the guide's span, the parameters are refitted **without that piece's points** (once per piece, not per dynamic-programming span). If the points outside the piece represent less than half of the guide's support, the guide is not proposed on that piece: the free model takes over, at its full cost. This half threshold is a convention that saves computation; it is the Occam term below that, in principle, penalizes weak support. A guide supported elsewhere is a genuine prediction.

**Cost.** The guide's uncertainty is an error **common** to all points of the span. The cost combines the deviations and an Occam term:

  J_g = r̃ᵀ (κ_c V + A Σ_g Aᵀ)⁻¹ r̃ + min( λ · c(m), ln det(I + Σ_g Aᵀ (κ_c V)⁻¹ A) )

- r̃: deviations passed through the dead zone of §3.5, the same loss as for free models;
- V = diag(v_i);
- A = ∂d/∂p: Jacobian of the deviations with respect to the guide's parameters;
- Σ_g: covariance of the out-of-span parameters.

The Occam term is 0 when the guide is perfectly known, and tends to the free model's price λ·c(m) as its uncertainty grows. A vague guide therefore never becomes a free model at no cost. The computation uses the Woodbury formula in O(c³), from prefix sums of Aᵀ V⁻¹ A and Aᵀ V⁻¹ r along the piece.

This model has neither a simplicity prior nor an extent limit. A circle cut into three 40° arcs by other shapes is thus proposed on each of the three pieces, each predicted by the other two. Its parameters are then **shared** in stage H (§10.5). A guide forced by the user makes this model mandatory over its span; a disabled guide no longer proposes it.

### 10.3 Corner or smooth junction

At each retained break, the §3.4 test decides, with Δk = 1 between "shared point and tangent" (G1) and "shared point only" (corner). There is also a perceptual filter, acknowledged as such: a turn of less than 3 orientation standard deviations is always smooth. Corners detected on the raster impose the break. Their type (§6.3) and user edits take precedence.

### 10.4 Béziers

We start from Schneider (Graphics Gems, free license) [R4 §2.1]:
- endpoint tangents given by the neighboring primitive or the guide; failing that, by the λ-MST estimator;
- chord-length parametrization;
- 2×2 system for the handle lengths, which are constrained to be positive;
- Newton reparametrization.

**Refinement by squared-distance minimization** (SDM, Wang-Pottmann-Liu 2006): quasi-Newton convergence, more robust than point-by-point projection. Readable references to port: `curve-fit-nd` (Blender, BSD-3) and `kurbo::fit` (MIT/Apache).

### 10.5 Joint fitting (H)

Each boundary is refitted in one block by a generic Levenberg-Marquardt (`num::lm`):
- scaled parameters (px, rad, radius);
- Nielsen damping;
- fixed maximum number of iterations;
- deterministic stopping criteria.

**Constraints eliminated by parametrization** (the most robust approach):
- Bézier–line: P1 = J + β·u, with J on the line;
- Bézier–Bézier G1: P2^A = J − β_A·d(φ), P1^B = J + β_B·d(φ).

**Remaining constraints**, such as line–circle tangency in the signed form s(n·C − ρ) − r = 0, where s is fixed by the side of the line on which the circle lies. They are handled by Schur complement: A = JᵀJ + μI is symmetric positive definite and banded for an open boundary, so we do a banded Cholesky factorisation of A, then solve the small dense system (C A⁻¹ Cᵀ) ν = c − C A⁻¹ Jᵀr, and finally δ = −A⁻¹(Jᵀr + Cᵀν). The full KKT matrix is indefinite: a direct Cholesky factorisation would fail on it. For a closed boundary, the wrap-around block is handled by the Woodbury formula.

**Guides shared between boundaries**: they couple the boundaries that use them. We solve per **connected component** of the "boundary — shared guide" graph. Each boundary keeps its banded matrix, and the Schur complement covers only the shared parameters: a small dense system. A component is capped at 50 boundaries and 200 shared parameters; beyond that, we alternate a fixed number of times between "shared parameters frozen, boundaries fitted" and "boundaries frozen, shared parameters fitted".

**Junctions**: junction points between three or more regions stay fixed during H. Those that exist from posterization onward were placed in D by intersecting the branches. Those that appear later (F′ repair, small-region merging) start from the inter-pixel edge vertex, are placed once by intersecting the primitives fitted in G, then frozen.

**No second segmentation**: G is not re-run after H. If a shared guide moves by more than τ_max during H, the affected spans are flagged in the statistics; this case serves as a test.

Curvature continuity (G2) is not targeted in the first version.

### 10.6 Done and measured in P5a

Module `trace/` (`criterion`, `moments`, `attach`, `segment`), selected by `Experimental::tracer` (internal setting, not in the interface, `--experiment tracer=legacy|segmented` on the command line). The **segmented tracer becomes the default tracer** for Logo and Illustration; the old fitter remains measurable (`tracer=legacy`) until its removal in P8.

**What is done.**
- §3 criterion: per-point variance (§9.4), κ_c of the coverage-point smoothing (three passes of [1 2 1]/4, a 7-tap binomial kernel: ρ_k = C(12, 6+k)/C(12, 6), κ_∞ = 4096/924 = 4.43) and its exact finite-span version (M5), dead zone below τ_perc, λ interpolated from G-AIC to G-MDL by Geometry (L: boundary diagonal, σ̄: square root of the median variance), λ_b = 2 ln(N_c + 1), δ_corner counted half at each end of a piece whose tangent differs from the data's by more than 3 standard deviations (at least 0.05 rad), prior π of §3.3.
- Dynamic programming per span between the **anchors** of the old fitter (sharp or rounded corners decided by the Corners tool, endpoints, status changes): corners, their edits and imposed fillets therefore remain those of the current interface. Nodes: every 8 points, curvature jumps (change in turn of more than 0.04 rad over 3 points), the ends of straight parts (`find_lines`) and of attached guides. Models: free line and arc in O(1) via centred block moments (R6) and Pratt circle by Newton on the characteristic polynomial (R11), free arc only if it turns by at least 25° (at least 4 points), Schneider's linear Bézier with the data's tangents (one Newton reparametrization) over at most 8 intervals and 96 points, and the "on-guide" model (§10.2) on the arena's segments, arcs, circles and ellipses, with Woodbury in O(c³) on prefix sums, Occam term min(λc, ln det(I + ΣAᵀ(κV)⁻¹A)), guide not proposed if more than half of its support lies in the piece, its covariance otherwise inflated by 1/(1 − share). A forced guide wins over its span; a disabled guide is not proposed.
- Tracing: lines; arcs and guide arcs as cubics of at most a quarter turn, on the side where the points pass (`Ellipse::arc_through`); full Schneider (Newton, splitting at the Detail tolerance) for Béziers, tangent to the neighboring primitives when the join is smooth. Two primitives meet at the intersection of two lines (at most 3 px from the node), otherwise at the midpoint of their projections if they are less than 0.2 px apart, otherwise via a short connecting segment; an arc that does not reach a fixed endpoint to within 0.02 px is joined to it by a segment (pinning the arc would distort a whole cubic).
- Verification (§12.3): a boundary that deviates from the points beyond the tolerance is re-traced once with λ and τ halved and variances capped at 0.01; then, as a last resort, by the legacy tracer without geometry. Color budget (§3.5): if the area tolerated under τ_perc (deviations beyond 2σ) exceeds 2% × Scale of the shape's area, pro rata to the boundary's length, it is re-traced once with τ/2.
- Stage D: an arc of which only the end points fall outside the Šidák deviation is refitted without them (up to three times, a tenth of the arc and at least 4 points per end): arcs meeting another edge at a corner were all rejected, and the battery's circle cut by bands was not found.

**Deviations from the document, imposed by measurement.**
- **τ_perc recalibrated**: ρ_max = 0.0033 instead of 0.01 (Scale = 1). The dead zone does not reduce the node count on the benchmark (1.680 M at τ = 0, 1.677 M at one third, 1.680 M at the document's value) but costs ΔE: 0.8623, 0.8717, 0.8939 (intermediate measurements, same code). One third is a compromise: the dead zone remains noticeable on large shapes and at high Scale settings.
- **Drift within the dead zone**: the parameters are those of least squares (§3.5), but a line that **ends** on a notch tilts to take it into the dead zone: at 2 τ_perc, the notch is still stepped over ("small detail" case, below) and the side tilts by 0.6 px near a 3 px notch. Bridging with robust refit and joint fitting (P5b) should address this; a runs test on the residuals (§6.4) would be another remedy.
- **Joins**: joining at the mean projections (§10.1 does not specify it) distorted the tips of thin strokes and the lines of flags; the connecting segment costs nodes. Threshold 0.1 px: ΔE 0.887, nodes +29.5%; 0.2 px: 0.895, +16%; 0.3 px: 0.9095, +9% (intermediate measurements); 0.2 px retained.
- **Nodes**: one node every 4 points instead of 8 does not change the result (0.8961 versus 0.8939) and costs time.
- **Points without measured variance**: the per-point coverage variances are not tabulated by simulation (§9.1) but set (§9.4); their κ_c is that of the smoothing, not of a simulation.
- **R7** (memo of span costs between two re-runs) **not done**: it requires the `Analysis` cache to be in place (done, §14.6) and a stable boundary identifier across two tracings; postponed to P5b, together with the "G–J re-run ≤ 300 ms" criterion.
- **Bridging, free ellipses, SDM, joint fitting**: P5b, as planned.

**Measurements** (`openvectorizer eval`, 515 cases; "worst" = image degraded by more than 10%).

| Variant | mean ΔE | p95 | nodes | worst / best |
|---|---|---|---|---|
| Reference (legacy tracer) | 0.9271 | 2.935 | 1,448,555 | — |
| **Segmented tracer (default)** | **0.8684** | **2.806** | 1,784,651 (+23.2%) | 28 / 165 |
| without finite κ_c (M5) | 0.8694 | 2.808 | 1,783,855 | 29 / 165 |
| inflated-variance ranking, two best models (instead of M6) | 0.8684 | 2.805 | 1,785,011 | 28 / 165 |
| coverage points everywhere (§9.4) | 0.8813 | 2.840 | 1,769,858 | 29 / 131 |
| edge points wherever matched | 0.8743 | 2.805 | 1,800,363 | 38 / 159 |
| without the "on-guide" model | 0.8721 | 2.805 | 1,779,485 | 32 / 154 |

- **M6 adopted**: the dynamic programming is exact (the dead-zone cost is computed only where the Jensen bound can still beat the best), for 4.34 M exact evaluations on the benchmark versus 14.28 M with the ranking of §10.1, which gives the same ΔE here.
- **M5 adopted**: finite κ_c, ΔE 0.8684 versus 0.8694.
- **R6, R11 adopted**: centred block moments (test: same sums to within 10⁻⁹ at 3,000 px from the origin), Pratt by Newton (cost equal to the geometric residual to within 2% on a noisy arc).
- **Worst**: the half-size signatures and icons (+0.25 to +0.35 ΔE: thin 1 to 2 px strokes, whose unmeasurable coverage points carry little weight), the Phosphor aeroplane (small 1.5 px fillets stepped over), the Ford logo. **Better**: round icons and pictograms (−0.5 to −1.2 on the downscaled variants), the IBM, Volkswagen and Coca-Cola logos.
- Traced pieces (all variants): 230,000 lines, 70,000 arcs, 109,000 Béziers, 6,900 on-guide; 3,089 boundaries re-traced after verification, 15 by the color budget; 8.0 M spans evaluated.

**Battery (§13.2)**, tests from `synth::complaints` (sharp image, then blurred by 0.7 px with noise of 2 codes; legacy tracer in parentheses):
- "interrupted lines" (line cut by three discs): deviation from the common line 0.004 and 0.004 px (0.003 and 0.005): **passed**, with both tracers (the old code's global alignment, `align`, also applies);
- "unfollowed ellipse" (disc cut by three bands; arc points more than 7 px from the bands, the zone of their corners): 0.100 and 0.043 px (0.352 and 0.252): **passed**, narrowly on the sharp image; all arcs follow the arena's circle (grouped arc), which did not exist before the trimming of arc ends;
- "small detail" (sharp quadrilateral without symmetry, Scale = 1, τ_perc = 0.81 px; the old code's symmetrization erased a rectangle's notch): notch of 0.5 τ_perc stepped over (side at 0.05 px); **notch of 2 τ_perc also stepped over: not passed** (drift above); 3 px notch kept (2.99 px), but the side tilts by 0.6 px as it approaches it.

**Timing** (native, single thread; the measurement machine is noisy): 2 MP scene with 60 shapes (`openvectorizer detect`, best of three), full vectorization 707 ms with the segmented tracer, of which 164 ms of tracing, versus 663 ms and 124 ms with the legacy one (+7% overall). Benchmark (single pass): tracing stage 17.7 s over the 515 cases versus 13.2 s (+34%). The dynamic programming is not yet optimized (block moments translated for every span; R7 absent).

**Effect on stage D** (`openvectorizer detect`, trimming of arc ends beyond 60°): unchanged on sharp, blurred and 30 dB images; at 20 dB, endpoints 0.63 px (0.60) and corners 93% (94%); in JPEG q50 + blur 1, corners found 89% instead of 93% (target 85%) and 12 extra arcs instead of 7 (JPEG corner roundings taken for arcs); corner position in JPEG q90 0.078 px instead of 0.14. The battery's cut circle is grouped.


### 10.7 Done and measured in P5b

**What is done.**
- **Plan then draw** (`trace::RunPlan`): each boundary is first segmented (G), then all are drawn (H) once the junctions are settled. Verification and the color budget judge a first drawing.
- **Joint fitting by parametrization** (§10.5, subset): (1) junctions between boundaries move to the closest point, in the damped least-squares sense, of the primitives (lines, arcs, ellipses, guides) that end there, within at most 1.5 px and only if it is closer to them than the junction (a frame junction stays on the frame; a junction where an unsegmented boundary ends does not move); (2) sharp corners between two spans of the same boundary likewise move to where their two primitives meet, unless the boundary then deviates from its points (thin tips); (3) a free line or arc that still misses a fixed endpoint is refitted **through** that point (line: principal axis of the scatter about the point; circle: Gauss-Newton on the center, one or two points imposed), if the cost difference stays below the price of the connecting segment it avoids (λ·2 + λ_b) and if the primitive moves by no more than max(0.2 px, τ_perc).
- **Robust refit and bridging** (§3.5): a line or an arc whose least-squares fit fails (a point beyond z_S σ) while the dead zone hides more than half of the residual is refitted by iteratively reweighted least squares under the truncated loss **without** dead zone (η = 10⁻³, 3 passes), starting from the fit and from each of its halves, and costed at those parameters. This is the answer to the P5a drift: a line ending on a notch can no longer tilt into it. The refit is done only for the model that wins its span (the span is then re-chosen), which makes it almost free. Bridging (at most two runs, area ≤ (2τ)², length ≤ β·L with β = 10% × Scale, 2 λ_b per run) is in place within the same exact cost.
- **Free ellipses** in the dynamic programming: Halíř-Flusser from the block moments (normalization by the root-mean-square distance to the centroid), first-order residual (algebraic residual over the mean squared gradient) for ranking, Sampson distance for the exact cost (M9, Eberly for a flattened ellipse), on spans that turn by at least 120°, with an axis ratio ≥ 0.2 and a minor axis ≥ 2 px; never where the circle already holds within the ellipse's extra cost.
- **SDM** (Wang-Pottmann-Liu) on the two handle lengths of a Bézier with imposed tangents, before any splitting.
- **Span-cost memo** (R7, `trace::memo`): stored in `Session`, key = FNV-1a hash of the points, variances, tangents, offered guides and settings other than λ; two generations (what the last tracing used is kept for the next one, the rest is freed). `eval --retrace` checks that a second tracing after a Geometry change gives a bit-identical SVG to a fresh computation (513 cases out of 513).
- Measurement of the **G targets** in `openvectorizer detect`; G–J time per image in `eval`; number of straight connecting segments in the report.

**Deviations from the document.**
- **No joint Levenberg-Marquardt and no Schur complement**: the constraints are all eliminated by parametrization (imposed point, meeting point), boundary by boundary then junction by junction. Guides shared between boundaries are not refitted together; G1 continuity between two neighboring primitives is not imposed (a neighboring Bézier takes their tangent, as in P5a). These two points remain for P6a, together with the global regularization that needs them.
- **Bridging almost inactive**: with ρ = 0.0033 (§3.5), (2τ)² is small and β·L short; without bridging, ΔE 0.8585 instead of 0.8584 and nodes identical to within 0.02%.
- **Free ellipses**: almost neutral on the benchmark (ΔE 0.8584 versus 0.8599 without, nodes −0.2%; relative to the legacy tracer, 14 degraded images instead of 17); between the two variants, 4 images gain and 4 lose more than 10% (Fluent guitar +0.03, blurred Nike logo +0.03, Apple apple +0.01). Kept for the battery's ellipses and for P6a.
- **SDM**: no measurable effect (−500 nodes out of 1.6 M): Béziers are not what costs nodes.
- **The dynamic programming is no longer exact in the M6 sense**: the cost of a robustly refitted model can fall below its Jensen bound; the bound is then lowered and the span re-chosen.

**Measurements** (`openvectorizer eval`, 515 cases; "worst" = images degraded by more than 10% relative to the **legacy tracer**).

| Variant | mean ΔE | p95 | nodes | worst |
|---|---|---|---|---|
| Legacy tracer | 0.9271 | 2.935 | 1,448,555 | — |
| Segmented tracer P5a | 0.8684 | 2.806 | 1,784,651 (+23.2%) | 28 |
| **P5b (default)** | **0.8584** | **2.761** | **1,595,876 (+10.2%)** | **14** |
| without joint fitting (`joint=false`) | 0.8588 | 2.766 | 1,783,777 (+23.1%) | 14 |
| without robust refit (`robust=false`) | 0.8647 | 2.783 | 1,593,708 | 27 |
| without free ellipses (`ellipses=false`) | 0.8599 | 2.779 | 1,599,722 | 17 |
| without SDM (`sdm=false`) | 0.8584 | 2.761 | 1,596,370 | 14 |
| without bridging (`bridge=false`) | 0.8585 | 2.760 | 1,596,134 | 14 |
| Eberly instead of Sampson (`sampson=false`) | 0.8584 | 2.761 | 1,595,919 | 14 |

- **Nodes**: joint fitting removes 188,000 nodes (−10.5%) and slightly improves ΔE (0.8588 → 0.8584): straight connecting segments at endpoints drop from 151,000 to 61,000. **The "no more nodes than the legacy tracer" target is not reached** (+10.2%). What remains is neither in the Béziers (SDM and prior π_Bézier from 1.5 to 0.5: −3,000 nodes) nor in λ (Geometry 0.5 → 1: −2,600 nodes, ΔE 0.872): it is mostly line commands (coat of arms of the United Kingdom: 13,314 versus 8,532), the short spans between neighboring anchors (tips, serifs) and the 77,000 remaining connecting segments, where the junction or anchor lies 0.3–0.8 px from the primitives ending there without a common point reconciling them. Imposing endpoints up to 0.5 px instead of 0.2 removes 44,000 more nodes but costs 0.0044 ΔE and 4 degraded images: not retained. The accepted compromise: at nodes +10%, ΔE −7.4% and p95 −5.9% relative to the legacy tracer.
- **Degraded images**: 14 instead of 28. Remaining: the half-size signatures and logos (1–2 px strokes, unmeasurable coverage points), the IBM logo in JPEG (fine stripes), the small synthetic icon, the Ford logo, the Phosphor camera, four flags (differences ≤ 0.06). None comes from a P5b contribution (each is measured with each variant disabled); they belong to thin-stroke variance and topology repair (P6b).
- **Fix along the way**: verification followed badly an open boundary closing through a moved junction (it started from the last segment) and replaced it with the legacy tracer (downscaled Nike logo: ΔE 0.585 → 0.255).
- Traced pieces (all variants): 222,000 lines, 63,000 arcs, 109,000 Béziers, 6,800 on-guide, 4,000 free elliptical arcs; 3,200 boundaries re-traced after verification.

**Battery (§13.2)**, sharp image, Scale = 1, τ_perc = 0.81 px:
- "small detail": notch of 0.5 τ_perc stepped over (0.000 px, side 0.000); **2 τ_perc kept (1.595 px out of 1.61; side 0.010 px): passed**; 3 px kept (2.992 px), side **0.000** px instead of 0.6;
- "interrupted lines" 0.004 / 0.005 px, "unfollowed ellipse" 0.066 / 0.057 px: passed.

**G targets** (`openvectorizer detect`, 12 scenes of 256 px per condition: 113 sides, 70 arcs (circles and fillets), 12 ellipses; a primitive is recovered if at least 80% of its length is traced by a piece of the right type; a whole circle or ellipse traced by the old code's whole-shape fit counts for both): sharp 99.5%, 30 dB 100%, 20 dB 98.5%, blur 1 97.4%, blur 2 93.8%, JPEG q90 95.9%, JPEG q50 94.9%, **JPEG q50 + blur 1 94.9%**, JPEG q30 + blur 1 95.4%: **targets met** (> 90% sharp, > 75% JPEG). The misses are small-radius fillets traced as Béziers.

**Timing** (native, single thread, best of three; noisy machine):
- **G–J re-run** (tracing stage per image, photos excluded): median 21 ms, p95 106 ms; with the memo, after a Geometry change, median 18 ms, p95 103 ms. **≤ 300 ms target met except on two engravings** (Tenniel's Alice 2.0 s, Dürer's rhinoceros 1.4 s: 3,000 to 50,000 small regions; on Alice, 0.62 s for the old code's repetition unification and 0.25 s for its symmetries, 0.39 s for cycles and association, 0.53 s for segmentation). The memo saves only 15%: segmentation is only part of G–J; cycle construction and association (independent of Geometry, Scale and Smoothing) could also be kept in `Session`.
- benchmark tracing stage: 21.3 s, versus 17.5 s in P5a and 13.4 s for the legacy tracer (**+22%, speed objective not met**); 2 MP scene: 711 ms of which 179 ms tracing (P5a 707 and 164 ms; legacy 659 and 125 ms).

---

## 11. Stage I — Global regularization

### 11.1 Candidate relations

| Relation | Candidate generation | Shared parameter |
|---|---|---|
| Collinearity, including of distant segments or segments interrupted by other shapes | clustering of (θ, ρ) via a grid | the line |
| Parallelism, orthogonality | histogram of θ mod π, 2–4° window | θ (or θ + π/2) |
| Horizontal, vertical, 45° axes | histogram attractors | θ |
| Equal radii | relative clustering 3–5% | r |
| Concentricity | centers within 2σ | C |
| Tangency | distance (C, line) ≈ r | signed constraint |
| Mirror or rotational symmetry | circular correlation of curvature via FFT, energy of Fourier harmonics; axis voting between regions | point matching |
| Repetition | signatures (Hu, elliptic Fourier descriptors), Procrustes alignment | mean shape + transformations |

The current modules `shape.rs` (symmetries, radial profile), `repeat.rs` (size buckets, Procrustes) and `align.rs` become candidate generators.

### 11.2 Acceptance

A relation that removes q degrees of freedom by bringing an element into a class ("this line joins the class of lines parallel to θ₁") is accepted if

  ΔJ_eff + 2 ln(n_type + 1) < λ · q

where n_type is the number of elements of that type in the image (lines for parallelism, arcs for equal radii). This is the description cost of choosing the class, the MDL equivalent of the number of tests in an NFA: without it, among hundreds of candidates, many accidental relations would be accepted. It does not depend on the generation windows. With 200 segments and Geometry = 1 (λ ≈ 19.5), a margin of about 9 per element remains; counting by pairs (2 ln of the number of pairs ≈ 19.8) would have ruled out any relation.

For a relation that touches several boundaries, λ is computed with L = diagonal of the bounding box of all the elements involved and σ̄ = square root of the median of their variances.

Deviations below the perception scale are free thanks to the dead zone (§3.5). There is therefore **no** second condition on the maximum deviation, which would contradict the rule "a detail below τ_perc does not prevent a symmetry".

**Order**: greedy, from the lowest ΔJ_eff to the highest. Contradictory relations are rejected: an inconsistent parallel/orthogonal cycle is detected by union-find with angle labels mod π/2. Refitting is done per **connected component** of the relation graph. Symmetry requires at least 3 matched elements: on small shapes, it is often accidental.

### 11.3 Solving

- **Same-value relations** (parallel, collinear, concentric, equal radius, axis, shared guide): by elimination. Union-find gives one variable per class, then Levenberg-Marquardt.
- **Others** (tangency, symmetry, equal lengths): by null space (QR of Cᵀ, then Cholesky on the reduced system) or by augmented Lagrangian.
- **In stages**, à la GlobFit: orientations, then positions, then equalities, with the junctions updated between each stage.
- Components capped at 200 unknowns for dense solving; beyond that, staged solving only.

### 11.4 Repetitions and `<use>`

The instances of a repeated shape are averaged in their canonical frame: noise drops as 1/√k for k copies. They are emitted as a master path and `<use>` elements with a transform. A lattice detector (most frequent difference vectors) aligns the positions on a grid or a circle when the criterion accepts it.

### 11.5 Done and measured in P6a

**What is done.**
- **Relations between primitives** (`trace::relations`), after segmenting all boundaries (G) and before drawing them (H): orientations (parallel and orthogonal in a single class modulo π/2, with two fixed attractors: horizontal-vertical and 45°), then collinearity between lines of the same direction, then common centers (q = 2) and equal radii (q = 1, on ln r, the radius precision taken with the center fixed for a circle already concentric). Elements: the free lines and arcs of the pieces, and each followed raster guide, with all its pieces, as **a single** element (the "shared guide" of §11.3). Candidates by neighbourhood in the sorted value (windows 3°, 1.5 px, 4%, 2 px; at most 16 partners, §14.3); greedy acceptance per §11.2, cheapest first, λ computed on the box of all the class's elements and their mean variance; solving by elimination (union-find, one value per class, precision-weighted mean; the other parameter follows to first order: the center of an arc whose radius is imposed, the radius of an arc whose center is imposed). A piece fixed by a relation is no longer refitted through its endpoints (P5b); a junction where only such a line ends (with Béziers) moves onto it. The whole circles of isolated shapes (formerly "whole-shape circles") enter the same classes. `align.rs` now runs only with the legacy tracer.
- **Symmetries** (`regular::symmetry`) and **repetitions** (`regular::repeat`) of isolated shapes, in place of `shape::symmetrize` and `repeat::unify` for the segmented tracer. Candidates from area moments: principal axes (mirror axes of an anisotropic shape; if the inertia is isotropic, axes through the farthest and nearest points from the center, and rotations of order 3 to 8), order-2 rotation always; axis refined by golden-section search on the abscissa where it cuts the contour (pairs s₀ ± t). Repetitions: size buckets (area, perimeter within 5%), normalized moments within 10%, rotation from the principal axes (or the farthest point), then iterated closest points (Procrustes, then point-to-line distance). Acceptance: the distances from each point to the image of its counterpart are judged under the variance of the two points (χ² at most 3 standard deviations above its expectation, Šidák point by point), stopping as soon as the verdict is certain; a "detail" (point beyond Šidák) is allowed if it represents at most 10% of the points (symmetry) or 5% of the points and only at corners (repetition). Each accepted point moves to the precision-weighted mean of itself and its images; the point's variance drops accordingly (by at most half for a symmetry: the images of the same contour are not independent). The points compared are those of the G tracing: the matched edge point where coverage is not measurable (§9.4); edge points follow the displacement.
- **`<use>`** (§11.4): a copy is traced by its master's curve, moved (rotation and translation); a region whose only contour is such a copy is written `<use href="#uN" fill="…" transform="matrix(…)"/>` of a path shared in `<defs>`, if it is at least 96 bytes. The master is traced on the mean of the copies (noise as 1/√k). If verification rejects the master's curve, its copies keep their explicit curve.
- **Cache**: `Session` also keeps the topology (regions, cycles, boundaries with their points, variances, statuses and association): the G–J re-run no longer rebuilds it (§14.6). The `eval` report gives the time of each part of the tracing and the total SVG size.
- **I targets** in `openvectorizer detect` (scenes of 9 shapes with known relations: axis-aligned rectangle, two rectangles rotated by the same angle, another one, an arbitrary triangle, two discs of equal radius, a concentric ring, an arbitrary disc); "symmetry" and "progressive simplification" battery cases as tests.

**Deviations from the document, imposed by measurement.**
- **Second-order ΔJ_eff, without dead zone**, from each element's normal matrix (exact for a line's angle, `(λ₊ − λ₋) sin² δ`, and for its offset): this is the conservative side (the dead zone would only make relations cheaper).
- **Common error**: the precision of an element's parameters is bounded by an error of 0.08 px common to all its points (the systematic error of §3.1, correlated along an edge, which the number of points does not average out): angle (2√3 σ / L)², offset σ², each circle parameter σ². Without it, long, sharp lines are so precise that two parallel sides measured 0.002 rad apart do not join: I targets 86% sharp and 43% in JPEG q50 + blur 1; with 0.05 px, 99% and 72%; with 0.08 px, **99% and 76%** for 1.4% accidental relations, ΔE unchanged to within 0.001.
- **Symmetries and repetitions judged without dead zone** (§3.5 would want it here too): with it, approximate symmetries of hand-drawn logos (Volkswagen, actual deviation 0.25 to 0.75 px) are imposed, and mean ΔE goes from 0.830 to 0.857. The rule "a detail below τ_perc does not break a symmetry" holds nonetheless (battery below): the weighted mean halves the detail, and the dead zone of G erases the rest.
- **No regular resampling** of the symmetric contour (the old code's, which also makes corners symmetric): it loses the per-point statistics and costs ΔE (variant `even_symmetry`, table below). Consequence: without an image (tests on label maps), a small pixel-exact square may be traced rotated by 3° because of the old `prepare`'s corner placement; it is exact with `even_symmetry`.
- **Contours of regions with several boundaries**: their repetitions and symmetries remain those of the old code (`regularize_regions`, variant `legacy_regions`). Statistical symmetry (`symmetrize_regions`, in place) accepts them too rarely under heavy JPEG: the feathers of the coat of arms of Germany, thin slits that the old code averages, go from ΔE 1.08 to 1.37 in JPEG q35 without it. This is not the costly item (0.1 s on the engravings); repetitions of non-isolated regions are not emitted as `<use>`.
- **No Levenberg-Marquardt or Schur complement** for relations (§11.3): elimination by classes suffices for same-value relations; tangency, symmetry between primitives and equal lengths are not done. G1 continuity remains that of P5b.
- **M7, M8 not addressed**: no single Occam term; the type priors remain taste values (the round-trip corpus is not in place).

**Measurements** (`openvectorizer eval`, 515 cases; "worst" = images degraded by more than 10% relative to the legacy tracer; size = sum of the SVGs).

| Variant | mean ΔE | p95 | nodes | size | worst |
|---|---|---|---|---|---|
| Legacy tracer | 0.9271 | 2.935 | 1,448,555 | 32.30 MB | — |
| P5b | 0.8584 | 2.761 | 1,595,876 | 33.46 MB | 14 |
| **P6a (default)** | **0.8267** | **2.697** | **1,584,003** | **33.35 MB** | **12** |
| without relations (`relations=false`) | 0.8334 | 2.737 | 1,581,911 | 33.34 MB | 11 |
| without symmetries (`symmetries=false`) | 0.8265 | 2.699 | 1,583,845 | 33.35 MB | 12 |
| without repetitions or `<use>` (`repeats=false`) | 0.8270 | 2.696 | 1,599,274 | 33.52 MB | 12 |
| region contours by statistical symmetry (`legacy_regions=false`) | 0.8260 | 2.698 | 1,583,782 | 33.37 MB | 16 |
| old code everywhere (`legacy_regular=true`) | 0.8526 | 2.736 | 1,597,919 | 33.47 MB | 14 |
| regular resampling of symmetries (`even_symmetry=true`) | 0.8302 | 2.710 | 1,584,173 | 33.37 MB | 15 |
| fixed pieces refitted at endpoints (`keep_regular=false`) | 0.8270 | 2.697 | 1,582,004 | 33.33 MB | 12 |

- **What wins**: replacing the old symmetry and repetition code for isolated shapes (0.8526 → 0.8267; the old code averaged, at fixed tolerances, shapes that are not copies) and the relations (0.8334 → 0.8267, p95 2.737 → 2.697). Statistical symmetries are almost neutral on the benchmark (they serve the battery); repetitions remove 1% of nodes and 0.5% of size, at equal ΔE. Keeping fixed pieces out of endpoint refitting changes nothing on the benchmark, but it is required for "interrupted lines" (otherwise the common line comes undone).

- **Degraded images** (relative to the legacy tracer): 12 instead of 14; relative to P5b, 7 worse and 91 better. Remaining: the half-size signature, the small synthetic icon (three variants), the IBM logo in JPEG q35, the Phosphor camera, three flags under 0.03; added: the downscaled synthetic thin strokes (+0.15) and the South African flag (+0.012); out: the Ford logo (two variants), the IBM logo in JPEG q75 and two flags. Better: symmetric pictograms and flags with stars (United States: 741 → 186 nodes, 11.2 → 7.9 kB, ΔE 0.200 → 0.151).
- **Nodes**: only −0.7% relative to P5b; **still +9.4% relative to the legacy tracer**. Relations do not remove nodes (a regularized line is still a line); repetitions remove them where there are any (flags, pictograms).
- **SVG size**: 33.35 MB versus 33.46 MB (−0.3%): **down, but only slightly**; the legacy tracer, with fewer nodes, produces 32.30 MB.
- Accepted relations (all variants): 6,150 parallel or orthogonal, 3,970 on an axis, 1,800 collinear, 4,260 equal radii, 960 common centers, for 193,000 lines and 61,000 arcs or circles: very little; most lines have no partner within their window or do not join it under the criterion.

**I targets** (`openvectorizer detect`, 12 scenes of 256 px per condition; a relation holds if the traced parameters are equal to within 10⁻⁷ rad or 10⁻⁶ px; "false": relations holding between elements that have none).

| Condition | Parallel / orthogonal | Axes | Equal radii | Common centers | Rate | False |
|---|---|---|---|---|---|---|
| sharp | 480/480 | 48/48 | 9/12 | 11/12 | **99.3%** | 23/1668 |
| sharp, 20 dB | 463/473 | 47/48 | 9/12 | 10/12 | 97.1% | 27/1657 |
| blur 1 | 473/473 | 48/48 | 6/9 | 9/11 | 99.1% | 21/1549 |
| blur 2 | 340/383 | 41/45 | 3/7 | 6/6 | 88.4% | 13/1145 |
| JPEG q50 | 427/458 | 48/48 | 7/12 | 9/11 | 92.8% | 20/1621 |
| **JPEG q50 + blur 1** | 323/433 | 45/47 | 5/7 | 6/9 | **76.4%** | 8/1378 |
| JPEG q30 + blur 1 | 235/413 | 43/48 | 2/6 | 4/7 | 59.9% | 11/1312 |

Targets met (> 90% sharp, > 75% JPEG q50 + blur 1), the second narrowly; equal radii are the least well met (two separate discs: their measured radii often differ by more than their precision). The G targets remain met (99.5% sharp, 94.9% in JPEG q50 + blur 1).

**Battery (§13.2)**:
- "symmetry" (sharp symmetric trapezoid, Scale = 1, τ_perc = 0.79 px): notch of 0.5 τ_perc **not traced**, symmetry followed, contour its own mirror image to within 0.08 px; notch of 2 τ_perc **kept** (1.69 px traced for 1.57): **passed**;
- "progressive simplification" (synthetic badge with details from 0.3 to 4 px): 96, 95, 91, 85, 80 nodes for Scale = 0, 0.25, 0.5, 0.75, 1, rank correlation −1.0: **passed**;
- "interrupted lines" 0.036 / 0.012 px (P5b 0.004 / 0.005: the common line is the relation's, the old after-the-fact alignment is no longer applied), "unfollowed ellipse" 0.037 / 0.035 px, "small detail" unchanged: passed.

**Timing** (native, single thread, best of three; noisy machine):
- **G–J re-run**: median 21 ms, p95 104 ms; with the memo after a Geometry change, median 17 ms, p95 95 ms. **Engravings: Alice 1.12 s (P5b 2.0 s), Dürer's rhinoceros 0.86 s (1.4 s); the 300 ms target is still not met on them.** On Alice, what remains is segmentation (0.4 s), the verification drawing and the drawing (0.3 s), the old code's corners (0.1 s); symmetries and repetitions of isolated shapes now cost only 0.1 s (0.87 s before).
- benchmark tracing stage: 17.9 s, plus 5.5 s of topology now computed once per `Session` (P5b: 21.3 s for both).

---

## 12. Thresholds, local adaptation and settings

### 12.1 Summary of constants

| Quantity | Value | Nature |
|---|---|---|
| noise σ_n (level function, map) | measured | image |
| blur σ_b | measured (§5.5) | image |
| σ_sys | measured on ground truth | calibration |
| probabilities p_H, p_L | 10⁻⁵, 10⁻² | false-alarm probability |
| NFA ε | 1 (calibrated on noise images) | number of false alarms |
| NFA angular precision | 22.5° (p = 1/8) | LSD theory |
| λ | from 2 to 2 ln(L/σ̄) | theory (G-AIC ↔ G-MDL) |
| type prior π | 0 / 0.5 / 1 / 1.5 | taste, calibrated on corpus |
| Šidák α | 10⁻² | probability |
| ΔE_min | 0.02 Oklab | perception |
| min. extent of free circle / ellipse | 25–30° / 120° | numerical conditioning |
| candidate window (angles, radii) | 2–4°, 3–5% | generation only |
| ρ_scale, β, τ_abs | Scale setting; 4 px cap | user; perception |
| bridging z, color budget | 4; 2% × Scale | perception, calibrated on corpus |
| JPEG echo; block boundary (§5.4) | ¼ of the macroblock's strongest edge; 0.75 px from the grid, 3 ΔE_min | degradation model, calibrated on synthetic data |
| ramp (§5.4) | 70% of the maximum at 3 and 6 px; blur > 4 σ₀ | limit of the full-resolution level |
| target error of the erf fit (§5.5) | 0.03 px, 5 to 9 columns | budget |
| ridge / edge-pair threshold (§5.7) | 2.4 σ₀ | calibration |
| activity tiles, row ring buffer | 8 px, 3 rows | technical, no effect on the result |
| noise tiles | 256 flat px min. | technical, **affects** the local thresholds |
| nodes, window W, k, pair caps | 1 node / 16 points, 200–400, 8, §14.3 | budget, **affects** the optimum when an optimal span exceeds the bound |

Constants remain. Each is labeled by its nature: image, theory, probability, perception, calibration or budget, and those that affect the result are flagged. **Since P8**, the label lives in the code: every engine constant carries `\[theory]`, `\[probability]`, `\[perception]`, `\[calibration]`, `\[taste]` (hand-tuned), `\[budget]`, `\[numeric]`, `\[technique]` (no effect on the result) or `\[definition]` (published constant) at the head of its comment, checked by `scripts/check-constants.mjs` (tally in §12.7). The calibration protocol (§13.1) sets those marked "calibration" or "taste". The only pixel lengths left are the τ_abs cap and computation margins derived from σ₀, σ_loc and σ_b.

### 12.2 Local adaptation

1. **Local noise**: level function + tile map (§4.3), hence local detection thresholds.
2. **Local blur**: σ_b per point (§5.5), hence the localization scale and the variance.
3. **Local complexity** κ_loc: chain length per unit area, normalized by the image median. In busy areas (texture, foliage), λ_local = λ · (1 + log(1 + κ_loc)): we simplify more and look for less geometry. This law is a first proposal, to be calibrated on the corpus (§13).

### 12.3 Verification (J)

Before output, each boundary is checked against the pixels, using the coverage rasterizer of `core`:
- the color difference between the local render and the source, over the boundary's band, must stay below ΔE_min, excluding tolerated and bridged points, which fall under the per-shape color budget (§3.5);
- the geometric deviation must stay below τ_max.

On failure, the boundary is re-traced **once** with λ halved, then emitted as is with a failure counter in the statistics. This generalizes the current verification (`Prepared::deviation`).

### 12.4 User settings

| Setting | Effect | Mapping from the old setting |
|---|---|---|
| **Geometry** (0–1) | λ from 2 to λ_MDL; weight of the type prior | same direction; conversion table for saved settings and the benchmark |
| **Scale** (0–1, default 0.3) | ρ_scale ∈ [0, 0.01], cap τ_abs, β ∈ [0, 10%] (§3.5) | replaces "relative = 0.02 × scale" |
| **Detail** | ΔE_min and minimum area | unchanged in meaning |
| **Clean-up** | bilateral denoising of the Preparation at a strength decided from the image (§4.5), read by every later stage; the palette's own smoothing is a separate setting (Palette › Color smoothing) | same name |
| **Smoothing** | Bézier prior, Taubin smoothing of fallback points | unchanged in meaning |
| **Quality/time** (new) | §12.5 | — |
| Corners, guides, palette | position-based edits (§7.3) | tested migration |

### 12.5 Quality/time

*Round 4: the three modes are replaced by the HQ checkbox (§20.2): one 4 Mi px cap, and the stages
that Fast turned off are skipped by HQ off on images above 1 Mi px.*

| Mode | Max analysis resolution | Localizer | Ellipses | Regularization |
|---|---|---|---|---|
| Fast | 1 MP | partial area or Devernay | Halíř–Flusser | collinearity + axes |
| Balanced (default) | 4 MP | partial area / erf / Devernay (§5.5) | + geometric LM | all, except symmetries between regions |
| Precise | 8 MP | same | + hyper-renormalization | all |

Beyond the analysis resolution, **the whole pipeline** runs on the downscaled image (Gaussian blur then area resampling), and the SVG is scaled back. This choice bounds both time and memory; it has been **approved by the project owner**. The caps are platform-specific: those in the table apply to the web version, and the desktop application, which in principle has more computing power and memory, may raise them. Input classification and noise are estimated on the original image (§4.1). User edits are stored in original-image coordinates and converted. In Precise mode, a full-resolution band-wise relocalization, around the found chains only, is a later option.

Target peak memory: Fast ≤ 100 MB, Balanced ≤ 300 MB (4 MP), Precise ≤ 500 MB (8 MP), with a warning in the interface for the latter.

### 12.6 Done and measured in P7

Timing measurements: `openvectorizer perf` (four 1920 × 1080 scenes with 60 shapes: sharp; blurred by 0.7 px with 3% noise; JPEG q60; blurred, noisy and saved as JPEG q50), best of five passes, lightly loaded machine; WASM via `scripts/perf-wasm.mjs` (the engine compiled for node, with and without `simd128`). P6b re-measured under the same conditions.

| 2 MP scene | P6b native | P7 native | P6b WASM SIMD | **P7 WASM SIMD** | P7 WASM scalar | P7 Fast, WASM SIMD |
|---|---|---|---|---|---|---|
| sharp | 767 ms | 577 ms | 957 ms | **717 ms** | 845 ms | 445 ms |
| blurred + 3% noise | 1,156 ms | 992 ms | 1,403 ms | **1,117 ms** | 1,331 ms | 589 ms |
| JPEG q60 | 914 ms | 718 ms | 1,137 ms | **891 ms** | 1,025 ms | 522 ms |
| noise + JPEG q50 | 2,768 ms | 1,073 ms | 3,298 ms | **1,196 ms** | 1,411 ms | 670 ms |

**P7 exit criterion (2 MP ≤ 1.2 s with SIMD, Balanced): met** on all four scenes, narrowly on the noisiest; the scalar objective (≤ 2.5 s) too. WASM SIMD gains only 15%: the remaining hot loops read tables (denoising weights, colors) or follow chains. Natively, the sharp scene breaks down as follows: analysis 111 ms (of which noise 84), edges 69, guides 70, denoising 29, palette 74, repair 39, topology 58, tracing 123. Process peak: 212 MB.

**Optimizations without any change in result** (bit-identical SVG on the 515 cases, verified by comparing outputs):
- sRGB → Oklab conversions (three cube roots) once per distinct color: a direct-mapped table of 2¹⁶ entries indexed by the 8-bit color (`num::memo`); a hit returns the value the function gave for that color, hence the same bits whatever the pixel order. Analysis Oklab planes, palette histogram and labeling, denoising. Same for the nearest palette color;
- labeling of the palette's edge pixels: the labels of neighboring flat pixels via bit masks (horizontal then vertical union) instead of scanning the 7 × 7 window; 3 × 3 mean of the flat-pixel mask as separable integer sums. Palette: 199 → 74 ms at 2 MP;
- bilateral denoising (R8): window offsets in the outer loops and the pixels of a run of active tiles in the inner loop; each pixel adds its neighbors in the same order (tested against the pixel-by-pixel loop, kept for variable alpha), with no branch and no dependency from one pixel to the next; a zero weight at the end of the table instead of a test. 254 → 205 ms on the noisy scene;
- sRGB encoding (`encode_u8`): a 1,024-entry table gives a nearby code, a few comparisons correct it (tested on all thresholds).

Per-point analysis of photos (§14.2) has not been revisited: the scenes above have only 15,000 to 30,000 points.

**Local thresholds (§5.4, §12.2 point 1).** The M2 factor is read on λ−, which noise along a single color direction leaves at zero: this is the case of luminance noise saved as JPEG, whose blocks are genuine lightness patterns (P2: 10⁵ false points per MP). The tensor now samples λ+ at one pixel in four per 32 px tile; each tile's median, divided by the median of the model distribution, gives a local factor; the factor at a point is the larger of the global factor and the bilinear interpolation of the tiles. It multiplies both thresholds, the position variances and the Steger ridge threshold. It is applied only to images recognized as JPEG: applied everywhere, it also raises the tiles full of edge feet (small text, hatching). Measurements:

| Variant | benchmark ΔE / p95 / nodes | false points per MP, 10-code noise + JPEG q50 | 2 MP noise + JPEG scene |
|---|---|---|---|
| without (P6b) | 0.8057 / 2.598 / 1,153,673 | ~10⁵ | 107,814 points, 2.8 s |
| quantile 0.25, everywhere | +0.002 / +0.009 / −3.1% | — | 50,649 points |
| quantile 0.5, everywhere | +0.014 / +0.048 / −7.1% | — | 30,815 points |
| quantile 0.25, JPEG only | +0.000 / +0.001 / −0.6% | — | 50,649 points |
| **quantile 0.5, JPEG only (retained)** | **+0.000 / +0.002 / −2.1%** | **5,087** | **30,815 points, 1.07 s** |

Edge accuracy does not change (`openvectorizer edges`: sharp 0.0057 px, JPEG q50 + blur 1 0.119 px, recall 100%); JPEG q50: 366 false points per MP (374 in P2), q30: 876 (899). The 5,087 remaining points per MP make 967 chains per MP, 166 of which have at least 8 points: the "≤ 1 guide per MP" target applies to stage D. Limitation: an unrecognized JPEG (49%) does not benefit.

**Quality/time setting (§12.5).** `Options` gains `quality` (Fast, Balanced, Precise) and `max_pixels` (0 = the mode's cap for the web: 1, 4 and 8 Mi px, 2²⁰ pixels per "MP"). Beyond it, the image is downscaled by area resampling (exact mean of the covered area, premultiplied colors), and **the whole** pipeline runs on the downscaled image; the SVG keeps the downscaled coordinates under a `viewBox` at the original size (`preserveAspectRatio="none"`), corners and guides are scaled back and edits converted. Fast additionally removes the erf fit from the localizer choice, free ellipses from the segmentation, repetitions and symmetries. Balanced keeps everything. **Deviations**: no Gaussian blur before downscaling (area averaging already filters; not measured); classification (JPEG) comes from the original image but **noise is measured on the downscaled image**, the one being analyzed, since downscaling averages it (pixel art is ignored beyond the cap); Precise differs from Balanced only by its cap (neither geometric LM nor hyper-renormalization of ellipses). The interface offers the three modes (except in Photo), with help text per mode; the desktop application doubles the caps (2, 8 and 16 Mi px), not measured on WebKitGTK; the interface itself now downscales only beyond 16 MP (the engine's limit). Session key: mode and cap.

Benchmark (images ≤ 1 MP: only the methods differ): Balanced and Precise identical; Fast ΔE +0.001, p95 +0.017, nodes +1.7%. Downscaling (`openvectorizer perf --caps`, random scene of 160 shapes, native, ΔE against the sharp scene):

| Image | cap 1 Mi px | 2 Mi px | 4 Mi px | 8 Mi px | none |
|---|---|---|---|---|---|
| 8.3 MP sharp: ΔE, time | 1.10, 0.7 s | 1.09, 1.1 s | 1.14, 2.2 s | 1.43, 3.7 s | 1.43, 3.6 s |
| 8.3 MP blurred, noisy, JPEG | 1.25, 0.9 s | 1.25, 1.6 s | 1.29, 3.0 s | 1.33, 5.7 s | 1.33, 6.2 s |
| 16 MP sharp | 0.92, 0.7 s | 0.91, 1.2 s | 1.05, 2.3 s | 1.14, 4.3 s | 2.11, 7.2 s |
| 16 MP blurred, noisy, JPEG | 0.90, 1.1 s | 0.93, 1.7 s | 0.92, 3.1 s | 0.98, 5.8 s | 1.01, 8.2 s |

Downscaling costs nothing in ΔE on these scenes; quite the opposite: at full resolution, the palette of at most 24 sources and the relative size thresholds (minimum area of a color at one ten-thousandth of the image) lose small shapes (P8: it is the palette, raised to 64 sources, §12.7). The default caps are therefore kept. Memory was not isolated (the process peak, 1.9 GB, includes rendering the synthetic scene in f64).

**SIMD and determinism (§13.6, §14.4).** Golden test `scripts/golden-wasm.sh` (run by `scripts/check.sh`): five small scenes (sharp, noisy, JPEG, noise + JPEG, transparent background) × Logo and Illustration, FNV-1a hash of the SVG; **identical** natively on x86-64, in WASM `simd128` and in scalar WASM (measured once with a build without `simd128`). The desktop application's WebView (WebKitGTK) has not been verified.

**Noise-indexed denoising (M11): not adopted.** Benchmark by filter strength and radius (ΔE sharp / JPEG q35 / noise, nodes): radius 2 and σ_c 0.03 (default) 0.788 / 0.743 / 0.793; without denoising, 0.778 / 0.732 / 0.817 but nodes +19.8%; σ_c 0.045: 0.779 / 0.736 / 0.793, nodes −2.7%; radius 3: 0.787 / 0.738 / 0.788 for twice the time. The benchmark's noise (±16 codes) is absorbed by the palette: raising it or indexing it on σ_n gains nothing, and a poorly recognized JPEG would not trigger it. The "JPEG artifacts" case (petals in JPEG q50, `perf --jpeg-case`) gives 14 shapes like the PNG at all strengths and at both Scale values (no spurious region); ΔE 0.42 to 0.44 versus 0.03 to 0.06 for the PNG, **whatever the strength**: the "≤ 1.1 × the PNG" criterion is not met, but the gap comes from the color shift of flat areas caused by compression, not from the artifacts. A separable approximation of the bilateral filter (1.6 times faster) gives ΔE +0.003, nodes +3.4%: not retained. The Clean-up setting keeps its meaning: no conversion table.

**Local complexity (§12.2 point 3, M10): mechanism done, not enabled.** The law λ·(1 + log(1 + κ_loc)) does not remove geometry from foliage: even λ × 10 on the textured half only brings followed guides from 581 down to 457 (the type priors then favor lines). What works: an extra cost of 20·λ·κ_loc for each geometric primitive (line, arc, ellipse, guide), with κ_loc = max(0, d / max(0.047 px⁻¹, median) − 1), d the density of edge points over a 32 px tile and its neighbors, and no whole shape (circle, symmetry, repetition) for isolated shapes in busy areas. "Local adaptation" case (contour-line foliage next to the "progressive simplification" badge): 26 guides followed on the foliage side versus 57 on the logo side (logo alone: 55): **passed**, tested. But on the benchmark, edge density also mistakes striped logos (IBM) and small lettering for texture: ΔE +0.035, p95 +0.075 (nodes −7.2%). The `busy` switch therefore stays off; a better discriminant than density is needed (chain length and curvature): P8.

**G–J re-run** (`eval --retrace`): median 14 ms, p95 70 ms; engravings 0.82 s (Alice) and 0.75 s (Dürer): **300 ms target still not met**, nothing has been done for it (planning costs 273 ms there despite the memo, verification 173 ms, isolated shapes 116 ms).

**Remaining**: G–J speed on engravings; JPEG strokes posterized into several hues, 2 px dots, strokes drawn by opacity (F′ targets); per-point analysis of photos; Precise-specific ellipse fits.

### 12.7 Done and measured in P8

**Last measurements of the legacy tracer.** Before its removal, the legacy tracer (RDP, Schneider, fillets, alignments and symmetries from M1–M3, switch `--experiment tracer=legacy`) was measured on the P7 code, with and without the F′ repair:

| Tracer (P7 code) | mean ΔE | p95 | nodes | SVG size |
|---|---|---|---|---|
| legacy, without F′ | 0.9274 | 2.937 | 1,443,355 | 32.12 MB |
| legacy, with F′ | **0.9094** | 2.833 | **1,018,148** | 24.33 MB |
| new, without F′ | 0.8273 | — | 1,564,505 | 33.12 MB |
| new, with F′ (P7) | **0.8061** | 2.600 | **1,128,959** | 25.12 MB |

**Why P6b announced −20.4% nodes while the legacy tracer produces fewer.** F′ acts on the label map, **before** tracing: it serves both tracers (−29.5% nodes for the legacy one, −27.9% for the new one). P6b compared the new tracer with F′ against the legacy tracer's reference measured in P6a, without F′ (1,448,555 nodes). With F′ on both sides, the new tracer has **10.9% more nodes** and SVGs 3.3% heavier, for an 11% better ΔE. 97% of the excess comes from emblems (+53,500 nodes, +13.8%), engravings (+32,400, +12.7%) and photos (+21,100, +8.9%); flags (−25.1%) and pictograms (−33.8%) have fewer, lettering (+17.1%) and signatures (+14.1%) more. ΔE is better in every category except pixel art (0.476 versus 0.473). Per image: 445 cases better, 12 degraded by more than 10%. **The "fewer nodes than the legacy tracer" target (P5b) is therefore not met**; the P6b and P7 figure is corrected in the roadmap.

**Removals.** Without any change in result (the 515 SVGs bit-identical, verified by comparing the files):
- the legacy tracer: `fit_prepared`, `fit_span`, the free arcs and fillet snapping of `fit.rs`, `align.rs` (alignments), `repeat.rs` (old repetition detector), the old radial symmetry of `shape.rs`, `regularize_regions` and `find_symmetry` from `planar.rs`;
- the switches of adopted or discarded variants, and their fallback paths: `tracer`, `edge_points`, `finite_kappa`, `jensen`, `on_guide`, `tau_factor`, `robust`, `bridge`, `joint`, `sampson`, `sdm`, `legacy_regular`, `relations`, `even_symmetry`, `keep_regular`, `legacy_regions`. Remaining: `ellipses`, `repeats`, `symmetries` (which Fast mode turns off), `repair` (F′ measurement) and `busy` (M10, off);
- the `openvectorizer migrate` command (measurement of edit migration from the legacy tracer to the new one, 99.4% in P5a: there is no longer a legacy tracer to migrate from);
- the "no geometry" fallback (Geometry = 0) goes through `fit::fit_plain`: Béziers and corners only, without arcs or forced lines.

**Region contours.** Contours of regions with several boundaries still went through the old regularization (§11.5, P6a deviation). They now go through the statistical symmetry of `regular::symmetry` (switch `symmetries`): ΔE 0.8061 → **0.8044**, p95 2.600 → 2.594, nodes 1,128,959 → 1,128,121; four cases degraded by more than 10% (the worst: noisy thin strokes, +0.23), nine better (blurred IBM −0.52). The German eagle's feather defect (P6a) does not come back.

**Constants.** Each of the engine's 282 constants (excluding the `libm` port, synthetic scenes, generated tables and measurement tools) carries its nature in its comment, in the form `\[nature]`:

| Nature | Meaning | Count |
|---|---|---|
| `theory` | follows from a model (degrees of freedom, variance of a box, exact quantile) | 26 |
| `probability` | false-alarm probability or chosen quantile | 6 |
| `perception` | perceptual threshold (ΔE_min, τ_abs, color budget) | 6 |
| `calibration` | measured on ground truth or the benchmark, with the measurement cited | 14 |
| `taste` | **hand-tuned** (thresholds from M1–M3, priors, margins) | 85 |
| `budget` | cost bound; may affect the result when reached | 49 |
| `numeric` | conditioning or convergence guard | 28 |
| `technique` | no effect on the result (table and tile sizes, sentinels) | 49 |
| `definition` | published constant (Oklab matrices, PCG32, Lanczos, Acklam) | 19 |

`scripts/check-constants.mjs` fails on a constant with no nature; it runs in `scripts/check.sh` and in continuous integration. The 85 "taste" constants are the remaining debt: roughly half come from the old fitter (`fit.rs`, still used for corners, fillets and the no-geometry fallback) and from the palette.

**Photo preset.** It used to go through VTracer. Measurements on the corpus's two photos (public domain), then on 2 × 2 photo mosaics (native, ΔE against the photo):

| Image | VTracer (P7 Photo preset): ΔE / p95 / size / time | new pipeline, default settings | new, Detail 0.8, min. area 2 |
|---|---|---|---|
| Earth (Apollo 17), 1 MP | 3.33 / 13.3 / 6.1 MB / 2.4 s | **3.43 / 12.2 / 4.6 MB / 1.7 s** | 2.76 / 9.5 / 11.9 MB |
| Hokusai, 0.6 MP | 5.06 / 21.8 / 3.2 MB / 2.1 s | **5.48 / 15.6 / 1.2 MB / 1.4 s** | 4.67 / — / 3.6 MB |
| Earth ×4, 3.7 MP | 3.35 / 13.3 / 24.4 MB / 17.1 s, 450 MB | 3.49 / 12.3 / 19.0 MB / 6.8 s, **1.26 GB** | — |
| Hokusai ×4, 2.5 MP | 5.15 / 21.6 / 13.6 MB / 15.3 s | 5.06 / 15.3 / 7.4 MB / 6.0 s | — |

At equal size, the new pipeline wins on both photos (VTracer at Detail 0.3: Earth 4.31 for 4.1 MB, Hokusai 5.90 for 1.9 MB; at Detail 1: 3.09 for 8.6 MB, 4.61 for 6.7 MB, versus 3.21 for 8.8 MB and 4.68 for 3.2 MB), its p95 is clearly better (fewer blotches of wrong color), and it is two to three times faster. The number of colors (64), the source cap, Geometry 0, Fast mode and Smoothing change nothing measurable on these photos; the minimum area and Detail control the fidelity / size trade-off. **Decision: the Photo preset goes through the new pipeline, with no settings of its own; VTracer and its dependency are removed.** The interface shows all settings in Photo (Corners, Quality, `Analysis` cache). WASM (node, SIMD): Earth 1.9 s, Hokusai 1.7 s, Earth ×4 7.6 s. **Shortfall: memory.** Earth ×4 climbs to 1.26 GB natively (1.4 GB for the node process in WASM): analysis takes 166 MB, topology 357 MB, then the fitting loop grows to 1.2 GB, of which ~210 MB for the span memo (1.0 GB without); the "≤ 300 MB at 4 MP" objective (§14.5) is not met on photos (it is on the 2 MP scenes: 211 MB for the process). Cap of 1 Mi px: 406 MB, ΔE 4.33; 2 Mi px: 707 MB, 3.91. Limitation: only two photos in the corpus.

**Memory round (docs/research/09-memory.md).** Measured by stage and allocation site on four large photos, then lowered with bit-identical outputs (all 651 benchmark SVGs byte-identical, golden test unchanged): one topology during a tracing instead of three copies, per-point data of the runs shared between the session and the tracing's working copy, exact-size vectors, the span memo bounded at 64 MB, stage I's pairs on 32-bit indices, each run's plan freed once drawn. Worst photo (door, 11.7 MP) at the 4 Mi px cap: 1861 → 924 MB of heap natively, 1646 → 894 MiB in WASM; iguana 1088 → 544 MB; the 2 MP scenes stay at 101–119 MB. Above a 1 GiB estimate the image is processed at a lower resolution (§14.5): the door at 8 Mi px (killed at 3 GB before) runs at 4.3 MP. The Precise cap recomputed with the rule "largest cap whose worst-photo peak is ≤ 1 GB and whose quality is not worse than the next smaller cap" is **4 Mi px**, the Balanced cap (not wired).

**Full resolution (16 MP, §12.6).** The loss at full resolution came mostly from the palette, limited to 24 sources: a 160-shape scene has more, and the palette merged genuine colors. No benchmark image reaches 24 sources (benchmark bit-identical); the cap goes up to **64** (the palette editor follows). `perf --caps`, ΔE against the sharp scene:

| Image | 1 Mi px | 2 Mi px | 4 Mi px | 8 Mi px | none |
|---|---|---|---|---|---|
| 8.3 MP sharp (24 → 64 sources) | 1.10 → 1.04 | 1.09 → 1.04 | 1.14 → 0.91 | 1.43 → 1.37 | 1.43 → 1.37 |
| 8.3 MP blurred, noisy, JPEG | 1.25 → 1.08 | 1.25 → 1.08 | 1.29 → 1.12 | 1.33 → 1.11 | 1.33 → 1.11 |
| 16 MP sharp | 0.92 → 0.83 | 0.91 → 0.87 | 1.05 → 1.01 | 1.14 → 1.10 | 2.11 → 1.44 |
| 16 MP blurred, noisy, JPEG | 0.90 → 0.86 | 0.93 → 0.89 | 0.92 → 0.88 | 0.98 → 0.94 | 1.01 → 0.97 |

The relative minimum area (one ten-thousandth of the image) plays no part (same result without it). The remaining gap at 16 MP sharp without a cap (1.44 versus 0.83 at 1 Mi px) is **not explained**; the default caps therefore stay in place, and full resolution is not recommended beyond 8 MP.

**Comparison with open-source vectorizers.** Protocol in [`COMPARISON.md`](COMPARISON.md): twenty public-domain images from the corpus, benchmark measurements via the new `openvectorizer score` command (any SVG against a reference image, with a segment count common to all tools), blind A/B comparison. The comparison remains to be run.

**Timing (end of P8).** `perf`, 2 MP, best of 3: native 585 / 999 / 722 / 1,078 ms; WASM SIMD 724 / 1,124 / 899 / **1,200 ms** (≤ 1.2 s criterion met, at the limit). G–J re-run (`eval --retrace`): median 13 ms, p95 69 ms; first tracing: median 15 ms, p95 84 ms; engravings 0.94 s (Alice) and 0.75 s (Dürer): **300 ms target not met**. Golden test: 15 SVGs (five scenes × three presets) identical natively and in WASM.

---

## 13. Validation

### 13.1 Synthetic ground truth

This is the only way to measure sub-pixel accuracy [R5 §4.2]. A generator (tests of `crates/core`) draws scenes with known parameters:

- **Shapes**: lines, polygons with angles from 30° to 170°, rounded corners of known radius, circles, ellipses (extents from 30° to 360°), Béziers, strokes from 0.75 to 4 px, dots from 2 to 8 px, text from 8 to 24 px (OFL-licensed font, rendered in the test), background gradients and fill gradients.
- **Rendering**: analytic anti-aliasing or 16×16 supersampling.
- **Degradations**: blur σ_b ∈ {0, 0.5, 1, 2}, noise (SNR from 10 to 40 dB), JPEG quality {30, 50, 75, 90}, nearest-neighbor and bilinear upscaling, sizes {32, 64, 128, 512, 4096}.

Fixed seeds; images of at most 256² for fast tests; the test profile compiles `core` with optimizations (set in P2 in `Cargo.toml`: the 107 tests of `core` take less than a second). Nothing is stored in the repository except the code.

**Calibration**: this corpus sets σ_sys, the tables (Devernay, c(φ), Steger, κ_c), ε and the priors π. The calibration corpus and the measurement corpus are distinct (different seeds). Since P2, `openvectorizer calibrate --write` regenerates `crates/core/src/calib/tables.rs` in 30 s (seeds from 10,000, 160 px scenes for σ₀ = 1 and 112 px for σ₀ = 0.7): blur map, Devernay bias, curvature residual, σ_sys with and without JPEG, variance ratio, correlation length, Steger tables. Each measurement uses the tables from the previous measurements and the identity for the subsequent ones; re-running the tool on its own tables yields the same file.

| Stage | Measurement | Target (sharp, SNR ≥ 20 dB) | Target (JPEG q50, blur 1) |
|---|---|---|---|
| A | error on σ_n | < 10% | < 25% |
| C | RMS edge position error | < 0.05 px | < 0.15 px |
| C | error on σ_b | < 15% or < 0.1 px | < 25% |
| D | segments: recall, endpoint error | > 95%, < 0.5 px | > 85%, < 1 px |
| D | corners: detection, position, sharp/rounded correct, radius | > 95%, < 0.2 px, > 95%, ± 10% | > 85%, < 0.5 px, > 85%, ± 20% |
| D | circles / ellipses (arc ≥ 120°): center, axes, angle | < 0.1 px, < 1%, < 1° | < 0.3 px, < 3%, < 3° |
| D | **false detections** (significant guides per MP on pure noise, texture, JPEG blocks, gradients) | ≤ 1 | ≤ 1 |
| F′ | thin strokes, text, dots: correct connected components, width | 100%, ± 0.2 px | > 95%, ± 0.4 px |
| G–I | primitives recovered with the right type | > 90% | > 75% |

**Stage C measurements (P2)**, via `openvectorizer edges`: 12 scenes of 256 px per condition, each with a polygon, a disc, an ellipse and a rounded-corner polygon in randomly drawn colors (sRGB distance 0.35 to 0.9 from the background). The error is the distance from each detected point to the exact contour; points within 4 + 2.5 σ_b px of a sharp corner are detected but not measured (a blurred corner is no longer on its contour). The signal-to-noise ratio is 20 log₁₀(contrast / noise σ) for the weakest edge in the scene. Recall is 100% in all conditions.

| Condition | RMS error (px) | predicted (px) | estimated σ_b (mean ± RMS error) | False points per MP |
|---|---|---|---|---|
| sharp | 0.006 | 0.008 | 0.04 ± 0.09 | 0 |
| sharp, 40 dB | 0.009 | 0.010 | 0.05 ± 0.09 | 0 |
| sharp, 30 dB | 0.023 | 0.023 | 0.06 ± 0.10 | 10 |
| sharp, 20 dB | **0.062** | 0.061 | 0.08 ± 0.14 | 51 |
| blur 0.5 | 0.006 | 0.009 | 0.50 ± 0.03 | 0 |
| blur 1 | 0.007 | 0.013 | 1.00 ± 0.02 | 0 |
| blur 2 | 0.022 | 0.047 | 2.01 ± 0.02 | 0 |
| blur 1, 30 dB | 0.034 | 0.031 | 1.00 ± 0.03 | 9 |
| JPEG q90 | 0.045 | 0.113 | 0.14 ± 0.18 | 4 |
| JPEG q50 | 0.121 | 0.124 | 0.56 ± 0.60 | 374 |
| JPEG q50, blur 1 | 0.119 | 0.136 | 1.15 ± 0.20 | 360 |
| JPEG q30, blur 1 | 0.182 | 0.143 | 1.19 ± 0.28 | 899 |
| JPEG q50 simulated 4:2:0, blur 1 | 0.131 | 0.143 | 1.23 ± 0.29 | 240 |

- **Position, sharp target (< 0.05 px)**: met down to 30 dB. At exactly 20 dB, 0.062 px: this is the noise floor (0.61/SNR for Devernay at σ₀ = 1, slightly less for the erf fit over 9 columns), which the prediction gives to within 1%. The target is met from about 22 dB upward; below that, it is the exact per-point variance that matters for stages G and H.
- **Position, JPEG q50 + blur 1 target (< 0.15 px)**: 0.119 px, met. Sharp JPEG images are at 0.12 px (the remaining echoes weigh on the mean); at quality 30, 0.18 px.
- **Blur (< 15% or < 0.1 px; < 25% for JPEG)**: 6%, 2% and 1% at σ_b = 0.5, 1, 2. On sharp edges, 0.09 px RMS error: below 0.1 px, narrowly (§5.5). JPEG q50 + blur 1: 20%.
- **False detections** (512 px images with no edge at all, per MP): white noise of 2 codes, 0; of 10 codes, 55 points in 16 chains, 1 of which has at least 8 points; ×2 upscaled noise, 62 points; texture (20-code noise blurred at 1.2 px), 109 points; gradient, 0; JPEG q50 gradient, 0; JPEG q30 gradient, 640 points in 175 chains, all shorter than 8 points. These rates are those set by p_H and p_L; the "≤ 1 per MP" target applies to the stage D guides, which the NFAs will validate. **One case fails**: 10-code noise compressed as JPEG q50 gives 10⁵ points per MP. Its 8×8 blocks are genuine contrasted patterns, and the scale factor (8) is not enough; it is a matter for local thresholds (P7) or Clean-up. **P7**: 5,087 points per MP with local thresholds (§12.6).
- **Thin strokes**: §5.7.

**Stage D measurements (P4)**, via `openvectorizer detect`: the same 12 scenes of 256 px per condition (12 polygons, 12 circles, 12 ellipses, 12 polygons with rounded corners of radius 7 to 14 px; 113 sides of at least 15 px, 113 sharp or rounded corners). A segment is recovered if it covers half of the side (within 3° and 1.5 px); the endpoint error is measured at the vertex (sharp corner) or at the tangent point (fillet), hence after segments are attached to corners. A corner is found if within 3 px + r/2 of the vertex.

| Condition | Segments: recall, endpoints RMS | Corners: found, position, sharp/rounded correct, radius error | Circles: center, radius | Ellipses: found, center, axes, angle |
|---|---|---|---|---|
| sharp | 100%, 0.016 px | 100%, 0.006 px, 100%, 0.3% | 0.001 px, 0.00% | 12/12, 0.001 px, 0.00%, 0.00° |
| sharp, 30 dB | 99%, 0.54 px | 97%, 0.024 px, 100%, 0.8% | 0.005 px, 0.00% | 12/12, 0.004 px, 0.01%, 0.02° |
| sharp, 20 dB | 98%, **0.60 px** | **94%**, 0.072 px, **94.3%**, 2.2% | 0.011 px (11/12) | 10/12, 0.013 px, 0.02%, 0.05° |
| blur 1 | 100%, 0.026 px | 100%, 0.010 px, 100%, 0.4% | 0.001 px | 12/12, 0.001 px, 0.01%, 0.00° |
| blur 2 | 99%, 0.55 px | 98%, 0.031 px, 100%, 0.9% | 0.003 px | 12/12, 0.003 px, 0.02%, 0.01° |
| JPEG q90 | 98%, 1.8 px | 97%, 0.14 px, 95.5%, 2.1% | 0.007 px | 12/12, 0.007 px, 0.02%, 0.03° |
| JPEG q50 | 98%, 2.8 px | 94%, 0.18 px, 95.3%, 3.8% | 0.025 px | 11/12, 0.25 px, 0.17%, 0.09° |
| JPEG q50, blur 1 | 98%, **2.6 px** | 93%, 0.16 px, 96.2%, 3.3% | 0.082 px, 0.06% | 11/12, 0.022 px, 0.05%, 0.09° |
| JPEG q30, blur 1 | 97%, 3.8 px | 94%, 0.29 px, 96.2%, 5.8% | 0.12 px | 8/12, 0.054 px, 0.09%, 0.17° |

- **Sharp targets (SNR ≥ 20 dB)**: met without noise, with blur, and at 30 dB (except endpoints at 30 dB, 0.54 px for 0.5). At exactly 20 dB, three misses: endpoints 0.60 px (target 0.5), corners found 94% and sharp/rounded 94.3% (target 95%). These are mostly the acute corners of the lowest-contrast scene (the SNR is that of the weakest edge) and a few sharp corners seen as rounded (r ≈ 2 px): the locus model is calibrated without noise.
- **JPEG q50 + blur 1 targets**: everything is met (segments 98% > 85%, corners 93% > 85%, position 0.16 < 0.5 px, sharp/rounded 96% > 85%, radius 3% < 20%, circles and ellipses well below the thresholds) **except endpoints**: 2.6 px RMS for a 1 px target. The error comes from a few 130 to 140° fillets judged sharp (their sagitta, 0.6 to 0.8 px, is below the JPEG noise of 0.16 px × κ_c): the segment then stops at the virtual vertex, 3 or 4 px from the tangent point, and a small number of half-found segments weigh on the root mean square.
- **Extras** (over 12 scenes): 0 when sharp and blurred; at 20 dB, 3 segments, 1 arc, 1 blob; in JPEG q50 + blur 1, 10 segments, 3 corners, 7 arcs (pieces of roundings or of echo edges).
- **False detections** (512 px structureless images, guides per MP): white noise of 2 and 10 codes, JPEG q50 noise, gradient and JPEG q50 and q30 gradients: **0**. ×2 upscaled noise: 1.0 (one blob). Texture: **1.9** (blobs): the ≤ 1 target is not met on texture. Mean over the eight types: 0.36 per MP. No false segment, corner or arc.

### 13.2 "Reported defects" battery

One generator per defect reported during testing, with a pass/fail criterion, run at every phase:

| Defect | Scene | Criterion |
|---|---|---|
| Geometry on gradients | gradient background, solid shape on top | 0 guides followed on the bands; shape contour followed |
| Contour of a gradient-filled shape | rectangle and circle in gradient on a plain background | guides followed on the contour, 0 on the internal bands |
| Long lines and circles missed | circle with diameter 60% of the image side, contrast ΔE = 0.05, + small details | large circle followed |
| Interrupted lines | a line cut by 3 shapes | a single shared line (deviation < 0.1 px) |
| Unfollowed ellipse | circle cut by 2 to 4 bands | a single circle shared by all the pieces, to within 0.1 px |
| Seams | adjacent dark shapes; blue/gray with a fringe | excess color difference on shared boundaries, relative to the interior of the regions (definition of §8.3), < ΔE_min, rendered at 1× and 4× |
| JPEG artifacts | colored petals in JPEG q50, at Scale = 0 and 0.3 | no spurious region (echoes removed by the perceptual floor, denoising and blending-region merging); mean ΔE ≤ 1.1 × that obtained on the PNG |
| Small detail breaking the symmetry | **sharp** symmetric shape, notch of depth 0.5 τ_perc then 2 τ_perc | symmetry recovered at 0.5 τ_perc; notch kept at 2 τ_perc |
| Thin shapes | 300 × 3 px stroke; 8 px text; 1 px gray rule between white and black | stroke width within ± 0.2 px; legible letters, no filled-in counter; rule kept |
| Pixel art | fake pixel art (non-integer upscale, blur, drift, JPEG); scenes, gradients, noise, a JPEG's block grid | grid and cells recovered; none of the others taken for pixel art (`pixel/tests.rs`) |
| Small neighboring element of a large shape | dot of an "i" 2 px from a large circle | the dot is kept at every Scale value |
| Progressive simplification | logo tested at Scale = 0, 0.25, 0.5, 0.75, 1 | node count decreasing (rank correlation ≤ −0.9, §3.5) |
| Icons on a transparent background | anti-aliased icons on alpha | no fringe; edge at the 50% alpha crossing, within 0.1 px |
| Local adaptation | half texture, half logo | guides followed per unit area on the texture side ≤ 50% of those on the logo side; on the logo side, result identical to that of the logo alone |

### 13.3 Non-regression benchmark

The 515 cases (`openvectorizer eval testdata --baseline testdata/baseline.json`):

- mean ΔE ≤ 0.927, p95 ≤ 2.93 (current values);
- **per image**: no image degraded by more than 10% in ΔE;
- additional tracking: node count, SVG size, share of contour length emitted as lines, arcs or ellipses.

This benchmark consists mostly of synthetic renders. It is not enough for real images, hence points 13.4 and 13.5.

### 13.4 Round-trip corpus and real images

- Renders of freely licensed icons and emojis (Noto Emoji and Material Symbols, Apache-2.0) at several resolutions, with and without JPEG. We compare against the original SVG:
  - Chamfer and Hausdorff distances of the contours;
  - corner precision and recall at 1–2 px;
  - node count;
  - share of regularized primitives.
- The data are downloaded on demand and never committed. The research datasets (YorkUrban, Prasad, Fornaciari, BIPED) are used occasionally, locally.
- **Comparison with open-source vectorizers** (VTracer, Potrace for black and white, AutoTrace), locally: some twenty freely licensed images. Measurements: ΔE, segments, time, visual A/B comparison. Objective: ΔE and segments at least as good on 60% of the images, and no image noticeably worse to the eye. Detailed protocol: [`COMPARISON.md`](COMPARISON.md) (P8; not yet run).

### 13.5 Performance, memory, robustness

- **Per-stage timers** in `eval` (native, release) and in the WASM worker (`performance.now()`), plus a memory probe (`memory.buffer.byteLength`), from phase P1 onward.
- **Downscaling beyond the cap** (§12.5): on five 16 MP images, ΔE, node count, time and memory as a function of the cap, to set the web and desktop defaults.
- **Stress tests**: a 2 MP photo, a 4000 px boundary, a 16 MP image (capping path). In continuous integration, assertions apply to the counted **work units**, which are deterministic; times are measured and published, but only cause failures in local release-mode measurements.
- **Edge cases**: 1×1, 1×N, fully transparent or constant image; NaN propagation.
- **Debug output**: an SVG of edge points, chains, guides (with covariance ellipses) and dynamic-programming breaks, for development.

### 13.6 Determinism

Golden test: hash of the SVG on a small corpus, **bit-identical** natively and in WASM (`wasm-pack test --node`), for the Logo and Illustration presets. The Photo preset still goes through the VTracer dependency, beyond the reach of `core`'s rules. **P8**: VTracer removed, the golden test covers all three presets (15 SVGs).

**Done in P7**: `scripts/golden-wasm.sh`, in `scripts/check.sh`, compares the SVG hashes of five small scenes (Logo and Illustration) between the native build and the WASM engine compiled for node (without `wasm-pack`); identical, with `simd128` as well as without (§12.6).

---

## 14. Rust implementation

### 14.1 Modules and dependencies

The layer order is num → raster → edges → topo → detect → guides → repair → trace → regular → svg, with no reverse dependency. Topology (posterization) comes before the detectors, since they use the topological junctions; the F′ repair comes after the guides. The coverage rasterizer is in `raster/`, and the J verification loop (which may re-run a tracing) in `trace/`, so that `svg/` does not depend on `trace/`.

| Module (crate `core`) | Content |
|---|---|
| `num/` | Own transcendental functions (§14.4), erf, inverse normal CDF; deterministic selection (fixed-pivot quickselect) for medians; fixed-size matrices; closed-form 2×2 eigenvalues, symmetric 3×3 (Jacobi), non-symmetric 3×3 (cubic + inverse iteration); Cholesky and LDLᵀ (banded or not); Householder QR; generic `lm`; stable roots; ln Γ (Lanczos); log binomial tail (recurrence on the term ratio, never computing 1 − tail); FFT; union-find; PCG32; total ordering. Each solver arrives in the phase that first uses it, with its tests. |
| `raster/` | `Plane<T>`, Oklab and Jacobian, Gaussian and derivative filters, bands, pyramid, noise model, input classification; **coverage rasterizer** (flattened lines, arcs and Béziers, analytic per-pixel coverage, shape-by-shape compositing) for J verification, seam measurement and tests |
| `edges/` | generalized tensor, NMS, Devernay, chaining, hysteresis, per-point analysis, partial area, erf, Steger |
| `detect/` | segments, junctions, arcs, circles, ellipses, grouping, blobs, NFA |
| `guides/` | guide arena, merging, statuses, edit migration; the exported type stays in `guide.rs` |
| `topo/` | posterization, regions, shared boundaries (extracted from `planar.rs`) |
| `repair/` | F′ repair via reversible overlays |
| `trace/` | association, dynamic programming, Béziers, joint fitting |
| `regular/` | relations, per-component solving, repetitions (takes over `shape.rs`, `repeat.rs`, `align.rs`) |
| `svg/` | output, anti-seam, `<use>` (extracted from `planar.rs`) |
| `calib/` | calibration tables (Devernay, c(φ), Steger, κ_c, σ_sys, blurred corner) **generated** by a fixed-seed tool in the repository, and committed as Rust code; the tool is re-run when a localizer changes. Since the localizers themselves use these tables, the tool runs them in "identity tables" mode (no correction) to avoid circularity |

### 14.2 Time budget

1920×1080 image (2 MP), single-threaded WASM. Reference scalar throughputs are 0.5 to 1.5 billion simple operations per second; SIMD speeds up filters by 2 to 4× [R5 §3.1].

| Stage | Operations per pixel (order) | Total | Scalar | SIMD |
|---|---|---|---|---|
| Oklab + Jacobian + noise | ~75 | 0.15 G | 100–300 ms | 60–150 ms |
| Gaussian σ₀ (9 taps × 2 passes × 3 channels), differences, tensor, NMS | ~100 | 0.2 G | 130–400 ms | 50–150 ms |
| Pyramid (⅓ of the previous) + Steger and blobs on L, including Steger at level 0 for thin strokes (Hessian by 3-point differences on smoothed L) | ~85 | 0.17 G | 110–340 ms | 50–140 ms |
| Per-point analysis (5 to 30% of pixels × ~300 ops) | — | 0.03–0.2 G | 20–400 ms | 20–300 ms |
| Chaining, D detectors | per point | ~0.05 G | 30–100 ms | 30–100 ms |
| Posterization (existing) | measured | — | 80–200 ms | 80–200 ms |
| Association, G–J (breakdown below) | per boundary point | ~0.3 G | 200–600 ms | 200–600 ms |
| **Total** (excluding Clean-up) | | | **≈ 0.7–2.3 s** | **≈ 0.6–1.6 s** |

G–J breakdown for a 2 MP image with N ≈ 10⁵ boundary points (photo case; a logo has 10 to 20 times fewer), i.e. N_c ≈ 10⁴ nodes:

| Item | Computation | Total |
|---|---|---|
| Dynamic programming, fast ranking | 10⁴ nodes × 8 spans × (line, circle, guide, linear Bézier ≈ 1000 ops) | ~0.08 G |
| Dynamic programming, exact dead-zone cost | 10⁴ nodes × 8 spans × 2 models × ~64 points × ~10 ops | ~0.1 G |
| Ellipses | only on spans that turn ≥ 120° or carry a guide | < 0.01 G |
| Schneider + SDM on the retained spans | 10⁵ points × 4 iterations × ~50 ops | ~0.02 G |
| Joint fitting | 10⁵ points × bandwidth² (≈ 36) × 10 iterations | ~0.04 G |
| Association and J verification | pixel bands around the boundaries | ~0.05 G |

**Objectives** (Balanced mode, 2 MP, excluding Clean-up): ≤ 1.2 s with SIMD and ≤ 2.5 s scalar. For re-running G–J after a slider move (§14.6): ≤ 300 ms on the Logo and Illustration corpus, whose boundaries are 10 to 20 times shorter than those of a photo. The current bilateral denoising (up to 7×7 with exponentials, of the order of 500 operations per pixel) alone costs about 1 G operations when enabled. It will need optimizing (separable approximation, exponential table), or enabling by default only when the measured noise justifies it. These figures are estimates, replaced by measurements from phase P1 onward.

**Measured in P2** (native, single thread, 1920×1080 scene with 60 shapes, best of three passes):

| Stage | Sharp image | Blurred 0.7 px + 3% noise | JPEG q60 |
|---|---|---|---|
| A–B: classification, Oklab, noise, smoothing, pyramid | 291 ms (of which noise 209) | 236 ms | 277 ms |
| C: tensor and NMS | 23 ms | 54 ms | 24 ms |
| C: chaining and hysteresis | 2 ms | 6 ms | 7 ms |
| C: per-point analysis (14,600 points) | 39 ms | 79 ms | 65 ms |
| C: thin strokes | 24 ms | 84 ms | 46 ms |
| **C total** | **88 ms** | **223 ms** | **142 ms** |

Per-point analysis costs 3 to 5 µs per point (about 400 pixel reads, plus the erf fit when chosen): ten times the 300-operation estimate, and the first item to optimize in P7 for photos (10⁵ points and more). Noise estimation (P1) is the heaviest item overall.

**Measured in P4** (same 2 MP scene, best of three passes; the measurement machine is noisy, ±20%): stage D 75 ms on the sharp image (orientations 5, whole conics 17, segments 1, corners 2, arcs and grouping 17, blobs 33), 48 ms in JPEG q60. Full vectorization of this scene takes 665 ms, of which 75 ms for stage D and the junctions (+12%). On the 515-case benchmark, stage D (with the junctions) takes 1.6 s out of the 11.7 s of the sharp renders (14%). On hatched drawings (10⁵ to 2·10⁵ edge points at 0.75 MP), 100 to 300 ms: arc grouping dominates there. Memory: 22 bytes per edge point (weight, orientation, flags, grid) and, for blobs, two f32 planes per scale of level 0 (Laplacian and smoothed plane), i.e. about 40 MB transient at 2 MP, freed before posterization; process peak 148 MB on the measurement above.

**Measured in P7**: 577 ms natively and **717 ms in WASM SIMD** for the sharp scene, 1.1 to 1.2 s in WASM SIMD for the noisy or JPEG scenes; breakdown and optimizations in §12.6.

### 14.3 Explicit bounds

Every pairwise or dynamic-programming stage has a cap. Beyond it, it degrades gracefully and counts the occurrence.

| Stage | Bound |
|---|---|
| Segmentation dynamic programming | nodes = candidate breaks (≥ 1 every 16 points); ≤ 8 intervals per span; window W = 200–400 points; ≤ 2 starts |
| Chaining | bucket sort, linear |
| Segment merging, arc grouping, multi-scale merging | spatial grid + angle bins; ≤ 16 partners per element; ≤ 10⁶ tests in total |
| Association | banded dynamic programming |
| Relations | ≤ 16 partners per primitive; per-component solving ≤ 200 unknowns |
| Symmetries and repetitions between regions | size and signature buckets; ≤ 10⁵ pairs checked |
| Work per boundary | budget in cost evaluations; fallback to Béziers only (§10.1) |
| Shared joint fitting | component ≤ 50 boundaries and 200 shared parameters, otherwise alternation (§10.5) |

### 14.4 Determinism

- **Transcendental functions** (exp, ln, ln1p, atan2, sin, cos, cbrt, pow, hypot, ln Γ): `num/` provides its own pure-Rust versions. They are ported from the sources of the `libm` crate (MIT, derived from musl and FreeBSD) and credited in `THIRD_PARTY.md`. The `std` versions and `mul_add` are banned in `core` by the clippy rule `disallowed-methods`, active from phase P0. Otherwise, a one-bit difference between the native maths library and the WASM one would flip discrete decisions: thresholds, NFAs, the dynamic-programming minimum, the greedy order.
- **SIMD**: filters are written as element-wise loops ("shifted axpys", §18.1, R3). Rust does not reassociate floats and never contracts them into FMAs, so the compiler can vectorize these loops without changing a single bit: there is only one code path, and enabling `simd128` does not change the result. Explicit intrinsics are used only as a last resort, with a bit-exact equality test against the plain loop. No relaxed-SIMD.
- **Order**: every greedy or sorted stage uses `total_cmp` + an index as a tie-breaker. NaNs are excluded before any sort (debug assertion). No `std` `HashMap` in `core`: sorted arrays, `BTreeMap` or fixed hashing.
- **Bands and tiles**: no effect on the result. Chaining and hysteresis are done on the global list.
- **Randomness** (k-means, possible RANSAC): PCG32 seeded from the image and the settings.

### 14.5 Memory

A 2 MP f32 plane = 8 MB. WASM memory never shrinks: the peak is permanent for the tab.

| Item | Size at 2 MP |
|---|---|
| Source image + Oklab (3 planes) + Oklab smoothed at σ₀ (3 planes, §5.1) | ~58 MB |
| σ₀ computation band (128 rows, ~10 planes) | ~10 MB |
| Pyramid (3 channels, ⅓) | ~8 MB |
| Edge points (~50 B × 0.1–0.6 M) | 5–30 MB |
| Posterization (labels, components, denoised copy) | ~40 MB |
| G–J (boundary points, prefix sums, banded matrices, topology copy) | 30–40 MB |
| **Peak objective** | **≤ 200 MB at 2 MP, ≤ 300 MB at 4 MP, ≤ 500 MB at 8 MP (Precise)** |

These figures are measured from phase P2 onward (§13.5). The per-mode resolution caps (§12.5) bound the case of very large images.

**Measured in the memory round** (docs/research/09-memory.md §3; heap above the input, native): 2 MP scenes 101–119 MB (process 213 MiB, WASM 136–153 MiB), within the objective; photos at the 4 Mi px cap 178–924 MB (WASM 183–894 MiB). On photos the peak follows the output, not the pixels: the boundaries of the topology (kept by the session), the plans of every run until stage I and stage I's candidate pairs. The objective of 300 MB at 4 MP holds for scenes and simple photos, not for the busiest ones (door: 971 k segments, 28 MB of SVG).

**Safety net.** After stage F the session estimates the peak of the vectorization from the pixels processed, the boundary points of the topology and the runs on a real edge (40, 210 and 3700 bytes each \[calibration], within ±14 % of the measured peaks). Above **1 GiB** \[budget] it drops its stages and runs them again on the image reduced to the cap that brings the estimate under 85 % of the budget (at least 1 Mi px, at most four times), a deterministic function of the image and the settings. `Stats.memoryPixels` reports the pixels processed and the interface shows a one-line message. Pixel art is never reduced. No benchmark image is affected. Cost: the abandoned stages (the door at 8 Mi px takes twice the time of a direct 4 Mi px run, and its first attempt sets the WASM peak, 1060 MiB).

**Relevance cues** (§7.4): the session keeps eight numbers per edge chain and, per edge point, its
persistence and surround energy (5 bytes); the ¼ planes live only during the raster stage. Measured
(`perf --memory`): the door 497 → 500 MB at peak, session 221 → 224 MB; the rusty chain 543 → 546 MB,
240 → 243 MB; within the estimate (500 and 571 MB), not recalibrated.

**Measured in P2** at 2 MP: source 8 MB; Oklab and smoothed Oklab 50 MB; pyramid 8 MB; stage C transient 27 to 30 MB, of which 25 MB for the three stabilized detection planes (M1), freed before per-point analysis; result 1.1 MB for 14,600 points (74 bytes per point). That is about 95 MB at peak for stages A to C, within budget.

### 14.6 Stage cache

The WASM module exposes an `Analysis` object that keeps stages A to F″. Its **key** is explicit: image hash, Clean-up, Detail, palette (number of colors and edits), stacking and quality mode. Everything that depends on other settings is outside the cache:
- small-region merges (§3.5), which depend on Scale, are done in G–J on a copy of the topology;
- the F′ repair is accepted by a slider-independent criterion (§8.2) and stored as per-guide overlays. Disabling or forcing a guide only applies or removes its overlay.

A change of Geometry, Scale or Smoothing, or a corner or guide edit, only re-runs G–J. Without this cache, interaction would be slower than today. The cache is designed from phase P5a, so that P6 does not break it. The worker explicitly frees the previous `Analysis` object (`free()`) when the image changes, since WASM memory is never returned.

**Done in P5a.** `core::Session` keeps stages A to F″ (image, analysis, edges, guide arena with the junctions, cleaned image, palette and label map); `Session::trace` runs G to J; `vectorize` is the composition of the two (test: bit-identical SVG to a fresh computation after a change of Geometry, Scale or Smoothing). Key: Clean-up, Detail, minimum area, number of colors and palette edit (those the palette reads); stacking and seam filling only affect output, outside the key. The WASM module exposes the `Analysis` class (`new`, `reusable`, `vectorize`); the worker keeps the latest one, reuses it for the same image (identified by `ImageData`) and an equal key, and calls `free()` on the old one before creating another. The Photo preset remains uncached (P8: it has the cache like the others, §12.7). The association (index of edge points) is redone on every tracing: a few milliseconds.

**Done in P5b.** The span-cost memo (R7, §10.7) is stored in `Session` (two generations, hash of each span); a second tracing after a Geometry change gives a bit-identical SVG to a fresh computation (`eval --retrace`).

**Done in P6a.** `Session` also keeps the topology (`planar::Topology`: components, cycles, boundaries with their points, variances, matched edge points and statuses): cycle construction and association are no longer redone by G–J. When the edge log is requested (tests, `detect`), the topology is rebuilt for that tracing only. Cost: the boundaries' memory stays allocated as long as the session lives. **Memory round**: the session keeps one topology, keyed by what it was built from (applied repairs, Scale merges, crack log); a tracing whose small-region merges differ from the kept one's drops it before building its own, and the next tracing reuses it while the key holds. The tracing's working copy shares the per-point data of the runs with it (copy on write). The span memo is bounded at 64 MB (estimated bytes; the oldest spans of the older generation go first), which only costs recomputations: results do not change. Everything else the session keeps (Oklab planes, edge points, cleaned image, base labels, raw detections) is read by re-association, the inspection overlays or a renewal, and stays. The web worker is replaced when a new image arrives after one whose WASM memory passed 512 MiB, which gives that memory back.

### 14.7 Numerical robustness

- Hartley normalization before any conic; denormalization afterwards.
- 2×2 eigenvalues: closed form with the stable eigenvector (choose the pair with the larger norm), with no division when Sxx ≈ Syy and Sxy ≈ 0.
- Polynomial roots in stable form, q = −½(b + sign(b)√Δ).
- Guard on every division by a denominator that may vanish (Devernay, Schneider, Halíř–Flusser), with a documented fallback.
- Solver tests: reconstruction A = VΛVᵀ, ‖VᵀV − I‖ < 10⁻¹², fixed-seed random matrices.

---

## 15. Licenses and sources

Rule: **permissive** code may be read and translated, citing the source in `THIRD_PARTY.md` and at the top of the file. For **copyleft** and unlicensed code, we implement from the paper only, without having the code open, and cite the paper in a comment [R5 §2].

| Module | Readable sources (permissive) | Paper only |
|---|---|---|
| Mathematical functions | `libm` (MIT, derived from musl) | — |
| Filters, pyramid | imageproc (MIT), OpenCV (Apache-2.0), VLFeat (BSD-2) | Young–van Vliet |
| Sub-pixel edges | Canny from OpenCV and imageproc; partial area: `subpixel-edges` (MIT) | Devernay 1995, IPOL 2017 (AGPL code) |
| Thin strokes | scikit-image Hessian (BSD-3) | Steger 1998 (ImageJ code, GPL-2) |
| Segments | OpenCV's `lsd.cpp` (permissive rewrite), ED_Lib/EDLines (MIT), ELSED (Apache-2.0) | LSD IPOL (AGPL code) |
| Corners | scikit-image Förstner (BSD-3), OpenCV cornerSubPix | Förstner & Gülch 1987 |
| Ellipses | EDCircles (MIT), OpenCV fitEllipseDirect, scikit-image EllipseModel | ELSDc (AGPL), AAMED (GPL-2), Fornaciari (unlicensed), Kanatani (terms unspecified) |
| Blobs | scikit-image blob_log/doh, VLFeat `mser.c` | — |
| Tracing, posterization | VTracer and visioncortex (MIT), ImageTracer.js (Unlicense) | Potrace 2003 (GPL) |
| Béziers, arcs | curve-fit-nd (BSD-3), kurbo (MIT/Apache), lyon_geom (MIT/Apache), FitCurves.c (Graphics Gems) | — |
| Regularization | — | GlobFit 2011 (unlicensed), Hoshyari 2018, CGAL regularization (GPL-3) |

**Pitfalls noted** [R5 §1–2]:
- `pytlsd`: MIT-licensed repository, but it includes `lsd.cpp` under AGPL;
- `h3ct0r/fast_ellipse_detector`: MIT label on unlicensed code;
- `ridge-detector`: MIT-licensed, but derived from GPL-2 code.

We therefore always read the file headers. No active patent is known on the retained methods. Microsoft's patent on Kopf-Lischinski (pixel art) must be checked before any depixelization; the pixel-art mode of §4.1 does not depixelize (polygons on the grid, uniform optional rounding).

---

## 16. Construction plan

The leads of §18 are attached to their phase. Each phase ends with:
- its synthetic tests (§13.1) and the defect battery (§13.2), even if partial;
- the non-regression benchmark;
- the timers and the memory probe;
- `scripts/check.sh` green.

Phases P3 onward improve the existing pipeline piece by piece, instead of building a second complete pipeline alongside it.

| Phase | Content | Exit criterion |
|---|---|---|
| P0 | `Plane`, conversions, transcendental functions + clippy rule, PCG32, total ordering, scene generator, build settings and width rules (R10), table-based bilateral filter (R8); new `baseline.json` reference recorded after switching to our own transcendental functions (the last bits change) | unit tests; clippy rule active |
| P1 | Oklab and Jacobian, noise model, input classification, band-wise Gaussians, pyramid, timers | σ_n within 10%; filters matching the analytic reference; times measured |
| P2 | Sub-pixel edges, chaining, per-point analysis, variance, Steger; σ_sys calibration; debug output | C targets; memory measured |
| P3 | Association and real edge / posterization edge status, **wired into the current pipeline** in place of `edges.rs` (SOFT_EDGE); coverage rasterizer and seam measurement | "gradients" battery case: no old-fitter geometry on the bands; no ΔE regression |
| P4 | Segments, corners, fillets, arcs, circles, ellipses, blobs; guide arena; all displayed as Candidates | D targets, including false detections |
| P5a | §3 criterion (dead zone included), dynamic programming (lines, arcs, "on-guide", linear then Schneider Béziers), Followed/Candidate statuses in the interface, edit migration, design of the `Analysis` cache | "interrupted lines", "unfollowed ellipse" and "small detail" cases (notch at 0.5 τ_perc on a sharp shape); ΔE ≤ reference; migration ≥ 95% |
| P5b | Ellipses in the dynamic programming, SDM, G1 joint fitting (Schur, shared components), bridging | G targets; G–J re-run ≤ 300 ms |
| P6a | Global regularization, `<use>` repetitions | I targets; "symmetry" and "progressive simplification" cases; SVG size decreasing |
| P6b | F′ topology repair (overlays), small-region merging | F′ targets; "small neighboring element" case |
| P7 | Local thresholds, Quality/time setting, SIMD, denoising optimization | 2 MP ≤ 1.2 s with SIMD (Balanced) |
| P8 | Removal of the old code and the replaced constants; evaluation on photos (Photo preset); comparison with open-source vectorizers | no unlabelled constant; decision on the Photo preset |

---

## 17. Risks and open questions

1. **NFA background model on flat images**: on flat areas, posterization or JPEG blocks, orientations are neither independent nor uniform. Block alignments may appear significant. Remedies: calibrating ε on such images, empirical distribution, perceptual floor. Target: ≤ 1 false detection per MP (§13.1).
2. **Localization space** (§5.5, point 4): confirmed in P2 for edges blended in gamma sRGB (0.006 px versus 0.042 px in Oklab). Still open for optical blur in linear light (0.09 px in both spaces).
3. **Variance formula** (§5.6): measured in P2. It underestimates the Devernay variance by a factor of 1.63; the factor is tabulated, and the corrected prediction then follows the measurement to within 1% at 30 and 20 dB. For JPEG, it does not describe the error: a JPEG-specific σ_sys replaces it.
4. **1D profile analysis** (§5.1): measured in P2 on discs of radius 4 to 35 px. Reading along the axis adds a term κ s² tan²φ, modeled and subtracted; the tabulated residual is 0.16 κ px² for Devernay (0.016 px on a disc of radius 10 px).
5. **Local complexity law** (§12.2): no reference, to be calibrated.
6. **Cost on photos**: bounds of §14.3 and Bézier fallback; the Photo preset is switched only after measurement (P8). **P8**: switched; time and size better than VTracer, but memory exceeds the objective (1.26 GB at 3.7 MP, §12.7).
7. **Topology repair** (§8.2): the newest of the stages, with no direct reference in the literature. The ΔE acceptance criterion is simple; its side effects on neighboring boundaries need watching.
8. **Seams**: the current strategy (gap-filling strokes) remains necessary. Its measurement (§13.2) will tell whether stacked mode should become the default.
9. **Gradients**: the "posterization edge" status prevents false geometry; rendering gradients in SVG remains a separate step.
10. **Downscaling beyond the cap** (§12.5): decision taken, the whole pipeline runs on the downscaled image. The per-platform caps (web and desktop) remain to be set using the §13.5 test.
11. **Blurred sharp corner** (§6.3): the observed-locus model of a blurred corner is tabulated by simulation; its validity for non-Gaussian blurs (JPEG, rescaling) remains to be measured.
12. **Dead zone** (§3.5): it makes deviations below τ_perc free. The per-shape color budget and the protection of significant guides limit abuse; their default setting is calibrated on the corpus.

---

## 18. Leads from the final review

The final review (Fable agent) proposed 22 leads, detailed in [`docs/research/06-improvement-ideas.md`](research/06-improvement-ideas.md). They fall into two groups.

### 18.1 Adopted optimizations

They do not change the method. Some change the last bits of a computation (order of operations, table instead of a function): they are then adopted **as the definition** of the computation, and the result remains identical between native and WASM.

| Lead | Content | Replaces or refines | Phase |
|---|---|---|---|
| R1 | NMS without angle or second square root: dominant axis ⇔ g11 ≥ g22; comparison on λ+; early rejection if g11 + g22 < L; normal computed only at the maxima | §5.3 | P2 |
| R2 | Activity map by 8×8 tiles (min and max per channel over the source bytes): a tile whose bound λ+ ≤ 2 Σ_c (range_c · ‖k′‖₁ · ‖k‖₁)² is below L is skipped; the skip is exact. **P2**: done for zero-range tiles (§5.3) | §5.1 | P2 |
| R3 | Separable filters as element-wise loops ("shifted axpys"), circular buffer of 2r + 1 rows; symmetric form k_j·(x₋ⱼ + x₊ⱼ) | §5.1, §14.4, §14.5 (the 10 MB band becomes a few rows) | P1 |
| R4 | Pyramid: blur and 2×2 averaging in a single pass with stride 2 | §2, §5.1 | P1 |
| R6 | Block moments between two nodes, centred on their centroid, accumulated by translation: no more differences of large sums | §10.1 (replaces the block prefix sums) | P5a (done, §10.6) |
| R7 | Memo of span costs per boundary, kept between two G–J re-runs; the residuals depend on neither Geometry nor Smoothing; invalidation per "dirty" boundary | §14.6 | P5b (done, §10.7: by span hash rather than by "dirty" boundary) |
| R8 | Existing bilateral filter: table-based weights, interior without bounds checks, flat tiles skipped, sRGB encoding by threshold table without `powf` | §14.2 | P0 |
| R9 | Flat arrays (CSR) instead of `Vec<Vec<_>>`, edge points permuted into chain order, reused `Scratch` buffers, counting before allocation, fixed-size solvers, row index for chaining | §14.1 | throughout the phases |
| R10 | WASM build with `+simd128`, `+bulk-memory`, `+nontrapping-fptoint`, `+sign-ext`; explicit `u32`/`u64` wherever the width of `usize` matters; never sort on a non-unique key; native targets x86-64 and AArch64 only | §14.4 | P0 |
| R11 | Pratt/Taubin circle by Newton on the characteristic polynomial (Chernov); χ² thresholds and normal quantiles tabulated once | §10.1, §5.4 | P5a (done, §10.6), P2 |

### 18.2 Method alternatives, to be settled by measurement

Each is compared with the document's method, in the indicated phase, on the ground truth of §13.1 and the battery of §13.2. It is adopted if it reaches at least the same targets at lower cost, or better targets at comparable cost; otherwise the document's method stays in place. The result of each comparison is recorded here.

| Lead | Alternative | Current method | Decision test | Phase |
|---|---|---|---|---|
| M1 | Detection in a variance-stabilized space: S_c(v) = Σ_{u<v} 1/σ_c(u), a 256-entry table per channel; noise estimated in integers. The whitened tensor reduces to first order to ∇Iᵀ D⁻¹ ∇I, with no Oklab or Jacobian | Oklab + Jacobian + per-pixel whitening (§4.3, §5.2) | C targets and false detections; time and memory. **P1**: the "noise estimated on encoded values, free curve per class" half is adopted (§4.3); the detection space remains to be settled in P2 | P1–P2 |
| M2 | Threshold scale factor measured on the thresholded statistic trace(G), per pyramid level, from two low quantiles, with a consistency check | thresholds derived from white noise (§5.4) | false detections per MP on JPEG, upscaling, correlated noise | P1–P2 |
| M3 | Closed-form distribution of the largest eigenvalue, P(λ+/σ_g² > x) = x e^{−x/2} + e^{−x} for C = 3 (formula derived by the agent) | simulated table (§5.4) | Monte Carlo test of the formula; to be redone for C = 2 and 4 | P2 |
| M4 | Devernay on ln λ+, exact for a Gaussian step, which also gives the per-point blur at a single scale | parabola on λ+ and bias table; two-scale blur (§5.3, §5.5) | position and σ_b error; fallback at low SNR | P2 |
| R5 | Profiles read along the dominant axis, without interpolation | profiles interpolated along the normal (§5.1) | error on small circles; cost per point | P2 |
| M5 | Exact κ_c(n) over a finite span, 1 + 2 Σ (1 − k/n) ρ_k | asymptotic value (§3.2) | "thin shapes" and "small detail" cases | P5a |
| M6 | Jensen bounds W·max(0, √(J/W) − τ)² ≤ J_deadzone ≤ J_OLS, for an exact dynamic programming | inflated-variance ranking + two best models (§10.1); bounds derived by the agent | number of exact evaluations and result, at low and high Scale | P5a |
| M7 | Single Occam term (Laplace evidence) for free and "on-guide" models | λ·c(m) and min(λc, ln det …) (§3.3, §10.2) | full battery; recalibration of Geometry | P5b |
| M9 | Sampson distance everywhere, Eberly for verification and for very flat ellipses | Eberly in the refinement (§6.4) | accuracy on ellipses; cost | P5b |
| M8 | Type priors derived from the frequency of primitives in the round-trip corpus | taste values (§3.3) | representativeness of the corpus for logos | P6a–P8 |
| M10 | Costs N_c and n_type computed locally, before any local complexity law | λ_local = λ(1 + log(1 + κ_loc)) (§12.2) | "local adaptation" case | P7 |
| M11 | Denoising strength indexed on the measured noise, automatic for JPEG | constants of the current bilateral filter | "JPEG artifacts" case; setting conversion table | P7 |

**Results of phase P2** (`openvectorizer edges --compare`: 12 scenes of 256 px per condition, tables recalibrated for each variant when they depend on it; stage C time alone on a 1 MP scene, sharp image then noisy at 20 dB). RMS position errors in px.

| Lead | Decision | Measurements |
|---|---|---|
| M1 | **Adopted**: detection on the variance-stabilized encoded channels | Versus per-pixel whitened Oklab: sharp 0.0057 / 0.0049; 30 dB 0.023 / 0.027; 20 dB 0.062 / 0.063; JPEG q50 + blur 1: 0.119 / 0.138; simulated 4:2:0: 0.131 / 0.167; false points at 20 dB: 51 / 1,300 per MP; time: 26 / 26 ms (sharp), 85 / 112 ms (20 dB). Same targets or better, cheaper under noise, and no more per-pixel Jacobian. Cost: 25 MB of transient planes at 2 MP |
| M2 | **Adopted in a different form**: median of the smallest eigenvalue λ−, exactly exponentially distributed for C = 3 (§5.4) | False points on edge-free images: 12,700 per MP with it, 82,800 without; accuracy unchanged on the scenes. The proposed form (two low quantiles of trace(G)) is discarded: on a clean logo, the non-zero pixels are the feet of edges |
| M3 | **Adopted**: closed form for C = 3 (and C = 1), trace bound for C = 4 | Formula confirmed by simulation (4·10⁵ draws, deviations below 4 standard deviations at x = 2, 6, 12, 18). The thresholds then match the stated probabilities: 30% more false points than with the bound (12,700 versus 9,800 per MP), identical accuracy |
| M4, position | **Discarded**: parabola on E kept | Parabola on ln: sharp 0.0067 versus 0.0057; identical elsewhere. The parabola on E is exact on a sharp grid-aligned step (§5.3); the one on ln is exact only for a Gaussian profile |
| M4, blur | **Discarded**: two-scale blur kept | Curvature of ln at a single scale: sharp edge 0.06 ± 0.10 px versus 0.04 ± 0.09; equal at 0.5, 1 and 2 px; better in JPEG 4:2:0 (1.15 ± 0.23 versus 1.23 ± 0.29). No measurable time gain (25.8 versus 25.7 ms): no reason to change |
| R5 | **Adopted**: windows along the dominant axis | Versus the interpolated normal: sharp 0.0057 / 0.0084; σ_b of a sharp edge 0.04 ± 0.09 / 0.10 ± 0.14; 20 dB 0.062 / 0.057 (interpolation smooths the noise); time 26 / 39 ms. On small circles, the κ s² tan²φ term is corrected (§5.5) |
| Localization space (§5.5) | gamma sRGB confirmed | Oklab: sharp 0.042; blur 1: 0.142; time 76 ms |
| JPEG on L only (§5.5) | **Discarded**: three channels | L only: 0.150 versus 0.119 (JPEG q50 + blur 1); 0.159 versus 0.131 (simulated 4:2:0) |
| R2 | Adopted (simple exact form) | 26 ms versus 30 ms without tile skipping, bit-identical result |
| Localizer choice (§5.5) | By predicted variance | Devernay alone: 20 dB 0.072; blur 1 at 30 dB 0.056; JPEG 0.216. Partial area alone: sharp 0.004; 30 dB 0.066. Erf alone: sharp 0.019. Choosing by variance picks the best everywhere (0.0057, 0.023, 0.062, 0.034, 0.119) |

**Results of phase P5a** (515-case benchmark, segmented tracer; details in §10.6).

| Lead | Decision | Measurements |
|---|---|---|
| M5 | **Adopted** | ΔE 0.8684 with finite κ_c, 0.8694 with the asymptotic value; "small detail" case unchanged |
| M6 | **Adopted**: exact dynamic programming | Same ΔE (0.8684) as the inflated-variance ranking of §10.1, for 4.34 M exact evaluations of the dead-zone cost instead of 14.28 M |
| R6, R11 | Adopted | Accuracy tests (moments at 3,000 px from the origin, Pratt versus geometric residual) |
| R7 | Postponed to P5b | The `Session` cache (§14.6) is in place; the span memo requires a stable boundary identifier |

**Results of phase P5b** (515-case benchmark; details in §10.7).

| Lead | Decision | Measurements |
|---|---|---|
| M9 | **Adopted** for the segmentation's free ellipses (Eberly kept for flat ellipses, b < 0.2 a, and for drawing) | ΔE 0.8584 in both cases, nodes within 0.003%; tracing stage 21 s instead of 25 s |
| M7 | Not addressed | The guides' Occam term remains that of P5a; to be revisited with regularization (P6a) |
| R7 | Done | Memo in `Session`; G–J re-run after a Geometry change: median 21 → 18 ms, p95 106 → 103 ms; bit-identity verified on 513 cases |

**Results of phase P6a** (details in §11.5).

| Lead | Decision | Measurements |
|---|---|---|
| M7 | Not addressed | The guides' Occam term remains that of P5a; relations use the λ·q of §11.2 |
| M8 | Not addressed | The round-trip corpus (§13.4) is not in place: nothing to measure; the priors remain those of §3.3 |


**Results of phase P7** (details in §12.6).

| Lead | Decision | Measurements |
|---|---|---|
| M10 | **Mechanism done, not enabled** (`--experiment busy`) | The λ_local law does not remove geometry from foliage (λ × 10: 581 → 457 followed guides). A cost of 20·λ·κ_loc per geometric primitive and no whole shapes in busy areas pass the "local adaptation" case (26 versus 57), but cost ΔE +0.035 on the benchmark (striped logos and small lettering taken for texture) |
| M11 | **Not adopted** | Filter strength and radius: ±0.01 ΔE per variant, ΔE / nodes trade-off with no gain; benchmark noise absorbed by the palette; "JPEG artifacts" case: no spurious region, identical ΔE at all strengths (0.42 versus 0.04 for the PNG, color shift of flat areas) |
| R10 (measurement) | Confirmed | Same SVGs natively, in WASM `simd128` and in scalar WASM; SIMD gains 15% |

**Results of phase P8** (details in §12.7). No new lead: P8 removes what the adopted leads replaced.

| Lead | Decision | Measurements |
|---|---|---|
| M5, M6, M9 | Fallback variants removed (`finite_kappa`, `jensen`, `sampson`) | Bit-identical SVGs on the 515 cases |
| M7, M8 | Not addressed | No round-trip corpus (§13.4); the priors remain "taste" |
| M10 | Mechanism kept, off (`busy`) | Not revisited in P8: a better texture discriminant than edge density is needed |

---

## 19. Project assessment (end of P8)

The engine is now entirely the one described in this document, for all three presets; the legacy tracer and VTracer have been removed. Final figures, against the targets set at the outset (§13, §14, §16).

| Objective | Target | Final result | |
|---|---|---|---|
| Benchmark fidelity (515 cases) | ΔE ≤ 0.927 (old engine, §13.3) | **0.804** (p95 2.594); legacy tracer re-measured in P7 with F′: 0.909 | met |
| No noticeably degraded image | 0 images > +10% ΔE versus the legacy tracer | 12 images (445 better) | **missed** |
| Node count | fewer than the legacy tracer (P5b) | 1,128,121 versus 1,018,148 (**+10.8%**); SVG size +3.3% | **missed** |
| Sub-pixel edges (C) | < 0.05 px sharp; < 0.15 px JPEG q50 + blur 1 | 0.006 px; 0.119 px (sharp target met from 22 dB upward) | met |
| Guides (D) | > 95% / > 85%; ≤ 1 false detection per MP | met except at 20 dB (corners 93%), segment endpoints in JPEG (2.6 px for 1) and texture (1.9 per MP) | partly |
| Primitives with the right type (G) | > 90% sharp; > 75% JPEG q50 + blur 1 | 100%; 97.9% | met |
| Relations (I) | > 90%; > 75% | 100%; 91.8% (74.4% in JPEG q30) | met |
| Strokes and dots (F′) | 100% sharp; > 95% JPEG | 79.5%; 55.3% (0.75–1 px strokes, 2 px dots, multi-hue JPEG strokes) | **missed** |
| Edit migration | ≥ 95% | 99.4% (P5a) | met |
| Time at 2 MP, WASM SIMD, Balanced | ≤ 1.2 s | 0.72 to 1.20 s | met, at the limit |
| G–J re-run (cache) | ≤ 300 ms | median 13 ms, p95 69 ms; engravings 0.94 and 0.75 s | **missed** on engravings |
| Memory | ≤ 200 MB at 2 MP; ≤ 300 MB at 4 MP | 211 MB for the process (scene rendering included); 3.7 MP photo: 1.26 GB | **missed** on photos |
| Determinism | native = WASM, bit-identical | 15 golden-test SVGs, three presets | met |
| Constants | none without a nature | 282 labeled, checked by script (85 "taste") | met |
| Photo preset | measured decision | new pipeline: better p95, smaller SVGs, 2–3 × faster than VTracer | done |
| Comparison with open-source vectorizers | ≥ 60% of images at least as good | protocol and measurement tool ready (`COMPARISON.md`), **not run** | to do |
| Battery cases (§13.2) | all passed | passed except "JPEG artifacts" (ΔE 0.42 versus 0.04 for the PNG: color shift of flat areas) and "local adaptation" passed only with `busy`, which is off | partly |

**Open questions**, in order of expected impact:
1. **Memory on photos**: the fitting loop keeps the points and the memo of every boundary; free per boundary or cap the memo.
2. **Nodes**: the excess lies in emblems, engravings and photos (unverified hypothesis: long jagged boundaries); to be looked for in the type priors (M8) and small-region merging.
3. **G–J speed on engravings** (planning and verification).
4. **F′ targets**: very thin strokes, 2 px dots, multi-hue JPEG strokes, strokes drawn by opacity.
5. **Full resolution**: unexplained gap at 16 MP without a cap.
6. **"Taste" constants**: the thresholds of the old fitter (corners, fillets) and of the palette, to be recalibrated or replaced.
7. **Comparison with open-source vectorizers** and a larger photo corpus (only two photos).
8. M7, M8, M10 and the Precise-specific ellipse fits.

---

## 20. The Detail slider

The Simple tab has one main control, **Detail** (0–100 %), from the lightest SVG (maximum
simplification) to the most detailed one (heaviest SVG). Each position is a point of a measured
Pareto front of fidelity (ΔE mean and p95) against size (nodes, bytes): every automatic setting
below takes, at that position, the value the joint optimization found
([`research/08-detail-slider.md`](research/08-detail-slider.md)). A setting changed by hand keeps
its value whatever the slider (docs/UI.md §7, items 4 and 6).

### 20.1 Inventory of the automatic settings

Every setting and threshold with an automatic value, by stage. *Role*: what it changes.
*Today*: the value before the slider (Detail 0.6). *Slider*: whether the anchor table drives it.

**Pre-processing (stage A, §4)**

| Setting | Role | Today | Slider |
|---|---|---|---|
| Input classification `preprocessing.jpeg` | JPEG: noise floor 2 levels instead of 0.5, local thresholds, compression echoes dropped | detected | no: a fact of the image |
| Noise factor `preprocessing.noiseScale` | multiplies the noise model, hence every threshold in units of noise | ×1 | no: flat response (|ΔE| ≤ 0.009 from ×0.5 to ×2, research/07 §3) |
| Downscale (pixel cap) | above the cap the whole pipeline runs on a reduced copy | 4 MP (Balanced) | no: set by HQ (item 5) |
| Pixel art `preprocessing.pixelArt`, grid, `pixelMerge` | own pipeline on the cell grid; merging tolerance of the cell colors | detected; merge from the spread in the cells (0.5–8) | merge only, in pixel-art mode (item 7b) |
| Rounding `rounding` | pixel art only: rounding of the grid's right angles | 0 | yes, in pixel-art mode (item 7b) |
| Clean-up `preprocessing.cleanStrength` | the Preparation clean-up, read by every later stage | automatic: 0 or 0.7 × Detail's band factor (§4.5) | measured (research 14 §8.1) |
| Color smoothing `denoise` | the palette's own smoothing of the prepared image | Detail-driven | measured (§20.2) |

**Guide detection (stages B–E, §5–§7)**

| Setting | Role | Today | Slider |
|---|---|---|---|
| Edge threshold factor `detection.edges.threshold` | multiplies the calibrated hysteresis thresholds | ×1 | no: flat response (research/07 §3) |
| Local thresholds `localThresholds` | JPEG only: thresholds raised per tile | on | no |
| Edge input (image, blur) | what the edges read | original, no blur | no: measured neutral (docs/UI.md §3.2) |
| Base shapes: kinds, minimum significance | which shapes are guides | all, 0 | no: the shapes are snapped only when they fit |
| Thin strokes and spots `strokes` | guides of the repair F′ | on | no |
| Minimum relevance (per script) | display only | edges and shapes 0.45, strokes 0.30 | no: changes no output |

**Vectorization (stages E–I, §8–§11)**

| Setting | Role | Today | Slider |
|---|---|---|---|
| Initial color count (k-means seeds) | fineness of the source colors | 8 + 40 × Detail = 32 | yes |
| Color merging threshold | sources closer than this (Oklab) join one color | (12 − 8 × Detail) / 100 = 0.072 | yes |
| Number of colors `maxColors` | upper bound on the colors | automatic (none) | no: the user's own choice in Simple |
| Minimum area `minAreaPx` | regions smaller than this (px) merge with a neighbor | 4 | yes |
| Tracing tolerance | allowed deviation of the fitted curves | 0.35 + 0.9 × (1 − Detail) = 0.71 px | yes |
| Smoothness `smoothness` | smallest turn of a sharp corner: 25° + 110° × s | 0.4 | measured (§20.2) |
| Geometry `geometry` | strength of fillets, arcs, circles, ellipses, symmetries | 0.5 | measured |
| Scale `scale` | size-relative tolerance and small-region merging | 0.3 | measured |
| Relations: free ellipses, symmetries, repeats | costly searches of stage G and I | on (off in Fast) | no: set by HQ (item 5) |
| Seams `fillGaps`, stacking | output form | on, stacked | no |

**Refinement**

| Setting | Role | Today | Slider |
|---|---|---|---|
| Corner mode `corners.mode`, sharp count | sharp or rounded corners | automatic | no: All sharp costs ΔE +0.45 on logos (research/07 §3) |
| Corner radius `corners.radius` | radius of rounded corners | 0 (best fit) | no |
| Repair F′ | strokes reconnected, spots restored, blend bands merged | on | no |

### 20.2 How the slider drives them

Measured in [`research/08-detail-slider.md`](research/08-detail-slider.md) (§4, revised in §8).
`Driven::at(detail)` (`options.rs`) reads the table `SLIDER` of ten anchors (0, 10 … 80, 100 %):
for each, the three parts of the former Detail (seeds `k0`, merging, tracing tolerance, in its
units), the minimum area, the clean-up, Scale and Smoothness; Geometry is 0.25 everywhere. Between
two anchors every value is linear in the position, the minimum area geometric (fractional, §3.5).
The default (60 %) is anchor A6′. Each driven setting of `Options` is an `Option` (`None`: from
the table); `Options::driven()` puts the values set by hand in place, so they win at any position.
The app mirrors the table in `$lib/engine/slider.ts` (a unit test reads `options.rs`).

**Pixel art** (§4.1) reads only two values from Detail: the automatic merging tolerance of the cell
colors, multiplied by 2^(2.5 × (0.6 − Detail)) (unchanged at the default), and the automatic
Rounding, 0.5 × (1 − Detail / 0.6) below the default, 0 above. Pixel art is automatic
(`preprocessing.pixelArt`: `auto`, `on`, `off`; older `true`/`false` read as `auto`/`off`): a
detected grid, or, without one, an image whose longest side is at most 64 px with at most 64
distinct opaque colors, traced one cell per pixel. Forced on without a grid, an image whose longest
side exceeds `maxCells` (256) gets square cells of that side / 256.

**HQ** (`hq`) replaces the quality modes: both analyze at most 4 Mi px (`PIXEL_CAP`, the memory
budget of research/09); without HQ, images analyzed above 1 Mi px skip the free ellipses, the
symmetries, the repeats and the erf localizer (`Options::budgeted`), which cost no measurable
quality on the benchmark (research/08 §6).

For the measurement, the three uses of today's single `detail` value are split (switches
`--experiment detail_k0=…`, `detail_merge=…`, `detail_tolerance=…`, measurement only): the initial
color count, the color merging threshold and the tracing tolerance can then take different
positions on the scale of Detail, which extends below 0 and above 1 for them.

### 20.3 Size: lighter than the PNG

A vectorization is a simplification: fewer color nuances, merged and simplified shapes. Its SVG is
therefore expected to be lighter than the same image stored without loss; the art is to find the
key details, sort them and reproduce them simplified without distorting them. The size is judged on
three measures, all reported by `eval` (console, `report.json`, `index.html`, and their change
against a baseline): the **node count** (ease of editing), the **SVG bytes**, and the **ratio of the
SVG bytes to the input encoded as a lossless PNG** (RGB, RGBA when the input has transparency;
the `image` crate's encoder, default compression, adaptive filtering), with its median and the
share of cases above 1 per family. A ratio above 1 means the SVG describes texture rather than the
drawing. Measured (research/08 §8.1): at the default, median 0.21 for logos, 0.37 for
illustrations, 3.35 for photos; photos pass 1 at about 27 % of the slider, engravings everywhere but
at 0 %.

### 20.4 Triage metrics

The detail triage (docs/UI.md §3.2) keeps the key details and drops the others; mean ΔE judges it
badly (posterization bands are close to a ramp on average, a lost 50 px spot barely moves a
megapixel's mean). Three measures, grounded in
[`research/10-perception.md`](research/10-perception.md) §4, are computed by `eval` on every case
(`crates/eval/src/perception.rs`, the salient zones and the smoothness test from the engine, §7.5; source and rendered output composited on white, Oklab ×100, one
JND = 2; deterministic) and reported in the console, `report.json` and `index.html` (with a triage
map per case: the source in gray, seams red, salient zones green when kept and magenta when lost),
per category and variant and against a baseline:

- **Gradient seams** (`seam_per_mp`): output boundaries where the source has no real edge, in crack
  pixels per megapixel. A crack whose output step is a local maximum across it and spans at least
  one JND (p − 1 to q + 1) is a seam when the source, smoothed 3×3, changes over that span by less
  than two JNDs and less than half the output step, in a smooth area (spread of the smoothed source
  within 3 px under one JND).
- **Salient-zone fidelity** (`salient_zones`, `salient_lost`, `salient_delta_e_mean`, `…_p95`):
  zones that pop out of their surround (Oklab distance of a pixel, smoothed 3×3, to the mean of a
  square surround of radius 1/64 to 1/4 of the shorter side: at least 4 JNDs and at least twice the
  surround's spread), 8-connected over neighbors of similar color, at least 9 px, texture elements
  (5 similar zones near) left out. A zone is lost when the output's mean color over it is further
  from the source's than half its contrast with the surround or than 5 JNDs (and than 2 JNDs).
  Summaries average the share lost and the zone ΔE over the cases with zones.
- **Colorfulness kept** (`colorfulness`, `colorfulness_out`): Hasler and Süsstrunk's colorfulness
  of the source and the output; the summary averages their ratio over colorful sources (M ≥ 15).
  Below 1, the output is duller.

Today's values and their causes: [`research/11-detail-triage-diagnosis.md`](research/11-detail-triage-diagnosis.md).

---

## Appendix A — Glossary

- **a contrario, NFA (number of false alarms)**: a structure is declared real if, in a pure-noise image of the same size, one would expect to see fewer than one by chance. NFA = number of structures tested × probability of seeing one as clear-cut by chance.
- **χ² (chi-squared)**: sum of squared normalized deviations; used to measure whether residuals are consistent with the expected noise.
- **MDL (minimum description length)**: we prefer the model that describes the data with the least total information, residual data included. An extra parameter must "pay for itself" through a sufficient reduction of the residuals.
- **G-AIC, G-MDL (Kanatani)**: "geometric" versions of these criteria, suited to curve fitting with little noise and many points; they set the price λ of a parameter.
- **Di Zenzo (tensor)**: a way of computing the gradient of a color image by combining the channels, with a single direction and strength.
- **NMS (non-maximum suppression)**: across an edge, only the pixel where the gradient is maximal is kept.
- **Devernay**: sub-pixel position of the maximum via a parabola through three values.
- **Scale selection (Lindeberg)**: finding the smoothing scale at which a structure responds most strongly; it reveals its size or its blur.
- **Pyramid**: increasingly small copies of the image (÷2 at each level), to detect large structures quickly.
- **Steger**: thin-stroke (ridge) detector that gives the center line and the width.
- **Förstner**: precise position of a corner, as the point closest to all the tangent lines of the nearby edges.
- **Dynamic programming**: a method that finds the best split of a curve into pieces by reusing the best splits of its prefixes.
- **PELT**: a pruning rule that speeds up this dynamic programming.
- **G1**: two pieces join with the same tangent (no visible angle).
- **Levenberg-Marquardt (LM)**: iterative least-squares parameter fitting method.
- **KKT, Schur complement**: a way of solving a constrained least-squares fit (for example "this line stays tangent to this circle").
- **Union-find**: a structure that groups elements into classes ("all these lines are parallel").
- **Šidák**: correction of a threshold when testing many points at once, so as not to wrongly reject a good line because one of its 500 points deviates slightly by chance.
- **Mahalanobis (distance)**: distance between two estimates, measured in units of their uncertainty.
- **Oklab**: a color space in which the distance between two colors matches the perceived difference well.
- **Inter-pixel edges (crack edges)**: the sides of pixels; region contours run along them before being smoothed.
- **κ_c (correlation factor)**: number of neighboring points that effectively share the same noise; we divide by it so as not to count the same information several times.
- **σ_sys (systematic error)**: actual accuracy of the localizer, measured on synthetic images; it prevents believing points to be more precise than they are.
- **τ_perc (perception scale)**: size below which a deviation is deemed invisible for a given shape; set by the Scale setting.
- **Dead zone**: zero loss as long as the deviation stays below τ_perc, increasing beyond.

## Appendix B — Complete example

*A logo: an orange circle cut into three by a white word, on a blue gradient background, saved as JPEG quality 70, 1200×800 px.*

1. **A**: JPEG detected. The noise level function gives stronger noise in the dark blue. The noise floor is raised for JPEG, and localization will be done on L only.
2. **C**: edge chains are found on the circle's contour (high strength, blur σ_b ≈ 0.6 px), on the letters, and almost nothing in the background gradient: the gradient there is weak and everywhere below threshold H.
3. **D**:
   - the circle's three arcs (about 100° each) are grouped, since their centers are compatible, and yield a Circle guide with a very low NFA;
   - the letter stems yield segments; their angles, sharp corners;
   - the rounded strokes yield arcs.
4. **F**: posterization produces the background as 4 blue bands, the circle in 3 pieces, and the letters.
5. **F″**:
   - the boundaries between blue bands find no matched edge point: they are **posterization edges**, traced as smooth Béziers, with no guide at all;
   - the circle's contour is a **real edge**, matched all along; the contrast test uses the local colors, which works despite the gradient behind.
6. **G**:
   - on each of the three pieces of the circle's contour, the "on-guide" model (0 parameters, cost = deviations from the global circle) beats the free arc and the Bézier;
   - the letters are split into lines and arcs, with sharp corners at the serifs;
   - a small 1 px JPEG smudge on the circle is absorbed: it stays below τ_perc (Scale = 0.5 gives ρ_scale = 0.005; circle box of 400 px, diagonal ≈ 566 px, hence τ_perc ≈ 2.8 px);
   - the dot of the "i", placed 2 px from the circle, is a significant Blob guide: it is neither bridged nor merged.
7. **H**: the three pieces share the same (C, r); the letters are refitted with G1 joins between lines and arcs.
8. **I**:
   - the vertical stems of the letters are made exactly vertical;
   - letters of the same height share their baseline and top lines (collinearity, even when interrupted between letters);
   - the two identical "o"s become one path and a `<use>`.
9. **J**:
   - verification: color difference below ΔE_min, except for the tolerated smudge, which falls under the circle's color budget;
   - output: a true circle as SVG arcs (`A`), letters as `L` and `A`, a background as Béziers;
   - the gap-filling strokes remove the seams.

In the interface, one sees the Circle guide **followed**, the letters' lines **followed**, and no guide on the gradient. If the user disables the circle, the three pieces revert to free arcs or Béziers.

## Appendix C — Main references

**Edges**: Canny 1986; Di Zenzo 1986; Devernay 1995; Grompone von Gioi & Randall, IPOL 2017; Trujillo-Pino et al. 2013; Lindeberg, IJCV 30(2) 1998 (two papers); Immerkær 1996; Steger, PAMI 20(2) 1998; Kakarala & Hero, PAMI 14(7) 1992; Verbeek & van Vliet 1994.

**Segments and a contrario**: Desolneux, Moisan & Morel 2000, 2001, 2008; Grompone von Gioi et al. (LSD), PAMI 2010 and IPOL 2012; Akinlar & Topal (EDLines 2011, EDPF 2012, EDCircles 2013); Fernandes & Oliveira (KHT) 2008.

**Corners**: Harris & Stephens 1988; Förstner & Gülch 1987; Xia, Delon & Gousseau (ACJ) 2014; Mokhtarian & Suomela 1998; He & Yung 2008; Lachaud, Vialard & de Vieilleville 2007; Kerautret & Lachaud 2012.

**Conics**: Kåsa 1976; Pratt 1987; Taubin 1991; Al-Sharadqah & Chernov 2009; Chernov & Lesort 2005; Fitzgibbon, Pilu & Fisher 1999; Halíř & Flusser 1998; Kanatani et al. 2011, 2012; Eberly (point–ellipse distance); Fornaciari, Prati & Cucchiara 2014; Pătrăucean et al. (ELSDc) 2017.

**Model selection and change points**: Kanatani, IJCV 26(3) 1998 and PAMI 26(10) 2004; Rosin & West, PAMI 17(12) 1995; Killick, Fearnhead & Eckley (PELT) 2012.

**Curves**: Schneider, Graphics Gems 1990; Wang, Pottmann & Liu, ACM TOG 2006; Taubin 1995; Selinger (Potrace) 2003; Hoshyari et al., SIGGRAPH 2018; Dominici et al. (PolyFit) 2020; Li et al. (GlobFit) 2011; Li et al. (Diffvg) 2020.

**Symmetry and repetition**: Hu 1962; Kuhl & Giardina 1982; Zabrodsky, Peleg & Avnir 1995; Loy & Eklundh 2006.

**Numerical statistics**: Pébay 2008 (moments by block combination).
