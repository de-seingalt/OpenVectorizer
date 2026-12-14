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
