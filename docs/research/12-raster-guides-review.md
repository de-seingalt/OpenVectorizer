# 12 — Quality review of the raster analyses

Item 4 of the raster guides plan (docs/UI.md §9). It reviews what each raster analysis finds,
misses, counts as noise, or duplicates, as the Expert mode now shows it. **Proposals only**: nothing
here changed the engine.

## 1. Corpus and method

- **Images.** Photographs from `testdata/corpus/photos`:
  - `colorful-underwater-landscape-of-a-coral-reef` (reef);
  - `hot-air-balloon-in-blue-sky-unsplash` (balloon);
  - `coral-reef-underwarer-photo` (underwater gradient);
  - `cavern-in-arraial-do-cabo` (cavern);
  - `old-door-chania` (door).

  The synthetic scenes `08-water-gradient-spots`, `09-radial-gradient-spots` and `10-sky-shared-hue`. Two
  logos (`nasa-logo`, `google-2015-logo`) and two illustrations (`fluent-butterfly-color`,
  `noto-1f30d`).
- **How the figures were read.** Each image was opened in the app (default settings, Chromium) and
  every section of Expert › Raster was read with Technical details on. The Overview was then
  captured with each map under the guides. The screenshots are not committed.
- **Units.** ΔE is the distance in Oklab ×100, where one just-noticeable difference (JND) is about 2.
  "Relevant" means at or above the automatic minimum relevance of the script: 0.45 for edges and
  shapes, 0.30 for strokes and spots.

| Image | Edge chains | Relevant edges (of listed) | Shapes (segments) | Strokes / MP | Spots | Busy tiles | Blur σ median (p90) | Salient zones (texture) | Smooth gradients (share) |
|---|---|---|---|---|---|---|---|---|---|
| reef | 11,025 | 12 / 1,500 | 128 (128) | 9,277 | 377 | 50 % | 0.00 (0.00) | 64 (557) | 2 (3 %) |
| balloon | 97 | 10 / 97 | 33 (30) | 163 | 21 | 4 % | 0.00 (0.53) | 7 (35) | 1 (97 %) |
| underwater | — | 40 / 1,060 | 148 | — | — | — | — | 22 (111) | 7 (61 %) |
| cavern | 18,859 | 0 / 1,500 | 160 (160) | 19,743 | 52 | 50 % | 0.00 (0.00) | 7 (686) | 6 (3 %) |
| door | 41,235 | 0 / 1,500 | 150 (150) | 18,225 | 782 | 50 % | 0.00 (0.00) | 13 (927) | 13 (10 %) |
| NASA logo | 87 | 32 / 87 | 59 (59) | 714 | 16 | 21 % | 0.00 (0.08) | 10 (2) | 0 (flat 73 %) |
| Google logo | 13 | 10 / 13 | 8 (8) | 11 | 0 | 8 % | 0.00 (0.23) | 3 (0) | 0 (flat 72 %) |
| butterfly | 153 | 36 / 153 | 49 (48) | 183 | 1 | 48 % | 0.00 (0.00) | 3 (0) | 3 (4 %) |
| globe (noto) | 9 | 9 / 9 | 4 (4) | 92 | 3 | 14 % | 0.00 (0.09) | 8 (0) | 3 (47 %) |
| 08 water | 7 | 6 / 7 | 0 | 51 | 7 | 0 % | 0.00 (0.14) | 7 of 7 spots (0) | 1 (98 %) |
| 09 radial | 6 | 5 / 6 | 1 circle | 0 | 3 | 0 % | 0.00 (0.19) | 6 of 6 spots (0) | 1 (99 %) |
| 10 sky | — (taken for pixel art) | grid 19 | — | — | — | — | — | none shown | — |

## 2. Findings

### 2.1 Photographs: almost no relevant guide in the Overview

On the door, the Overview shows 4 relevant guides out of 41,235 edge chains: no edge, 3 lines and
1 stroke. The cavern shows 7 and the reef 14. On the reef, the 12 relevant edges lie in the coral
texture, not on the fish or on the outline of the large pink coral (screenshot reviewed).

The causes are in `relevance.rs`:

- **Scale is a share of the diagonal.** Scale carries 0.4 of the weight and needs
  L ≥ 0.15 · D to reach 1 (265 px on the door). On a photo, a meaningful outline is usually broken
  into chains of 20–80 px, so its scale factor is 0.1–0.3.
- **Isolation counts neighbors without regard to strength.** It counts neighbors in 0.1 · D. In a
  photo every chain has dozens, and a strong subject outline is penalized as much as texture.
- **Long wiggly chains through texture win.** They are long, so scale favors them; nothing measures
  their curvature or the busyness around them.
- **The list is capped.** It keeps at most 1,500 guides per script (`MAX_PER_SCRIPT`), the most
  relevant first. The other 9,500–39,700 chains are not listed at all. This affects the display
  only; the tracing still receives every chain.

**Proposal.** Make relevance rest on measurements that separate subject from texture:

