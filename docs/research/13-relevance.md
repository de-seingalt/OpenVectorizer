# 13 — Relevance of the guides: a measured score that acts on the output

A study of the relevance score of the raster guides (`crates/core/src/relevance.rs`,
docs/ALGORITHM.md §7.4), following the review of [12-raster-guides-review.md](12-raster-guides-review.md)
§2.1 and §2.3–§2.5. **Nothing in the engine or the app changed**: the measurements come from a
throwaway tool, linked against the engine, that rebuilds the session's edge chains (checked: the same
chain count as `Session::guide_set` on the photos, e.g. 41,251 on the old door) and measures every
chain. The note ends with a proposed score (§5), the way the tracing should use it (§6) and an
ordered implementation plan for approval (§7).

## 1. The problem

The relevance R of a guide is the weighted geometric mean of five factors (weights 0.4, 0.15, 0.15,
0.15, 0.15):

| Factor | Formula | What it really measures |
|---|---|---|
| scale | min(1, L / 0.15 D), D the diagonal | length as a share of the image |
| contrast | c / (c + 0.05), c the mean Oklab step | contrast, saturating early |
| significance | 1 for every edge chain | nothing (no a contrario test on chains) |
| persistence | E / (E + 8 px), E the extent | length again (a formula, not a measurement) |
| isolation | 1 / (1 + n / 4), n neighbors within 0.1 D not twice longer | local count, blind to strength |

Weights and constants were set by hand. The operator's findings:

1. **The relevance only filters the display.** The tracing receives every guide, so the Minimum
   relevance setting changes nothing in the SVG. The one experiment that fed it to the tracing
   (`relevant_guides=true`, base shapes and spots only) changed almost nothing (§7.4): the score was
   poor and the tracing did not exploit it.
2. **Far too many edges are discarded on photos**: 4 relevant guides out of more than 3,000 on the
   old door (0 of 41,251 edge chains). Lowering the minimum shows visibly better sets; the best
   minimum depends on the image type.
3. **Size should be relative to the image's own distribution of edge lengths** (many small, some
   medium, few large): cut adaptively, keep medium and large, and keep the significant main lines.
4. **The score should rest on perception**: contrast in JND units, edge sharpness (σ_b, now measured
   per chain, `GuideItem.blur`), color saliency (`perception.rs`), Gestalt closure and continuity,
   a real persistence across scales, isolation against texture.

## 2. Literature

Only published, verifiable work is cited, for its findings, never its code. Where a detail is
recalled rather than checked, the confidence is stated.

### 2.1 What a "main line" is for the visual system

- **Biederman & Ju (1988)**, "Surface versus edge-based determinants of visual recognition",
  *Cognitive Psychology* 20(1), 38–64; **Biederman (1987)**, "Recognition-by-components",
  *Psychological Review* 94(2), 115–147: objects are recognized from line drawings of their
  occluding contours and part boundaries about as fast as from color photographs. The lines that
  carry recognition are the object and part outlines, not surface texture.
- **Walther, Chai, Caddigan, Beck & Fei-Fei (2011)**, "Simple line drawings suffice for functional
  MRI decoding of natural scene categories", *PNAS* 108(23), 9661–9666; **Walther & Shen (2014)**,
  "Nonaccidental properties underlie human categorization of complex natural scenes",
  *Psychological Science* 25(4), 851–860: scene categories survive the reduction to contours, and
  removing contours hurts more when the removed ones are long and carry junctions than short ones
  (the length effect is the result recalled with medium confidence).
- **Cole, Golovinskiy, Limpaecher, Barros, Finkelstein, Funkhouser & Rusinkiewicz (2008)**,
  "Where do people draw lines?", *ACM TOG* 27(3): artists drawing the same object agree largely
  with each other; the lines they draw are occluding contours and strong, persistent shading and
  crease lines, not every image edge.
- **Martin, Fowlkes, Tal & Malik (2001)**, "A database of human segmented natural images and its
  application to evaluating segmentation algorithms and measuring ecological statistics", *ICCV*;
  **Martin, Fowlkes & Malik (2004)**, "Learning to detect natural image boundaries using local
  brightness, color, and texture cues", *IEEE TPAMI* 26(5), 530–549; **Arbeláez, Maire, Fowlkes &
  Malik (2011)**, "Contour detection and hierarchical image segmentation", *IEEE TPAMI* 33(5),
  898–916: the Berkeley benchmark. People asked to segment a photograph mark object and region
  boundaries and leave texture edges out; a gradient detector fails mostly by firing on texture, and
  a *texture gradient* (difference of local edge statistics on each side) is what removes those false
  boundaries. The benchmark scores a boundary map by precision and recall against the human
  boundaries, with a distance tolerance, and the ultrametric contour map orders boundaries in a
  hierarchy by the scale at which they disappear. This is the protocol borrowed in §3.

*Implications.* "Main lines" are outlines of objects and regions. Texture edges are real edges but
not main lines. A relevance score is a boundary classifier and must be judged as one: precision and
recall of the main lines, at a tolerance.

### 2.2 Length and closure: Gestalt and contour integration

