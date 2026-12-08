# 06 — Improvement ideas: mathematics and Rust/WASM optimization

A single reading of `docs/ALGORITHM.md` (version 4). This document does not redo the correctness audit; it proposes new ideas. Each idea gives the targeted section, the idea, its benefit and its risk. Nothing has been compiled or measured: the gains are estimated orders of magnitude, and the formulas marked "derived here" must be re-checked by a test before adoption.

Constraints respected: everything in Rust without external libraries, GPL/AGPL sources through the papers only, single-threaded WASM, bit-identical output natively and in WASM.

---

## 1. Mathematical ideas

### M1. Detect in a variance-stabilized space, with a 256-entry table (§4.2, §4.3, §5.2)

**Observation.** The whitened tensor of §5.2 is G = ∇Lᵀ Σ_n⁻¹ ∇L with Σ_n = J·D·Jᵀ (D diagonal in linear light, J the linear → Oklab Jacobian). But ∇L = J·∇I to first order, so

  G = ∇Iᵀ Jᵀ (J D Jᵀ)⁻¹ J ∇I = ∇Iᵀ D⁻¹ ∇I.

The Oklab Jacobian **cancels out entirely**: detecting in whitened Oklab is equivalent, to first order, to detecting channel by channel in RGB with each channel divided by its noise standard deviation. Oklab therefore brings nothing to detection; it costs a Jacobian and a 3×3 inversion per pixel.

**Idea.** Replace "Oklab + Jacobian + per-pixel whitening" with a per-channel variance-stabilizing transform:

  S_c(v) = Σ_{u<v} 1/σ_c(u), v ∈ 0..255

where σ_c(u) is the noise standard deviation at encoded level u (including the floor of §4.3). It is a **table of 256 floats per channel**. In the S planes the noise has unit variance and identity covariance: G = Σ_c ∇S_c ∇S_cᵀ, without weighting, and the χ²_{2C} distribution of §5.4 applies as is. The local tile map (§4.3, item 4) remains a scalar factor applied to the threshold.

The level function σ_c(u) is estimated directly on the encoded values: Immerkær responses in integers (i16, exact), a 2D histogram (intensity class × |r|), median read from the histogram. No more float sorting, no more Poisson-Gaussian model (hardly credible after a tone curve and JPEG): a smoothed monotone curve over 16 classes is enough, falling back to the global value for sparse classes.

**Why it is better.**
- About 75 operations per pixel replaced by 3 table lookups; three Oklab planes and the Jacobian disappear from the detection path (20 to 30 MB at 2 MP).
- On a clean image the floor (0.5/255 in encoded sRGB) dominates, so S is proportional to encoded sRGB: the detection space **coincides** with the localization space chosen in §5.5 (item 4). A single SNR, a single covariance for §5.4 and §5.6.
- Noise estimation in integers: deterministic by construction.

Oklab remains in use where it makes perceptual sense: palette, ΔE_min (computed only at edge points, from the two colours on either side), check J.

**Risk.** The equivalence is first-order (J constant over the kernel support). It is exact where the thresholds matter (nearly flat areas), but the strength E differs on high-contrast edges, which may slightly shift the NMS maximum on a blurred edge between very distant colours. To be measured on the ground truth (C targets). Inter-channel correlation is still ignored, as today.

### M2. Calibrate the thresholds on the detection statistic itself, per level (§4.3, §5.4, §17 risk 1)

**Observation.** σ_g² = σ_n² · Σk′² · Σk² assumes **white** noise. A JPEG, a bilinear upscale or a resampled image have correlated noise: Immerkær's (high-pass) mask sees less noise in it than the (band-pass) Gaussian derivative, and the gap grows with the pyramid level, where correlated noise does not drop by a factor of 4 per level. The H and L thresholds are then too low, precisely on the images at risk of false detections.