1. **Contrast relative to the local busyness.** Use a chain's mean step against the steps of the
   edges around it (κ_loc's tile, or a 32 px window), instead of the absolute step.
2. **A real persistence** (§2.3).
3. **Edge sharpness** (§2.5), so that a sharp subject stands out against a soft background.
4. **Salient zones** (§2.7), as a pointer to the subject.
5. **Scale saturating at an absolute length.** For example 0.15 · D, but at most about 150 px.

Each step should be checked against the photos above and the logos, which must keep their relevant
outlines.

### 2.2 Tracing › Geometry on the reef: 34,198 followed guides drawn

Expert › Tracing › Geometry draws every guide the tracing followed. On the reef that is 34,198
overlays, which is unreadable at any zoom. The same happens on any photo; logos are fine.

**Proposal.**

- Draw only the followed guides at or above the Overview's relevance, and show a count of the
  others.
- Alternatively, past a few thousand guides, draw a density map of the followed guides, and switch
  to the guides themselves when zoomed in.
- Let the kind toggles of Shapes filter this view too.

### 2.3 Persistence is a formula, not a measurement

The persistence factor is `E / (E + 8 px)`, where E is the guide's extent. It says "long guides
survive a blur", which scale already says. It never looks at a coarser level of the image, so it
cannot tell a 40 px chain that survives blur (a real outline) from a 40 px chain that disappears
(grain).

**Proposal.** Measure it.

- Run the tensor and non-maximum suppression once more on the L plane halved twice (a 4× coarser
  level).
- A guide's persistence is the share of its points that have a coarse-level edge point within
  1 coarse px, in a direction within 20°.
- On a 2 MP image this costs about 1/16 of the edge detection.
- It needs the halved planes, which the vectorization does not build (§2.4).

### 2.4 The pyramids are not built during the vectorization

`Analysis.pyramids` is filled only by `analysis::analyze`, for the CLI's `analyze` command. The
vectorization passes `pyramids: false`. Meanwhile, the spot detection (`detect/blobs.rs`) halves L
by itself for its scale space.

**Proposal.** Build the L pyramid once in the session and share it between the blobs and the
measured persistence (§2.3). Check that memory stays within the §14.5 estimate: one more plane is
at most a third of an L plane.

### 2.5 Edge sharpness reads 0 almost everywhere, so its status says nothing

The median blur σ_b is **0.00 px on every image reviewed**, photos included. The p90 is also
0.00 on the reef, the cavern and the door. As a result, the Edge sharpness status read "Sharp
edges" on every image, including the soft underwater photo.

The cause is in `edges/local.rs`: `out = raw.map_or(0.0, …)`.

- Points with no estimate (no response at the second scale, or a fallback) get 0, the same value
  as an edge sharper than the resolution.
- The calibration table also maps every sub-resolution value to 0.
- So the figures mix "not measured" with "sharp". On the reef, 34,366 of 135,159 points are
  fallbacks.

The localizer only needs σ_b for the points it can measure, so this does not hurt the tracing. It
does make the measurement useless as an importance cue.

**Proposal.**

- Store NaN for unmeasured points, as `raw_out` already does.
- Compute the statistics and the map over measured points only, and report the share measured.
- Give each chain its median σ_b.

*Done for the display* (after this review, on the operator's request): the statistics count only
the measured points and report their share, each edge chain carries the median σ_b of its measured
points, and the Edges section colors the kept edges by it. The localizer still receives 0 for the
unmeasured points, as before (engine output unchanged).
- Then sharpness can become a relevance factor: the chain's σ_b against the image's distribution.
  A sharp subject against a blurred background (depth of field) would then rank above the
  background.

### 2.6 Texture (busyness): half the tiles are always busy, and it is unused by default

κ_loc measures density against the image's **median** density, floored at 0.047 px⁻¹. On every
photo, half the tiles are above the median, so the share of busy tiles is 50 % by construction:
reef 299/600, cavern 344/690, door 704/1,410. That figure says nothing about how textured a photo
is. Only images whose median falls under the floor (balloon 4 %, logos 8–21 %) give a meaningful
share.

The `busy` experiment that uses κ_loc in the tracing stays off. Measured: ΔE +0.035 and p95 +0.075.
Edge density mistakes striped logos (IBM) and small lettering for texture (docs/ALGORITHM.md, M10).

**Proposal.**

- Use an absolute density reference: points per px at the detection scale, calibrated on the
  synthetic scenes, rather than the image's median.
- Add the discriminant P8 already asks for: chain length and curvature. Texture is many short
  curved chains; lettering is long straight or regularly curved ones.
- Show the busy share only once it is absolute.

### 2.7 Salient zones (new, from the benchmark)

- **Synthetic scenes.** Every spot is found: 08 7/7, 09 6/6, each with the hue of its paint (unit
  test in `crates/eval`).
- **Logos.** NASA has 10 zones (the stars, the tip of the red swoosh) and 2 texture elements. Google
  has 3 and the globe 8, which is sound.
- **Reef.** 64 zones, mostly white highlight specks on the water and the fish. 557 texture elements
  are set aside: most of the coral.
- **Balloon.** The balloon is the subject, but its stripes are cut into **35 texture elements** (many
  similar small zones close together). Only 7 zones remain, 4 of them at the vignetted top-right
  corner of the sky. The texture rule (5 similar zones within twice the largest surround) is right
  for foliage but wrong for a small multicolored object.

  **Proposal.** Group the texture elements whose union is compact and pops out of the surround,
  and treat the group as one salient object. This is the "grouped zone" of
  research/10-perception.md §2.2. Leave out the zones that touch the image border.

### 2.8 Smooth areas (new, from the benchmark's seams)

- **Correct cases.**
  - balloon: one gradient over 97 % of the image, slope 0.12 ΔE/px, span 28.5;
  - synthetic scenes: 98–99 %;
  - underwater gradient: the water is found (61 % in 7 gradients) and the dark seabed is flat;
  - globe: the ocean shading (47 %).
- **Misses.**
  - The reef's water (3 %): ripples and caustics spread more than one JND within 3 px, which is
    right for the seam metric but misses a gradient a viewer sees.
  - The cavern's turquoise water (waves).
- **False gradients.** Shaded rock faces in the cavern and stone on the door: slopes of 0.88–1.06
  ΔE/px, at the limit of the test. They are fine texture smoothed by the 3×3 mean, not ramps.

**Proposal.**

- Require a coherent direction: the structure tensor's coherence over the area, or the mean
  gradient vector against the mean gradient norm.
- Lower the slope accepted for a gradient (for example 0.6 ΔE/px).
- Keep the benchmark's test as it is: the seam metric needs exactly that window.

### 2.9 Other findings

- **Scene 10 is taken for pixel art in the app at full size** (480 × 240, a 19-line grid). The
  benchmark only showed it at half size (research/11 §3). In pixel-art mode the perception maps
  find nothing ("No zone stands out"), although the analysis of the rendered scene finds its six
  spots. The false grid on smooth gradients needs its own fix: reject a grid whose cells are not
  flat inside.
- **JPEG classification.** Scene 09 (an SVG rendered by the browser) is classified as JPEG, so the
  JPEG grain filter raises 99 tiles. Its 8-bit radial gradient has regular steps that look like
  block boundaries. Meanwhile the reef, the door and the cavern, which are JPEG files, are not classified as JPEG:
  their block artifacts are below what the classifier detects, so this may be right.
  **Proposal.** Require block steps on both axes, aligned to the 8 px grid, and away from smooth
  ramps.
- **Lines and curves on photos.** They are segments only: 128/128 on the reef, 150/150 on the
  door. The door's arch is not found as an arc. Its outline is broken into short chains, and the
  arc test needs a long one. Every shape found is kept, because the minimum significance is 0.
- **Thin strokes on photos.** There are 9,000–20,000 per MP, with a median width of 1.2–1.4 px
  (the detection scale): mostly grain and texture ridges. They are not shown as relevant (1 of
  1,500), and the repair uses only those that a lost region needs.
- **ρ (the junction indicator, λ−/λ+ per edge point) is unused.** It is stored per point
  (`EdgePoints.rho`, 4 bytes per point: 0.5 MB on the reef's 135,159 points). No stage has read it since the raster
  corners were removed. Keep it for the corners and junctions design of Tracing (docs/UI.md §3.3),
  or compute it on demand there and drop it from the stored points.

## 3. The Overview: what it shows, and why

Every raster analysis whose result is a guide or a map is in the Overview:

- **Guide scripts, each with its eye toggle:** edges, lines and curves, thin strokes and spots; for
  pixel art, the grid instead.
- **Maps under the guides, one at a time:** similar-color zones, salient zones, smooth areas,
  texture, edge sharpness, and the JPEG grain filter. The last three are not offered for pixel art,
  which skips those stages.

Left out:

- **The maps of Preparation** (JPEG blocks, grain, clean-up). The Overview's image is already
  their result, and they stay in their own tab.
- **The boundary status.** It is a vector analysis, in Tracing.

## 4. Proposed order

1. Fix edge sharpness (NaN and measured share, §2.5): small, and it unblocks sharpness as a cue.
2. Make the busy share absolute (§2.6).
3. Measure persistence on a shared pyramid (§2.3, §2.4).
4. Rework relevance on photos with these measurements (§2.1), measured on the photos above and
   the logos.
5. Thin the Geometry overlay (§2.2): independent of the rest, and a UI change only.
6. Separately: the false pixel-art grid (§2.9) and the JPEG classification of smooth gradients
   (§2.9), each measured on the benchmark.
7. Salient zones: group texture elements into objects (§2.7). Smooth areas: require a coherent
   direction (§2.8). Display only; the benchmark keeps its own tests.
