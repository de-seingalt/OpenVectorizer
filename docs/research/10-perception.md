# 10 — Perception: the grounds of the detail triage

Phase B1 of the detail triage (docs/UI.md §3.2, docs/ALGORITHM.md §7.4 and §20). A vectorization is
a simplification: the art is to find the key details, rank them, keep those that carry the reading
of the image and drop the others, so that the result is lighter, cleaner and easier to read. This
note surveys what is known about human visual perception that bears on those choices, so that they
rest on measured findings rather than impressions. It ends with the metrics now computed by `eval`
(§4) and a recommended design (§5); the measurements of today's engine and the plan of the next
phases are in [11-detail-triage-diagnosis.md](11-detail-triage-diagnosis.md).

The question came from feedback on an underwater reef photograph vectorized with the default
settings: (1) the smoothly varying water was cut into bands of color whose seams the eye sees, where
one uniform background would read better; (2) small, colorful, contrasting zones (a yellow sponge,
orange coral, red touches, the yellow fins of a fish) were melted into their surroundings, and one
shared vivid yellow over those zones would have kept the image's brilliance instead of dulling it;
(3) the single Detail slider should act on this triage.

Only papers and books are used: their findings, never their code. For each topic, the
implications are given for four decisions: **(a)** when to flatten a gradient rather than keep
bands, **(b)** which small zones to keep and with which color, **(c)** how to rank details,
**(d)** how to measure the result.

## 1. Units