**Idea.** Keep Immerkær for the **shape** of the level function, and measure a scale factor γ_o per pyramid level on the statistic that is actually thresholded: T = trace(G). In a flat area T/γ follows χ²_{2C}. γ is fitted from two low quantiles of T over the image (for example 10% and 25%, read from a histogram):

  γ = q₂₅(T) / χ²_{2C;0.25}, validated if q₁₀(T)/q₂₅(T) ≈ χ²_{2C;0.10}/χ²_{2C;0.25}.

If the quantile ratio does not agree (less than a quarter of the image is flat), the white-noise prediction is kept. γ > 1 signals correlated noise; it also corrects var_n (§5.6) and, as a first approximation, κ_c.

**Why it is better.** The thresholds become right whatever the noise spectrum, without a spectrum model. It is a direct answer to risk 1 of §17, and it replaces part of the calibration of ε "on noise images and JPEG flat areas".

**Risk.** The low quantiles are biased upwards if the image is textured everywhere; the agreement test bounds this case. On a pure digital flat area, T = 0 everywhere: the floor of §4.3 remains necessary.

### M3. Exact distribution of the largest eigenvalue, in closed form (§5.4)

The document proposes a simulated table to make the test on λ+ exact. For C = 3 channels, G/σ_g² follows a 2×2 Wishart distribution with 3 degrees of freedom, whose eigenvalue density is proportional to (l₁ − l₂)·e^{−(l₁+l₂)/2}. The double integral can be computed by hand (derived here):

  P(λ+/σ_g² > x) = x·e^{−x/2} + e^{−x}  (C = 3)

Check: at the 10⁻² quantile of χ²₆ (x = 16.81), this tail is 3.8·10⁻³, i.e. the factor 2.6 stated in §5.4. For C = 1, λ+ = trace and the tail is e^{−x/2}. For C = 2 and C = 4 (alpha), the same integral gives erf terms, or is computed once by 1D quadrature at initialization.

**Benefit.** No more simulated table or seed; the threshold is solved by Newton on a closed-form expression. **Risk**: none if a Monte Carlo test confirms the formula; to be redone for C = 2 and 4.

### M4. Devernay on the logarithm: zero bias and free blur (§5.3, §5.5)

**Idea.** The gradient profile across a step blurred by a Gaussian of total blur s is itself Gaussian: its **logarithm is exactly a parabola**. We therefore interpolate on ℓ = ln λ+ (no square root needed):

  η = ½ (ℓ_a − ℓ_c) / (ℓ_a − 2ℓ_b + ℓ_c)

For a straight Gaussian step, η is exact, without a bias table. The same three values give the blur, in a single pass and at a single scale:

  s² = −2 cos²θ / (ℓ_a − 2ℓ_b + ℓ_c),  s² = σ₀² + σ_b² (+ 1/12 for pixel integration)

where θ is the angle between the normal and the dominant NMS axis (the sampling step across the edge is cos θ).

**Why it is better.** Devernay's bias table shrinks to the deviation from the Gaussian model (pixel integration, curvature). The blur σ_b becomes available as soon as the computation band, for each point, without a second scale; averaged along a straight portion as in §5.5, it can replace the two-scale estimator or cross-check it (two independent estimators: a disagreement signals a neighbouring edge or a non-Gaussian profile, which is precisely the exclusion criterion of §5.5).

**Risk.** The logarithm amplifies noise on small values: to be reserved for points above the H threshold (the neighbouring values are still ≈ 0.6 times the maximum at s ≈ 1.1). On weak edges the Rice bias of the magnitude is not Gaussian; fall back on the ordinary parabola. Cost: three ln per edge point, negligible.

### M5. Effective sample count over a finite span (§3.2)

**Observation.** n_eff = n/κ_c is the limit for large n. Over a short span (5 to 15 points, κ_c ≈ 3.5), it gives an n_eff smaller than the number of model parameters, whereas it is on such spans that the dynamic programming makes its decisions.

