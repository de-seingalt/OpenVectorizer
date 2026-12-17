# 16 — Contour quality: what ΔE does not see

The operator's finding of 2026-12-17, on the comparison sheet of research 14 §9: on the phosphor
rocket icon at Detail 0.9, render 1 (today's rule) has jagged, notched, discontinuous outlines that
keep the low-resolution staircase; render 2 (`--experiment graded_noise=true`) has smooth, clean,
continuous outlines with regular corners, and the operator judges it far better geometrically. Mean
ΔE says the opposite: 0.384 against 1.249. The benchmark's quality metric (mean Oklab ΔE, p95,
salient zones) is blind to contour quality.

**Nothing in the engine changed.** The measures are a prototype in `crates/eval`
(`contour.rs`) and a dev command, `openvectorizer contour` (`crates/cli/src/contourbench.rs`). A
blind comparison sheet for the operator is in `prive/` (not in the repository). The note ends with
a combined-score proposal and an ordered plan for approval (§5, §6).

**Summary.**

- ΔE averages color over areas; a notch, a staircase step or a facet moves a few tenths of a pixel
  of area, so it barely registers. On the rocket, the mean outline offset to the vector truth is
  0.068 px for render 1 and 0.078 px for render 2: **area and distance metrics cannot tell them
  apart** (§3.1).
- Render 2's ΔE gap is not its geometry: **0.42 comes from a background of #fdfdfd instead of
  #ffffff** (under one JND on every pixel, invisible), **0.42 from the gray fins it lost** (the
  duotone drawn monotone), the rest from small shifts. Render 2's contours with the fins put back
  and a white background score 0.414, still behind render 1 (0.384): ΔE prefers the staircase (§3.2).
- Supersampled 8×, the **shape** separates them at once: spurious corners 8.7 against 0.1 per 100 px
  of boundary, spurious kinks 2.0 against 0.8, excess bending 2.55° against 0.64°, notched boundary
  2.7 % against 0.6 %, normal error 3.0° against 1.5°; and the **color term** sees render 2's lost
  fins (one flat color of three lost). Render 2's contours with render 1's colors score best on
  every term (§3.2).
- On the benchmark (510 graphics with a vector truth, four settings), **ΔE and the geometry
  disagree** on most pairs of renders where both move clearly: 119 of 207 between Detail 0.6 and
  0.9, 222 of 319 between 0.3 and 0.9, 4 of 4 between today's rule and `graded_noise` at 0.9. The
  detailed end lowers mean ΔE by 0.025 and **multiplies the spurious corners by 2.6** (7.0 → 18.3
  per 100 px), the notched boundary by 1.4 and the excess bending by 2.5; looked at, the extra
  nodes are notches, slivers and facets on outlines the truth draws smooth (§3.3).