- **Field, Hayes & Hess (1993)**, "Contour integration by the human visual system: evidence for a
  local 'association field'", *Vision Research* 33(2), 173–193: a path of aligned elements is seen in
  a field of random elements; visibility grows with alignment and with the number of elements (the
  path's length).
- **Kovács & Julesz (1993)**, "A closed curve is much more than an incomplete one: effect of closure
  in figure-ground segmentation", *PNAS* 90(16), 7495–7497: fragmented *closed* contours are detected
  in clutter at element spacings where open ones are not. Closure is a strong grouping cue of its
  own.
- **Elder & Goldberg (2002)**, "Ecological statistics of Gestalt laws for the perceptual organization
  of contours", *Journal of Vision* 2(4), 5: in natural images, proximity is the strongest cue that
  two edge fragments belong to one contour, then good continuation, then similarity of contrast;
  **Geisler, Perry, Super & Gallogly (2001)**, "Edge co-occurrence in natural images predicts contour
  grouping performance", *Vision Research* 41(6), 711–724: the same from edge co-occurrence
  statistics, which match human grouping.
- **Wagemans et al. (2012)** (already in research/10 §2.5): review of grouping and figure–ground.

*Implications.* A long contour matters more than a short one, but what counts is the length of the
*perceived* contour, and closed contours count more. An outline broken into 20–80 px chains (the
photos, research/12 §2.1) is one long contour to the eye: length must be measured after grouping
(continuation across gaps, closure), or the score punishes the outlines of photos.

### 2.3 Meaningful length and contrast: the a contrario framework

- **Desolneux, Moisan & Morel (2001)**, "Edge detection by Helmholtz principle", *Journal of
  Mathematical Imaging and Vision* 14(3), 271–284; **Desolneux, Moisan & Morel (2008)**, *From
  Gestalt Theory to Image Analysis: A Probabilistic Approach*, Springer (Interdisciplinary Applied
  Mathematics 34): a curve of length l (in independent samples) whose contrast is at least μ
  everywhere is *ε-meaningful* when its number of false alarms NFA = N_tests · H(μ)^l is below ε,
  H(μ) being the share of the image's pixels with gradient norm at least μ. Length and contrast trade
  off through **the image's own distribution of contrasts**: the same chain is meaningful on a calm
  image and not in a busy one. No parameter but ε (1 by convention, and the result depends on it only
  logarithmically).
- **Cao, Musé & Sur (2005)**, "Extracting meaningful curves from images", *JMIV* 22, 159–181: the
  "minimal contrast" test over-detects pieces of curves in textured areas; they use a model built on
  the local distribution, which removes texture boundaries.
- **Tepper, Musé & Almansa (2013)**, "On the role of contrast and regularity in perceptual boundary
  saliency", *JMIV*, doi:10.1007/s10851-012-0411-6: meaningful boundaries from contrast *and*
  regularity (smoothness); either one alone produces false boundaries in texture.
- **Grompone von Gioi, Jakubowicz, Morel & Randall (2010)**, "LSD: a fast line segment detector with
  a false detection control", *IEEE TPAMI* 32(4), 722–732 (the engine's lines already use this NFA);
  **Grompone von Gioi & Randall (2016)**, "Unsupervised smooth contour detection", *Image Processing
  On Line* 6, 233–267: a contrario smooth contours validated with a rank test.

*Implications.* The "significance" factor, today 1 for every chain, has a principled and cheap
definition: −log₁₀ NFA from the chain's length and contrast against the image's contrast
distribution (measured in §4.5). It is adaptive per image by construction, which is the operator's
point 3 stated in probabilistic terms. Cao et al. and Tepper et al. warn that it alone keeps texture:
it needs the local context (§2.6).

### 2.4 Thresholds on heavy-tailed distributions

- **Otsu (1979)**, "A threshold selection method from gray-level histograms", *IEEE Transactions on
  Systems, Man, and Cybernetics* 9(1), 62–66; **Kittler & Illingworth (1986)**, "Minimum error
  thresholding", *Pattern Recognition* 19(1), 41–47: two-class splits; they assume two modes.
- **Zack, Rogers & Latt (1977)**, "Automatic measurement of sister chromatid exchange frequency",
  *Journal of Histochemistry & Cytochemistry* 25(7), 741–753 (the triangle method); **Rosin (2001)**,
  "Unimodal thresholding", *Pattern Recognition* 34(11), 2083–2096: for a histogram with one dominant
  peak and a long tail (Rosin's examples include edge magnitudes), the threshold is the corner of the
  histogram, the point furthest from the line joining the peak to the end of the tail.
- **Satopää, Albrecht, Irwin & Raghavan (2011)**, "Finding a 'Kneedle' in a haystack: detecting knee
  points in system behavior", *ICDCS Workshops*: the same corner, on a normalized curve.
- **Jiang (2013)**, "Head/tail breaks: a new classification scheme for data with a heavy-tailed
  distribution", *The Professional Geographer* 65(3), 482–494: for "far more small things than large
  ones", split at the mean, keep the head, repeat while the head is a minority (under about 40 %).
- **Clauset, Shalizi & Newman (2009)**, "Power-law distributions in empirical data", *SIAM Review*
  51(4), 661–703: the lower bound x_min of a power-law tail is the value that minimizes the
  Kolmogorov–Smirnov distance between the data above it and the fitted power law.

*Implications.* The log-length histogram of edge chains is unimodal with a long right tail (§4.1):
Otsu and Kittler–Illingworth have no second mode to find; the corner (triangle/Rosin), head/tail
breaks and the tail's x_min are the methods built for that shape. Each is measured in §4.4.

### 2.5 Scale-space persistence

- **Witkin (1983)**, "Scale-space filtering", *IJCAI*; **Bergholm (1987)**, "Edge focusing", *IEEE
  TPAMI* 9(6), 726–741; **Lindeberg (1998)**, "Edge detection and ridge detection with automatic scale
  selection", *IJCV* 30(2), 117–156: structure that persists over a range of scales is significant;
  edge focusing tracks edges from a coarse scale (where only the main ones remain) to fine scales
  for their position. Lindeberg (1993), "Detecting salient blob-like image structures and their
  scales with a scale-space primal sketch", *IJCV* 11(3), 283–318: the lifetime of a structure across
  scales as its significance.
- **DeCarlo & Santella (2002)** (research/10 §2.6): a multi-scale segmentation whose regions are kept
  at the scale attention justifies.
- **Arbeláez et al. (2011)** (§2.1): boundary strength as the scale at which two regions merge.

*Implications.* Persistence should be measured: does the chain have an edge at the same place and
orientation on a coarser level? Texture (small elements) vanishes after one or two halvings; an
outline stays. Measured in §4.6.

### 2.6 Texture, surround suppression and isolation

- **Grigorescu, Petkov & Westenberg (2003)**, "Contour detection based on nonclassical receptive
  field inhibition", *IEEE TIP* 12(7), 729–739: an edge response is inhibited by the edge energy in
  an annulus around it (the visual cortex's surround suppression); isolated contours survive,
  texture edges suppress each other. Fewer false contours than Canny on natural images with
  ground truth.
- **Martin, Fowlkes & Malik (2004)** (§2.1): texture gradient; **Rosenholtz, Li & Nakano (2007)**
  and **Julesz (1981)** (research/10 §2.2): clutter and textons.

*Implications.* Isolation should weigh neighbors by their **strength**, not count them: a chain is
texture when the edge energy around it is comparable to its own; a strong outline in a busy area
(the reef's fish) stays relevant because its contrast stands far above the surround's. The ratio of
a chain's contrast to the local contrast level is measured in §4.7.

### 2.7 Sharpness and depth of field

- **Elder & Zucker (1998)**, "Local scale control for edge detection and blur estimation", *IEEE
  TPAMI* 20(7), 699–716: the blur of each edge point is measurable from the edge alone (the engine's
  σ_b follows the same idea).
- **Pentland (1987)**, "A new sense for depth of field", *IEEE TPAMI* 9(4), 523–531; **Marshall,
  Burbeck, Ariely, Rolland & Martin (1996)**, "Occlusion edge blur: a cue to relative visual depth",
  *JOSA A* 13(4), 681–688: blur is a depth cue; a blurred boundary is read as further away, its
  weight varying between observers.
- **Enns & MacDonald (2013)**, "The role of clarity and blur in guiding visual attention in
  photographs", *Journal of Experimental Psychology: Human Perception and Performance* 39(2)
  (online 2012, doi:10.1037/a0029877): the experiments compare attention to sharp and blurred regions
  of photographs; secondary sources report that in at least one experiment blur was **ignored** by
  attention rather than repelling it (low confidence on the details: the full text was not read).
- **Bae & Durand (2007)**, "Defocus magnification", *Computer Graphics Forum* 26(3) (Eurographics):
  photographers use a shallow depth of field to isolate the subject; per-edge blur estimates give the
  defocus map.

*Implications.* Sharpness is a **relative** cue: in a photograph with a shallow depth of field, the
subject's edges are sharper than the background's, and a viewer reads the sharp ones as the subject.
It is not an absolute cue: a uniformly soft photo or a deliberately blurred logo has no sharp
subject, and a blurred-but-strong outline (a large soft shape) is still a main line. Only the
chain's sharpness **relative to the image's own σ_b distribution** can enter the score, and only when
that distribution is spread (§4.8).

### 2.8 Contrast in JND units

- Units of research/10 §1: Oklab ×100, one JND ≈ 2. **Peli (1990)**, "Contrast in complex images",
  *JOSA A* 7(10), 2032–2040: the perceived contrast of a feature is relative to the local mean
  luminance in its frequency band, not to the global one. **Barlow (1958)** and Riccò's law
  (research/10 §2.8): small features are detected by contrast × size.

*Implications.* Contrast enters as steps above the visibility threshold (c / JND), saturating once
it is obvious (several JNDs); relative to the local level (§2.6) for the texture test.

## 3. Method and criterion

### 3.1 Corpus

- **Graphics with exact truth**: the 85 ground-truth SVGs of `testdata` (synthetic scenes 01–10,
  logos, icons, flags, illustrations, emblems, lettering, pictograms, signatures; pixel art left
  out), rendered as `eval` renders them, each in five variants: clean, JPEG 35, noise (±16), blur 1.2
  and half size (425 cases).
- **Photographs**: the 26 photos of `testdata/corpus/photos` (including the reef, the balloon, the
  underwater gradient, the door and the cavern), clean, noise, JPEG 35 and half size (104 cases).
- **Subject over texture, with truth** (new, generated by the study tool, not committed): a
  background with small texture elements (discs of radius 1–4 px and short strokes, 0, 15 or 60 per
  10,000 px, color offset 0.06 or 0.18 in sRGB, background sharp or blurred by σ = 2.5 px for a depth
  of field), and a subject of six solid shapes (three large, three medium; polygons, ellipses,
  circles; color offset 0.12, faint, or 0.35, strong) composited on top; 512 × 384 (two seeds) and
  1024 × 768 (one seed, dense texture only); clean, noise and JPEG 35 (132 cases). The **main lines
  are the subject's outlines**, known exactly; every other edge is texture.

The edge chains are those of the session at the default settings (same detection, same thresholds,
same pixel cap). 714,000 chains in all.

### 3.2 Criterion

The relevance is a classifier of boundaries; it is judged as the Berkeley benchmark judges one
(Martin et al. 2004, §2.1), on chains rather than pixels:

- **recall**: the share of the truth's edge pixels (weighted by their step, capped at 20 ΔE)
  covered by a **kept** chain within 1.5 px (2.5 px at half size), divided by the same share for
  **all** chains: 100 % means the selection loses nothing the detector found;
- **precision**: the share of the kept chains' length that lies on the truth.

The truth differs by corpus: for the graphics, every edge of the clean rendering (a step of at least
1.5 ΔE), so recall measures what a selection loses on drawings where every edge matters, and
precision on the degraded variants measures noise and JPEG artifacts kept; for the photos, the
chains of the clean photo, so on the degraded variants precision measures the junk kept (there is no
"main line" truth for photos); for the subject-over-texture scenes, the subject's outlines only:
recall of the main lines against the share of texture kept. Photos are also judged on overlays
(§4.9).

Per chain, the tool records: length L and closure; the length of its group after joining chains
by continuation (endpoints within 4 px, tangents within 35°, contrasts within a factor 2: the
cues of Elder & Goldberg 2002) and whether the group closes; mean and 10th-percentile contrast
(Oklab ×100, with the opacity step); median σ_b over measured points and the share measured; the
a contrario −log₁₀ NFA (§4.5); the measured persistence at 1/2 and 1/4 scale (§4.6); the surround
energy (§4.7); the five current factors and R, recomputed exactly as `relevance.rs` does.

## 4. Measurements

### 4.1 Length distributions

Share of the chains per octave of length (clean variants), in %:

| Family | chains | 1–2 px | 2–4 | 4–8 | 8–16 | 16–32 | 32–64 | 64–128 | 128–256 | 256–512 | ≥ 512 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| photos (26) | 227,924 | 11.9 | 17.2 | 21.7 | 23.8 | 16.7 | 6.9 | 1.6 | 0.3 | 0.0 | 0.0 |
| subject over texture (44) | 39,980 | 9.3 | 13.2 | 17.1 | 22.8 | 24.8 | 10.9 | 1.5 | 0.2 | 0.2 | 0.0 |
| logos (15) | 538 | 2.0 | 4.8 | 7.6 | 15.1 | 9.3 | 17.3 | 20.1 | 12.3 | 7.1 | 4.5 |
| illustrations (18) | 485 | 15.9 | 15.5 | 14.6 | 5.8 | 6.6 | 10.7 | 14.4 | 8.0 | 4.9 | 3.5 |
| flags (10) | 269 | 0.7 | 3.0 | 3.3 | 27.5 | 26.8 | 10.8 | 7.4 | 7.4 | 11.2 | 1.9 |
| icons (11) | 41 | 0 | 0 | 0 | 0 | 0 | 22.0 | 22.0 | 22.0 | 31.7 | 2.4 |
| other graphics (21) | 4,782 | 11.5 | 12.8 | 14.4 | 19.2 | 16.9 | 13.3 | 6.0 | 3.4 | 1.5 | 0.9 |

| Family | median chains per image | median chain length | 90th percentile of L / D | chains under 0.02 D |
|---|---|---|---|---|
| photos | 3,449 | 9.0 px | 0.027 | **82 %** |
| subject over texture | 262 | 11.2 px | 0.039 | 55 % |
| logos | 22 | 106 px | 0.49 | 19 % |
| illustrations | 13 | 75 px | 0.66 | 22 % |
| flags | 14 | 268 px | 0.59 | 13 % |
| icons | 4 | 314 px | 1.55 | 0 % |

- On photos the log-length histogram is **unimodal with a long right tail** (peak at 8–16 px): the
  shape for which the corner, head/tail and tail-onset methods are built (§2.4), not Otsu's two modes.
  Graphics have few, long chains and a flat or bimodal histogram.
- **The scale factor alone sinks photos.** With weight 0.4, a scale factor under 0.136 caps R below
  0.45 whatever the other factors: that is L < 0.0204 D, 22 px on a 1,100 px diagonal. 82 % of photo
  chains are shorter; the 90th percentile of a photo's chains is 0.027 D, so only a few percent can
  pass at all. On the door, the longest chain (913 px, a crack running through the stone) reaches
  0.37.
- **Grouping by continuation does not rescue them.** Joining chains whose ends meet with continuous
  tangents and similar contrast puts 7–22 % of a photo's chains in groups, but the median length
  moves only from 9.0 to 10.1 px (door 6.9 → 8.6, reef 8.4 → 9.7); 0–6 % of chains close a contour
  (29 % on the iguana's scales). Photo outlines are not a few long contours broken by the detector:
  they are made of short real pieces, and their length *relative to the image's own chains* is what
  distinguishes them.

### 4.2 What the current score keeps

Recall and precision as defined in §3.2; "kept" is the mean share of chains kept per image, "length"
the share of chain length:

| Selection | Group | Variant | kept | length | recall | precision |
|---|---|---|---|---|---|---|
| all chains | graphics | clean | 100 % | 100 % | 100 % | 99.6 % |
| | graphics | JPEG 35 / noise | 100 % | 100 % | 100 % | 88.3 / 91.4 % |
| | photos | half / JPEG 35 / noise | 100 % | 100 % | 100 % | 80.7 / 94.5 / 72.8 % |
| | subject over texture | clean | 100 % | 100 % | 100 % | 43.1 % |
| current R ≥ 0.45 | graphics | clean | 69 % | 84 % | **84.3 %** | 99.7 % |
| | graphics | JPEG 35 / noise | 39 / 66 % | 88 % | 96.8 / 96.1 % | 96.6 / 98.2 % |
| | photos | half / JPEG 35 / noise | 4.9 / 2.0 / 0.6 % | 26 / 15 / 7 % | **31.9 / 16.5 / 11.8 %** | 90.9 / 99.3 / 94.2 % |
| | subject over texture | clean / JPEG 35 / noise | 18 / 6 / 31 % | 43 / 40 / 62 % | 91.6 / 83.0 / 82.3 % | 96.5 / 94.3 / 96.4 % |
| current R ≥ 0.30 | photos | noise | 4.1 % | 23 % | 34.2 % | 89.0 % |
| current R ≥ 0.20 | photos | noise | 17.7 % | 53 % | 65.1 % | 81.5 % |
| | subject over texture | clean | 62 % | 89 % | 98.5 % | 45.8 % |

- On the synthetic subject over texture the current score works well (92 % of the outlines at 96 %
  precision): the subject is large there, so length, which the current score mostly measures,
  separates it. On photos the same score keeps a few percent of the edge length: the operator's
  finding 2, measured.
- **A bug: transparent graphics get no relevant edge at all.** The contrast factor reads only the
  Oklab step of the edge points (`support_contrast`), not their opacity step (`EdgePoints.alpha`). On
  a logo drawn on a transparent background the color step at the outline is 0, the factor is floored
  at 10⁻⁶ and R ≤ 0.13: the Ford, Nike and Apple logos, the biohazard, peace and recycling symbols and
  the four signatures keep **0 %** of their outlines, the German eagle 45 %. This is the whole of
  the 15.7 % mean loss on clean graphics; the median loss is 0.3 %. The measurements below use the
  contrast √(ΔE² + (100 Δα)²); the current R is left as the engine computes it.
- **Which factor kills** (counterfactual: the factor set to 1, minimum 0.45): scale is the binding
  one. Without it the photos keep 87–90 % of their chains (34 % on noise); without isolation 13–26 %;
  without persistence the result barely moves (2.0 → 2.1 % on JPEG photos), since persistence
  repeats length. Lowering the minimum to 0.20 keeps 53 % of the photos' length but the subject over
  texture falls to 46 % precision: no single fixed minimum suits both, because the score has no term
  that separates texture from outline once length stops doing it.

### 4.3 Adaptive length thresholds

Each method computed per image on its own chain lengths; a chain is kept when L ≥ the threshold
(no other factor). Recall / precision as in §3.2; "length" is the share of chain length kept:

| Threshold | graphics clean: recall | graphics noise: recall / precision | photos JPEG 35: length / recall | photos noise: precision | texture clean: recall / precision |
|---|---|---|---|---|---|
| none | 100 % | 100 / 91.4 % | 100 / 100 % | 72.8 % | 100 / 43.1 % |
| Otsu on log L | 83.4 % | 84.7 / 92.5 % | 85.4 / 84.9 % | 75.1 % | 96.1 / 45.4 % |
| triangle (Rosin) on log L | 65.3 % | 72.6 / 93.8 % | 28.5 / 30.5 % | 81.7 % | 87.6 / 85.3 % |
| head/tail, first break (the mean) | 77.1 % | 79.7 / 94.1 % | 68.7 / 69.2 % | 78.1 % | 93.6 / 52.7 % |
| head/tail, second break | 60.0 % | 66.9 / 97.2 % | 37.9 / 39.8 % | 84.2 % | 88.4 / 72.7 % |
| power-law tail onset x_min (Clauset) | 95.0 % | 95.3 / 92.9 % | 59.1 / 60.0 % | 81.9 % | 96.6 / 49.5 % |
| current R ≥ 0.45 | 84.3 % | 96.1 / 98.2 % | 14.5 / 16.5 % | 94.2 % | 91.6 / 96.5 % |

- Every length-only cut **loses real edges on graphics** (5 to 40 % of the outline length): a short
  chain of a logo is a real, wanted detail. Length must not be a hard cut; on graphics nothing should
  be cut at all.
- On photos the methods disagree wildly (the triangle keeps 28 % of the length, Otsu 85 %): the
  log-length histogram has no natural break. The **head/tail breaks** behave most predictably across
  families (the first break keeps 69–77 % of photo length and the second 38–44 %, on every photo
  variant), which is what "many small, some medium, few large" asks for: the first break is the
  mean, the line between small and medium; the second, between medium and large. The power-law
  x_min fits graphics (it keeps nearly everything there) but is erratic on photos.
- Used alone, no length threshold separates texture from the subject on the synthetic scenes
  (precision 45–73 % at good recall, against the current score's 96 %, which there benefits from
  the subject's size): length belongs **inside** the score, relative to the image (§5), not as the
  score.

### 4.4 Which cue separates what

Precision of the kept length when the threshold is set, per image, to keep 95 % of the truth (a
ranking test: it does not depend on a threshold value), mean over cases:

| Cases | current R | length | contrast | −log NFA | surround (low) | persistence ½ | persistence ¼ | proposed (§5) |
|---|---|---|---|---|---|---|---|---|
| graphics JPEG 35 (junk) | 97.7 | 97.5 | 99.7 | 98.3 | 97.9 | 98.3 | 96.0 | 98.6 |
| graphics noise (junk) | 99.1 | 99.3 | 99.8 | 99.8 | 98.3 | 99.5 | 99.0 | 99.7 |
| photos noise (junk) | 76.0 | 75.8 | 78.2 | 77.0 | 78.1 | 76.2 | 74.9 | 77.4 |
| sparse texture, sharp | 99.5 | 99.5 | 80.4 | 97.9 | 47.0 | 80.6 | 97.7 | 99.5 |
| dense texture, blurred background | 83.2 | 81.0 | 81.6 | 85.1 | 53.5 | 54.2 | 80.4 | 92.5 |
| dense texture, sharp | 47.6 | 47.3 | 45.4 | 49.3 | 21.6 | 43.9 | **68.3** | **70.7** |
| dense texture, sharp, JPEG 35 | 31.5 | 30.1 | 51.6 | 34.1 | 24.7 | 44.3 | **70.5** | **63.3** |
| dense texture, sharp, noise | 31.3 | 31.6 | 48.8 | 33.3 | 29.9 | 49.5 | **67.8** | **63.1** |
| mean of the 15 texture and graphics rows | 81.5 | | | | | | | **89.5** |

- **Junk** (noise and JPEG chains) is best rejected by **contrast** and by the a contrario
  significance (§4.5); all cues are close on photos (75–78 %), where the clean photo's own chains are
  the truth and include its texture.
- **Texture against the subject**: once the subject is not simply the longest thing in the image
  (dense, sharp texture), the measured **persistence at ¼ scale** is the single best cue (68 % against
  47 % for the current score and for length), and the only one that holds under JPEG and noise.
  Persistence at ½ is too weak a blur: texture elements of 2–8 px survive it.
- The surround energy alone ranks poorly (22–53 %): the subject's own outline crosses busy
  neighborhoods too. It helps a little in combination (§5).

### 4.5 A contrario significance of chains

−log₁₀ NFA = −log₁₀ N_chains − (L / 2) · log₁₀ H(μ), with μ the 10th percentile of the color
gradient norm (Oklab ×100, σ₀-smoothed, with the opacity gradient) along the chain, H the share of
the image's pixels at least that strong, L / 2 independent samples (Desolneux et al. 2001; the
minimum instead of the 10th percentile gives the same picture, slightly stricter).

- On graphics, chains with NFA > 1 cover 0.4 % of the clean truth (1.0 % at half size, 0.2–0.6 % on
  the other variants), while they hold a large part of the JPEG and noise junk: as a gate (NFA > 1 →
  R = 0) it raises the precision on JPEG 35 from 88.3 to 93.3 % and on noise from 91.4 to 95.5 % for
  a recall of 99.0–99.8 %.
- On photos it keeps 62 % of the chains of the JPEG variant (88 % of the length) and 42 % of the
  noise variant's: it says "this edge is real", nothing about its importance. On the synthetic
  scenes it keeps the texture (75 % of chains, precision 44 %): texture is meaningful, as Cao et al.
  (2005) warn.
- It replaces the significance factor that is 1 for every chain today, costs one sorted histogram
  of the gradient norm per image (17 ms on a 2 MP photo, a plane of floats that the edge detection
  already builds), and adapts to the image by construction.

### 4.6 Measured persistence

Share of a chain's points with an edge point of the coarser level (the analyzed image reduced by
2 or 4, edges detected with the same settings) within one coarse pixel plus 1 px, normals within 20°.

- **Discrimination** (length-weighted AUC, main vs not): subject over texture 0.85 at ½; true vs
  junk on degraded graphics 0.96 at ½. At ¼ it is the best texture cue of §4.4.
- **Cost**, measured with a full detection on the reduced image (the upper bound): ¼ scale **9 %**
  of the edge stage on photos (25 ms of 273 ms, median), ½ scale 28 %. The engine version needs only
  the tensor and non-maximum suppression on the L plane halved twice (no localizer, no chaining),
  so it is cheaper still; the memory is a sixteenth of one plane. The pyramid is not built during the
  vectorization today (research/12 §2.4): building L at ¼ once and sharing it with the blob detector,
  which halves L by itself, is the cheap path.
- **Limit**: on small graphics (the half variants, 100–200 px), the fine details of a drawing (the
  inner lines of a small icon) do not survive ¼ and get a low persistence although they are wanted;
  persistence must not be a gate, and its weight must be checked on the graphics recall (§5.4).

### 4.7 Texture: surround energy

ρ = (sum of the contrasts of the **other** chains' points within 8 px of each point) / (2 · 8 px ·
the chain's own contrast), averaged over the chain: about the number of edges of comparable
strength crossing its neighborhood (Grigorescu et al. 2003, with strengths instead of counts).

- Medians: subject outlines 0.59, texture 0.74 (synthetic, clean); true edges 1.28, junk 2.43
  (graphics noise); photos 1.9–2.2. The best single cut (Youden) is ρ ≈ 1.5 on the degraded
  graphics, which sets the constant ρ₀ = 1.5 below.
- The current isolation counts neighbors of comparable or smaller *length* within 0.1 D (110 px on a
  photo), whatever their strength: every photo chain has dozens, so it multiplies R by 0.1–0.3 on
  photos and by 1 on logos. Removing it alone raises the photos from 2 to 15 % of the chains kept
  (§4.2).

### 4.8 Sharpness

- **Measured share.** σ_b is measured on **under 1 %** of the edge points of the door, the cavern,
  the reef's coral, the spruce forest, the rusty chain and Hokusai's wave (`blur_raw` is NaN: no
  response at the second scale or a fallback), on 20–48 % of the points of photos with a smooth
  subject (balloon 44 %, pomegranate 44 %, underwater 43 %, gazania 48 %). Where measured, the median
  chain σ_b is 0 on most photos and the 90th percentile 0.3–2.6 px.
- **Where it works it works well.** Subject over a blurred background (σ = 2.5 px): subject outlines
  median σ_b 0.04 px (90th percentile 0.38), background texture 2.25 px (10th percentile 1.51): a
  clean separation, and the score with sharpness keeps 92.5 % precision against 83.2 % today (§4.4,
  "dense texture, blurred background").
- **Hence a relative and conditional factor**: compare a chain's σ_b with the image's own quartiles,
  and only when the image has enough measured chains (≥ 15 % of them, ≥ 20) whose interquartile range
  is at least 0.5 px; otherwise the factor is 1. A uniformly soft photo or a blurred logo is not
  penalized: only the softer part of an image with a sharp part is.

### 4.9 Photos: what a better score shows

Overlays of the chains kept on the door and the reef (not committed; read as images). The current
score keeps 0 chains on the door and 12 on the reef, in the coral texture. The proposed score at a
minimum of 0.5 keeps 3,152 of 41,251 chains on the door (27 % of the length): the arch, the lintel,
the door's planks, the steps, the joints of the larger stones; the wood grain and the small stones
are partly kept, the fine stone texture dropped. On the reef it keeps 1,231 of 10,994 (35 % of the
length): the outlines of the coral heads, the fish, the surface's ripples. On a rubble wall the
stones are the drawing; whether their joints are "main lines" or texture to drop is a question of
the output's size, which only the benchmark of §6 can settle: the relevance should rank, and the
tracing should spend precision by rank.

## 5. Proposed score

### 5.1 Two questions, not one

The measurements separate two questions that the current score mixes:

1. **Is the edge real?** (not noise, not a JPEG artifact). Answered by the a contrario test of
   §4.5, adaptive to the image, with no free constant but ε = 1.
2. **Is it a main line or a detail?** (structure against texture). Answered by a ranking of the
   real edges on measured cues, relative to the image's own distributions.

### 5.2 Formula

R = 0 when the chain's NFA ≥ 1 (not meaningful); otherwise R is the weighted geometric mean of five
factors in 0..1:

| Factor | Definition | Weight | Grounds (§2) | Measured (§4) |
|---|---|---|---|---|
| **length** | L_g / (L_g + L*): L_g the length of the chain's continuation group, doubled when the group closes; L* the image's **second head/tail break** of its chain lengths (the line between medium and large) | 2 | contour integration, closure (Field et al., Kovács & Julesz); heavy-tailed breaks (Jiang) | §4.1, §4.3 |
| **contrast** | c / (c + c̃): c the mean step √(ΔE² + (100 Δα)²), opacity included; c̃ the median chain contrast of the image, at least 2 JNDs (4 ΔE) | 1 | JND units, local contrast (Peli) | §4.2 bug, §4.4 |
| **persistence** | max(p¼, 0.05): the share of the chain's points found again on the ¼-scale level | 2 | scale space (Witkin, Lindeberg, Arbeláez et al.) | §4.4, §4.6 |
| **texture** | 1 / (1 + (ρ / ρ₀)²), ρ the surround energy, ρ₀ = 1.5 | 0.5 | surround suppression (Grigorescu et al.), texture gradient (Martin et al.) | §4.7 |
| **sharpness** | 1 / (1 + s), s = max(0, σ_b − q₂₅) / max(0.5 px, q₇₅ − q₂₅) on the image's measured chain σ_b quartiles; 1 when the image's σ_b does not spread (§4.8) or the chain has no measured σ_b | 1 | depth of field, blur as depth (Pentland, Marshall et al.) | §4.8 |

The weights are those of the best of five variants on the ranking test (§4.4; the variants differed
by the persistence level, its weight, the length weight and the texture weight). Removed against
today: the diagonal-relative **scale** (§4.1: it sinks photos), the **persistence formula**
(it repeated length), the count-based **isolation** (blind to strength), the constant
**significance** (now the gate). Shapes (segments, arcs, circles, ellipses) keep their own NFA in the
gate and the same factors on their support chains; strokes and spots keep today's score until a
study of their own (their 1,500-per-script listing is unchanged).

### 5.3 How each constant is set

No constant is set by eye; each has a measurement that sets it and a test that keeps it:

- **ε = 1** (the gate): the a contrario convention; checked by the graphics recall (≥ 99 % kept,
  §4.5) and the junk precision (§4.4).
- **L*** is not a constant: the image's own second head/tail break.
- **c̃** is the image's median chain contrast; its floor of 2 JNDs comes from research/10 §1.
- **ρ₀ = 1.5**: the Youden point of ρ between true edges and junk on the degraded graphics (§4.7).
- **The ¼ level** (rather than ½): §4.4, the best texture cue; ½ lets 2–8 px elements through.
- **The sharpness quartiles and the spread condition** (≥ 15 % of chains measured, interquartile
  range ≥ 0.5 px): the measured shares of §4.8, so that only images with a real sharp/soft contrast
  use the factor.
- **The weights**: fitted on the ranking test of §4.4 (synthetic truth and degraded graphics), then,
  once the tracing uses R (§6), re-checked by the benchmark sweep of §6.1, which is the final judge:
  the weights and the minimum are kept only where the fidelity/size front improves.

### 5.4 What it does, measured

Set metrics as §4.2 (recall / precision, mean over cases), the proposed score against today's:

| Selection | graphics clean: recall | graphics JPEG 35: recall / precision | photos JPEG 35: length kept | texture clean: recall / precision | dense texture, ranking (precision at 95 % recall) |
|---|---|---|---|---|---|
| current R ≥ 0.45 | 84.3 % | 96.8 / 96.6 % | 14.5 % | 91.6 / 96.5 % | 53–65 % |
| proposed R ≥ 0.20 | 98.9 % | 98.4 / 95.9 % | 84.5 % | 99.5 / 45.1 % | **74–82 %** |
| proposed R ≥ 0.35 | 96.0 % | 94.1 / 98.1 % | 42.2 % | 99.3 / 52.5 % | |
| proposed R ≥ 0.50 | 90.2 % | 89.6 / 98.6 % | 32.3 % | 99.1 / 58.5 % | |

- Transparent logos and signatures get their outlines back (the opacity step in the contrast).
- On photos the proposed score keeps the structure the operator saw at a lower minimum (the door's
  arch, lintel, planks and steps; the reef's coral heads and fish, §4.9) instead of 0 to 12 chains.
- The ranking is better where it matters (dense texture: +16 to +21 points of precision at equal
  recall, §4.4 and this table); the absolute minimum is not a solved problem: at any fixed minimum,
  graphics lose a few percent of their outline (inner lines of small icons, which persistence at ¼
  does not see) and the synthetic texture keeps half its chains (its sparse, contrasted specks are
  real, visible, persistent features). Two consequences for §6: the tracing must not drop what is
  under the minimum, only simplify it, and graphics need a guard.
- **Guard for graphics** (to measure in §7 item 4): a chain is never in the lowest class when its
  group is longer than 0.05 D or its contrast is above 2 c̃, and an image with fewer than a few
  hundred chains per megapixel (every logo, icon and flag of the corpus; photos have thousands) skips
  the lowest class. The thresholds come from §4.1's distributions and are checked on the graphics
  recall (target ≥ 99.5 % outside the lowest class).

### 5.5 The Minimum relevance and per-image adaptivity

The adaptivity sits in the factors (L*, c̃, the NFA's H, the sharpness quartiles are the image's
own), so one default minimum means the same thing on a logo and a photo: "a medium-or-longer,
contrasted-for-this-image, persistent, non-texture, in-focus edge". The display default is the
value that keeps the subject outlines of the synthetic truth (recall ≥ 99 %) at the best precision:
0.35 for the Overview (§5.4). For the tracing, §6 uses two thresholds derived from one setting and
measured on the benchmark, not fixed here.

## 6. How the tracing should use the relevance

Today every chain reaches the tracing through the boundary ↔ edge association (F″, §9): a crack
matched to an edge point makes its sub-piece a **real edge**, which gets the geometric models
(lines, arcs, on-guide, symmetries) and the coverage or edge-point positions with their variance;
the rest is a **posterization edge**, traced with Béziers only. The relevance never enters. The
proposal gives each real-edge sub-piece the relevance of the chains it follows and lets that decide
how much precision the piece is worth, so that the Minimum relevance acts on the SVG.

1. **Relevance of a boundary piece.** `RunStatus.matched` already gives, per crack, the matched
   edge point, and `EdgePoints.chain` its chain: the piece's relevance is the length-weighted mean R
   of the chains of its matched points (no new association). Unknown cracks take their neighbors'.
2. **Three classes, one threshold.** With R_min the Minimum relevance (Detail-driven, point 4):
   - **R ≥ R_min — kept**: traced as today (real-edge geometry, its tolerance, guides, symmetries).
     For graphics nearly everything is here or in the next class (§5.4 guard).
   - **R_min / 2 ≤ R < R_min — simplified**: still a real edge for its position, but traced with
     the tolerance and τ_perc multiplied by a factor k_s (first value to measure: 2), without
     whole-shape geometry (no symmetry, no repeat, no on-guide model), corners only at turns of more
     than the Smoothness angle × 1.5. Fewer nodes where nobody looks (DeCarlo & Santella 2002).
   - **R < R_min / 2 — detail**: treated as a posterization edge (Béziers only, coverage position,
     tolerance × k_s), and its regions become candidates for the small-region merge (§6.3).
3. **Small regions on irrelevant boundaries.** A region whose whole boundary is "detail" and whose
   area is under the Scale-driven merge area × k_a (first value: 4) merges with its most similar
   neighbor (the existing `SmallZones` path, §3.5 point 3), unless it is a salient zone
   (`perception.rs`: a salient zone is never merged for irrelevance; this is the protection of phase B4 in
   research/11). This is where the operator's "details that may go" leave the output: the texture's
   specks, not the subject's.
4. **Minimum relevance and Detail.** The Minimum relevance of the edges becomes a real setting of
   the Tracing tab (Expert), with the Overview showing the three classes in three colors; its
   automatic value is driven by Detail (a new column of the `SLIDER` table, measured like research/08:
   one sweep of R_min per anchor, the value on the fidelity/size front). The per-image adaptivity
   lives in the score itself (L*, the NFA, the surround, the relative sharpness all come from the
   image's own distributions), so one threshold means the same kind of edge across image types
   (§5.5); its value is set by the benchmark, not here.

### 6.1 Measurement protocol

Each step behind an experiment switch first (`--experiment relevance_trace=…`), then default:

- `eval testdata --baseline testdata/baseline.json --jobs 1` through `scripts/safe-run.sh`, all
  687 cases; columns: mean ΔE, p95, nodes, bytes, SVG/PNG ratio (median and share above 1), seams
  per MP, salient zones lost and their ΔE, colorfulness kept; per family and variant.
- **Expected**: graphics (logos, icons, flags, pictograms, lettering, signatures, emblems,
  illustrations) bit-identical or within ±0.01 ΔE, since the guard of §5.4 keeps their edges out of the lowest class; photos
  fewer nodes and bytes (the target: the SVG/PNG ratio of photos falls, today median 3.35 at the
  default, research/08 §8.1) at a small ΔE cost; salient zones lost not worse (they are protected).
- **Never regress**: the gate of `eval --baseline` (mean ΔE worse by at most 0.25) holds on the
  whole benchmark; in addition, per family, mean ΔE not worse by more than 0.02 on graphics, and on
  photos the ΔE cost is reported against the nodes and bytes saved for the operator's decision.
- The heatmaps of the photos (`target/eval/*.diff.png`) and the triage maps are read where ΔE rises,
  to check the error lies in texture, not on the subject's outline.
- Sweep of k_s, k_a and R_min with `--report-only`, one process at a time, to place the new Detail
  anchors.
- **Relation to the past experiment.** `relevant_guides=true` removed the irrelevant *base shapes
  and spots* from the tracing, which then fell back on the free models on the same edge points:
  nothing changed (0.7894 → 0.7892 ΔE). The proposal acts on the **edge chains**, through the
  tolerance and the merge of the pieces they explain, which is where the nodes of photos are
  (research/08 §8.1: photos are the cases above the PNG size).

## 7. Implementation plan (for approval; not started)

Each item: goal · files · tests · acceptance. Engine items are measured with `eval --baseline`
(`--jobs 1`, `scripts/safe-run.sh`), with a new baseline only in its own commit when an item changes
the output. Items 1–4 change **no** SVG (display and analysis only); 5–7 change the output behind
an experiment switch first.

1. **Contrast with opacity (bug fix).** The contrast factor uses √(ΔE² + (100 Δα)²) per edge point,
   so transparent logos and signatures get relevant outlines. · `relevance.rs` (`support_contrast`),
   `docs/ALGORITHM.md` §7.4 · unit test: a black disc on a transparent background has an outline of
   relevance ≥ the automatic minimum · SVG unchanged (display only); Ford, Nike, Apple and the
   signatures show their outlines in the Overview.
2. **Shared ¼-scale level and measured persistence.** Halve the L plane twice once per session
   (`raster/pyramid.rs::halve`), run the tensor and non-maximum suppression on it (no localizer,
   no chaining), store the coarse points on a grid; per chain, p¼ = share of points with a coarse
   point within 1 coarse px + 1 px and normals within 20°. Share the halved planes with the blob
   detector (`detect/blobs.rs`), which halves L itself today. · `raster/pyramid.rs`, `edges/`
   (a coarse-points function), `lib.rs` (session field), `detect/blobs.rs`, `docs/ALGORITHM.md`
   §7.4, §14.5 · tests: a disc's outline persists (p¼ ≥ 0.9), a field of 2 px dots does not
   (≤ 0.2); determinism; golden native = WASM · `perf` on 2 MP: edge stage +≤ 10 %; `perf --memory`
   on the large photos within the §14.5 estimate (recalibrate if not); SVG unchanged.
3. **The other measured cues.** Per chain: the a contrario NFA (sorted histogram of the σ₀ color
   gradient norm with opacity, H(μ) at the chain's 10th-percentile gradient, L/2 samples); the
   continuation groups and their closure (endpoints within 4 px, tangents within 35°, contrasts
   within ×2; union-find, deterministic order); the surround energy ρ (8 px, other chains' points);
   the image's L* (second head/tail break), c̃, and σ_b quartiles with the spread condition.
   · new `crates/core/src/relevance/` submodules (`cues.rs`), `relevance.rs` · unit tests on
   synthetic scenes (a long low-contrast outline on a calm image is meaningful, a noise speck is not;
   two collinear chains with a 3 px gap are one group; a closed ring closes; a sharp disc over a
   2.5 px-blurred texture gets the higher sharpness factor; the spread condition is off on a
   uniformly blurred image) · `perf`: + ≤ 5 % on 2 MP; SVG unchanged.
4. **The new score and its display.** Replace the five factors by those of §5.2 (gate + five
   factors, weights 2/1/2/0.5/1), show them in the clicked guide's details (plain names, numbers
   under Technical details), the Overview's minimum default 0.35, the guard of §5.4; keep the
   1,500-per-script listing, the most relevant first. · `relevance.rs`, `inspect.rs`, generated TS
   types, `app/src/lib/locales/*.json` (factor names), docs/ALGORITHM.md §7.4, docs/UI.md · tests:
   the current unit test (disc relevant, dots not) still passes; transparent disc relevant; a
   graphics recall test on three corpus logos (every truth edge above the lowest class);
   determinism; golden · acceptance on the study's protocol, re-run as a dev command
   (`openvectorizer relevance`, crates/cli, the throwaway tool of this note made permanent):
   graphics clean recall ≥ 99.5 % outside the lowest class, dense-texture ranking ≥ 74 %,
   photos: the door's arch and the reef's fish in the Overview at the default (screenshots for the
   operator); SVG unchanged.
5. **Relevance of boundary pieces** (experiment `relevance_trace`, off). Each real-edge sub-piece
   gets the length-weighted mean R of the chains of its matched points (`RunStatus.matched`,
   `EdgePoints.chain`); the Tracing › Boundaries view shows the three classes. · `assoc.rs`,
   `planar.rs`, `inspect.rs`, app view · tests: a piece on a relevant chain is "kept", a piece on
   texture "detail"; determinism · SVG unchanged with the switch off.
6. **The tracing spends precision by class** (behind the switch): "simplified" pieces get tolerance
   and τ_perc × k_s and no whole-shape geometry; "detail" pieces are traced like posterization edges
   (Béziers, coverage, tolerance × k_s); regions entirely bounded by "detail" pieces under k_a × the
   Scale merge area join their most similar neighbor unless they are salient zones. Sweep k_s ∈
   {1.5, 2, 3}, k_a ∈ {2, 4, 8}, R_min ∈ {0.25, 0.35, 0.5} with `--report-only`, one process.
   · `trace/` (per-piece tolerance), `repair.rs` (`SmallZones` path), `options.rs`
   (`Experimental`), docs/ALGORITHM.md §9–§10 · tests: a logo traced identically (bit-identical SVG
   on the clean logos); a textured synthetic scene loses nodes on its texture and keeps its subject
   within the old error · acceptance (§6.1): graphics families within ±0.01 ΔE and their node
   counts unchanged; photos: nodes and bytes down (target −20 % at the default), mean ΔE on photos
   reported, the whole-benchmark gate (+0.25) held; salient zones lost not worse; heatmaps read.
7. **Minimum relevance as a Detail-driven setting.** Adopt item 6 as default if accepted, the
   Minimum relevance of the edges becomes a Tracing setting (Expert), its automatic value a column
   of the `SLIDER` anchors measured like research/08 (one R_min per anchor on the fidelity/size
   front), mirrored in `slider.ts`; manual value wins. · `options.rs`, `app/src/lib/engine/slider.ts`
   and its test, `DEFAULT_OPTIONS`, generated TS, locales, docs/UI.md, docs/ALGORITHM.md §20
   · tests: table monotone, manual wins, old settings load; e2e of the setting · acceptance: at
   every anchor the front is at least as good as today's (ΔE/p95 against nodes/bytes, triage
   metrics), new baseline in its own commit.

Order rationale: 1 is a bug and free; 2–3 give the measurements (and the pyramid the blobs need);
4 makes the Overview right without touching the output; 5–7 are the output changes, each measurable
alone.

### 7.1 Implementation (approved plan, as carried out)

The order of §7, one commit or more per item, each checked by `cargo test`, clippy, and for the
engine items `eval --baseline` (`--jobs 1`, by category through `scripts/safe-run.sh`) and the
golden test. Items 1–4 must leave every SVG bit-identical.

1. **Contrast with opacity.** Goal: transparent outlines get their contrast. Files: `relevance.rs`
   (`support_contrast` reads `EdgePoints.alpha`, √(ΔE² + Δα²) in engine units), ALGORITHM §7.4.
   Test: a black disc on a transparent background has an outline at or above the automatic
   minimum. Acceptance: SVG unchanged (`relevant_guides` is off).
2. **¼ level and measured persistence.** Goal: p¼ per chain. Files: `raster/pyramid.rs` (two
   halvings of L, a, b, and of the opacity on a transparent image, kept by the raster stage),
   `edges/coarse.rs` (color tensor and non-maximum suppression on the ¼ planes, perceptual floor,
   points on a grid with their orientation; p¼ of a run of points), `detect/blobs.rs` (reads the
   shared halvings of L instead of halving L itself: same bits), `lib.rs` (raster stage),
   ALGORITHM §7.4, §14.5. Tests: a disc's outline persists (≥ 0.9), a field of 2 px dots does not
   (≤ 0.2), determinism, blobs unchanged. Acceptance: `perf` edge stage + ≤ 10 % on 2 MP;
   `perf --memory` on the large photos within the §14.5 estimate; SVG unchanged.
   The color planes (not only L) are halved so that an isoluminant outline (a flag's red against
   blue) persists; the blobs keep reading L.
3. **The other cues.** Goal: per chain the a contrario −log₁₀ NFA, the continuation group (length,
   closure), the surround energy ρ, the sharpness; per image L*, c̃, the σ_b quartiles and the
   spread condition. Files: `relevance/cues.rs` (the module becomes `relevance/mod.rs`), the raster
   stage (the gradient-norm histogram is read before the smoothed planes are freed; the cues of
   the chains are kept by the session: a few floats per chain). Tests of §7 item 3. Acceptance:
   `perf` + ≤ 5 % on 2 MP; SVG unchanged.
4. **The new score and its display.** Goal: §5.2's gate and five factors for the edge chains and
   the base shapes (their own NFA in the gate, the factors on their support), strokes and spots
   unchanged; the Overview's edge minimum 0.35; the §5.4 guard (flag per guide, and per image the
   sparse-image skip of the lowest class) exposed for item 5. Files: `relevance/`, `inspect.rs`,
   generated TS (`Factors` fields become optional: a guide shows its own factors), the guide
   details of `DetectionPanel.svelte`, locales en + fr, ALGORITHM §7.4, UI.md; the dev command
   `openvectorizer relevance` (`crates/cli/src/relevancebench.rs`, the protocol of §3 and the
   tables of §4.2, §4.4, §5.4) with the subject-over-texture generator in `synth/texture.rs`.
   Tests: disc relevant and dots not; transparent disc relevant; three corpus logos (a transparent
   one among them) with every truth edge above the lowest class; determinism; golden.
   Acceptance: on `openvectorizer relevance`, graphics clean recall ≥ 99.5 % outside the lowest
   class, dense-texture ranking ≥ 74 %; screenshots of the door and the reef in the Overview;
   SVG unchanged.
5. **Relevance of boundary pieces** (`--experiment relevance_trace`, off). Goal: each real-edge
   run of a boundary gets the length-weighted mean R of the chains of its matched points, and a
   class (kept / simplified / detail, with the guard). Files: `assoc.rs` / `planar.rs`,
   `options.rs` (`Experimental`), `inspect.rs`, the Tracing › Boundaries view. Tests of §7 item 5.
   Acceptance: SVG unchanged with the switch off.
6. **Precision by class** (behind the switch). Files: `trace/`, `repair.rs`, `options.rs`,
   ALGORITHM §9–§10. Sweep k_s, k_a, R_min with `--report-only`, one process, by category.
   Acceptance of §6.1; if the front is ambiguous, the numbers go to the operator.
7. **Detail-driven setting.** Only if item 6 is accepted: three `SLIDER` columns (minimum
   relevance, simplified/detail limit, loosening of the simplified class) measured per anchor with
   held-out validation (research/08), the Expert setting under Vector › Tracing with Auto/reset,
   `slider.ts` mirror and its test, `DEFAULT_OPTIONS`, generated TS, locales, e2e and screenshots,
   new baseline in its own commit.

**Scope change (operator, 2026-12-14).** The pipeline becomes a strict linear chain (docs/UI.md §1):
the pre-processing (size, pixel art, a clean-up whose strength is decided from signals measured
before it) runs first and every detection reads its output. The edge chains the score is measured
on will change, so items 1–4 were carried out and items 5–7 (tracing by class, Detail-driven
thresholds) **stopped**, to be planned again on the new chain. The constants of §5 stay reproducible:
`openvectorizer relevance` measures them again on whatever chains the engine produces.

**Chain order** (docs/UI.md §1: a module uses only what earlier modules and tabs produced). Every
cue of the score comes from the edge stage or before it: the edge chains and their points (σ_b
included), the ¼ level that the edge stage builds from the planes it reads, the gradients of those
planes' σ₀ smoothing. Nothing comes from the Zones tab (salient zones, smooth areas) or later. The
base shapes' relevance adds only their own length and test, from the Shapes stage where it is shown.
The relevance therefore stays in the Edges and Shapes sections and the Overview, with no loss;
§2.6's texture cue is the surround energy of the chains, not the salient zones.

#### Results

Commits: plan `35b2eee`; item 1 `b0e5764`; items 2–3 `334b58f`; item 4 `755caaf` (and the
documentation commit that carries this section).

- **SVG unchanged.** Every case of the benchmark gives the same ΔE, p95, nodes, bytes and paths as
  `testdata/baseline.json` (eval by category, `--jobs 1`); golden test native = WASM.
- **Cost** (`perf`, 2 MP scenes, best of 3): the ¼ level 13 ms (after vectorizing the halving's
  horizontal pass, same bits; 20 ms before), the cues 7–13 ms. Edge stage 69 → 89 ms on the sharp
  scene, 286 → 312 ms on the blurred noisy JPEG; stage D 69 → 62 and 43 → 36 ms (the blobs read the
  shared halvings of L): edges + stage D +6 to +9 %, whole vectorization +1 to +2 %. The plan's
  "edge stage + ≤ 10 %" holds for edges and stage D together, not for the edge stage alone on the
  simple scenes (the halvings cost per pixel, the edges per point).
- **Memory** (`perf --memory`, the two largest photos): the door 497 → 500 MB at peak (session
  221 → 224 MB), the rusty chain 543 → 546 MB (240 → 243 MB); within the §14.5 estimate, not
  recalibrated.
- **Deviations from §5**, measured:
  - persistence also asks the coarse edge to keep half the fine point's step: without it, 5 px
    specks of strong contrast and the mean tone of a field of dots persisted (the old unit test's
    dots scored 0.353 against the 0.35 minimum, persistence 0.83); with it they score under it;
  - the sparse-image guard counts chains, not chains per megapixel: on the benchmark the graphics
    have 9 to 5,067 chains per megapixel and the photos 163 to 29,500 (small drawings are small),
    while in absolute count the graphics have at most 170 chains but for four emblems (854–1,323)
    and the photos at least 606 but for the balloon (100): the limit is 300;
  - the gradient histogram of the NFA reads every other pixel of every other row (128 bins per
    octave of the squared norm), for time.
- **Protocol** (`openvectorizer relevance`, the tables of §4.2 and §5.4 on the engine's chains;
  len = share of chain length kept, rec = recall, prec = precision, class = recall outside the lowest
  class at R_min = 0.35 with the guard, rank = precision at 95 % recall), in %:

| Cases | chains | R ≥ 0.20 len / rec / prec | R ≥ 0.35 len / rec / prec | R ≥ 0.50 len / rec / prec | class | rank |
|---|---|---|---|---|---|---|
| graphics clean (85) | 73 | 97.9 / 98.4 / 99.8 | 92.0 / 93.6 / 99.9 | 85.1 / 87.7 / 99.9 | **99.74** | 99.8 |
| graphics JPEG 35 | 105 | 90.3 / 98.9 / 95.4 | 84.6 / 95.6 / 97.4 | 77.6 / 89.0 / 98.8 | 99.86 | 97.9 |
| graphics noise | 168 | 90.2 / 98.5 / 97.9 | 84.0 / 93.6 / 99.6 | 77.3 / 87.7 / 99.8 | 99.68 | 99.7 |
| graphics blur | 53 | 98.0 / 98.4 / 99.6 | 94.6 / 95.7 / 99.9 | 88.0 / 90.2 / 99.9 | 99.65 | 99.7 |
| graphics half | 39 | 95.9 / 97.1 / 98.2 | 81.9 / 85.0 / 99.4 | 73.4 / 77.5 / 99.6 | 99.56 | 99.2 |
| photos JPEG 35 (26) | 3,073 | 84.6 / 87.6 / 96.1 | 64.8 / 69.5 / 96.8 | 46.6 / 51.8 / 97.6 | 88.6 | 95.5 |
| photos noise | 8,059 | 73.0 / 85.2 / 76.8 | 56.5 / 72.3 / 79.4 | 35.0 / 52.7 / 85.7 | 86.5 | 75.8 |
| photos half | 2,549 | 68.4 / 77.6 / 86.2 | 57.5 / 68.0 / 87.4 | 39.8 / 50.6 / 89.8 | 82.4 | 82.7 |
| texture clean (44) | 798 | 92.1 / 99.9 / 45.3 | 70.9 / 99.9 / 54.8 | 62.3 / 99.9 / 61.0 | 99.92 | 95.8 |
| dense texture, sharp, clean | 1,853 | 93.6 / 99.7 / 11.9 | 51.6 / 99.7 / 21.1 | 36.2 / 99.6 / 29.3 | 99.72 | **85.1** |
| dense texture, sharp, JPEG 35 | 2,042 | 86.9 / 99.5 / 14.3 | 60.4 / 99.5 / 20.3 | 41.8 / 99.3 / 28.5 | 99.69 | **82.4** |
| dense texture, sharp, noise | 1,501 | 92.9 / 99.7 / 16.5 | 59.8 / 99.7 / 24.8 | 39.1 / 99.6 / 37.4 | 99.84 | **87.7** |
| dense texture, blurred background, clean | 832 | 85.3 / 100 / 46.8 | 79.5 / 100 / 51.7 | 69.6 / 100 / 59.9 | 100 | 99.7 |

  Acceptance of item 4: graphics clean recall outside the lowest class 99.74 % (target ≥ 99.5 %);
  dense-texture ranking 82–88 % (target ≥ 74 %). The ranking test here is the precision of the
  most relevant chains that reach 95 % of the truth they explain, by points, close to but not the
  same as §4.4's (length precision at the threshold that keeps 95 % of the truth): the figures are
  not comparable digit for digit with §4.4. The graphics that still lose outline to the lowest
  class are the four dense emblems (89–97 %, not sparse at 854–1,323 chains), the flag of Brazil
  (86–94 %: its motto and stars) and some half-size variants. The subject's precision on texture
  (21–25 % at 0.35 on dense sharp texture) is the §5.4 limit, unchanged: the texture's specks are
  real, visible, persistent edges; the score ranks them below the subject (rank 82–88 %) but no
  minimum removes them, which is what the classes of §6 were for.
- **Overview** at the default minimum (screenshots of the e2e `screens` run, not committed): on the
  door, the arch, the lintel, the planks, the steps and the joints of the stones; on the reef, the
  fish, the coral heads and the surface's ripples. The edges list stops at its 1,500 most relevant
  chains (`MAX_PER_SCRIPT`): on the busiest photos more chains pass the minimum than are listed.
- **Sharpness**: its spread condition uses the quartiles of all measured chains, so it acts only
  when the sharp part and the blurred part each hold a good share of the measured chains (a test
  with half the image blurred triggers it; six sharp discs over 168 blurred dots do not).

#### Items 5–6 on the linear chain (2026-12-15)

Carried out on the linear chain (research 14 §8 item 9), behind `--experiment relevance_trace`
(off by default; every SVG is unchanged with it off). The rules as built are ALGORITHM §9.5; they
depart from §6 and §7 item 6 where a measurement decided:

- **A boundary is loosened only when it has no kept piece** (a boundary is fitted as one run: one
  tolerance per run). Its corners stay sharp only above 1.5 × the Smoothness angle and it gets no
  raster guide; its whole-shape geometry, repeats and symmetries **stay**: on the textured
  synthetic scene, sending the loose boundaries to the plain path added 6–9 % nodes (the `<use>`
  copies of the texture's specks are the cheapest drawing); keeping them, −3 to −5 %.
- **The merge is bounded by area, not thickness.** A region bounded by detail alone merges when its
  area is at most k_a × the smallest shape (Detail-driven). A τ_perc thickness bound merged about
  10 regions on the sailboats (886 of the candidates were "too thick"); the area bound, 692.
- **Salient zones are approximated.** The per-pixel salient zones cost about 160 bytes per pixel:
  the merge spares a region whose color differs from its neighbor's by the salient contrast
  (4 JND) or that holds a thin-stroke center (rigging, hatching).
- **An image with fewer than 300 chains is traced as it is** (the sparse-image rule of §5.4), and
  the guard of §5.4 keeps its pieces out of the detail class.

**Sweep** (photos, 156 cases, `--jobs 1`, against the baseline of `e632845`; dJ = ΔJ of research 08
at k = 0.43, negative = better than moving along the Detail front; "salient lost" over 4,242 zones):

| R_min | split | k_s | k_a | ΔE | p95 | nodes | bytes | dJ | SVG/PNG median | salient lost |
|---|---|---|---|---|---|---|---|---|---|---|
| 0.35 | 0.5 | 2 | 4 | +0.029 | +0.091 | −8.0 % | −6.8 % | +0.0040 | 2.684 → 2.560 | +23 |
| 0.35 | 0.5 | 3 | 4 | +0.039 | — | −8.0 % | −8.1 % | +0.0138 | — | +30 |
| 0.35 | 0.5 | 1.5 | 4 | +0.025 | +0.073 | −8.0 % | −5.8 % | −0.0006 | 2.684 → 2.588 | +22 |
| 0.35 | 0.5 | 1 | 4 | +0.020 | +0.057 | −7.9 % | −4.3 % | −0.0042 | 2.684 → 2.625 | +17 |
| 0.35 | 0.5 | 1 | 8 | +0.024 | +0.061 | −8.4 % | −4.7 % | −0.0025 | 2.684 → 2.621 | +20 |
| 0.35 | 0.5 | 1 | 16 | +0.026 | +0.064 | −8.6 % | −4.9 % | −0.0008 | 2.684 → 2.620 | +23 |
| 0.25 | 0.5 | 1 | 4 | +0.018 | +0.047 | −7.3 % | −4.4 % | −0.0041 | 2.684 → 2.617 | +15 |
| 0.35 | 0 | 1 | 4 | +0.006 | +0.019 | −0.4 % | +2.4 % | +0.0045 | 2.684 → 2.744 | +3 |
| 0.35 | 0.75 | 1 | 4 | +0.025 | +0.077 | −9.6 % | −5.8 % | −0.0066 | 2.684 → 2.597 | +17 |
| **0.35** | **1** | **1** | **4** | +0.031 | +0.104 | **−11.6 %** | **−7.5 %** | **−0.0087** | 2.684 → 2.559 | +27 |
| 0.50 | 1 | 1 | 4 | +0.043 | +0.155 | −15.2 % | −9.7 % | −0.0135 | 2.684 → 2.521 | +40 |

(The first two rows were measured before the loose boundaries kept their repeats; the k_s
ordering is the same after.) What the sweep says: the **loosening only costs error** (k_s = 1, no
loosening, is best); the **gain comes from the detail class** (split 0: no detail, no gain; split
1: every piece under R_min that the guard does not protect is detail); the merge is best small
(k_a 4: the merge alone, k_a 0 against 4, is −3.2 % nodes for +0.007 ΔE, dJ −0.0011). Raising
R_min moves along a better front than Detail does (dJ −0.0135 at 0.5) but loses more salient
zones. The constants (`RELEVANCE_TRACE` in `options.rs`) are set to R_min 0.35, split 1, k_s 1,
k_a 4: the best dJ at the default minimum; a boundary with no kept piece then differs from today
only by its corners and its raster guides.

**At those values** (all 687 cases, by category):

| family | cases changed | ΔE | p95 | nodes | bytes | dJ |
|---|---|---|---|---|---|---|
| photos | 156 / 156 | +0.031 | +0.104 | −11.6 % | −7.5 % | −0.0087 |
| graphics (510) | 27 / 510 | +0.0006 | +0.003 | −3.0 % | −1.1 % | −0.0003 |
| of which emblems (36) | 24 / 36 | +0.008 | — | −4.2 % | — | — |
| drawings (3 engravings) | 3 / 3 | **+0.175** | **+0.679** | −8.6 % | −4.6 % | **+0.141** |
| pixel art | 0 / 18 | 0 | 0 | 0 | 0 | 0 |

Icons, flags, illustrations, pictograms, signatures, synthetic and pixel art: bit-identical (the
sparse-image rule and the guard); logos and lettering, one case each within 0.0003 ΔE. The
whole-benchmark gate (+0.25) holds. Photos, by variant: blur dJ −0.017, half −0.016, noise −0.009,
jpeg35 −0.006, jpeg75 −0.003, clean −0.002. Worst photos: the rusty chain and the spruce forest
(+0.09 to +0.10 ΔE for −18 % nodes), dense texture everywhere.

**Time and memory.** On the rusty chain (the densest photo), a conversion takes 7.1 s instead of
5.5 s (the topology is built twice when regions merge, and the thin-stroke map is read), with
a lower peak (480 MB against 533 MB: fewer nodes).

**Thin structures.** The sailboats (clean: 3.903 → 3.966 ΔE, 135,798 → 110,373 nodes, salient
zones lost 0 → 0): the masts, the bowsprit and the hull's stripes are drawn as before, and the
heatmaps around the schooner are the same; what is lost (the masts' tops above the sails, the small
boat's mast) was already lost before the tracing, at the palette. The thin-line icons are
bit-identical. **The engravings fail**: their hatching is dense, sharp and of low relevance (the
texture of §5.4), so it becomes detail and its small white gaps merge: +0.12 to +0.21 ΔE each for
−5 to −9 % nodes, a worse front than Detail's (dJ +0.14). They hold 2,000–20,000 chains, far above
the sparse-image rule.

**Verdict: not adopted; item 7 not started.** Two acceptance points of §7 item 6 fail: the node
target (−11.6 % against −20 %) and "salient zones lost not worse" (+27 of 4,242, +0.6 point), and
the engravings regress. The photos gain is real but modest (dJ −0.009, the SVG/PNG-24 median
2.684 → 2.559). The switch stays as an experiment with the measured constants. Leads, for the
operator: the engravings need a cue that tells hatching (regular, oriented, part of a drawing)
from texture before the detail class may act on them; the salient zones lost come from the merge
and the detail class on small high-contrast regions, which the contrast approximation does not
fully protect.

## 8. Decisions for the operator

1. **Rank, then spend precision; do not delete.** The study finds no fixed minimum that both keeps
   every graphic edge and drops photo texture (§5.4). Proposed: the relevance decides how precisely
   a boundary is traced (three classes, §6), and the benchmark decides the minimum (item 7), rather
   than removing edges from the tracing.
2. **The stones of a rubble wall.** On the door, the score keeps the stone joints as structure. If
   the operator wants them simplified at the default, that is a Detail position chosen on the
   benchmark's size/fidelity front (item 7), not a change of the score.
3. **Sharpness is conditional.** It acts only on images whose measured σ_b spreads (photos with a
   smooth subject or a shallow depth of field, such as the balloon, the pomegranate, the underwater
   gradient, the gazania, §4.8; not the door, the cavern or the reef's coral, where σ_b is measured on
   under 1 % of the points). Making it act more widely needs σ_b measured on more points (research/12 §2.5),
   a separate study of the localizer.
4. **The dev command** of item 4 (`openvectorizer relevance`) makes this note's protocol
   reproducible in the repo; the subject-over-texture generator would live in `synth` (it is
   deterministic and has an exact truth).

**Operator's answers (2026-12-14).** (1) Rank and simplify, do not delete: approved. (2) The stone
joints: left to the benchmark's size/fidelity front and the Detail setting. (3) Conditional
sharpness: accepted. (4) The `openvectorizer relevance` dev command: kept in the repo.
Plan of §7 approved, with item 7 made explicit: the Simple tab's Detail slider drives the
minimum relevance, the limit between the "simplified" and "detail" classes, and the loosening of the
simplified class, calibrated on the size/fidelity front like the other driven settings; a manual
setting in Expert overrides the slider. To start once the preparation work (UI §9.3) is merged.

## References

Arbeláez, Maire, Fowlkes & Malik 2011 (IEEE TPAMI 33(5)); Bae & Durand 2007 (Computer Graphics Forum
26(3)); Bergholm 1987 (IEEE TPAMI 9(6)); Biederman 1987 (Psychological Review 94(2)); Biederman & Ju
1988 (Cognitive Psychology 20(1)); Cao, Musé & Sur 2005 (JMIV 22); Clauset, Shalizi & Newman 2009
(SIAM Review 51(4)); Cole et al. 2008 (ACM TOG 27(3)); DeCarlo & Santella 2002 (ACM TOG 21(3));
Desolneux, Moisan & Morel 2001 (JMIV 14(3)) and 2008 (Springer, IAM 34); Elder & Goldberg 2002
(Journal of Vision 2(4)); Elder & Zucker 1998 (IEEE TPAMI 20(7)); Enns & MacDonald 2013 (J. Exp.
Psychol. HPP 39(2), doi:10.1037/a0029877); Field, Hayes & Hess 1993 (Vision Research 33(2)); Geisler,
Perry, Super & Gallogly 2001 (Vision Research 41(6)); Grigorescu, Petkov & Westenberg 2003 (IEEE TIP
12(7)); Grompone von Gioi, Jakubowicz, Morel & Randall 2010 (IEEE TPAMI 32(4)); Grompone von Gioi &
Randall 2016 (IPOL 6); Jiang 2013 (The Professional Geographer 65(3)); Kittler & Illingworth 1986
(Pattern Recognition 19(1)); Kovács & Julesz 1993 (PNAS 90(16)); Lindeberg 1993 (IJCV 11(3)) and 1998
(IJCV 30(2)); Marshall, Burbeck, Ariely, Rolland & Martin 1996 (JOSA A 13(4)); Martin, Fowlkes, Tal &
Malik 2001 (ICCV); Martin, Fowlkes & Malik 2004 (IEEE TPAMI 26(5)); Otsu 1979 (IEEE Trans. SMC 9(1));
Peli 1990 (JOSA A 7(10)); Pentland 1987 (IEEE TPAMI 9(4)); Rosin 2001 (Pattern Recognition 34(11));
Satopää, Albrecht, Irwin & Raghavan 2011 (ICDCS Workshops); Tepper, Musé & Almansa 2013 (JMIV,
doi:10.1007/s10851-012-0411-6); Walther, Chai, Caddigan, Beck & Fei-Fei 2011 (PNAS 108(23)); Walther
& Shen 2014 (Psychological Science 25(4)); Witkin 1983 (IJCAI); Zack, Rogers & Latt 1977 (J.
Histochem. Cytochem. 25(7)); and those of research/10.