**Idea.** Use the exact value for the mean of n evenly spaced points:

  κ_c(n) = 1 + 2 Σ_{k=1}^{n−1} (1 − k/n) ρ(k·Δs),  n_eff = n / κ_c(n) ≥ 1

κ_c(n) grows from 1 (n = 1) towards the asymptotic value of §3.2. It is one table per boundary (constant Δs), filled once, indexed by span length: no overhead in the loop.

**Why it is better.** Tests over short spans (notches, small arcs, sides of 8 px letters) stop being over-penalized by a factor of up to 3. Šidák's threshold z_S benefits too.

**Risk.** The exact value for a parameter of high spatial frequency (curvature of a short arc) is even smaller than κ_c(n); the formula therefore remains conservative. A full generalized least-squares treatment is not practical (the Gaussian correlation matrix is very ill-conditioned). PELT pruning, already disabled in the common case, loses its additivity condition.

### M6. Rigorous O(1) bounds for the dead zone (§3.5, §10.1)

**Observation.** The quick sort uses an inflated variance v_i + (τ_perc/3)², a heuristic without guarantee; the ranking may discard the true best model.

**Idea.** The function f(u) = max(0, √u − τ)² is convex in u = d². By the weighted Jensen inequality (w_i = 1/v_i, W = Σw_i, J_ols = Σ w_i d_i²):

  W · max(0, √(J_ols/W) − τ_perc)²  ≤  J_dead-zone  ≤  J_ols

Both bounds come out of the sums already computed. An exact scheme follows: a model whose lower bound (plus penalties) exceeds another's upper bound is eliminated without evaluation; the exact O(n) evaluation is run only for models whose intervals overlap.

**Why it is better.** The dynamic programming result becomes exact with respect to the dead-zone cost, without the "two best models" rule, and the constant 1/3 disappears. At Scale = 0 the bounds coincide: no exact evaluation.

**Risk.** When the RMS residual is below τ_perc, the lower bound is 0 and does not discriminate; this is the frequent case at high Scale. The number of exact evaluations may then exceed that of the current scheme: keep the budget in work units as a safeguard, and measure.

### M7. A single Occam term for free and "on-guide" models (§3.3, §10.2, §6.4)

**Idea.** The cost of §10.2 contains min(λ·c(m), ln det(I + Σ_g Aᵀ(κ_c V)⁻¹A)). A free model is the limiting case of a guide whose prior covariance is Σ₀ = diag(L²) (unknown parameter within the bounding box). We can therefore write **a single** cost for all models:

  description cost = ln det(I + Σ_prior Aᵀ(κ_c V)⁻¹A) ≈ Σ_p 2 ln(L/σ_p)

with Σ_prior = Σ₀ (free) or Σ_g (guide). This is the Bayesian evidence under the Laplace approximation; λ_MDL = 2 ln(L/σ̄) is the version in which all parameters are assumed determined to within σ̄. The Geometry slider interpolates as today between 2·c(m) and this term.

**Why it is better.**
- The min() and the "less than half of the support" convention of §10.2 become unnecessary: a weakly supported guide has a wide Σ_g and pays continuously up to the price of the free model.
- A poorly determined parameter (radius of a 15° arc) has σ_p close to L: it costs almost nothing but contributes almost nothing. The minimum extents of 25–30° and 120° in §6.4 become pure numerical safeguards again (σ_p < L), with no value in degrees.
- The matrix AᵀV⁻¹A is already available from the span moments.

**Risk.** The term grows as ln n_eff per parameter (BIC-like behaviour), which Kanatani deliberately avoids for geometric fitting. The priors π and the conversion table for the Geometry setting would need recalibrating. A structuring but uncertain idea: to be prototyped on the §13.2 battery before changing §3.

### M8. Type priors drawn from the round-trip corpus (§3.3, §12.1)