- A truth-free version (the output's boundary normals against the orientation of the reference
  raster's own antialiased edges) follows the truth-based normal error closely on the graphics
  (Spearman 0.83), so the measure extends to photos; there it reads 15–18° at every Detail, a
  level set by texture, and needs a blind check before it decides anything (§3.4).
- A blind sheet of **24 pairs** (A/B randomized, no scores, synced loupe) is ready for the operator
  (§4). The combined score Q = ΔE_vis + w_G · G + w_C · C (§5) gets its weights from those answers
  and is validated on a second, fresh sheet before it enters `eval` and the decisions (§6).

## 1. State of the art

### 1.1 Contour and shape similarity

- **Chamfer distance** (Barrow, Tenenbaum, Bolles & Wolf 1977; Borgefors 1988): the mean distance
  from each point of one boundary to the nearest point of the other, read off a distance transform;
  symmetric when both directions are averaged. Cheap, robust, and blind to how a boundary wiggles
  inside the tolerance: a staircase that stays within half a pixel of a slanted edge scores nearly
  like the edge itself.
- **Hausdorff distance** (Huttenlocher, Klanderman & Rucklidge 1993): the largest of those
  distances, usually as a partial (rank) Hausdorff, e.g. the 95th percentile, to survive outliers.
  It sees a lost or a spurious piece, not jaggedness.
- **Edge-map figures of merit**: Pratt's figure of merit (1978), Baddeley's Δ metric (1992), and the
  boundary precision / recall / F-measure of the Berkeley benchmark (Martin, Fowlkes & Malik 2004)
  with a bipartite matching at a distance tolerance (BSDS code, BSD-licensed). They count missed
  and spurious boundary length; the tolerance makes them blind to sub-tolerance shape.
- **Turning function** (Arkin, Chew, Huttenlocher, Kedem & Mitchell 1991): the tangent angle as a
  function of normalized arc length; the L2 distance between two turning functions compares
  closed shapes up to rotation and the start point. A staircase's turning function is a square
  wave where the truth's is flat: the measure sees exactly what chamfer misses, but it needs the
  two contours put in correspondence (one closed curve each), which a vectorizer's stacked or
  split shapes do not give.
- **Fréchet distance** (Alt & Godau 1995) and elastic shape analysis (square-root velocity,
  Srivastava, Klassen, Joshi & Jermyn 2011): order-preserving correspondences; same requirement.
- **Curvature scale space** (Mokhtarian & Mackworth 1992) and **curvature energy** (the elastica,
  ∫κ² ds, as in snakes, Kass, Witkin & Terzopoulos 1988): a smooth outline has a low, slowly
  varying curvature between its corners; a staircase or a polygonized arc concentrates the
  turning in many small spikes.
- **Tangent continuity**: G¹ continuity of the drawn curve between corners, the property
  vectorization papers ask of their output (below); its failures are exactly the "notches".

### 1.2 Smoothness, jaggedness, corners

- Measures of the **jaggedness** of an outline come from digital geometry: the chain code of a
  digitized line and its run lengths (Freeman 1961), digital straight segments (Rosenfeld 1974),
  the excess of the polygonal length over the smoothed length. Anti-aliasing and upscaling studies
  score "jaggies" visually or by the angular error of the edge normal against the true edge
  orientation, the principle used here (§2.2).
- **Corner detection** on contours: Rosenfeld & Johnston 1973 (k-cosine), Teh & Chin 1989
  (support region), Mokhtarian & Suomela 1998 (CSS corners); on images Harris & Stephens 1988.
  Their evaluations score **localization error** (distance to a labeled corner), the **angle** and
  the rate of **false and missed corners** against ground truth (Mokhtarian & Suomela 1998; Rosin
  1996 on corner angle estimation). The chord-based turning used here is the k-cosine with a fixed
  arc length instead of a fixed number of points.

### 1.3 Perceptual image metrics

- **SSIM** (Wang, Bovik, Sheikh & Simoncelli 2004) and **MS-SSIM** (Wang, Simoncelli & Bovik 2003):
  local luminance, contrast and structure; more sensitive to edge structure than ΔE, but at the
  source's resolution a notch is one or two pixels of a few percent and it still averages out.
- **Gradient-based**: FSIM (Zhang, Zhang, Mou & Zhang 2011; phase congruency and gradient
  magnitude), GMSD (Xue, Zhang, Mou & Bovik 2014; deviation of the gradient-magnitude
  similarity). They see edge strength, not edge direction.
- **Learned**: LPIPS (Zhang, Isola, Efros, Shechtman & Wang 2018; code BSD-2-Clause, AlexNet / VGG
  weights from torchvision, BSD) and DISTS (Ding, Ma, Wang & Simoncelli 2020; MIT). They correlate
  best with human judgments of distortions of natural images; they need a neural-network runtime
  (not in our dependency set: Python or an ONNX runtime in a dev script), they are not trained on
  flat-color vector art, and they give one number with no hint of what is wrong.
- **FLIP** (Andersson et al. 2020; BSD-3-Clause): a rendering-oriented difference map with edge and
  point detectors; it flags flickering edges but, like the others, scores a pair of images at one
  resolution.

### 1.4 How vectorization papers score geometry

- Learning-based vectorizers (DiffVG, Li, Lukáč, Gharbi & Ragan-Kelley 2020; LIVE, Ma et al. 2022;
  and their successors) report **MSE / PSNR, SSIM or LPIPS** of the rasterized output and the
  number of paths: the same blindness as ours. LIVE adds a penalty on self-intersecting curves
  (the "Xing" loss), an admission that pixel losses do not constrain the geometry.
- Line-drawing and technical-drawing vectorization (Bessmeltsev & Solomon 2019; Egiazarian et al.
  2020) score **against vector ground truth**: Hausdorff and mean minimal deviation between
  primitives, IoU, and the number of primitives.
- Clip-art and pixel-art vectorization (Kopf & Lischinski 2011; Hoshyari, Dominici, Sheffer, Carr,
  Wang, Ceylan & Shen 2018, *Perception-driven semi-structured boundary vectorization*; Dominici,
  Schertler, Griffin, Hoshyari, Sigal & Sheffer 2020, *PolyFit*) are judged by **user studies**:
  the cues their participants rank are **accuracy, simplicity, continuity (G¹ between corners) and
  regularity**, and the papers note that pixel-accurate fits can lose to smoother, simpler ones.
  This is the operator's judgment on the rocket: render 2 is continuous and regular, render 1 is
  accurate in area but not in shape. None of these papers releases a geometric score we could
  reuse; their cues are what §2 measures.

**What the literature gives us.** No single standard measure: area or pixel metrics (ΔE, PSNR,
SSIM, LPIPS) for color fidelity, chamfer / Hausdorff / boundary F-measure for position, and
turning or curvature for shape, with corners scored by localization, angle and false-alarm rate.
The cheap way to compare shapes without contour correspondence is to compare **local normals**
between nearest boundary points, and to count **turning maxima** (corners, kinks) matched to the
truth's; supersampling makes both visible.

## 2. Prototype measures

`crates/eval/src/contour.rs` (measurement only; nothing in the engine reads it) and the dev
command `openvectorizer contour` (`crates/cli/src/contourbench.rs`):

```sh
# given SVGs against a ground truth (and the supersampled renders and boundary maps with --dump)
openvectorizer contour --truth testdata/corpus/icons/phosphor-rocket-duotone.svg --svgs a.svg,b.svg
# the benchmark, one JSON line per case (eval's metrics and the contour terms); --save keeps the SVGs
scripts/safe-run.sh openvectorizer contour testdata --truth-only --filter icons/ --out icons.jsonl --detail 0.9
```

### 2.1 Supersampling

Both the truth SVG and the output SVG are rendered by resvg at k times the source's size, k the
largest integer that keeps the render under 4 MP, at most 8 (the rocket, 128 px: k = 8; a 600 px
flag: k = 6; a 2 MP photo: k = 1). At the source's resolution a one-pixel notch is one or two pixels
of a few ΔE; at k = 8 it is an 8-pixel step whose boundary turns twice by 90°.

### 2.2 Boundaries and the terms against a truth

A render's **boundaries**: Di Zenzo color gradient (the largest eigenvalue and its eigenvector of
the summed Oklab ×100 structure tensor) after a Gaussian of one supersampled pixel, non-maximum
suppression along the normal, and a step of at least 4 ΔE (two JNDs). Each boundary pixel keeps its
normal orientation (modulo 180°). An exact Euclidean distance transform with the nearest pixel's
index (Felzenszwalb & Huttenlocher 2012) pairs each output boundary pixel with the nearest truth
boundary pixel and conversely. Distances are in source pixels.