Colors are compared in Oklab (Ottosson 2020), scaled ×100 like the rest of the project
(`eval`'s ΔE). Oklab is built to be perceptually uniform from the same data as CAM16-UCS, with a
simpler form. One just-noticeable difference (JND) is taken as **2** in these units: the threshold
commonly used for ΔE*ab is about 2.3 (Mahy, Van Eycken & Oosterlinck 1994), and Oklab ×100 has the
range of CIELAB in lightness. This is a JND between two uniform patches side by side; a sharp step
inside a smooth area is visible at a far smaller difference (§2.4), so thresholds expressed in JNDs
below are conservative for seams.

## 2. Findings

### 2.1 Visual saliency: center–surround contrast

- **Koch & Ullman (1985)**, "Shifts in selective visual attention: towards the underlying neural
  circuitry", *Human Neurobiology* 4, 219–227; **Itti, Koch & Niebur (1998)**, "A model of
  saliency-based visual attention for rapid scene analysis", *IEEE TPAMI* 20(11), 1254–1259.
  Bottom-up attention is driven by local feature contrast: center–surround differences of
  intensity, red–green and blue–yellow opponency and orientation, computed between a fine "center"
  scale and a coarser "surround" scale (ratios of 8 to 16 in their pyramid), normalized so that a
  map with one strong peak counts more than a map with many similar peaks, then summed into a
  saliency map.
- **Harel, Koch & Perona (2006)**, "Graph-based visual saliency", *NIPS 19*: the same feature
  contrast, with the normalization expressed as dissimilarity to the surroundings on a graph;
  better at predicting fixations.
- **Achanta, Hemami, Estrada & Süsstrunk (2009)**, "Frequency-tuned salient region detection",
  *CVPR*, 1597–1604: saliency as the CIELAB distance between a lightly blurred pixel and the image's
  mean color; whole objects, sharp borders, very cheap. Its global "surround" makes every region far
  from the average color salient, including large ones.
- **Cheng, Zhang, Mitra, Huang & Hu (2011)**, "Global contrast based salient region detection",
  *CVPR*, 409–416 (*TPAMI* 37(3), 2015): region contrast, the color distance of a region to the other
  regions weighted by their size and by spatial proximity; a segmentation-level saliency.
- Evaluations: **Borji & Itti (2013)**, "State-of-the-art in visual attention modeling", *TPAMI*
  35(1), 185–207; **Bylinskii, Judd, Oliva, Torralba & Durand (2019)**, "What do different
  evaluation metrics tell us about saliency models?", *TPAMI* 41(3), 740–757.

*Implications.* (b) A small zone deserves protection when its color differs strongly from its
*local* surround, not from the image's average: a yellow fin among blue water is salient whatever
the global palette. Contrast must be taken at several surround scales (a detail is small relative
to some surround, not to the image). (c) Center–surround contrast in Oklab (lightness and the two
opponent axes, which Oklab's a and b approximate) is a sound first factor of priority. The
normalization of Itti et al. already says that many similar peaks count less than one (see §2.2).
(d) The metric of §4.2 uses a multi-scale center–surround contrast.

### 2.2 Pop-out, similarity and texture

- **Treisman & Gelade (1980)**, "A feature-integration theory of attention", *Cognitive Psychology*
  12(1), 97–136: a target differing by one basic feature (color among them) "pops out": it is found
  in parallel, whatever the number of distractors.
- **Duncan & Humphreys (1989)**, "Visual search and stimulus similarity", *Psychological Review*
  96(3), 433–458: search efficiency falls continuously as the target becomes more similar to the
  distractors **and** as the distractors become less similar to each other: what matters is the
  target–distractor difference relative to the distractors' spread.
- **Rosenholtz (1999)**, "A simple saliency model predicts a number of motion popout phenomena",
  *Vision Research* 39(19), 3157–3163; **Rosenholtz, Li & Nakano (2007)**, "Measuring visual
  clutter", *Journal of Vision* 7(2):17: saliency as the Mahalanobis distance of a feature from the
  local distribution of features; clutter as the spread of that distribution.
- **Wolfe (1994)**, "Guided Search 2.0", *Psychonomic Bulletin & Review* 1(2), 202–238; **Wolfe &
  Horowitz (2004)**, "What attributes guide the deployment of visual attention and how do they do
  it?", *Nature Reviews Neuroscience* 5, 495–501: color is one of the few undoubted guiding
  attributes, with luminance, orientation, size and motion.
- **Nagy & Sanchez (1990)**, "Critical color differences determined with a visual search task",
  *JOSA A* 7(7), 1209–1217: a color target pops out only above a color difference several times the
  discrimination threshold, and the required difference grows when the target is small.
  **D'Zmura (1991)**, "Color in visual search", *Vision Research* 31(6), 951–966: a color target pops
  out when it is linearly separable from the distractors in color space.
- **Julesz (1981)**, "Textons, the elements of texture perception, and their interactions",
  *Nature* 290, 91–97: many repeated small elements are seen pre-attentively as one texture region;
  only an element differing from the others (a different texton) stands out.

*Implications.* (b) Pop-out is a contrast **relative to the surround's spread**: the same yellow
spot is salient on calm water and not inside a multicolored reef texture where yellows abound.
A small zone that is one of many similar ones is an element of a texture; the texture (its region,
its average color) is what is perceived, not each element. Several **disjoint** zones of the
**same** vivid color are not a texture when they are few and apart: each pops out, and they group
by similarity (§2.5). (c) Priority grows with contrast/spread (Rosenholtz's z-score) and falls when
many similar elements are near (the *isolation* factor of `relevance.rs` has the same meaning).
(d) The metric of §4.2 normalizes the contrast by the surround's spread and drops texture elements.

### 2.3 Color appearance, chroma and small fields

- **Moroney, Fairchild, Hunt, Li, Luo & Newman (2002)**, "The CIECAM02 color appearance model",
  *IS&T/SID 10th Color Imaging Conference*, 23–27; **Li, Li, Wang, Xu, Luo, Cui, Melgosa, Brill &
  Pointer (2017)**, "Comprehensive color solutions: CAM16, CAT16, and CAM16-UCS", *Color Research &
  Application* 42(6), 703–718; **Ottosson (2020)**, "A perceptual color space for image processing"
  (technical note, Oklab). Appearance models separate lightness, chroma (colorfulness) and hue;
  uniform spaces derived from them make Euclidean distance match perceived difference.
- **Fairchild (2013)**, *Color Appearance Models*, 3rd ed., Wiley: the Hunt effect (colorfulness
  grows with luminance) and the Helmholtz–Kohlrausch effect (saturated colors look brighter than
  neutral ones of the same luminance): chroma contributes to how much a zone "shines".
- **Mullen (1985)**, "The contrast sensitivity of human colour vision to red–green and blue–yellow
  chromatic gratings", *Journal of Physiology* 359, 381–400: chromatic contrast sensitivity is
  low-pass and falls at lower spatial frequencies than luminance sensitivity. **Zhang & Wandell
  (1997)**, "A spatial extension of CIELAB for digital color-image reproduction", *Journal of the
  SID* 5(1), 61–63 (S-CIELAB): errors are judged after filtering each opponent channel by its own
  contrast sensitivity; fine chromatic detail matters less than fine luminance detail.
- **Berlin & Kay (1969)**, *Basic Color Terms*, University of California Press: color is perceived
  and remembered in a small number of categories; a change of category (red to magenta, orange to
  yellow) is a change of identity, not of shade.
- **Bartleson (1960)**, "Memory colors of familiar objects", *JOSA* 50(1), 73–77: colors are
  remembered more saturated than they are.
- A mathematical fact rather than a finding: the mean of colors of different hues has a lower chroma
  than their average chroma (the a/b vectors partly cancel). Any color produced by averaging pixels
  of a mixed cluster — a k-means center, a merged region — is duller than its members.

*Implications.* (b) The color given to a small salient zone should keep its **chroma and hue
category**: a mean over a cluster that mixes the zone with its fringe or its neighbors desaturates
it and may change its category, which is what "dulled" means. Because small chromatic zones are
seen with less chromatic sensitivity (Mullen), a small zone needs *at least* its own chroma to stay
visible; a representative taken towards the vivid end of the zone's colors (and memory colors are
more saturated) is closer to what is perceived and remembered than the pixel mean. (c) Chroma
contrast and lightness contrast both count; chroma adds to a zone's apparent brightness. (d) A
dulling measure is needed in addition to ΔE: the colorfulness ratio of §4.3.

### 2.4 Gradients, banding, Mach bands, contrast sensitivity

- **Ratliff (1965)**, *Mach Bands: Quantitative Studies on Neural Networks in the Retina*,
  Holden-Day (after Mach 1865): the visual system exaggerates changes of luminance gradient; a ramp
  that ends abruptly shows bright and dark bands at its corners. Each step of a staircase is seen
  with an overshoot on both sides, which is why banding is so visible.
- **Cornsweet (1970)**, *Visual Perception*, Academic Press (the Craik–O'Brien–Cornsweet
  illusion): a local edge profile determines the perceived lightness of the whole regions on its
  two sides; edges, not the slow variations between them, carry the appearance of surfaces.
- **Land & McCann (1971)**, "Lightness and Retinex theory", *JOSA* 61(1), 1–11: perceived lightness
  discounts gradual changes (illumination) and keeps edges (reflectance boundaries).
- **Campbell & Robson (1968)**, "Application of Fourier analysis to the visibility of gratings",
  *Journal of Physiology* 197, 551–566; **Barten (1999)**, *Contrast Sensitivity of the Human Eye and
  Its Effects on Image Quality*, SPIE Press: luminance contrast sensitivity is band-pass; it falls
  at low spatial frequencies (slow ramps are hard to see) and peaks at a few cycles per degree, where
  a contrast under 1 % is visible. A step contains all frequencies, the visible ones included.
- **Daly & Feng (2004)**, "Decontouring: prevention and removal of false contour artifacts",
  *Proc. SPIE* 5292 (Human Vision and Electronic Imaging IX): false contours of quantized smooth
  gradients stay visible at 8 bits per channel; they are removed by low-pass filtering a
  higher-bit-depth version of the image, i.e. by giving the smooth area back a continuous
  variation instead of steps.
- **Tu, Lin, Wang, Adsumilli & Bovik (2020)**, "BBAND index: a no-reference banding artifact
  predictor", *ICASSP 2020* (arXiv:2002.11891): banding is detected as edges of small step in
  flat (low-gradient) regions, weighted by their visibility; their banding score follows human ratings.
- **Orchard & Bouman (1991)**, "Color quantization of images", *IEEE Transactions on Signal
  Processing* 39(12), 2677–2690: color quantization produces contouring in smooth regions; they
  weight smooth regions more heavily in the quantizer because errors there are more visible than in
  busy areas.

*Implications.* (a) A palette can approximate a smooth ramp only with steps, and a step of one JND
between two uniform patches (2 in our units, about 10 % luminance contrast at mid-gray) is already
**far above** the visibility of a sharp step (under 1 %): there is no number of bands, reachable
with a palette, that hides the seams; more bands make more, fainter seams. The two clean options
are **no step at all** — one flat color, which the eye accepts as a uniform surface because slow
variations are weakly seen and discounted (Campbell & Robson, Land & McCann) — or a continuous
gradient (an SVG gradient, later). Bands are the worst choice: they add edges that are not in the
image, and edges are what perception reads as structure (Cornsweet, Retinex). Flattening has a
fidelity cost (ΔE grows with the ramp's range) but no structural cost; banding has both. (c) A
boundary that is a posterization step in a smooth area has no priority at all. (d) Seams are
measured like BBAND: visible output steps where the source is smooth (§4.1).

### 2.5 Figure–ground and grouping

- **Rubin (1921)**, *Visuell wahrgenommene Figuren*; **Wertheimer (1923)**, "Untersuchungen zur
  Lehre von der Gestalt II", *Psychologische Forschung* 4, 301–350; review: **Wagemans, Elder,
  Kubovy, Palmer, Peterson, Singh & von der Heydt (2012)**, "A century of Gestalt psychology in
  visual perception I", *Psychological Bulletin* 138(6), 1172–1217: smaller, enclosed, convex,
  symmetric regions tend to be seen as figure, the larger surrounding one as ground; elements group
  by proximity and **similarity** (of color among others).
- **Palmer & Rock (1994)**, "Rethinking perceptual organization: the role of uniform
  connectedness", *Psychonomic Bulletin & Review* 1(1), 29–55: connected regions of uniform color
  are the first units of perceptual organization.
- **Palmer (1999)**, *Vision Science: Photons to Phenomenology*, MIT Press: overview of grouping and
  figure–ground cues.

*Implications.* (a) The ground (water, sky, a blurred background) is read as one surface; a uniform
color reinforces that reading (uniform connectedness), bands split it into false units. (b) Small
vivid zones are figures: they carry the reading of the image. Giving several disjoint zones of one
hue **one shared color** makes their similarity grouping explicit (the "same yellow" of several
sponges or fins) and spends a single palette entry on them. (c) Figure cues (small relative to the
surround, enclosed by one region) raise a region's priority; ground regions can be simplified
hardest.

### 2.6 Abstraction, stylization and palettes

- **DeCarlo & Santella (2002)**, "Stylization and abstraction of photographs", *ACM TOG* 21(3)
  (SIGGRAPH), 769–776; **Santella & DeCarlo (2004)**, "Visual interest and NPR: an evaluation and
  manifesto", *NPAR*: a hierarchical (multi-scale) segmentation, each region kept at the
  finest scale the viewers' attention justifies (measured by eye tracking), the rest abstracted
  into large flat regions with smooth boundaries; viewers' attention then concentrates on the kept
  detail, and abstraction where nobody looks goes unnoticed.
- **Collomosse & Hall (2002)**, "Painterly rendering using image salience", *Eurographics UK*:
  detail is spent where salience is high, not where edges are merely strong (texture has strong
  edges and low salience).
- **Winnemöller, Olsen & Gooch (2006)**, "Real-time video abstraction", *ACM TOG* 25(3)
  (SIGGRAPH), 1221–1226: abstraction by iterated bilateral filtering, difference-of-Gaussians edges
  and a soft luminance quantization whose transitions are **sharp where the image has strong
  gradients and smooth where it is flat**, explicitly to avoid banding in smooth areas.
- **Kyprianidis, Collomosse, Wang & Isenberg (2013)**, "State of the 'art': a taxonomy of artistic
  stylization techniques for images and video", *IEEE TVCG* 19(5), 866–885: survey; region-based
  abstraction keeps salient regions at fine scale and merges the rest.
- **Heckbert (1982)**, "Color image quantization for frame buffer display", *Computer Graphics*
  16(3) (SIGGRAPH), 297–307: quantizers that follow pixel counts (popularity, and to a lesser degree
  median cut and k-means) give the palette to large areas and lose small, distinct colors.
- **Lin & Hanrahan (2013)**, "Modeling how people extract color themes from images", *CHI*,
  3101–3110: when people pick the few colors that represent an image, they choose colors from
  salient regions and vivid, distinct colors, not the most frequent ones; a model weighting
  saliency and color diversity matches their choices far better than k-means.
- **Chang, Fried, Liu, DiVerdi & Finkelstein (2015)**, "Palette-based photo recoloring", *ACM TOG*
  34(4), 139: palette extraction by a k-means that down-weights colors near already chosen ones, so
  that a few entries are not spent on one dominant region.
- Vector abstraction with gradients: **Orzan, Bousseau, Winnemöller, Barla, Thollot & Salesin
  (2008)**, "Diffusion curves", *ACM TOG* 27(3); **Sun, Liang, Wen & Shum (2007)**, "Image
  vectorization using optimized gradient meshes", *ACM TOG* 26(3); **Favreau, Lafarge & Bousseau
  (2017)**, "Photo2ClipArt: image abstraction and vectorization using layered linear gradients",
  *ACM TOG* 36(6): clip-art-like vectorization of photographs as a few regions, each with at most a
  linear gradient, chosen by an explicit trade-off between fidelity and simplicity.

*Implications.* (a) Stylization research treats smooth areas as areas to flatten or to keep
continuous, never to step (Winnemöller et al.), and the clip-art literature reaches photographs
with a few regions and linear gradients (Favreau et al.): SVG gradients are the later step of B3.
(b) A palette that follows pixel counts is the documented cause of lost small colors (Heckbert); a
palette people accept as representative includes the salient, vivid colors (Lin & Hanrahan). Small
salient zones must reserve palette entries; the dominant region must not take most of them
(Chang et al.). (c) Detail is spent by attention/salience, across scales (DeCarlo & Santella); a
region-level priority with a multi-scale hierarchy is the established structure. (d) The
evaluation of stylization asks where attention goes, which is what the salient-zone metric checks
(the kept zones are the ones attention selects).

### 2.7 Perceptual image metrics

- **Wang, Bovik, Sheikh & Simoncelli (2004)**, "Image quality assessment: from error visibility to
  structural similarity", *IEEE TIP* 13(4), 600–612 (SSIM): structure (local correlations) matters
  more than pixel error; a false edge is a structural error.
- **Zhang & Wandell (1997)** (S-CIELAB, §2.3); **Mantiuk, Kim, Rempel & Heidrich (2011)**,
  "HDR-VDP-2", *ACM TOG* 30(4), 40; **Andersson, Nilsson, Akenine-Möller, Oskarsson, Åström &
  Fairchild (2020)**, "FLIP: a difference evaluator for alternating images", *Proc. ACM Comput.
  Graph. Interact. Tech.* 3(2): visibility-weighted color error (contrast sensitivity filtering in
  an opponent space) plus a term for edges and points that differ.
- **Zhang, Isola, Efros, Shechtman & Wang (2018)**, "The unreasonable effectiveness of deep features
  as a perceptual metric", *CVPR* (LPIPS): learned; noted but not used (a network, not a model).
- **Hasler & Süsstrunk (2003)**, "Measuring colourfulness in natural images", *Proc. SPIE* 5007
  (Human Vision and Electronic Imaging VIII): a one-line colorfulness measure on opponent
  sRGB channels that follows people's colorfulness ratings (correlation about 0.95).
- **Tu et al. (2020)** BBAND (§2.4): banding visibility.

*Implications.* (d) Mean ΔE is blind to the two defects at hand: it rewards bands (they are close
to the ramp on average) and barely notices a lost 50-pixel spot in a megapixel. The triage needs
measures of its own: seams (BBAND-like), salient-zone fidelity, colorfulness. A visibility-weighted
error (S-CIELAB or FLIP) would also judge flattening fairly (a slow ramp replaced by its mean is a
low-frequency error the eye weakly sees, a seam is a high-frequency one); it is a candidate for a
later phase, not needed for B1.

### 2.8 Size and visibility of small details

- **Riccò (1877)**; **Barlow (1958)**, "Temporal and spatial summation in human vision at different
  background intensities", *Journal of Physiology* 141, 337–350: below a critical area, the
  threshold contrast of a spot falls in inverse proportion to its area (contrast × area is what is
  detected); above it, contrast alone matters.

*Implications.* (c) For small zones, visibility, hence priority, grows like contrast × area up to a
critical size, then with contrast only: a tiny spot needs a strong contrast to matter, a large one
does not need to be small to matter. (b) The smallest zone worth protecting is set by contrast ×
area, not by area alone (today's minimum area is area alone).

## 3. Summary of the implications

| | (a) gradients | (b) small salient zones and their color | (c) priority of details | (d) measurement |
|---|---|---|---|---|
| Saliency (§2.1) | — | local, multi-scale center–surround contrast | contrast is the first factor | center–surround zones |
| Pop-out, texture (§2.2) | — | contrast relative to the surround's spread; texture elements are not details | z-score; isolation | z-score, texture filter |
| Color appearance (§2.3) | flatten within one hue family | keep chroma and hue category; vivid representative, not a mean over a mixed cluster | chroma counts | colorfulness ratio |
| Banding, CSF (§2.4) | flat or continuous, never stepped | — | posterization steps have no priority | seam length |
| Gestalt (§2.5) | the ground is one surface | figures; a shared color for similar zones | figure cues | — |
| Abstraction (§2.6) | flatten, gradients later | reserved palette entries for salient colors | salience across scales | attention-led checks |
| Metrics (§2.7) | flattening judged by visibility | — | — | ΔE is not enough |
| Small spots (§2.8) | — | protect by contrast × area | contrast × area up to a critical size | — |

## 4. Metrics adopted in `eval` (phase B1)

`crates/eval/src/perception.rs`; both images composited on white, Oklab ×100, deterministic f64.
Constants carry their nature tag; their values follow the findings above. They are reported per case
(console, `report.json`, `index.html` with a triage map per case) and summarized per category and
variant, with their change against a baseline (docs/ALGORITHM.md §20.4).

### 4.1 Gradient seams (`seam_per_mp`)

The length of the output's color boundaries that lie where the source has no real edge, in crack
pixels (sides of pixels) per megapixel, in the spirit of BBAND (Tu et al. 2020): edges of small
step in flat areas. A crack between two 4-neighbors p, q of the rendered output is a **boundary**
when its step is a local maximum across the crack (an anti-aliased step is counted once) and the
colors at p − 1 and q + 1 differ by at least one JND. It is a **seam** when, over the same span, the
source smoothed 3×3 changes by less than two JNDs and less than half the output step (the source does
not explain it: no edge, no steep ramp) and the source around p is smooth (spread of the smoothed
source within 3 px under one JND: a ramp of up to about 1 ΔE per pixel; texture is above). Counted
in both directions (city-block length, at most √2 × the Euclidean one).

### 4.2 Salient-zone fidelity (`salient_zones`, `salient_lost`, `salient_delta_e_mean/p95`)

Salient zones of the source, by a center–surround pop-out model (§2.1–2.2): each pixel, smoothed 3×3,
is compared with the mean of square surrounds of radius 1/64, 1/32, 1/16, 1/8 and 1/4 of the image's
shorter side (at least 3 px). It is salient at a scale when its Oklab distance to that mean is at
least 4 JNDs (an obvious difference, §2.2 Nagy & Sanchez) and at least 2 times the surround's spread
(the root of its total variance, floored at one JND: Rosenholtz's z-score, Duncan & Humphreys'
target–distractor against distractor–distractor similarity). Zones are the 8-connected components of
salient pixels joining neighbors of similar color (within 3 JNDs, so the stripes of a multicolored
object are zones of their own), of at least 9 px. A zone with at least 5 others of a similar color
(within 3 JNDs) within twice the largest surround radius is a texture element (Julesz) and is left
out. The edges of large regions are not salient: on one side of an edge the other color fills at
most half of the surround, which gives a z-score of at most 1.

For each zone: the mean color of the source and of the output over the zone (a mean, so that a
sub-pixel shift of its outline does not count), and its contrast to its surround. The zone is
**lost** when the output's mean color is further from the source's than half its contrast (melted
into its surround) or than 5 JNDs (another color, such as a red spot drawn magenta: §2.3 color
categories), and than 2 JNDs. Reported: the number of zones and of lost zones, and the per-pixel ΔE
over the zones' pixels (mean, 95th percentile). Summaries average, over the cases with zones, the
share lost and the zone ΔE.

### 4.3 Colorfulness kept (`colorfulness`, `colorfulness_out`)

Hasler & Süsstrunk's colorfulness M of the source and of the output; their ratio (summarized over
sources with M ≥ 15, the "slightly colorful" class and above) is below 1 when the output dulls the
image. A global measure: the chroma lost by small zones shows in §4.2, the dulling of large colored
areas here.

## 5. Recommended design

Grounded in §2, for the phases B2–B5 (their plan and acceptance are in
[11-detail-triage-diagnosis.md](11-detail-triage-diagnosis.md) §5).

1. **Smooth areas are flattened, not stepped (a).** A region whose boundaries with its neighbors
   are posterization edges (no matched edge point: the F″ status already computed) and whose source
   is smooth (the seam criterion of §4.1) belongs to a *smooth area*; the regions of one smooth area
   and of one hue family (`zones.rs`, a color category boundary is a real perceptual boundary, §2.3)
   are merged into one flat region with their area-weighted mean color, as long as the color range
   of the area stays within a flattening tolerance driven by Detail. Beyond it, the area is cut at
   its strongest internal change into as few flat parts as needed. An SVG linear or radial gradient
   per smooth area (Favreau et al. 2017) is the later option that removes the fidelity cost.
2. **Salient zones get their own colors (b).** Salient zones are detected at analysis time with the
   model of §4.2 (on the analyzed image). Zones of the same hue family and similar lightness form a
   group; each group reserves one palette entry before the k-means, with a **vivid
   representative**: the median hue and lightness of the zones' interior pixels and a chroma at the
   upper quartile of theirs, so that fringes and mixtures do not dull it (§2.3; Lin & Hanrahan
   2013). The k-means then fits the rest; the blend and fringe filters of the palette never remove a
   reserved entry, and the color weights of the dominant flat areas are capped so that they cannot
   take most entries (Chang et al. 2015; Heckbert 1982).
3. **Salient zones are protected from small-zone merging (b).** The minimum area, the speck
   removal, the F′ small-region merge and the blend-band repair skip a zone whose priority is above
   the current minimum, down to a size floor set by contrast × area (Riccò/Barlow): a 2 px spot of
   strong contrast is kept, a 6 px spot of faint contrast may go.
4. **One priority for every detail (c).** Per region (and, through `relevance.rs`, per boundary):
   P = pop-out (center–surround z, §2.2) × visibility (contrast × min(area, critical area), §2.8) ×
   persistence (the zone or boundary survives at a coarser pyramid level, DeCarlo & Santella's
   hierarchy) × isolation (1 / (1 + n/4) for n similar neighbors, texture) × figure (small and
   enclosed by one region), with posterization steps inside smooth areas at zero. The factors are
   in 0..1, combined as a weighted geometric mean like the guide relevance.
5. **Detail moves the minimum priority (c).** The default is the best triage for the image from its
   measured features (share of smooth area, number and strength of salient zones, texture);
   lowering Detail raises the minimum priority and the flattening tolerance, raising it lowers them;
   the top-priority details (the strongest salient zones, the most relevant guides) are kept at every
   position.
6. **Measure with the triage metrics (d)**: seams, salient-zone loss and ΔE, colorfulness, together
   with ΔE, p95, nodes and bytes, per family; flattening is expected to raise ΔE on gradient images
   while removing their seams, and that trade-off is the operator's call on the numbers. A
   visibility-weighted error (S-CIELAB or FLIP) is the candidate to arbitrate it later.

## References

Achanta, Hemami, Estrada & Süsstrunk 2009 (CVPR); Andersson et al. 2020 (FLIP, Proc. ACM CGIT 3(2));
Barlow 1958 (J. Physiol. 141); Bartleson 1960 (JOSA 50(1)); Barten 1999 (SPIE Press); Berlin & Kay
1969 (UC Press); Borji & Itti 2013 (TPAMI 35(1)); Bylinskii et al. 2019 (TPAMI 41(3)); Campbell &
Robson 1968 (J. Physiol. 197); Chang et al. 2015 (ACM TOG 34(4)); Cheng et al. 2011 (CVPR) and 2015
(TPAMI 37(3)); Collomosse & Hall 2002 (Eurographics UK); Cornsweet 1970 (Academic Press); Daly &
Feng 2004 (Proc. SPIE 5292); DeCarlo & Santella 2002 (ACM TOG 21(3)); Duncan & Humphreys 1989
(Psych. Review 96(3)); D'Zmura 1991 (Vision Research 31(6)); Fairchild 2013 (Wiley); Favreau,
Lafarge & Bousseau 2017 (ACM TOG 36(6)); Harel, Koch & Perona 2006 (NIPS); Hasler & Süsstrunk 2003
(Proc. SPIE 5007); Heckbert 1982 (SIGGRAPH); Itti, Koch & Niebur 1998 (TPAMI 20(11)); Julesz 1981
(Nature 290); Koch & Ullman 1985 (Human Neurobiology 4); Kyprianidis et al. 2013 (IEEE TVCG 19(5));
Land & McCann 1971 (JOSA 61(1)); Li et al. 2017 (Color Res. Appl. 42(6)); Lin & Hanrahan 2013 (CHI);
Mahy, Van Eycken & Oosterlinck 1994 (Color Res. Appl. 19(2)); Mantiuk et al. 2011 (ACM TOG 30(4));
Moroney et al. 2002 (CIC 10); Mullen 1985 (J. Physiol. 359); Nagy & Sanchez 1990 (JOSA A 7(7));
Orchard & Bouman 1991 (IEEE TSP 39(12)); Orzan et al. 2008 (ACM TOG 27(3)); Ottosson 2020 (Oklab);
Palmer 1999 (MIT Press); Palmer & Rock 1994 (Psychon. Bull. Rev. 1(1)); Ratliff 1965 (Holden-Day);
Riccò 1877; Rosenholtz 1999 (Vision Research 39(19)); Rosenholtz, Li & Nakano 2007 (J. Vision
7(2)); Rubin 1921; Santella & DeCarlo 2004 (NPAR); Sun et al. 2007 (ACM TOG 26(3)); Treisman &
Gelade 1980 (Cognitive Psychology 12(1)); Tu et al. 2020 (ICASSP); Wagemans et al. 2012 (Psych.
Bulletin 138(6)); Wang et al. 2004 (IEEE TIP 13(4)); Wertheimer 1923 (Psych. Forschung 4); Winnemöller,
Olsen & Gooch 2006 (ACM TOG 25(3)); Wolfe 1994 (Psychon. Bull. Rev. 1(2)); Wolfe & Horowitz 2004
(Nat. Rev. Neurosci. 5); Zhang et al. 2018 (LPIPS, CVPR); Zhang & Wandell 1997 (J. SID 5(1)).