The values π = 0 / 0.5 / 1 / 1.5 are tagged "taste". The corpus of §13.4 (Noto Emoji, Material Symbols) gives the actual frequency p_m of each piece type in hand-drawn SVGs. The code length of the type choice is −2 ln p_m; in units of λ, π(m) = −2 ln(p_m/p_line)/λ_ref. The constant moves from "taste" to "corpus statistic", and the Geometry setting keeps its role as a multiplier. **Risk**: the corpus (icons) is not representative of logos; the source SVGs encode almost everything as Béziers, so their pieces must first be reclassified (line, arc, other) at zero tolerance.

### M9. Sampson distance everywhere, Eberly only for checking (§6.4, §10.1, §10.5)

The dynamic programming cost is already of the form f²/|∇f|² (Sampson). The geometric ellipse refinement by Eberly's distance (bisection per point and per iteration, branchy, not vectorizable) can use the same residual: for points at a distance very small compared with the radius of curvature, Sampson and the true distance differ at second order in d·κ. We minimize Σ w_i f_i²/|∇f_i|² by Levenberg-Marquardt, and Eberly is used only for the final check (J) and for very flat ellipses. **Benefit**: a single residual type from D to H, analytic Jacobians, cost divided by 5 to 10 on ellipses. **Risk**: bias near the ends of the major axis of very eccentric ellipses (b/a < 0.2); keep Eberly in that case.

### M10. Local complexity law: test the null hypothesis first (§12.2, §17 risk 5)

λ_b = 2 ln N_c and the choice cost 2 ln(n_type + 1) already grow with the density of structures. Before calibrating λ_local = λ(1 + log(1 + κ_loc)), measure the battery's "local adaptation" case by simply computing N_c and n_type **locally** (per tile or per component) instead of globally. If the criterion passes, the reference-free law disappears. **Risk**: none, it is an experiment to run before adding the law.

### M11. Cleanup indexed on the measured noise (§12.4, `denoise.rs`)

The current bilateral filter uses σ_c = 0.015 + 0.05·strength and a radius of 1 to 3 px, unrelated to the image. With the noise model: σ_c(x) = k·σ_n(x) in stabilized units (M1), k ∈ [0; 4] driven by the setting. The "automatic" default becomes k = 2 when the JPEG flag is raised, 0 otherwise, which also addresses the remark of §14.2 about its cost. **Risk**: change of behaviour of the setting, conversion table to plan for.

---

## 2. Rust/WASM optimization ideas

### R1. NMS without `atan2` or a square root per pixel (§5.2, §5.3)

- Dominant axis: |cos θ| ≥ |sin θ| ⇔ cos 2θ ≥ 0 ⇔ **g11 ≥ g22**. No angle to compute.
- The NMS compares λ+ (monotone in E): a single square root per pixel (the discriminant) instead of two.
- Early rejection: λ+ ≤ trace, so if g11 + g22 < threshold L, the pixel is discarded without a square root.
- The normal is computed only at the retained maxima: n ∝ (g12, λ+ − g11) or (λ+ − g22, g12), taking the pair with the larger norm (same rule as §14.7).

Same result as the θ formulation, up to the rounding of the axis decision (to be frozen as the definition). Gain: one `atan2` and one square root fewer over 2 MP, i.e. on the order of 50 to 100 ms in scalar code.

### R2. Tile activity map (§5.1)

Compute, on the source bytes, the per-channel min and max of each 8×8 tile (integers, trivially vectorizable), then dilate by the kernel radius + 1. For a tile, the bound

  λ+ ≤ trace ≤ 2 Σ_c (range_c(S) · ‖k′‖₁ · ‖k‖₁)²

proves, if it is below the L threshold, that no point can be retained there: derivatives, tensor and NMS are skipped. The skip is **exact**: a retained point has E ≥ L, strictly greater than any value of a skipped tile, so the NMS comparisons do not change; the one-pixel margin guarantees that Devernay's neighbours a and c are computed. The smoothed planes are never read back in these tiles (the per-point analysis only reads around edges).