| Term | What it sees | Blind to |
|---|---|---|
| `edge_mean` | symmetric chamfer, truncated at 3 px | notches, facets (they stay within tolerance) |
| `edge_p95` | the larger directed 95th percentile (partial Hausdorff) | the same |
| `missed`, `spurious` | share of truth (output) boundary length with no counterpart within 1 px: lost shapes and lines, posterization seams, specks; `spurious_pieces` counts the spurious pieces ≥ 1 px | shape within 1 px |
| `normal_err`, `notched` | mean angle between a matched output pixel's normal and its truth pixel's; share above 20° | a smooth curve drawn as long facets (each facet's normal is nearly right) |
| corners: `corner_recall`, `corner_pos_err`, `corner_angle_err` | the truth's visible geometric corners found within 1.5 px, their distance and turning-angle error | corners made by two overlapping shapes (no vertex of either path) |
| `spurious_corners` | output corners (≥ 45° over two 0.5 px chords) with no truth corner within 1.5 px, per 100 px of output boundary: **staircase steps and notches** | facets |
| `spurious_kinks` | output turning maxima of 12–45° with no truth corner or kink near, per 100 px: **a curve polygonized into facets** | — |
| `bend_excess` | RMS turning of the visible output geometry away from corners, minus the truth's: the wiggle of the outlines | localized defects in long clean outlines |
| `colors`, `colors_lost`, `color_loss` | the truth's flat colors (clusters of ΔE 4 whose most frequent exact value covers ≥ 80 % of their interior pixels, ≥ 3 px²), the share of each one's interior (≥ 1 px from a boundary) that the output draws within half the distance to the nearest other truth color (2–10 ΔE); lost under 50 %; `color_loss` is the mean share lost, each color counted alike | gradients (not flat) |

The corners, kinks and the bend come from the **geometry**, not the render: every visible filled
outline and stroke outline (strokes expanded by tiny-skia, text flattened by usvg) is flattened,
resampled every 0.1 px, and turned into the angle between the chords of 0.5 px before and after each
sample (a k-cosine at fixed arc length, Rosenfeld & Johnston 1973). Only samples within 0.5 px of a
boundary of their own render count (shapes hidden under others do not). With chords as long as a
one-pixel staircase step the turning is a flat 90° plateau with no maximum; half a pixel makes
each step a corner pair.

### 2.3 Without a truth

`jag_ref`: for each output boundary pixel, the angle between its normal and the orientation of the
**reference raster's** own edge there, read from the structure tensor of the reference at its own
resolution (gradient after a Gaussian of 1 px, tensor smoothed by 1 px), where that edge is strong
(a 4 ΔE step) and coherent ((λ₁ − λ₂)/(λ₁ + λ₂) ≥ 0.6, so corners and texture are not judged);
`jag_ref_cover` is the share of the output boundary judged. An antialiased edge carries its
sub-pixel orientation in its gray levels, so a staircase the image does not support reads as
normals off by up to 45°. With `corners_per_100`, `kinks_per_100` and `bend` of the output geometry
alone, it is the truth-free part, the one usable on photographs.

Unit tests (`cargo test -p openvectorizer-eval contour`): an exact copy scores 0 everywhere and finds
the three corners of a triangle; a one-pixel staircase along its hypotenuse stays within 0.6 px
(chamfer) but has ≥ 30 % notched boundary, > 20 spurious corners per 100 px and a `jag_ref` 10° higher;
a gray square left out is one color lost of three; the distance transform is exact.

Cost: about 1.1 s per graphic at 4 MP (both renders, two boundary maps, two distance transforms,
the geometry), against 10–70 ms for the vectorization: a measurement tool, not something to add to
every `eval` run as is (§5.3).

## 3. Results

### 3.1 Why ΔE cannot see it

At the source's resolution (the rocket is 128 px) an outline that steps by one pixel and one that
follows the true curve cover the same pixels to within the antialiasing: the area difference of a
notch is a fraction of a pixel, spread over a pixel or two, a few ΔE locally and nothing in the
mean. Distances to the truth do no better: the symmetric chamfer between the supersampled
boundaries is 0.068 px for render 1 and 0.078 px for render 2, their partial Hausdorff (p95) 0.28
and 0.25 px. Every staircase of a vectorizer that follows its input stays within half a pixel of
the truth, which is exactly the tolerance of all the position metrics of §1.1.

### 3.2 The rocket

`openvectorizer contour --truth testdata/corpus/icons/phosphor-rocket-duotone.svg`, scale 8. The
two renders of the operator's sheet, and two hybrids built by hand to separate the effects:
render 2 with the truth's fins (the `opacity="0.2"` path, under its outline), and the same with
render 2's background #fdfdfd written #ffffff.

| | ΔE | p95 | chamfer px | normal ° | notched | spur. corners /100 px | spur. kinks /100 px | bend excess ° | corner pos. px | colors lost | `jag_ref` ° |
|---|---|---|---|---|---|---|---|---|---|---|---|
| truth | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 / 3 | 1.9 |
| render 1 (today, Detail 0.9) | **0.384** | 1.93 | 0.068 | 3.0 | 0.027 | 8.7 | 2.0 | 2.55 | **0.10** | **0 / 3** | 4.0 |
| render 2 (`graded_noise`) | 1.249 | 5.87 | 0.078 | **1.5** | **0.006** | **0.1** | **0.8** | **0.64** | 0.45 | 1 / 3 | **2.2** |
| render 2 + fins | 0.867 | 0.78 | 0.078 | 1.5 | 0.006 | 0.1 | 0.8 | 0.64 | 0.45 | 0 / 3 | 2.2 |
| render 2 + fins, white background | 0.414 | 0.78 | 0.078 | 1.5 | 0.006 | 0.1 | 0.8 | 0.64 | 0.45 | 0 / 3 | 2.2 |

- Every shape term ranks render 2 first, by factors of 2 (normal error) to 87 (spurious corners);
  only the corner position does not (0.45 px: render 2 rounds the apex of its fins slightly).
- The color term sees what render 2 loses: the fins' gray (one of three flat colors, 99 % of its
  area drawn another color). Under the gray, render 2 keeps the fins' outlines (missed boundary
  0.1 %): the loss is a color, not a shape.
- Render 2's ΔE gap of 0.865 splits into 0.417 for the background tint (#fdfdfd: ΔE 0.7 per
  pixel, under one JND), 0.418 for the fins, and nothing for the smoother outlines: once both are
  repaired render 2 is still 0.03 behind render 1. **"Contours of 2 with the colors of 1" is best
  on every term but ΔE**, which still prefers render 1.
- With the prior geometry score of the blind sheet's key (each term of §2.2 divided by its spread
  over the benchmark and summed: render 1 2.33, render 2 0.61), render 2 wins any combination
  Q = ΔE + w_G·G + w_C·C with 1.72 w_G > 0.865 + 0.333 w_C; the white-background hybrid beats
  render 1 for any w_G > 0.02.

### 3.3 The benchmark

`contour testdata --truth-only`, each category on its own through `scripts/safe-run.sh`, one
process, six variants per source; four settings: Detail 0.3, the default 0.6, 0.9, and 0.9 with
`graded_noise` (`d03`, `d06`, `d09`, `d09g`). 528 cases each (the 510 graphics and the 18 pixel-art
cases); pixel art is left out of the means below.

The default, by family (truth terms; `jag_ref` truth-free):

| Family | n | ΔE | chamfer px | missed | spurious | normal ° | notched | corner recall | spur. corners /100 | spur. kinks /100 | bend excess ° | colors lost | color loss | `jag_ref` ° |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| emblems | 36 | 2.157 | 0.456 | 0.184 | 0.078 | 9.0 | 0.137 | 0.462 | 24.6 | 3.2 | 1.4 | 3.97 | 0.274 | 6.7 |
| flags | 60 | 0.365 | 0.107 | 0.023 | 0.005 | 2.3 | 0.040 | 0.657 | 2.4 | 0.8 | 0.5 | 0.02 | 0.006 | 2.0 |
| icons | 66 | 0.837 | 0.096 | 0.003 | 0.005 | 1.9 | 0.016 | 0.759 | 1.2 | 0.8 | 0.9 | 0.02 | 0.005 | 2.1 |
| illustrations | 108 | 0.489 | 0.250 | 0.018 | 0.077 | 3.3 | 0.032 | 0.665 | 10.0 | 1.6 | 2.2 | 0.26 | 0.024 | 3.7 |
| lettering | 36 | 0.677 | 0.204 | 0.044 | 0.016 | 6.7 | 0.099 | 0.564 | 5.0 | 1.2 | 0.1 | 0.33 | 0.101 | 5.2 |
| logos | 90 | 0.510 | 0.154 | 0.029 | 0.007 | 3.2 | 0.038 | 0.495 | 4.1 | 1.0 | 0.6 | 0.00 | 0.000 | 2.9 |
| pictograms | 30 | 0.345 | 0.092 | 0.015 | 0.002 | 1.5 | 0.012 | 0.904 | 1.5 | 0.4 | 1.7 | 0.00 | 0.000 | 2.0 |
| signatures | 24 | 1.147 | 0.200 | 0.032 | 0.018 | 7.0 | 0.088 | 0.522 | 3.7 | 1.0 | −0.9 | 0.04 | 0.023 | 5.2 |
| synthetic | 60 | 0.673 | 0.472 | 0.062 | 0.211 | 3.0 | 0.049 | 0.757 | 11.7 | 1.0 | 0.7 | 0.45 | 0.126 | 3.5 |
| **graphics** | 510 | 0.698 | 0.222 | 0.038 | 0.051 | 3.7 | 0.047 | 0.643 | 7.0 | 1.2 | 1.0 | 0.42 | 0.049 | 3.4 |