Expected gain on the Logo and Illustration presets (often more than 80% of pixels in flat areas): stages B and C divided by 3 to 5. None on a photo. The same map can be reused for the bilateral filter (R8) and for Steger at level 0.

### R3. Separable filters written as "shifted axpys": SIMD without intrinsics (§5.1, §14.4)

Rust does not reassociate floats and never contracts into FMA. An **element-wise** loop therefore gives the same result whether or not it is vectorized. Both passes just need to be element-wise:

```rust
// vertical pass: for each coefficient, a whole row
for (j, &kj) in kernel.iter().enumerate() {
    let src = ring.row(y + j);
    for (o, &s) in out.iter_mut().zip(src) { *o += kj * s; }
}
// horizontal pass: same scheme on shifted slices of the same row
for (j, &kj) in kernel.iter().enumerate() {
    for (o, &s) in out.iter_mut().zip(&line[j..j + w]) { *o += kj * s; }
}
```

The order of the additions is fixed by j, identical in scalar code, in SSE/NEON and in `simd128`. Consequences: no second code path, no scalar/SIMD equality test to maintain, and the SIMD gain planned for P7 is available from P1 by enabling `+simd128`. Symmetric variant: out += k_j·(row[−j] + row[+j]), 5 multiplications instead of 9 (to be frozen as the definition, since the rounding differs from the 9-term form).

**Ring buffer.** The horizontal pass writes into a ring of 2r + 1 rows, the vertical pass reads the ring: the "band of 128 rows × 10 planes" (~10 MB, §14.5) shrinks to a few rows per plane, entirely in L1/L2 cache. Splitting into bands becomes a mere traversal detail.

**Risk.** Check that bounds checks are eliminated (`zip` over slices of the same length); reflected borders handled by copying the row into a widened buffer, not by a test inside the loop.

### R4. Pyramid: blur and decimation in one pass (§2, §5.1)

"Gaussian then 2×2 mean" is a fixed separable kernel (g ∗ [½, ½]) evaluated with a stride of 2. By computing only the outputs that are kept, the horizontal pass produces half the width and the vertical pass half the height: about 3 times fewer multiplications to build the pyramid, with the same centre convention (§2). To be frozen as the definition of the level, since the rounding differs from the two-step version.

### R5. Profiles along the dominant axis, without interpolation (§5.1, §5.5)

The per-point analysis samples a profile along the normal, hence by interpolation in the smoothed planes (≈ 300 operations per point). Bilinear interpolation adds a blur that depends on the sub-pixel position (variance t(1 − t) per axis, 1/6 on average), which biases s and σ_b. Alternative: read the profile **along the dominant NMS axis** (row or column of pixels), without interpolation. For a straight edge it is the same profile, stretched by 1/cos θ (θ ≤ 45°): s_axis = s/cos θ, normal position = axial position × cos θ. The step across the edge is cos θ ≤ 1 px: sampling is finer at 45°. The 1D convolutions towards the higher scales are done on this profile, with σ_axis = σ/cos θ.

**Benefit**: direct reads, no interpolation blur to tabulate, per-point cost divided by about 3. **Risk**: the anisotropy of §5.1 (σ₀ along the edge) is no longer exactly aligned with the edge; the curvature effect must be re-measured on small circles (risk 4 of §17, which already exists).

### R6. Moments by accumulating node-aligned blocks (§10.1)