- **Corners**: on clean graphics the engine finds 72 % of the truth's visible corners within
  1.5 px (all variants 64 %). Looked at, many are rounded or chamfered on purpose-sharp shapes:
  the Swiss flag's cross gets a 3.5 px concave curve at each outer corner; the chart's bars get
  rounded tops. (Corners made by two overlapping shapes, such as the cross's inner corners, are
  not vertices of either path and are not counted: a limit of the geometric detection.)
- **Missed boundaries** see what ΔE forgives: the chart scene at `clean` (ΔE 0.053) loses its three
  light gridlines entirely (23 % of the truth's boundary length missed); the great seal loses 32 %.
- **Colors**: the emblems lose 4 of their flat colors on average (color loss 0.27), lettering 0.10,
  the gradient scenes their small spots (0.5, what the salient-zone metric also says); logos,
  pictograms and icons none.
- The small-icon scene (16 px, drawn on its pixel grid by the automatic pixel-art mode) is the
  most "jagged" case of all (spurious corners 236 per 100 px): the terms measure shape against the
  truth, and a grid-aligned output is not the truth's shape; pixel-art outputs are kept on their
  grid by rule (CLAUDE.md), so a combined score must not push them off it (the pixel-art family
  stays out of G, or is scored against its grid).

The four settings (510 graphics):

| Run | ΔE | p95 | nodes | normal ° | notched | spur. corners /100 | spur. kinks /100 | bend excess ° | corner recall | missed | colors lost | color loss | `jag_ref` ° |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| d03 | 0.923 | 2.82 | 326,584 | 3.60 | 0.045 | 4.7 | 0.84 | 0.63 | 0.644 | 0.058 | 0.55 | 0.068 | 3.34 |
| d06 | 0.698 | 2.20 | 546,366 | 3.67 | 0.047 | 7.0 | 1.21 | 1.00 | 0.643 | 0.038 | 0.42 | 0.049 | 3.42 |
| d09 | 0.673 | 2.11 | 1,385,187 | 4.73 | 0.066 | 18.3 | 3.12 | 2.54 | 0.683 | 0.031 | 0.37 | 0.040 | 4.64 |
| d09g | 0.674 | 2.12 | 1,385,564 | 4.74 | 0.066 | 18.4 | 3.12 | 2.55 | 0.683 | 0.031 | 0.37 | 0.041 | 4.64 |

From 0.6 to 0.9 the boundaries get closer to the truth's (missed 3.8 → 3.1 %, corner recall +4 pt,
colors lost −12 %), which ΔE sees, and much rougher (spurious corners ×2.6, kinks ×2.6, notched
×1.4, bend ×2.5), which it does not. From 0.3 to 0.6 the roughness grows less (spurious corners
4.7 → 7.0) while the losses fall more (missed 5.8 → 3.8 %, colors lost 0.55 → 0.42): on these terms
the move from 0.6 to 0.9 costs far more shape per unit of ΔE than the move from 0.3 to 0.6.

**Disagreement.** A pair of renders of one case is decisive for ΔE when it moves by ≥ 0.03, for
the geometry when the prior G (§3.2) moves by ≥ 0.5 (half a benchmark spread):

| Pair of settings | cases that differ | both decisive | agree | disagree |
|---|---|---|---|---|
| d06 / d09 | 372 | 207 | 88 | **119** |
| d03 / d06 | 452 | 241 | 102 | **139** |
| d03 / d09 | 481 | 319 | 97 | **222** |
| d09 / d09g | 7 | 4 | 0 | **4** |

Typical disagreements, Detail 0.6 → 0.9 (ΔE better, geometry worse):

| Case | ΔE | nodes | spur. corners /100 | notched | bend excess ° |
|---|---|---|---|---|---|
| icons/lucide-camera clean | 0.231 → 0.161 | 59 → 154 | 0.2 → 7.0 | 0.001 → 0.019 | 0.55 → 3.04 |
| icons/lucide-anchor clean | 0.277 → 0.224 | 60 → 169 | 1.9 → 11.7 | 0.016 → 0.038 | 2.17 → 4.22 |
| logos/nasa-logo clean | 0.295 → 0.204 | 878 → 2,534 | 12.0 → 39.2 | 0.031 → 0.064 | −1.45 → 1.66 |
| illustrations/noto-1f525 (fire) clean | 0.595 → 0.560 | 312 → 1,510 | 9.2 → 51.0 | 0.025 → 0.106 | 2.00 → 7.17 |
| illustrations/fluent-cat_face-flat jpeg75 | 0.209 → 0.121 | 254 → 940 | 4.1 → 36.6 | 0.015 → 0.062 | 2.06 → 6.81 |
| emblems/uk-royal-coat-of-arms clean | 2.022 → 1.749 | 21,280 → 60,972 | 38.6 → 116.7 | 0.184 → 0.213 | 1.16 → 5.25 |

Looked at supersampled (the camera icon): at 0.9 the stroke's inner fillet becomes a facet, and
notches and one-pixel slivers appear along the outer curve; at 0.6 the outline is the truth's. And
`graded_noise` at Detail 0.9 shows the same split on the four icons it changes: the lucide settings
icon 0.668 → 0.335 ΔE for 84 → 234 nodes and spurious corners 0.6 → 8.9 per 100 px; the heart 0.222
→ 0.164 for 0.7 → 2.9; the rocket the other way (smoother, but a color lost). **A lower clean-up
strength buys ΔE with jagged outlines**: the clean-up's smoothing of the antialiasing staircase is
a geometric gain that ΔE cannot credit, which bears on every clean-up decision of research 14–15.