The dynamic programming spans start and end on nodes, and cover at most 8 intervals. Instead of differences of prefix sums (with Pébay's combination to limit the loss of significant digits), store **one moment vector per inter-node interval**, centred on its own barycentre (15 moments up to order 4, plus the weighted sums). For a start node i, the loop over j = i+1..i+8 **accumulates** the blocks by translating moments:

```rust
let mut acc = Moments::zero_at(origin_i);
for j in i + 1..=(i + 8).min(n) {
    acc.add_translated(&block[j - 1]);   // ~100 operations
    costs(i, j, &acc);                   // line, circle, ellipse
}
```

There is no longer any subtraction of large numbers: the loss of significant digits of §10.1 disappears by construction, without per-boundary normalized coordinates. Cost: 8·N_c translations, less than the model evaluations themselves. The sums AᵀV⁻¹A and AᵀV⁻¹r of the "on-guide" model follow the same scheme.

### R7. Span cost memo and "dirty" boundaries (§10.1, §14.6)

The residuals J_ols(i, j, m), the fitted parameters and the maximum deviation of a span depend **neither on Geometry nor on Smoothing**: only the penalties λ·c, λ·π, λ_b depend on them. The exact dead-zone cost depends on τ_perc (Scale), not on λ.

- A flat table per boundary, `[N_c × 8 × M]` of `f64`, filled lazily ("not computed" sentinel), kept between two reruns of G–J.
- Geometry change: only the min-plus recurrence is replayed (N_c × 8 × M additions), i.e. under a millisecond per boundary; the missing exact evaluations are filled in on demand.
- Scale change: invalidation of the "dead zone" layer only for the shapes whose τ_perc changes (it is capped by τ_abs for large shapes).
- Editing a corner or a guide: a "dirty" flag per boundary and per relation component; the others keep their segmentation and their H fit.

**Benefit**: the 300 ms target for a slider move becomes easy to meet, including outside the Logo corpus. **Risk**: memory (10⁴ nodes × 8 × 5 models × 8 bytes = 3.2 MB, acceptable) and rigour of the invalidations; a test compares the incremental rerun with a full computation, bit for bit.

### R8. Existing bilateral filter (`denoise.rs`, §14.2)

The current code computes one exponential per neighbour (up to 49 per pixel), tests bounds in the inner loop and calls `powf` per pixel on output.

- **Table-driven colour weight**: exp(−d²·inv_c) tabulated over quantized d² (1024 entries up to 9σ_c², 0 beyond). Deterministic, and no more exponentials per pixel.
- **Interior and borders separated**: the inner loop without bounds tests, the borders in a separate loop.
- **Flat tiles** (map from R2): output = input.
- **sRGB encoding without `powf`**: a table of 255 thresholds (the linear value halfway between two codes) and a lookup (a coarse table indexed by the high-order bits, then one or two comparisons). The result is the exact rounding, without any transcendental function, hence identical on all targets.

Expected gain: on the order of 5 to 10 times on this filter (1 G operations today, §14.2).

### R9. Data structures and allocations

- **Flat arrays instead of `Vec<Vec<_>>`.** The current engine contains about twenty of them (`planar.rs`, `fit.rs`, `palette.rs`). CSR form: one data array and one array of `u32` offsets. Edge chains become ranges (start, length) in the point arrays, **permuted once** into chain order after chaining: all subsequent passes are sequential.
- **Replace the `std` `HashMap`s** (`planar.rs`, `align.rs`, `repeat.rs`), already banned by §14.4: for pixel-corner keys (x, y), a dense array indexed by y·(w + 1) + x or a sorted `Vec` with binary search; for size buckets, sort then traverse by groups.
- **Reused scratch buffers.** A `Scratch` structure passed as `&mut` to stages G–H (dynamic programming tables, banded matrices, Jacobians), emptied with `clear()` between boundaries. The WASM allocator is slow and memory is never given back: every fragmentation peak is permanent.
- **Two passes for large arrays**: count the edge points per band, then allocate exactly. A `Vec` that doubles copies its contents and leaves up to 3 times the size as a permanent peak.
- **Small fixed-size solvers**: `[[f64; N]; N]` via const generics for N ≤ 6 (line, circle, ellipse), without allocation; banded Cholesky on a flat n × width `Vec<f64>`, in place.
- **Spatial index of edge points**: the points come out of the bands already sorted by (y, x). An array of row starts is enough for the 5×5 neighbourhood of the chaining (cursors on rows y − 2 to y + 2), instead of an 8 MB index plane.

### R10. WASM compilation settings and determinism pitfalls (§14.4)

- `+simd128`, `+bulk-memory` (native copies and fills), `+nontrapping-fptoint` (without it, every `as` float → integer conversion is wrapped in tests), `+sign-ext`; `opt-level = 3`, `codegen-units = 1`, LTO, `panic = "abort"`. All are supported by current browsers.
- In WASM, scalar `f64` costs as much as `f32`: the "f64 outside the planes" choice of §2 is free; only the SIMD width of the planes matters.
- **`usize` is 32 bits in WASM and 64 natively.** Any computation that can overflow or whose result depends on the width (fixed hashing, PCG32, index products) must use explicit `u32`/`u64`. Item to check: `sort_unstable` has used pivot choices that depend on the word width; with a total key and a tie-breaking index (already required by §14.4) the result is the same, but the rule must be "never sort on a non-unique key", including with `sort_unstable`.
- Native target: x86-64 and AArch64 only (no x87, whose extended precision would break equality).

### R11. Small targeted gains

- **Pratt/Taubin circle by Newton** on the characteristic polynomial (Chernov's method: start at 0, monotone convergence, fixed number of iterations) instead of a 4×4 generalized eigenproblem per span (§10.1).
- **χ² thresholds and normal quantiles**: computed once per (C, p) or per quantized n_eff, and tabulated; z_S is not recomputed per span.
- **Contrast and ΔE_min only at edge points** (with M1): two Oklab conversions per point instead of three planes.

---

## 3. Shortlist, ranked

| Rank | Idea | Expected gain | Cost | Phase |
|---|---|---|---|---|
| 1 | **M1** — detection in a variance-stabilized space with a 256-entry table; noise estimated in integers | 100–300 ms (scalar, 2 MP) and 20–30 MB less; per-pixel Jacobian and whitening removed; detection and localization in the same space | cheap to write, but it is an architectural choice: to be validated on the C targets before P2 | P1 |
| 2 | **R3 + R4** — filters as shifted axpys with a ring buffer; single-pass pyramid | SIMD ×2 to ×4 on the filters from P1, without a second code path or equality test; ~10 MB less band | low | P1 |
| 3 | **R1 + R2 + M3** — NMS without `atan2`/square root, flat tiles skipped exactly, closed-form distribution of λ+ | stages B–C ÷ 3 to 5 on logos and illustrations; one simulated table fewer | low to medium | P2 |
| 4 | **M2** — threshold factor measured on the detection statistic, per pyramid level | correct thresholds under correlated noise (JPEG, upscales); reduces risk 1 of §17 | low; possible bias on fully textured images | P1–P2 |
| 5 | **M4** — Devernay on the logarithm, per-point blur at a single scale | zero localization bias on a Gaussian step; σ_b free and cross-checked | very low; fallback needed at low SNR | P2 |
| 6 | **R6 + R7** — node-aligned block moments; cost memo and dirty boundaries | loss of significant digits removed by construction; near-instant Geometry change, 300 ms target comfortably met | medium (invalidations to be tested bit for bit) | P5a |
| 7 | **M5 + M6** — finite-span n_eff; Jensen bounds for the dead zone | correct decisions on short spans (small text, notches); exact dynamic programming, constant 1/3 removed | low; M6's gain uncertain at high Scale | P5a |
| 8 | **R8 + M11** — table-driven bilateral filter, strength indexed on the measured noise | filter ×5 to ×10; two hand-tuned constants fewer | low | P7 (R8 possible from P0) |

Ideas kept in reserve, to be prototyped before deciding: **M7** (unified Occam term, the most structuring but the most uncertain, P5b), **M8** (priors drawn from the corpus, P6a–P8), **M9** (Sampson everywhere, P5b), **M10** (experiment on the local complexity law, P7), **R5** (profiles along the dominant axis, P2, to be compared on small circles).