Correlations over the 528 default cases (Spearman with mean ΔE): chamfer 0.59, normal error 0.54,
notched 0.51, spurious 0.48, spurious corners 0.45, color loss 0.41, missed 0.40, spurious kinks
0.40, bend excess 0.05, corner recall −0.14. Hard cases are hard for every term; the differences
between renders of one case are where they part.

### 3.4 Without a truth: photographs

`jag_ref` (§2.3) against its truth-based counterpart on the 528 graphics: Spearman 0.83 with the
normal error, 0.77 with the notched share; on the rocket 4.0° / 2.2° (truth 1.9°). On the
photographs (26 sources, clean and half, 2 MP at most, scale 1–2) and the three engravings:

| Set | Detail | n | ΔE | nodes | `jag_ref` ° | notched | judged | corners /100 | kinks /100 | bend ° |
|---|---|---|---|---|---|---|---|---|---|---|
| photos clean | 0.3 | 26 | 5.583 | 1,449,202 | 14.2 | 0.220 | 0.68 | 49.6 | 8.3 | 8.6 |
| photos clean | 0.6 | 26 | 4.220 | 4,837,961 | 15.9 | 0.255 | 0.63 | 111.7 | 13.8 | 10.7 |
| photos clean | 0.9 | 26 | 3.314 | 15,653,174 | 15.4 | 0.242 | 0.64 | 351.9 | 26.1 | 15.8 |
| photos half | 0.3 | 26 | 6.350 | 355,754 | 16.9 | 0.287 | 0.69 | 25.5 | 3.6 | 7.2 |
| photos half | 0.6 | 26 | 5.147 | 1,157,992 | 18.1 | 0.314 | 0.65 | 42.5 | 5.9 | 8.3 |
| photos half | 0.9 | 26 | 4.692 | 3,426,650 | 16.9 | 0.298 | 0.68 | 101.0 | 15.5 | 11.3 |
| drawings | 0.3 / 0.6 / 0.9 | 3 | 10.64 / 9.16 / 7.77 | 178 k / 269 k / 1.2 M | 14.5 / 15.4 / 15.9 | 0.22 / 0.24 / 0.26 | 0.7 | 38 / 48 / 170 | 5.7 / 7.5 / 13.0 | 8.8 / 9.7 / 12.9 |

On photos the normal error sits at 15–18° whatever the Detail (graphics: 2–7°): the reference's
orientation is coherent on two thirds of the output boundary, but texture and soft edges leave
it loose; the corners and kinks per 100 px simply follow the node count. As a truth-free score it is
a candidate, not a result: the second blind sheet (§6 item 3) should include photo pairs.

## 4. Blind validation sheet

`prive/blind-contour-pairs/index.html` (git-ignored, private, in French for the operator): 24 pairs
of renders of one case each, with the original (the truth rendered at scale k by resvg with the
corpus fonts), the input the engine received (as a pixelated thumbnail), A and B side by side
(rendered by the browser), a zoom loupe synced across the row, no scores, A/B order randomized; a
radio choice per pair (A better / B better / equivalent) with an optional comment, kept in the
browser's storage, and a "copy my answers" button that gives one line per pair (`P01=A …`). The
answer key, with every score of both renders, is `prive/blind-contour-pairs/key.json`.

Selection (generator kept outside the repository; the pairs, not a rule, are what is private):
pairs of settings d06/d09 (up to 13), d03/d06 and d03/d09 (up to 4 each) and every d09/d09g pair of
the clean icons (the rocket, the lucide settings and heart icons), at most one pair per source and
four per family; a pair is kept when the renders differ and

- **disagree** (12): ΔE and the prior G both move clearly (≥ 0.03, ≥ 0.5) in opposite directions;
- **agree** (8): both move clearly the same way;
- **color** (4): the color loss moves by ≥ 0.1.

The 24: emblems 4, icons 4, illustrations 4, logos 4, synthetic 4, flags, lettering, pictograms and
signatures 1 each; variants clean, JPEG 75/35, half, blur and noise. The operator's answers
calibrate the weights of §5 and tell which terms carry the judgment.

## 5. A combined score (proposal)

### 5.1 What it must do

- Keep ΔE for what it measures well: the colors of the areas.
- Add what it does not see: the **shape** of the boundaries (notches, staircases, facets, wiggle,
  corners lost or displaced, lines lost, specks) and the **loss of a flat color** as such, whatever
  its area (a fin, a window, a thin stripe count as one color each).
- Stop counting what is invisible: the rocket's render 2 pays 0.42 ΔE for a background of #fdfdfd
  instead of #ffffff, a difference under one JND on every pixel (§3.2).
- Stay one number per case for the decisions (research 08's J), with its parts reported.

### 5.2 Form

```
Q = ΔE_vis + w_G · G + w_C · C
G = a₁·notched + a₂·spurious_corners/10 + a₃·spurious_kinks + a₄·max(0, bend_excess)
    + a₅·(1 − corner_recall) + a₆·missed + a₇·spurious
C = color_loss                     (mean share of the truth's flat colors lost, each color alike)
J = Q + k · ln(nodes)              (research 08, k the slope of the front at the band)
```

- **ΔE_vis**: the mean of the per-pixel ΔE where it exceeds one JND (2 ΔE ×100, research 10), i.e.
  mean(max(0, ΔE − JND)) or the mean over pixels above it; a near-white tint costs nothing, a
  fin drawn in the background color still costs its full ΔE. \[perception] To be measured beside
  the plain mean before choosing (plan item 2); the plain mean stays in the report.
- **G** in ΔE-equivalent units; a₁…a₇ \[calibration] from the operator's blind choices (below); the
  terms' own thresholds keep their tags (§2: JND-based \[perception], chords and corner angle
  \[taste], match distances \[definition]).
- **C**: \[calibration] w_C from the same choices; colors_lost is reported beside it.
- **Prior before calibration** (what the blind sheet's key calls G): each term divided by its
  standard deviation over the four benchmark runs and summed, w_G and w_C unknown. On the rocket
  render 2 wins when 1.72 w_G > 0.865 + 0.333 w_C, and the repaired hybrid beats render 1 for any
  w_G > 0.02 (§3.2).
- **Pixel art** is scored against its own grid or left out of G: its outputs stay on the grid by
  rule, and G would push them off it.
- **Photos** (no truth): Q = ΔE (as today) plus, once validated, w_J · max(0, jag_ref − jag of the
  reference's own boundaries); reported only until a blind sheet of photos is answered.

### 5.3 Calibration and validation

1. The operator answers the blind sheet (§4): each pair gives a preference A ≻ B, B ≻ A or "=".
2. Fit a Bradley–Terry (logistic) model P(A ≻ B) = σ(Q(B) − Q(A)) on the decided pairs: three free
   weights first (ΔE_vis, G with the prior's equal z-weights, C); the seven a_i only when a
   second sheet gives enough pairs (≥ 60). Report the agreement of each candidate with the
   operator: ΔE alone, ΔE_vis alone, G alone, Q.
3. Validate once on a **second, fresh sheet** (new cases and settings, pairs chosen by the same
   rule; the first sheet's cases excluded), as research 08's held-out third.
4. Acceptance: Q agrees with the operator on clearly more decided pairs than ΔE (target ≥ 80 %
   and ≥ 15 points above ΔE on the validation sheet); otherwise the terms are revised, not the
   weights forced.

### 5.4 How it enters `eval`, the baseline and the decisions

- `eval --contour` (later on by default for the graphics): the contour terms per case in
  `report.json` (`Metrics` gains `contour: Option<ContourMetrics>`, `#[serde(default)]` so old
  baselines load), the family means and Q in the summaries, three columns in the gallery
  (G, C, notched) and a boundary-overlay image per case (output boundary pixels colored by their
  normal error, spurious corners marked) to look at, as the heatmaps are.
- Cost: about 1.1 s per graphic at 4 MP today, i.e. +9 min on the 510 graphics in one job. The truth
  side (render, boundaries, distance transform, geometry) is the same for the six variants of a
  source and is computed once per source (−40 %); the scale cap can drop to 2 MP (k = 4 on the
  600 px flags: steps still 4 px wide).
- Baseline: a dedicated commit adds the fields; the regression gate keeps "mean ΔE not worse than
  +0.25" and adds "mean Q not worse than +0.25" and, per family, a report of G and C (no gate until
  the weights are validated).
- Decisions: research 08's J becomes J = Q + k · ln(nodes) for every Detail anchor; until the
  weights are validated, each decision reports ΔE, G and C side by side and a change that worsens G
  or C on a family by more than its run-to-run noise is flagged.

## 6. Plan (for approval; nothing started)

Ordered items; each one `cargo test`, clippy pedantic `-D warnings` on the touched crates, and
heavy runs through `scripts/safe-run.sh`, one at a time, `--jobs 1`, by category.

1. **The operator answers the blind sheet** (`prive/blind-contour-pairs/index.html`). · Goal: the
   ground truth of preference. · Files: none in the repo. · Acceptance: answers pasted in the
   conversation.
2. **Fit and compare** (results added to this note). · Goal: agreement of ΔE, ΔE_vis, G, C and
   Q with the answers; the weights w_G, w_C. · Files: `crates/eval/src/contour.rs` (ΔE_vis: the
   per-pixel ΔE above a JND, computed by `evaluate`), `crates/cli/src/contourbench.rs` (a `--fit
   answers.txt key.json` mode or a small report). · Tests: ΔE_vis of a uniform tint under one JND
   is 0. · Acceptance: §5.3 item 4 on the first sheet (fit), numbers reported.
3. **Second (validation) sheet**, with photographs and the truth-free terms. · Goal: held-out
   check of Q; first reading of `jag_ref` on photos. · Files: the sheet generator (dev script,
   private). · Acceptance: §5.3 item 4 on fresh pairs; if it fails, back to item 2 with the
   failures as diagnostics (never as targets).
4. **Promote the measure to `eval`** (`eval --contour`). · Goal: §5.4. · Files:
   `crates/eval/src/{lib.rs,contour.rs}` (truth side cached per source, boundary overlay image),
   `crates/cli/src/bench.rs` (summary fields, gallery columns, overlay), `testdata/README.md`,
   docs/ALGORITHM.md §20 (metrics). · Tests: those of §2.3, plus: a report without contour terms
   still loads; same numbers with 1 or 2 jobs. · Acceptance: on the 510 graphics the same terms as
   the prototype (bit-identical); cost ≤ +60 % of `eval` time on the graphics.
5. **Baseline commit** with the new fields (no engine change; ΔE fields unchanged). · Files:
   `testdata/baseline.json`. · Acceptance: `eval --baseline` passes with the new gate.
6. **Re-check the recent decisions under Q** (report only, then decisions for the operator):
   - research 14 §9 (`graded_noise`, not adopted): at Detail 0.9 it is the rocket's case; §3.3
     already gives the d09 → d09g numbers; redo at the three bands with Q;
   - research 14 §8 (the linear chain's strength 0.7 and the band factors): the strength ladder
     (0 / 0.35 / 0.5 / 0.7 / 1.0, `preprocessing.cleanStrength`) on the graphics, Q and J by
     family: does the clean-up that ΔE calls neutral make contours smoother (graphics jpeg, noise)?
   - research 15 §9 (`two_level_veto` + `vetoed_smoothing`, `stroke_guard` at Detail 0.2): the
     palette effect that saves the rocket's ΔE is a color effect; does it also cost geometry?
   - research 13 §7.1 (`relevance_trace`, not adopted on photos and engravings): the truth-free
     terms on photos and drawings (fewer nodes for +0.03 ΔE: smoother or more jagged?).
   · Files: none in the engine; a section added to this note. · Acceptance: a table per decision with ΔE, G, C, Q,
   nodes, J, and the recommendation; any change of an adopted default goes back to the operator.
7. **Engine work the measure points to** (each a plan of its own, after item 6): the corners the
   engine rounds or chamfers on clean graphics (corner recall 0.72 on clean cases, §3.3), the light
   gridlines and thin lines lost at low contrast (`missed` on the chart), the facets of
   antialiased curves at Detail 0.9 (the rocket's render 1).

## 7. Tooling and files

- `crates/eval/src/contour.rs`: the measures (`measure`, `ContourMetrics`, `TruthTerms`,
  `FreeTerms`, `boundary_map`), constants tagged by nature; unit tests.
- `crates/cli/src/contourbench.rs`, `openvectorizer contour`: the benchmark mode (one JSON line per
  case: `eval`'s metrics and the contour terms, `--save DIR` keeps the SVGs and inputs) and the
  files mode (`--svgs a.svg,b.svg --truth t.svg [--reference r.png] [--dump DIR]`).
- The runs of §3 (`--truth-only`, by category, `--detail 0.3 / 0.6 / 0.9`, `--experiment
  graded_noise=true`; photos and drawings `--filter photos/ --variants clean,half`) took about
  25 min per setting on the graphics in one process.

## References

Alt & Godau 1995 (IJCGA 5(1)); Andersson, Nilsson, Akenine-Möller, Oskarsson, Åström & Fairchild
2020 (Proc. ACM CGIT 3(2), FLIP); Arkin, Chew, Huttenlocher, Kedem & Mitchell 1991 (IEEE TPAMI
13(3)); Baddeley 1992 (Robust Computer Vision, Wichmann); Barrow, Tenenbaum, Bolles & Wolf 1977
(IJCAI); Bessmeltsev & Solomon 2019 (ACM TOG 38(1)); Borgefors 1988 (IEEE TPAMI 10(6)); Ding, Ma,
Wang & Simoncelli 2020 (IEEE TPAMI 44(5), DISTS); Dominici, Schertler, Griffin, Hoshyari, Sigal &
Sheffer 2020 (ACM TOG 39(6), PolyFit); Egiazarian et al. 2020 (ECCV); Felzenszwalb & Huttenlocher
2012 (Theory of Computing 8); Freeman 1961 (IRE Trans. EC-10(2)); Harris & Stephens 1988 (Alvey
Vision Conference); Hoshyari, Dominici, Sheffer, Carr, Wang, Ceylan & Shen 2018 (ACM TOG 37(4));
Huttenlocher, Klanderman & Rucklidge 1993 (IEEE TPAMI 15(9)); Kass, Witkin & Terzopoulos 1988 (IJCV
1(4)); Kopf & Lischinski 2011 (ACM TOG 30(4)); Li, Lukáč, Gharbi & Ragan-Kelley 2020 (ACM TOG 39(6),
DiffVG); Ma et al. 2022 (CVPR, LIVE); Martin, Fowlkes & Malik 2004 (IEEE TPAMI 26(5)); Mokhtarian &
Mackworth 1992 (IEEE TPAMI 14(8)); Mokhtarian & Suomela 1998 (IEEE TPAMI 20(12)); Pratt 1978 (Digital
Image Processing, Wiley); Rosenfeld 1974 (IEEE Trans. Computers C-23(12)); Rosenfeld & Johnston 1973
(IEEE Trans. Computers C-22(9)); Rosin 1996 (Image and Vision Computing 14); Srivastava, Klassen,
Joshi & Jermyn 2011 (IEEE TPAMI 33(7)); Teh & Chin 1989 (IEEE TPAMI 11(8)); Wang, Simoncelli & Bovik
2003 (Asilomar, MS-SSIM); Wang, Bovik, Sheikh & Simoncelli 2004 (IEEE TIP 13(4)); Xue, Zhang, Mou &
Bovik 2014 (IEEE TIP 23(2), GMSD); Zhang, Isola, Efros, Shechtman & Wang 2018 (CVPR, LPIPS); Zhang,
Zhang, Mou & Zhang 2011 (IEEE TIP 20(8), FSIM); and those of research/10 and research/13.
