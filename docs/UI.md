# User interface — design note

How the interface follows the pipeline. The engine stages (A to J) are described in
[ALGORITHM.md](ALGORITHM.md); the settings in `crates/core/src/options.rs`.

## 1. Principle

The pipeline works in four steps, and the interface follows them:

| Step | What it does | Engine stages |
|---|---|---|
| **1. Pre-processing** | Raster processing only, in a fixed order: input classification (JPEG) and noise model, which set the thresholds; downscale to the quality cap; pixel art (its own pipeline when active); clean-up. Its output is the image the posterization reads | A, clean-up, `pixel` (§4, §12.2) |
| **2. Guide detection** | Scripts that read the raster and produce vector guides: edges, base shapes (segments, arcs, circles, ellipses), similar-color zones, thin strokes and spots, and the pixel-art grid when active. Each guide gets a relevance | B, C, D (§5–§7) |
| **3. Tracing** | Palette and posterization, association of the boundaries with the edges, the vector tracing with its geometry, its corners and junctions | E, F, F″, G, H, I (§8–§11) |
| **4. Refinement** | Fine filters: corners (sharp or rounded, radius), small details blended into larger areas, seams | F′, corner decisions of G, §3.5, §8.2, §8.3 |

By default everything is automatic and the user sees a single, simple panel. Advanced users open one
tab per step: its detailed settings, a view to check what the step produced, and the choice of what to
keep. The tabs read **Simple** (default), **Pre-processing**, **Guide detection**; Tracing and
Refinement are designed below (§3.3, §3.4) but not built. There is no separate overview tab: the
Simple tab compares the original with the vector, and each step tab has its own overview.

**A strict linear chain (operator rule, 2026-12-15).** The pipeline is one ordered chain, and the
interface follows its order exactly: the tabs from left to right, and within a tab the sections from
top to bottom, are the stages in the order they run. A module may use what the modules above it and
the earlier tabs produced, never what a module below it or a later tab produces, and never the
source image once Pre-processing has run: the pre-processing (size, pixel art, clean-up with a
strength decided from signals measured before it) is the first stage, and every later stage reads its
output. A module may read the outputs of all the earlier modules, not only the one just before it, so the
order is set by the dependencies: an analysis that a module needs to shape its result must run, and be
placed, before it. A setting therefore only affects the sections below it and the later tabs. Conversely, every module
uses the conclusions of the modules before it to shape its own result (the edges use the clean-up's
output, the noise left after it, the JPEG and pixel-art findings; the shapes use the edges; and so
on), and turning a module off removes its influence on every later module, which then works as if it
had not run. The edges used to ignore the stages before them (they read the source and did not
use the clean-up); since research 14 (§8 item 8) every stage after the clean-up reads the prepared
image. Where today's engine or layout still breaks this rule (a relevance that would use later-tab
analyses such as salient zones; the noise model, still that of the image before the clean-up, see
research 14 §8.1), it is recorded as a deviation to remove, not a precedent.

**Automatic by default, every setting overridable.** The engine always chooses every setting itself;
each one can be set by hand, and a setting changed by hand shows a small "Auto" reset control
(`AutoReset.svelte`) that brings it back to the automatic value it displays. While a setting is on
automatic, the same place shows "Auto: value", the value the engine resolved. In the options, a
setting with an automatic choice is `null` (`Option<T>` in Rust) when automatic: `denoise`,
`preprocessing.jpeg`, `preprocessing.noiseScale`, `preprocessing.pixelGrid`,
`preprocessing.pixelMerge`, `detection.edges.threshold`; the inspection report (`AnalysisReport`)
returns the values the engine resolved. The other settings are plain values whose automatic value is
the engine's default (`DEFAULT_OPTIONS`, mirroring `Options::default()`); switches that are on by
default count as manual when turned off. Every default is automatic, and the automatic defaults
reproduce the engine's output bit for bit.

## 2. Simple tab

Automatic processing and four controls (round 4):

- **Detail** (`detail`): one slider from a light file to a close copy. It drives every automatic
  value along a measured table of anchors (docs/ALGORITHM.md §20, docs/research/08): the clean-up,
  the palette's seeds and merging, the minimum area, the tracing tolerance, Scale, Smoothness and
  Geometry. In pixel art it drives only the merging of close cell colors and Rounding.
- **Colors** (`maxColors`): automatic, or a maximum number; the palette editor.
- **High quality** (`hq`): off (the web default), the costliest stages (free ellipses, symmetries,
  repeats, erf localization) are skipped on images analyzed above 1 MP; on (the desktop default,
  from `$lib/platform`), every stage runs. Both analyze at most 4 MP (the memory budget,
  docs/research/09-memory.md); grayed out for pixel art.
- **Pixel art** (`preprocessing.pixelArt`: `auto`, `on`, `off`): checked "detected automatically"
  when a grid was found or the image is small with few colors; unchecking forces it off, checking
  forces it on.

**Manual overrides win.** A driven setting changed by hand in a step tab (`null` = automatic) is
kept as the slider moves; the Simple tab then shows "N manual settings are kept and don't follow
the slider" with **Reset all to automatic**, and each setting keeps its own reset. The pixel-art
choice counts too. The language menu is in the header.

## 3. Step tabs

Both built tabs share one layout (`PreprocessingPanel.svelte`): the filters (or scripts) in pipeline
order, each with a switch (optional ones), a badge saying why it cannot be turned off (required ones,
with a one-line reason) or that it only measures (inspection ones), a one-line result in its header,
and, once selected, its description, results, settings, view and "Reset to automatic". A dot marks a
filter changed by hand. Only the open tab is rendered, and inspections are computed only while a step
tab is open, from the analysis the worker already holds (`Analysis.report()`, `layer(kind)`,
`guides()`, `zones(settings)`, `block_layer()`, `snap_grid()` in `crates/wasm`): the vectorization is
not slowed down and its output is unchanged.

**Choice of view per filter.** Each filter's preview is the most useful one for tuning it:

- a filter that outputs **a modified raster** (clean-up, pixel art) shows it against the original
  with the before/after split, so the change is judged where it happens; a difference map is the
  alternative for subtle changes;
- a filter that **measures** something per pixel or per tile (noise, JPEG blocks, raised thresholds,
  busyness, edge points, zones) shows it as a map over the image, with its legend, unit and cost;
- a script that outputs **vector guides** draws them as SVG over the image its script reads, each
  clickable to see its relevance (§3.2);
- the input classification and the downscale change no pixel of the analysis: the original (and the
  JPEG block map, which is what the JPEG detection reads).

### 3.1 Step 1 — Pre-processing

Purpose: prepare the raster. Fixed order; its output is the image the posterization reads.

| Filter | Role | Settings (automatic first) | Results shown | View |
|---|---|---|---|---|
| Input classification | required: every later filter reads the input class | `preprocessing.jpeg`: auto / yes / no | badges JPEG, small, transparent; JPEG ratio and significance against their thresholds; σ₀; what the image is made of (main colors, soft boundaries, thin strokes per MP: information only) | JPEG blocks (source image); original |
| Noise model | required: every threshold is in units of noise | `noiseScale`: auto (×1) or ×¼…×4 | per channel mean and range, alpha, floor, local factor of the 64 px tiles | local noise |
| Downscale | required: time and memory grow with the pixels | the quality mode of the Simple tab | source and analyzed sizes, the cap | original |
| Pixel art | optional (off: never pixel art) | `pixelArt`; grid `pixelGrid` (auto, snapped from a selection, drawn, or typed); color merging `pixelMerge` (auto from the spread inside the cells); `rounding` 0–100 % | cell, offset, cells, fit quality, drift, detected or set by hand, colors (cells → output) | normalized pixel art against the original (split), grid drawn over it; original |
| Clean-up | optional (off: strength 0); not used in pixel-art mode | `preprocessing.cleanStrength`: automatic from the image ("Automatic: 70 %, JPEG compression", "Automatic: off, sharp image"; Detail moves it by bands, research 14) or 0…100 % | the automatic strength and why, noise at mid gray, noise away from edges and in pure blacks and whites (research 15 §4), pixels changed, mean and largest change | before/after split; what it removed (×8) |

**Pixel-art grid tool.** "Draw a square around one pixel", then a drag on the preview draws a
rectangle; on release the grid is **snapped** from it (the default action, `pixel::snap`): a
constrained search with the cell within ±25 % of the rectangle and any phase (±½ cell), whose fit
quality (share of the color steps on the grid lines) is shown. The snapped grid becomes
`preprocessing.pixelGrid` at once (accept); then the user can keep the rectangle as drawn instead,
adjust the four numbers (cell width and height, offset x and y, px), or reset the grid to automatic.
The grid is drawn over the preview while the pixel-art filter is selected.

**What a disabled or overridden filter does to the pipeline** (the vectorization runs again; the
worker *renews* its session, keeping the stages a change does not reach, `Session::renew`):

- JPEG forced on or off: noise floor (2 or 0.5 levels), local thresholds, compression echoes dropped
  from the edges, localization tables.
- Noise factor: every noise level and floor of the model is multiplied, so every threshold expressed
  in units of noise moves with it; the analysis is rebuilt from stage A.
- Pixel art off: never pixel art, the normal pipeline runs. A grid set by hand makes the image pixel
  art with that grid. When pixel art is active, the base shapes, thin strokes, the repair, the
  sub-pixel edge machinery and the fine palette settings are skipped; their cards say "Not used in
  pixel-art mode".
- Clean-up off: every later stage (edges, shapes, strokes and spots, zones, palette) reads the
  analyzed image as it is. On automatic a sharp drawing or pixel art is never cleaned; the palette's
  own smoothing of the prepared image (`denoise`, Detail-driven) is set in Palette › Color smoothing.

### 3.2 Step 2 — Guide detection

Purpose: produce the vector guides the tracing reads, and show which ones matter. The guides are
global, aesthetic guides (the lines that structure the drawing), not details.

| Script | Role | Input settings | Other settings | Results | Views |
|---|---|---|---|---|---|
| Edge detection | required: everything below and the boundary status read the edges | image (original by default, or pre-processed), blur (px) | threshold factor (auto ×1) | points, chains, strength, blur, threshold factor, flags | guides; script input; points; blur; boundary status |
| Local thresholds | optional, JPEG only | (edges) | `localThresholds` | raised tiles | raised tiles |
| Base shapes | optional | (edges) | kinds (segment, arc, circle, ellipse), minimum significance | per kind: kept / found | guides; script input |
| Similar-color zones | inspection: changes no result | image (pre-processed by default), blur | hue tolerance, gray chroma, smallest zone (not engine options) | zone count, hue families | zones |
| Thin strokes and spots | optional | (edges) | `strokes` | strokes, points, spots | guides; strokes and spots map; script input |
| Busyness | inspection | — | — | busy tiles, largest κ | κ per tile |
| Pixel-art grid | information, pixel art only | — | (Pre-processing) | cells | grid lines over the normalized pixel art |

Defaults are today's inputs: the edges read the analyzed image, the zones the cleaned one; the output
with the defaults is bit-identical. The base shapes, thin strokes and spots are found on the edges, so
they share the edges' input. Resolution changes go through the quality cap (Downscale); the zones
neutralize lightness and contrast by construction (hue families), so no separate setting was added.

**Views.** The tab opens on its **overview**: the processed raster (the cleaned image, or the
normalized pixel art) with the retained guides of every script overlaid, which is exactly what the
vectorization receives. Selecting a script switches the preview to that script's input (the `Input`
layer: the image it reads after its input settings) and its output (all its guides). A second click
on the selected script, or the Overview card, goes back.

**Relevance** (`crates/core/src/relevance/`, `Session::guide_set`; docs/research/13-relevance.md).
Every guide gets a deterministic relevance in 0..1, shown when it is clicked (plain words; the
factors under Technical details). Edge chains and base shapes: 0 when the a contrario test finds the
edge is not real (shown as "not a real edge"), otherwise the weighted geometric mean of

- *length*: the length of the line it continues against this image's long lines;
- *contrast*: its step (color and opacity) against this image's typical edge;
- *persistence*: the share of it still found when the image is reduced to a quarter;
- *texture*: low when comparable edges crowd around it;
- *sharpness*: lower when it is blurrier than the image's sharp edges (only on images with a sharp
  part and a blurred part).

Every cue comes from the edge stage (the edges, the ¼ level the edge stage builds, the gradients of
the planes it read), so the relevance respects the chain order of §1: the Edges section shows it for
the chains, the Shapes section for the shapes, and no later analysis (zones) enters it. Thin strokes
and spots keep the first score (scale, contrast, significance, persistence of the extent, isolation).

By default only relevant guides are shown: each script has a minimum relevance, automatic
(`GuideSet.autoMinRelevance`: edges and shapes 0.35, strokes and spots 0.30, grid 0) and overridable
with a slider and its reset. Guides under it are hidden in the overview and drawn faint and dashed when
their script is selected. **Display only**: the tracing receives the same guides whatever the minimum
(a guide's "Used by the tracing" says whether the tracing reads it).

Measured, not adopted (whole benchmark, 515 cases, against the baseline):

- (a) edges and shapes reading the pre-processed image: mean ΔE 0.8044 → 0.8033, p95 2.594 → 2.590,
  nodes −0.03 %, no case worse by more than 10 %. Too small to justify changing the default; the
  setting is there to try per image.
- (b) only the relevant base shapes and spots given to the repair and the tracing (`--experiment
  relevant_guides=true`): mean ΔE 0.7894 → 0.7892, p95 2.556 → 2.555, nodes −0.16 %, 107 cases
  changed, none worse by more than 10 %. Neutral on fidelity, slightly lighter; kept as an
  experiment until the detail triage below is designed.

**Detail triage (plan).** The relevance is the first piece of a triage between what the tracing must
keep and what it may simplify. Later: (1) feed the relevance into the tracing as a weight: a
boundary that follows a relevant guide keeps its geometry (snapped, never simplified away), a boundary
on texture only (no relevant guide) may be simplified harder or merged; (2) link the minimum
relevance to the Simple tab's **Detail**: a lower Detail raises the minimum (fewer, larger guides kept,
simpler result), a higher one lowers it, so that one control moves the colors, the shapes and the
guides together; (3) measure each step on the benchmark (ΔE, p95, nodes) and on the round-trip corpus
before adopting it, as for (b).

**Junctions and the followed status** are not shown in Pre-processing or Guide detection: junctions are
still computed as before (they anchor the meeting points of the tracing), and whether the tracing
followed a guide is a fact of the tracing. Both belong to the Tracing tab (§3.3).

**Similar-color zones** (`crates/core/src/zones.rs`, inspection only). Each pixel's hue and chroma in
Oklab's a/b plane, lightness left out; pixels under the gray chroma are one neutral family. Hues are
grouped by leader clustering of their histogram; zones are the 4-connected components of one family;
zones under the smallest area join the neighbor they share the longest border with. Later uses (not
wired): a prior for the palette (shades of one hue family as one color with a gradient), a test for
posterization edges (a boundary inside one zone is shading), and a guide for a "flat colors" mode.

### 3.3 Step 3 — Tracing (not built)

Settings, moved from the Simple tab's Advanced group: Geometry (`geometry`), Scale as a geometric
tolerance (`scale`), cut-out shapes (`stacking`). Detail and Colors stay in the Simple tab, with the
palette editor here as well.

Views: the palette and the label map (posterization) over the image; the boundaries by status (real or
posterization edge); the guides with their status per tracing (followed, forced, off, candidate), the
junctions.

Manual choices: the guides of the tracing, by kind — lines, arcs, circles, ellipses, symmetries,
repetitions, alignments (`line`, `arc`, `circle`, `ellipse`, `symmetry`, `repeat`, `align`) and the
primitives measured on the raster (`segment`, `junction`): turn a followed guide off
(`disabledGuides`) or force a candidate (`forcedGuides`). This is the "Show guides" tool of today.

Corners and junctions between color regions are where vectorizers usually deform shapes and lose
detail; they will get a dedicated, careful design at this vector step (where they exist: the raster
corner detector of stage D was removed, ALGORITHM.md §6.2).

### 3.4 Step 4 — Refinement (minimal, round 4)

Built: the Corners settings (mode, `sharpCount`, `radius`, per-corner edits) and, until the Tracing
tab exists, the tracing settings (Geometry, Scale, guides, Smoothness, minimum area, cut-out shapes,
seam filling), each showing the value Detail gives it while automatic. The rest below is designed,
not built.

Settings: the fine corner settings (`sharpCount`, `radius`, per-corner edits, minimum corner angle
`smoothness`), Scale as the size under which small regions
merge with their neighbor (`scale`, §3.5), minimum area (`minAreaPx`), seam filling (`fillGaps`).
In pixel-art mode the only refinement is Rounding (Pre-processing).

Views: corners (sharp, rounded, edited); the regions created or merged by the repair (strokes
reconnected, spots restored, blend bands merged); the small regions merged by Scale.

Manual choices: per-corner edits (`corners.edits`: sharp or rounded, radius; by group); the repair
guides (`stroke`, `blob`): turn one off to undo its overlay (§8.2).

## 4. Order of delivery

1. **Pre-processing and Guide detection tabs** (round 3): the filters and scripts, their results,
   settings, switches and views; relevance; the pixel-art pipeline and its grid tool.
2. **Tracing tab**: its settings moved, the guide list with its status and the junctions, the
   posterization views; the design of corners and junctions between color regions.
3. **Refinement tab**: corner and repair tools moved, the repair and merge views.
4. **Simple tab, final**: once every setting has a home in a step tab, the "Advanced" group goes.
5. Later: detail triage driven by relevance (§3.2); paint areas where the clean-up is stronger, weaker
   or off.

## 5. Conventions

- One tab per step, in pipeline order, after the Simple tab; on a narrow screen the panels go under
  the viewer.
- A tab never changes the result by being opened; settings changed in a tab vectorize again as today.
- Views reuse the viewer (zoom, pan, compare split) and are computed on demand by the worker, from the
  cached analysis (§14.6), in compact form (bytes per cell, point lists).
- While a result, a map or the summary is being computed, the viewer shows an indeterminate bar and
  "Updating…", the status bar and the panel say so in a polite live region, and what is still on
  screen is faded and labeled "previous result" until the latest request answers (or fails, with its
  error). The busy state appears only after 150 ms, so fast updates don't flicker.
- The result is drawn through its own view box, stretched over the image: above the pixel cap the
  engine traces a reduced copy and keeps the reduced coordinates under a view box of that size.
- Every string is in the locale files (`app/src/lib/locales`, English reference); controls are
  keyboard usable and labeled.

## 6. Round 3 plan

The work list of round 3, in order. Each item: goal · files touched · tests · acceptance check.
Deviations are recorded under the item with their reason.

1. **Tabs.** Simple (default: original vs vector) | Pre-processing | Guide detection; Tracing and
   Refinement documented only, no overview tab. · `app/src/App.svelte`, panels, locales,
   `docs/UI.md` · e2e: the three tabs, Simple selected by default · the tabs show, Simple is the
   default, Tracing/Refinement content is described in §3. *Done: `e47df28`.*
2. **Remove the image type.** `Options::preset`, `--preset`, the filter and its strings, the
   automatic choice; its measured features stay as information. · `crates/core` (options,
   inspect), `crates/cli`, app filters/panel/locales, docs · unit test: old settings load; e2e:
   no image-type control · bit-identical benchmark. *Done: `6eeef08` (`eval --per-type` replaced
   by `--options FILE`).*
3. **Pre-processing tab = raster processing only**, fixed order: input classification (JPEG) and
   noise model, downscale to the quality cap, pixel art, clean-up. Its output is the image the
   posterization reads. Automatic settings with per-setting reset; switches for optional filters,
   a one-line reason for required ones; each filter's most useful preview. · panels, `filters.ts`,
   locales · unit tests of the filter list, e2e · cards in that order, edge/shape/stroke/zone
   cards moved out. *Done: `e47df28`. Deviation: Downscale has no setting of its own (its cap is
   the Simple tab's quality mode) and its view is the original; Busyness (an inspection of the
   edges) moved to Guide detection with the edge scripts.*
4. **Guide detection tab**: edges, base shapes (segments, arcs, circles, ellipses; no corners, no
   junctions), similar-color zones, thin strokes and spots, the pixel-art grid when active. Each
   script's input settings (image, blur; defaults = today's inputs, bit-identical). Default view:
   processed raster with the retained guides, as the vectorization receives them; selecting a
   script shows its input and output. Every guide has a deterministic relevance score
   (`relevance.rs`), shown in its details; per-script minimum relevance, automatic and
   overridable; dropped guides faint and dashed for the selected script. Display only. Measured,
   not adopted: (a) edges/shapes reading the pre-processed image, (b) only relevant guides given
   to the tracing. · `crates/core` (relevance, options.detection, inspect), `crates/wasm`, worker,
   panels, Viewer, locales · unit tests (relevance is deterministic and bounded; inputs reach the
   edges), e2e (overview draws guides; selecting a script changes the preview) · bit-identical
   benchmark with defaults; numbers of (a) and (b) recorded here. *Options and edge input: done in
   `1c97371`; (a) mean ΔE 0.8044 → 0.8033, p95 2.594 → 2.590, nodes −0.03 %, 0 cases worse by more
   than 10 %. Relevance, script inputs, layers and WASM API: `e182189`; UI: `e47df28`; (b) mean ΔE
   0.7894 → 0.7892, p95 2.556 → 2.555, nodes −0.16 %, 107 cases changed, none worse by more than
   10 % (experiment `relevant_guides`, not adopted). Deviations: the shapes, strokes and spots
   share the edges' input (they are found on the edges), so only the edges and the zones have input
   settings; no separate resolution setting (the quality cap is the resolution) and no
   lightness/contrast neutralization setting (the zones neutralize them by construction; the
   edges are a color gradient, where neutralizing contrast would change what an edge is). The
   automatic minimum is per script (edges and shapes 0.45, strokes and spots 0.30: thin strokes
   are thin and broken and score lower than boundaries of the same importance).*
5. **Pixel art**: grid (automatic, robust to fake pixel art; manual square + "Snap grid from
   selection"), one pixel per cell, color merging, shapes on the grid, Rounding 0–100 %, other
   stages skipped and their settings disabled in the UI; synthetic tests; new baseline in its own
   commit. · `crates/core/src/pixel`, `synth/pixel.rs`, `lib.rs`, wasm, Pre-processing card,
   Viewer grid tool · `pixel/tests.rs`; e2e: square + snap draws a grid on a generated image ·
   only pixel-art cases change. *Engine done: `9852054`, baseline `506c787` (18 cases changed,
   497 bit-identical; mean ΔE 0.8045 → 0.7894, nodes −0.39 %). UI: `e47df28`. Deviations:
   detection plausibility needs at least 8 cells, an occupancy of 0.75 and a contrast ratio of 4
   (synthetic scenes of a few large flat shapes were taken for pixel art otherwise); Rounding is
   `Options.rounding`; rounding is applied only at vertices where one cell differs from its three
   same-colored neighbors (a convex arc for it and the same arc as a concave fillet for the
   others), which keeps every boundary shared and so leaves no gap or overlap; an enlargement
   with full bilinear smoothing (a ramp as wide as the cell) is not detected, slight blur is.*
6. **Remove raster corner detection** (detector, Förstner, guide kind, options/UI/strings, their
   calibration tables), the tracer's own corners untouched; baseline in its own commit. ·
   `detect/`, `calib/`, `guide.rs`, app · detect tests, old settings with corner edits load ·
   *Done: `707e157`, baseline `252a096` (108 cases changed: mean ΔE 0.8044 → 0.8045, p95 2.594 →
   2.598, nodes +0.01 %).*
7. **Junctions and the followed status** not shown in Pre-processing or Guide detection (still
   computed); noted for the Tracing tab with the dedicated design of corners and junctions. ·
   panels, `inspect.rs`, `docs/UI.md` · e2e: no junction kind in Guide detection. *Done:
   `e47df28` (UI) and §3.2–3.3 (notes).*
8. **Docs**: `docs/UI.md` (structure, filters/scripts, previews, relevance and detail triage),
   `docs/ALGORITHM.md` (presets removed, pixel art, corners removed, future work), README,
   CLAUDE.md. *Done: `d25b895` (and the notes of each item's commit).*
9. **Verification**: `scripts/check.sh` on the committed tree; e2e extended; screenshots
   `round3-*.png`. *Done: `scripts/check.sh` passes (all gates, both browsers); the default
   benchmark is bit-identical to the pixel-art baseline `506c787`; e2e covers the three tabs, the
   filter order, the overview drawing guides, a script changing the preview, the minimum
   relevance, the pixel-art square + snap drawing a grid on a generated fake pixel art (cell
   13.5 px, slight blur, JPEG; snapped within 0.3 px from a square 15 % too large and a few px
   off), the skipped stages and the image type gone.*

## 7. Round 4 plan

The work list of round 4 (single Detail slider, HQ mode, tri-state pixel art, Refinement tab), in
order. Each item: goal · files touched · tests · acceptance check. Deviations are recorded under the
item with their reason. The operator reviews the measurement report after item 3 before the engine
is wired.

1. **Photo corpus.** About 20 public-domain or CC0 photographs (license checked on each source
   page; no identifiable faces as the main subject, no trademark as the subject), varied
   (landscape, macro, architecture, objects, animals, food, low light, texture), at most 2 MP,
   through the existing Commons mechanism (`testdata/corpus/commons.tsv`, `scripts/fetch_commons.py`,
   generated `COMMONS.md`; files committed like the other Commons files), with the usual
   degradation variants. · `testdata/corpus/commons.tsv`, `testdata/corpus/photos/`,
   `testdata/corpus/COMMONS.md`, `testdata/README.md` · `eval` runs on the new cases · existing
   cases unchanged; the new cases get baseline entries in their own commit. *Done: `461da29`
   (21 photos, 960 px wide, at most 1.4 MP), baseline `eda81d9` (515 cases bit-identical, 136 new).
   Deviations: the photos are the only raster sources that run the degradation variants (the
   engravings stay `clean` only, so no non-photo case changes); four candidates were left out
   (a visible tool brand, and three near-duplicates of other textures and food).*
2. **Inventory and documentation.** Every automatic setting and threshold by stage
   (pre-processing, guide detection, vectorization, refinement) with its role, current value and
   how the single slider drives it. · `docs/ALGORITHM.md` (new chapter "The Detail slider"), kept
   up to date by the later items · — · every setting of `Options` with an automatic value is
   listed. *Done: `0cf51e7` (ALGORITHM.md §20.1). The three uses of `detail` (seeds, color
   merging, tracing tolerance) are measured apart through experiment switches (`db4efff`,
   `94c1319`, bit-identical when unset).*
3. **Measure the fidelity/size curve.** Joint optimization of the settings of item 2 on the
   benchmark (objective of docs/research/07, swept over its trade-off k), giving a Pareto front of
   fidelity (ΔE mean, p95) against size (nodes, SVG bytes); about 10 anchor points from the
   lightest to the most detailed, interpolated monotonically in size; the default position (60 %)
   at least as good as today's defaults; HQ on/off quality and time; part of the corpus held out
   (by source image) and reported separately. Sweeps under `/mnt/data/dev-out/vectorizer/`. ·
   `docs/research/08-detail-slider.md` · — · the report gives the curves, the anchor table, the
   held-out results, the recommended mapping, the HQ comparison and the risks. **Stop for review.**
   *Done: `docs/research/08-detail-slider.md`. Deviations: the heavy descent chain was stopped at
   k = 0.06 (every lever at its bound); the anchors were chosen along the front with every setting
   monotone rather than taken as the raw optima; timings were taken at `nice 19` on a shared
   machine.*
4. **Engine.** One `detail` drives every automatic value through the anchor table; each driven
   setting becomes automatic or manual (`Option`, `None` = from the slider); manual values always
   win. · `crates/core/src/options.rs` (and a new module for the anchor table), stages reading the
   values, generated TS types, `DEFAULT_OPTIONS`, CLI · unit tests: the table is monotone, a
   manual value wins over the slider, old settings load · a new baseline in its own commit listing
   the changes if the default output changes.
   *Done: `8a26984`, baseline `f14793b` (623 of 651 cases change; ΔE 1.693 → 1.543, p95 4.99 →
   4.82, nodes +26 %, bytes +14.5 %). The table is in `options.rs` (`Driven`, `SLIDER`), mirrored
   in `app/src/lib/engine/slider.ts`. Deviation: four behavior tests of stages tuned at the old
   defaults pin those settings (`options::legacy()`).*
5. **HQ mode** replaces Fast/Balanced/Precise: off (default on the web) accounts for the slider and
   the processing time (pixel cap, costly stages reduced); on (default in the desktop app)
   maximizes quality regardless of time. · `options.rs` (`quality` → `hq`), CLI, app, `$lib/platform`
   · unit test: old `quality` values load; e2e: the checkbox · default per platform.
   *Done: `8a26984`, `c2da060`. As decided after review: one 4 Mi px cap for both (the memory
   budget, docs/research/09); HQ off skips the costly stages of the former Fast mode above 1 Mi px
   (they save only 2–5 % of the time at the same cap, research/08 §8.5); no larger desktop cap.*
6. **Manual overrides win.** A setting changed by hand in an advanced tab is kept when the slider
   moves; Simple shows "N manual settings are kept and don't follow the slider" with "Reset all to
   automatic"; each setting keeps its own reset. · app (settings store, Simple panel), locales ·
   unit and e2e tests · the banner counts and resets.
   *Done: `c2da060` (`$lib/overrides.ts`; counted: minimum area, clean-up, Scale, Smoothness,
   Geometry, Rounding, pixel merging and the pixel-art choice).*
7. **Tabs.** Simple keeps only the Detail slider, the number of colors, the HQ checkbox and the
   Pixel art checkbox; a new Refinement tab (after Guide detection) holds the Corners settings. ·
   `App.svelte`, panels, locales · e2e · Simple shows exactly four controls.
   *Done: `c2da060`. The Refinement tab also holds the tracing settings of the former Advanced
   group (Geometry, Scale, guides, Smoothness, minimum area, cut-out, seams) until the Tracing tab
   exists; the language menu moved to the header; the tab list wraps on two rows.*
7b. **Pixel art: tri-state auto/on/off.** `preprocessing.pixelArt: "auto" | "on" | "off"` (default
   auto; old bools load, true → auto, false → off). Auto triggers on small images (longest side
   ≤ 64 px [taste]) or a detected grid. With no grid (small image or forced on) each pixel is a
   cell. A cap of 256 cells on the longest side [taste] (adjustable in the Pixel art card) reduces
   larger images before processing. The Simple checkbox shows the detection (checked "detected
   automatically" / unchecked) and toggles to force off / on; the choice counts in the banner.
   With pixel art active the slider drives only color merging and Rounding; HQ is grayed out. In
   Pre-processing, the Pixel art filter off forces off. CLI `--pixel-art auto|on|off` (convert,
   eval, perf). · `crates/core/src/pixel`, options, CLI, app · tests: 16×16 and 32×32 trigger auto;
   a too-large forced image is reduced to the cap; CLI on/off; e2e both ways · as specified.
   *Done: `8a26984`, `c2da060`. Deviation: the small-image trigger also needs at most 64 distinct
   opaque colors [taste], since 16 small antialiased benchmark icons regressed as pixel art
   (research/08 §8.5). The cap applies to images without a grid (a detected grid is kept).*
8. **Verification.** File size monotone in the slider; manual overrides kept when the slider moves;
   native = WASM golden; e2e for the slider, banner, HQ, pixel-art checkbox and Refinement tab;
   benchmark vs baseline; screenshots `round4-*.png`; `scripts/check.sh` passes on the committed
   tree.
   *Done: size monotone along the slider on the benchmark (research/08 §8.3) and in a unit test;
   overrides kept (unit and e2e); golden test: 6 SVGs identical native and WASM; e2e covers the
   slider, banner, HQ, pixel art both ways and the Refinement tab; screenshots in
   `round4-*.png` (outside the repo); `scripts/check.sh` passes, e2e on Chromium and Firefox.*

## 8. UI simplification plan

The step tabs grew technical: figures, timings, method explanations and jargon in the default view,
and a section that would not close. This round makes the interface clear, readable and minimal:
the tool is complex, using it must not be. Each item: goal · files touched · tests · acceptance
check. Deviations are recorded under the item with their reason.

**Principles** (they apply to every tab, and to every new control):

- **User words, not jargon.** Say what a control does to the result ("Clean-up", "Grain
  tolerance"), never how the engine does it ("bilateral", "Oklab", "NFA", "tensor", "levels", "σ").
- **At most one line of help per setting**, written as its effect on the result.
- **Progressive disclosure.** The essentials are visible; details are one click away. A section
  shows its name, its switch and its status; opening it shows its 1–3 settings and its view.
- **No technical figures by default.** Timings, memory, pixel counts, cell sizes, thresholds and
  method explanations live in a "Technical details" fold, closed by default. One global switch,
  "Show technical details" (off by default, remembered), opens them all, for curious users and
  development. Nothing is deleted, only moved.
- **Every control shows its effect in the preview**: opening a section shows its most useful view.

1. **Principles** in this document (above). · `docs/UI.md` · — · the principles are written down.
2. **Collapsible sections.** Clicking the header of an open section collapses it; one section open
   at a time; the full list stays visible. Built on the shadcn-svelte Accordion (keyboard usable:
   Enter/Space toggle, arrows move between headers). · `PreprocessingPanel.svelte`,
   `components/ui/accordion` (generated) · e2e: a second click collapses the section · the list
   of sections is always visible and an open section closes on its header.
3. **Lean filter cards**: name, switch (optional filters), a status in plain words ("Light
   clean-up", "No JPEG compression"), at most 1–3 settings with plain labels; the automatic mark
   and its reset stay but are visually light. · `PreprocessingPanel.svelte`, `AutoReset.svelte`,
   `filters.ts` (status words) · unit tests of the status words, e2e · each card shows at most
   three settings by default.
4. **Technical details folded away**: timings, memory, pixel counts, cell sizes and method
   explanations go into a "Technical details" fold per card (and one for the step), closed by
   default; a global "Show technical details" switch opens them, remembered across sessions. ·
   panels, `$lib/prefs.svelte.ts`, locales · e2e: the figures are hidden by default and shown by
   the switch, which survives a reload · no figure in the default view.
5. **Rewrite every UI string** (`en.json` reference, `fr.json` complete): short, concrete,
   result-oriented, no jargon in the default view. · locales · locale tests · no "Oklab", "NFA",
   "tensor", "levels" in the default view.
6. **Simpler preview controls**: fewer buttons, clear labels (the view switch names what is shown;
   opacity and dimming under "Display"), every function still reachable. · panels, `Viewer.svelte`
   · e2e · every former control is still reachable.
7. **Stop point: pilot on the Pre-processing tab** (items 2–6 there only, plus the global switch);
   before/after screenshots (example image and one photo of `testdata/corpus/photos`), committed,
   reviewed by the operator before Guide detection and Refinement follow.
   *Pilot built. Pre-processing (`PreprocessingPanel.svelte`, now that tab only; Guide detection
   moved to `DetectionPanel.svelte`, unchanged for now): sections on the Accordion, all closed
   at first (the preview shows the original); required filters show a check mark ("Always on",
   with its reason in a tooltip) instead of a "Required" badge; statuses in plain words
   (`grainLevel`, `cleanupLevel` in `filters.ts`, [taste] thresholds); the automatic mark is
   `AutoReset quiet` ("Auto", its value in the tooltip); each section's figures, method
   explanation, view explanation and cost, and the rare settings (pixel-art largest size, typed
   grid) are in its Technical details; the step's size, memory and timings in one at the bottom,
   above the "Show technical details" switch (`$lib/prefs.svelte.ts`, saved in local storage).
   Preview: the view switch has at most two plain choices ("Cleaned image" / "What was
   removed"); opacity and dimming are under "Display"; map legends read "Less … More" (their
   numbers and unit with the technical details); the viewer's third mode is named "Result".
   Screenshots: `screens.spec.ts` (runs only with `SCREENSHOTS_DIR`), `before-*` / `after-*`.*
8. **Verification** (after approval): e2e updated (section collapse, technical-details switch,
   every previous behavior still reachable); `pnpm check && pnpm lint && pnpm test &&
   pnpm test:e2e` pass.

**Round 2 of the simplification** (after the operator's review of the pilot), in order:

9. **Pilot fixes.** (a) The pixel-art switch means "detect pixel art" (automatic detection
   allowed); its status follows the tri-state auto/on/off without ambiguity: "Auto · not
   detected", "Auto · detected", "Forced on", "Off"; forcing on stays in Simple and in the
   section. (b) The thresholds of the plain-word statuses (`grainLevel`, `cleanupLevel`) are
   set from their measured distribution over the benchmark photos and their degradations, so a
   normal sharp photo does not read "Strong grain" or "Strong clean-up". (c) At most one help
   line per opened section; the others go to Technical details. · `PreprocessingPanel.svelte`,
   `filters.ts`, locales · unit tests of the statuses, e2e · as stated.
   *Done. (a) The switch is labeled "Detect pixel art" (on: `auto`, off: `off`); statuses "Auto ·
   not detected", "Auto · detected: C × R pixels", "Forced on", "Grid set by hand", "Off"; the
   section offers "Treat as pixel art anyway" (forces `on`; "Back to automatic" undoes it).
   (b) Measured with the WASM `Analysis.report()` on the 23 photos × 6 variants of the
   benchmark (the `*.in.png` of `eval`): mean noise of the color channels, clean p10/p50/p90
   2.0/3.2/9.5 (a JPEG has a floor of 2; textured photos read high: texture counts as noise),
   `noise` variant 9.8/11.2/14.5, `blur` 0.5; clean-up change over the image (share changed ×
   mean change), clean 2.0/4.8/7.0, `blur` 0.9/2.6/3.7, `noise` 10.9/11.7/12.3, drawings
   below 0.25. Thresholds: grain low < 3, strong ≥ 9.5; clean-up nothing < 0.25, light < 3,
   strong ≥ 9 ([calibration]). The door photo now reads "Some grain" and "Medium clean-up".
   (c) The section's help line is the only one; setting and view hints moved to Technical
   details.*
10. **Guide detection and Refinement** simplified on the same principles: accordion sections,
    lean cards, plain-word statuses, technical details folded, strings rewritten (en, fr),
    simpler view switches. · `DetectionPanel.svelte`, `RefinementPanel.svelte`, locales · e2e
    · every previous behavior still reachable.
    *Done. Shared parts: `StepSection.svelte` (a section: switch or "always on" mark, name,
    status, manual dot, content rendered only while open) and `ViewControls.svelte` (at most
    three views in the switch, the others with opacity and dimming under "Display"; legends
    "Less … More", numbers in technical mode). Guide detection: "All guides" (the overview,
    shown when no section is open; its per-script counts in Technical details), then Edges,
    JPEG grain filter, Lines and curves, Color zones, Thin strokes and spots, Texture (and the
    pixel-art grid); statuses such as "41235 edges", "150 shapes found", "Not needed (no
    JPEG)", "For viewing only"; visible settings: edge threshold ("Find more … Find fewer"),
    minimum relevance, shape kinds (show/use), zone color tolerance and smallest zone; the
    script inputs, minimum significance, gray chroma, counts, factors of a selected guide and
    every map explanation in Technical details; edges show Guides / Points / Status, with Image
    read and Blur under Display (`Filter.mainViews`). Refinement: three sections, Corners
    (mode, radius, show corners, the selected-corner editor; the number of sharp corners and
    the sharp-corner angle in Technical details), Geometry (Geometry, show guides; Scale in
    Technical details), Shapes (smallest shape, cut-out shapes, fill seams); selecting a corner
    on the image opens Corners. The "Show technical details" switch is at the bottom of each
    step tab (one shared, remembered setting). Fixed on the way: opening a script set its
    minimum relevance by hand (the slider's echo of the automatic value); a tolerance of 0.01
    now ignores it.*
11. **Inspect lens.** In the viewer's Original and Result modes (not Compare), an "Inspect"
    toggle (toolbar icon button, tooltip "Inspect (I)", key `I`, ignored while typing; `Esc`
    turns it off) shows around the pointer a circular window onto the other image (Result mode:
    the original; Original mode: the result), aligned pixel for pixel with the current zoom and
    pan, of constant on-screen size (about 180 px; `[` and `]` resize it within bounds,
    remembered); hidden when the pointer leaves the image; press and drag on touch; a thin
    ring. It reuses the nested view box of results traced below the pixel cap. ·
    `Viewer.svelte`, `$lib/prefs.svelte.ts`, locales · e2e: toggled by key and button, shown on
    hover, same screen size at two zoom levels, closed by `Esc` · no misalignment.
    *Done. The lens clips the other layer with `clip-path: circle()` in its own coordinates:
    the original image over the result (Result mode), or the result's viewport SVG with its
    nested view box (or the map, in the step tabs) over the original (Original mode), so it is
    aligned whatever the zoom, pan or pixel cap. The pointer position is applied once per
    animation frame. Size 180 px, 80–400 px by 20 px with `[` / `]`, saved in local storage
    (`LENS` in `$lib/prefs.svelte.ts`, [taste]). Touch: press and drag shows it and suspends
    the pan. The button appears only in Original and Result modes; `I` does nothing in
    Compare.*
12. **Verification** (item 8): e2e updated (sections collapse, the technical-details switch
    survives a reload, everything reachable, Inspect); `pnpm check && pnpm lint && pnpm test
    && pnpm test:e2e` pass; screenshots in `ui-round2/`, with the lens in both modes at two
    zoom levels.
    *Done: `pnpm check`, `pnpm lint`, `pnpm test` (39) and the e2e suite (Chromium and
    Firefox, 11 tests) pass. pnpm hangs on this workstation (corepack), so the same commands
    ran through the local binaries, the e2e against a `vite preview` started by the run
    (through `scripts/safe-run.sh`). e2e: sections open and close on their header (each tab),
    the technical-details switch is shared by the tabs and survives a reload, every former
    control is reached (other views under Display, settings in Technical details), the lens
    (key and button, hover, constant size at two zoom levels, `[`/`]`, leaving the preview,
    Original mode, `Esc`). Screenshots: `round2-*` (both images, every tab and section) and
    `inspect-*` (both modes, two zoom levels).*

## 9. Raster guides plan

Goal (operator): every analysis the engine runs, and every measurement it makes, appears in the
interface, at least in the Technical details of the relevant section; only intermediate data that
are not measurements stay hidden. The interface is reorganized into **more tabs with fewer sections
each and one preview view per section** (no view switch inside a section: opening a section shows
its view), and raster work is clearly told apart from vector work. Analyses that come from the
posterized label map belong to the vector tabs. The principles of §8 still apply: plain words, one
help line per section, figures in Technical details, accordion sections that close on their header.

The first plan (an inventory, then everything in one Guide detection tab) was revised after the
operator's review of the inventory (§9.1); its items 2–6 are replaced by the items below. Each
item: goal · files · tests · acceptance check. Deviations are recorded under the item with their
reason.

1. **Three modes at the top of the panel: Simple | Retouch | Expert.**
   - **Simple**: unchanged (Detail, colors, HQ, pixel art).
   - **Retouch**: only what exists and is interactive today, surfaced without new tools: the
     palette bubbles (merge and edit colors by drag and drop, as in Simple, where they stay) and
     the single-corner edit (select a corner on the result: sharp or rounded, radius, back to
     automatic), until now in Refinement › Corners. Only in Retouch is the preview interactive for
     them (corner selection on the image); in Simple and Expert the preview is display-only. One
     line says more retouching tools will come. No new retouch tool (zone recolor, local merge,
     keep a detail, flatten a gradient): postponed until Expert and the algorithm are settled.
   - **Expert**, two groups of tabs. **Raster**: Preparation (source image, grain, size, pixel art,
     clean-up), Edges (detected edges, edge sharpness, JPEG grain filter, texture), Shapes (lines
     and curves, thin strokes and spots, the pixel-art grid when active), Zones (similar-color zones;
     salient zones and smooth areas from item 3), Overview (every guide handed to the vectorization,
     each analysis toggleable: the start of the importance map). **Vector**: Palette (the palette,
     main colors), Tracing (boundary status: real edge or posterization seam; geometry and
     smoothness; followed guides; junctions), Regions (small regions, stroke and spot repair,
     smallest shape, cut-outs and seams), Finishing (corners sharp or rounded, symmetries and
     repeats). The vector tabs are display-first: they show the existing analyses and host the
     existing tracing settings (moved from Refinement), no new setting. Every section has exactly
     one view. The measurements not shown so far are added to Technical details: the source's
     colorfulness (moved from eval into the engine, eval calling it), σ₀, the share of flat tiles
     the edge detection skips, the share of busy tiles, thin strokes per MP, stroke widths and
     spot radii, the edge thresholds. Names are in the locales and provisional ("Zones" for the
     raster tab, so that it is not confused with the vector "Palette"; "Regions" for the vector
     clean-up, so that it is not confused with the raster clean-up).
   - Navigation fits the 320 px panel: a segmented mode switch, then in Expert a compact row of
     tabs per group with its label ("Raster", "Vector"); keyboard usable.
   · `app/src/App.svelte`, `PreprocessingPanel.svelte`, `DetectionPanel.svelte`, new
   `RetouchPanel.svelte` and `VectorPanel.svelte` (replacing `RefinementPanel.svelte`),
   `ViewControls.svelte` (no view switch), `Viewer.svelte` (display-only markers outside Retouch),
   `filters.ts` (one view per section, tabs), locales (en, fr), `crates/core/src/inspect.rs` (the
   new figures in the report), `crates/eval/src/perception.rs` (colorfulness from the core) ·
   unit tests of the filter list (one view each, every section in one tab), e2e updated (modes,
   Expert tabs, one view per section, Retouch corner editing, Technical details) · the vectorization
   output is unchanged (report fields only).
   - *Done.* Deviations, for the operator's review: Retouch also hosts the guide on/off and
     forcing by click (an existing interactive tool, so it moved there with the corners); the
     boundary status left Edges for Tracing › Boundaries (it reads the posterized label map);
     edge sharpness is its own section in Edges (its view: the blur map); the views that no
     longer have a section (the edge-strength map, "Image read", "What was removed" of the
     clean-up, the ridge map of strokes) are dropped by the one-view rule. The colorfulness
     moved into the core uses its deterministic `hypot`: eval's per-case values are to be checked
     bit-identical in item 5.
   - Operator's review of the stop point: approved. The Overview must show every raster analysis
     with its eye toggle: the guide scripts (edges, lines and curves, thin strokes and spots; the
     grid for pixel art) and, one at a time under the guides, the maps of the Edges, Shapes and
     Zones tabs (done with item 3). Preparation's maps stay in their tab: the Overview's image is
     their result.
   - Operator's request after the stop point: edge sharpness is drawn in the Edges section itself
     (each kept edge colored by the median σ_b of its measured points, viridis from bright = sharp
     to blue = blurred, with a dark casing; edges not kept gray, unmeasured ones white), and the
     separate Edge sharpness section is gone. Every scale legend names its ends in plain words
     under a caption; the numbers only with Technical details.
2. **Stop point**: screenshots of the three modes and of every Expert tab (the example image, one
   photo of `testdata/corpus/photos` and the reef) in
   `/mnt/data/dev-out/vectorizer/screens/three-modes/` (`SCREENSHOTS_DIR`), committed work, a
   summary for the operator's review.
3. (After approval) **Two Expert scripts moved from eval into the engine**, eval calling the core
   implementation so its metrics stay bit-identical: **Salient zones** (multi-scale center–surround
   pop-out in Oklab, grouped by hue family, a priority, textures set aside) and **Smooth areas**
   (smooth gradients without real edges, with extent and slope). Display only, in Expert › Zones,
   and toggleable in the Overview. *Done*: `crates/core/src/perception.rs` (docs/ALGORITHM.md §7.5);
   the benchmark is identical on all 687 cases (every field of `testdata/baseline.json` but the
   times), colorfulness included, thanks to a correctly rounded `hypot` in the engine. · new core module(s), `perception.rs`, `inspect.rs`, wasm, app,
   `docs/ALGORITHM.md` §7.5 · unit tests on the synthetic scenes 08–10 (spots salient, ramps
   smooth), determinism · eval columns identical on every case.
4. **Quality review of the existing detections** → `docs/research/12-raster-guides-review.md`:
   finds, misses, noise, overlaps on the reef, balloon and underwater-gradient photos, the
   synthetic scenes 08–10, some logos and illustrations; including the relevance "persistence"
   factor (a formula, not a measurement: propose a real multi-scale measure), ρ unused since the
   raster corners were removed (kept for the corners and junctions design), the pyramids not built
   during the vectorization, busyness unused by default, edge sharpness as an importance cue (sharp
   subject against a blurred background). Proposals only, not coded.
5. **Verification**: benchmark bit-identical on every case (`eval --baseline` through
   `safe-run.sh`, jobs ≤ 2), golden native = WASM, e2e covering the three modes, Expert navigation,
   one view per section, Retouch corner editing, Technical details; screenshots;
   `scripts/check.sh` passes.

### 9.1 Inventory of the raster analyses (item 1)

Audit of `crates/core` (stages A to D, `inspect.rs`, the stages after them that read the raster)
and of `crates/eval/src/perception.rs`. "Shown" is where the Pre-processing (P) or Guide detection
(G) tab shows it today; "TD" is Technical details. Decisions: **P** stays in Pre-processing,
**G** shown in Guide detection, **T** belongs to Tracing (from the label map, or acting on the
vector outlines), **I** internal only.

**Pre-processing (stage A and the clean-up)**

| # | Analysis (code) | Reads → produces | Used by | Shown today | Proposed (first plan) |
|---|---|---|---|---|---|
| 1 | Input classification (`raster/classify.rs`) | source → JPEG score and significance, small, transparent | noise floor, σ₀, local thresholds, localization tables, JPEG echo filtering | P: Input classification (badges, TD figures) | **P** |
| 2 | JPEG block map (`inspect.rs` `Blocks`, view only) | source → block-step ratio per 8×8 block | nothing (it shows what #1 measures) | P: Input classification view | **P** |
| 3 | Noise model (`raster/noise.rs`) | source → level function per channel, alpha noise, floor, local factor per 64 px tile | every threshold: tensor, ridges, blobs, association | P: Noise (grain map, TD) | **P** |
| 4 | Downscale (`raster/resample.rs`) | source → analyzed image at the pixel cap | everything after | P: Downscale | **P** |
| 5 | Pixel-art grid (`pixel/grid.rs`, `sample`, `merge`) | source → cell size and phase, drift, fit quality, one color per cell | its own pipeline | P: Pixel art; G: grid lines | **P** (grid lines stay a G guide when active) |
| 6 | Clean-up flat-tile test (`denoise.rs` `busy_tiles`) | analyzed image → tiles with any color change | speed shortcut of the bilateral filter | — | **I**: a shortcut, not a result |
| 7 | Oklab planes and σ₀ smoothing (`analysis.rs`) | analyzed image → L, a, b, smoothed at σ₀ | tensor, ridges, blobs | σ₀ in P: Input classification TD | **I** (σ₀ figure moves to G: Edges TD, the scale edges are found at) |

**Guide detection (stages B to D, and the inspections on the raster)**

| # | Analysis (code) | Reads → produces | Used by | Shown today | Proposed (first plan) |
|---|---|---|---|---|---|
| 8 | Color gradient tensor and non-maximum suppression (`edges/tensor.rs`) | edge input → λ+ (strength) per candidate, direction | edge points | G: Edges, "Points" view (strength) | **G** as today |
| 9 | Junction indicator ρ = λ−/λ+ per edge point (`edges/mod.rs`) | tensor → one value per point | **nothing** (stored, read by no stage since the raster corners were removed, §6.2) | — | **I** for now; kept for the corners-and-junctions design of Tracing (§3.3) |
| 10 | Flat tiles skipped by the tensor (`tile_skip`, `EdgeStats.skipped`) | edge input → tiles with no possible edge | speed | — | **I**: a shortcut; its share as one Edges TD figure |
| 11 | Global threshold calibration (M2, `edges/thresholds.rs`) | tensor histogram → threshold factor | edge thresholds | G: Edges TD | **G** as today |
| 12 | Local thresholds (P7, `LocalScale`) | tensor quantiles per tile (JPEG) → raised tiles | edge thresholds | G: JPEG grain filter (raised areas) | **G** as today |
| 13 | Chaining and hysteresis (`edges/chain.rs`) | points → chains, point correlation κ_c | shapes, relevance, tracing weights | G: Edges guides (κ_c not shown) | **G** as today; κ_c **I** |
| 14 | Edge blur σ_b per point (`edges/local.rs`) | edge input → blur (px) per point | localization, systematic error tables, association reach (F″), shape scale | G: Edges › Display › "Blur" (hidden by default), median in TD | **G**, promoted: its own section "Edge softness" (plain status such as "Sharp edges" / "Soft edges"), the view leaves Edges' Display |
| 15 | Sub-pixel position, localizer choice, position variance, flags (`edges/local.rs`) | edge input → position, Devernay / partial area / erf, var_n, σ_sys, fallback, crowded, stroke flank | tracing weights (`planar.rs`), shape fits | G: Edges TD (flag counts) | **I** (method detail); counts stay in TD |
| 16 | Contrast and opacity step per point (`edges/mod.rs`) | edge input → Oklab step, alpha step | relevance (contrast), association, shapes, blobs | G: a clicked guide's contrast factor | **I** as a field; shown through relevance |
| 17 | Thin strokes (Steger ridges, `edges/steger.rs`) | L smoothed at σ₀ → center lines, width, contrast | F′ repair (strokes), edge points flagged as flanks | G: Thin strokes and spots | **G** as today; width and contrast added to a clicked stroke's details |
| 18 | Spots (blobs, `detect/blobs.rs`) | L, its own halvings (scale space of the Laplacian) → center, radius, contrast, NFA | F′ repair (spot inserted), protected small zones | G: Thin strokes and spots | **G** as today |
| 19 | Segments, arcs, circles, ellipses (`detect/lines.rs`, `arcs.rs`, `arena.rs`) | edge chains → shapes with NFA, fusions, groupings | tracing ("on-guide" model, §10.2) | G: Lines and curves | **G** as today |
| 20 | Gradient orientations of the a contrario tests (`detect::mask_gradients`) | edge input → orientation per pixel near edges | the NFA of #19 | — | **I** |
| 21 | Busyness κ_loc (`edges/busy.rs`) | edge-point density per 32 px tile | tracing only under the experiment `busy` (off) | G: Texture (κ map, TD) | **G** as today; the share of busy tiles (`ImageFeatures.busy`, shown nowhere) becomes its TD figure |
| 22 | Similar-color zones (`zones.rs`) | cleaned image → hue families, zones | nothing (inspection) | G: Color zones | **G** as today |
| 23 | Relevance (`relevance/`) | edge chains and shapes → a contrario gate, length, contrast, persistence (measured on the ¼ level), texture, sharpness; strokes and spots → scale, contrast, significance, persistence, isolation | display (tracing only under the experiment `relevant_guides`, off) | G: overview filter, clicked guide | **G** as today (research 13) |
| 24 | Image pyramids (`raster/pyramid.rs`, `Analysis.pyramids`) | Oklab planes → halved levels | **not built by the vectorization** (only `analysis::analyze` for the CLI); the blobs halve L themselves | — | **I**: nothing to show |
| 25 | Thin strokes per MP (`ImageFeatures.strokes`) | ridges → count per MP | nothing (information) | P: Input classification TD | **G**: moves to Thin strokes and spots TD |
| 26 | Script input image (`Input` layer) | the prepared image (edges) or the zones' choice, blurred → the image a script reads | edges, zones | G: "Image read" view | **G** as today |

**Missing today, from eval (item 3)**

| # | Analysis (code) | Reads → produces | Used by | Shown today | Proposed (first plan) |
|---|---|---|---|---|---|
| 27 | Salient zones (`crates/eval/src/perception.rs` `salient_pixels`, `salient_zones`) | source → zones that pop out of their surround (5 scales), texture elements set aside | eval metrics only | eval triage map | **G**: new section "Salient zones", grouped by hue family, with a priority |
| 28 | Smooth areas (the smooth-window test of `seams`: spread of the 3×3-smoothed source within 3 px under 1 JND) | source → smooth pixels | eval metric (seams) only | — | **G**: new section "Smooth areas", extent and slope |
| 29 | Colorfulness of the source (`perception::colorfulness`) | source → one number | eval ratio | — | **I** (an eval comparison); optionally one TD figure of Salient zones |

**From the label map or the vector outlines: Tracing**

| # | Analysis (code) | Reads → produces | Used by | Shown today | Proposed (first plan) |
|---|---|---|---|---|---|
| 30 | Palette flat-pixel mask (`palette.rs` `flat_mask`) | cleaned image → flat or edge pixel | k-means weights, labeling of edge pixels | — | **T**: a part of the palette (raster, but only the palette reads it; it overlaps #28, item 5) |
| 31 | Palette, label map (`palette.rs`) | cleaned image → sources, groups, labels | everything after | Simple tab palette editor | **T** |
| 32 | Main colors and soft boundaries (`ImageFeatures.colors`, `.soft`) | palette sources; boundary status | nothing (information) | P: Input classification TD | **T**: leave Pre-processing |
| 33 | Boundary status (`assoc.rs`, `Status` layer): real edge or posterization edge | label map + edge points | tracing geometry | G: Edges "Status" view | **T**: leaves Guide detection; until the Tracing tab exists, a view of Refinement › Geometry (which hosts the tracing settings meanwhile) |
| 34 | Junctions (`Arena::add_junctions`) | label map | tracing anchors | — (removed from G in round 3) | **T** (already decided, §3.3) |
| 35 | F′ repair: strokes, spots, blend bands; small zones (`repair.rs`) | label map + #17, #18 | label map | — | **T** / Refinement (§3.4) |
| 36 | Followed status of the guides | last tracing | display | — in G (counted in `ShapeCount.followed`, not displayed); the Refinement guide tool | **T** |
| 37 | Symmetries, repeats, relations (`regular/`, `trace/relations.rs`) | vector outlines | tracing | — | **T** |

### 9.2 Decisions: where each analysis appears

Operator's decisions on §9.1: everything measured appears; one view per section; raster and vector
apart (§9 item 1). Placement in the Expert tabs (number of §9.1 in brackets):

| Tab | Section (its one view) | What it shows (Technical details) |
|---|---|---|
| Preparation | Source image (JPEG blocks) [1, 2] | JPEG score and significance, small, transparent |
| | Pixel art (pixels) [5] | grid, drift, quality, colors |
| | Size (original) [4] | source and analyzed sizes, cap |
| | Grain (grain map) [3] | noise per channel, alpha, floor, local factor |
| | Clean-up (prepared image, split) [6] | automatic strength and its reason, override; noise at mid gray, the two-level noise (away from edges, in pure blacks and whites), pixels changed, mean and largest change |
| Edges | Edges (edge guides over the image read, the kept ones colored by their sharpness σ_b [14], the others gray; legend "Sharp edge" … "Blurred edge") [8, 11, 13, 15, 16] | points, chains, strength, thresholds and their factor, σ₀ [7], flat tiles skipped [10], flags (crowded, fallback), input settings; blur median and p90, range, share of points measured, color scale in px |
| | JPEG grain filter (raised areas) [12] | raised tiles |
| | Texture (busyness map) [21] | busy tiles and their share, largest κ |
| Shapes | Lines and curves (their guides) [19] | kept / found per kind, minimum significance |
| | Thin strokes and spots (their guides) [17, 18] | strokes, points, strokes per MP [25], edge points on stroke flanks, stroke widths, spots and their radii |
| | Pixel-art grid (grid lines; pixel art only) [5] | cell, fit quality |
| Zones | Similar-color zones (zones) [22] | settings, families; the source's colorfulness [29] |
| | Salient zones (salient map: zones by hue family, texture elements light) [27] | zones, texture elements set aside, share, contrast median · max |
| | Smooth areas (smooth map: gradients by slope, flat areas light) [28] | gradients and flat areas, their shares, slope and span median · max |
| Overview | All guides (every script, each toggleable) [23]; under them, one map at a time: similar-color zones, salient zones, smooth areas, texture, JPEG grain filter (the last two not for pixel art); edge sharpness is drawn on the edges of the Edges section instead | retained / all per script |
| Palette | Palette (result) [31] | colors, main colors [32], sources; Color smoothing (the palette's own smoothing of the prepared image) |
| | Smallest shape (result) | minimum area |
| Regions | Repair (result with the repair guides) [35] | strokes and spots repaired |
| | Small regions (result) | Scale, which sets them |
| Tracing | Boundaries (boundary status map; under the experiment `relevance_trace` the real edges show their relevance class: kept, simplified, detail; ALGORITHM §9.5) [33] | share of soft boundaries [32] |
| | Geometry (result with the followed guides, display only) [36] | Geometry, Smoothness; junctions found and followed [34] |
| Finishing | Corners (result with the corners, display only) | sharp / all, mode, radius |
| | Symmetries and repeats (result with them) [37] | symmetries and repeats found and followed |
| | Cut-outs and seams (result) | |

The order of the tabs and of the sections is that of the linear chain (§1;
research/14-linear-chain.md §2, item 1 of its §8): pixel art above Size (it reads the full-size
input), Grain below it (measured on the image at the size analyzed); the smallest shape with the
palette, which removes the shapes under it; Regions before Tracing, with the small regions that
Scale merges before the tracing (Scale is set there, and the tracing reads it too); cut-outs and
seams last, in Finishing: they are the output. The edge points flanking a thin stroke are counted
with the thin strokes, which flag them.

Not shown (intermediate data, not measurements): the clean-up's flat-tile shortcut [6] itself, the
Oklab planes [7], ρ [9], κ_c [13], per-point localizer and variance [15] (their counts are shown),
per-point contrast [16] (shown through relevance), the orientations of the a contrario tests [20],
the pyramids [24] (not computed), the palette's flat-pixel mask [30].

### 9.3 Preparation chain plan

Goal (operator): Preparation shows the image the rest of the pipeline receives, its size can be
reduced on purpose, and every later raster tab is based on that prepared image. Each item: goal ·
files · tests · acceptance check. Deviations are recorded under the item with their reason.

1. **Image size: voluntary reduction.** Expert › Raster › Preparation › Image size offers
   Automatic (default: the current pixel cap) · Full size · 3/4 · 1/2 · 1/3 · 1/4 (ratio of the
   side; area 56 %, 25 %, 11 %, 6 %). A new option `Options.sizeRatio` (`None`: automatic; else the
   side ratio, 0 < r ≤ 1) sets the cap from the image's own size, so that a choice keeps its
   meaning from one image to the next (an absolute `maxPixels` would not); an explicit
   `maxPixels` and the memory safety net (§14.5) still lower it, and the cap never goes below
   `MIN_PIXEL_CAP` (256 × 256: the choices that would are disabled). Pixel art ignores it (its
   cells are already one pixel each). The SVG keeps the original size. Each choice shows one
   plain-word hint ("about 3× faster, fine details may go") derived from a measurement of time,
   ΔE and nodes per ratio, through `safe-run.sh`, on a logo, an illustration, a photo and the reef;
   the figures are in Technical details and below. · `crates/core/src/{options.rs,lib.rs,inspect.rs}`,
   generated TS, `$lib/engine` (`DEFAULT_OPTIONS`, slider budget), `PreprocessingPanel.svelte`,
   `filters.ts`, locales · core tests (cap from the ratio, Full size lifts the default cap, the
   SVG keeps the source size, pixel art unchanged, session key), unit tests of the choices,
   e2e · the default output is bit-identical (benchmark).
   *Done.* `Options.sizeRatio` (`pixel_cap_for` in `options.rs`, mirrored by `analyzedPixels` in
   `slider.ts`); the session key holds the pixels analyzed, so Full size on an image under the cap
   reuses the automatic session. The choices are a radio list in Image size, each with its hint;
   the size analyzed per choice is in Technical details. Measured natively (release build, one
   run through `safe-run.sh`; photos: best of 3), default settings, HQ off; ΔE against the
   source (photos: `score`) or the ground truth (drawings: `eval`, clean variant):

   | Image (size) | Choice | Pixels | Time (ms) | ΔE | p95 | Nodes | Bytes | Salient lost |
   |---|---|---|---|---|---|---|---|---|
   | Photo, butterfly (2000 × 1356) | Automatic = Full | 2.71 MP | 1836 | 2.348 | 6.22 | 148,528 | 3.16 MB | 2/13 |
   | | 3/4 | 1.53 MP | 1102 (×0.60) | 2.415 | 6.72 | 79,897 | 1.67 MB | 4/13 |
   | | 1/2 | 0.68 MP | 570 (×0.31) | 2.568 | 7.63 | 35,722 | 0.73 MB | 6/13 |
   | | 1/3 | 0.30 MP | 303 (×0.17) | 2.676 | 8.38 | 17,555 | 0.36 MB | 8/13 |
   | | 1/4 | 0.17 MP | 223 (×0.12) | 2.722 | 9.41 | 9,602 | 0.20 MB | 8/13 |
   | Photo, pomegranate (3011 × 2004) | Automatic | 4.19 MP | 6644 | 2.983 | 6.67 | 252,094 | 5.52 MB | 7/27 |
   | | Full | 6.03 MP | 9060 | 2.995 | 6.63 | 327,274 | 7.20 MB | 5/27 |
   | | 3/4 | 3.39 MP | 5056 (×0.56 of Full) | 2.937 | 6.28 | 223,841 | 4.86 MB | 8/27 |
   | | 1/2 | 1.51 MP | 2866 (×0.32) | 3.050 | 6.65 | 147,871 | 3.06 MB | 9/27 |
   | | 1/3 | 0.67 MP | 1792 (×0.20) | 3.338 | 7.52 | 95,019 | 1.93 MB | 9/27 |
   | | 1/4 | 0.38 MP | 1304 (×0.14) | 3.615 | 8.71 | 79,314 | 1.57 MB | 11/27 |
   | Reef (960 × 639, benchmark) | Automatic = Full | 0.61 MP | 2013 | 6.780 | 17.21 | 202,411 | 4.01 MB | 19/70 |
   | | 3/4 | 0.35 MP | 1173 (×0.58) | 7.715 | 20.70 | 116,848 | 2.30 MB | 24/70 |
   | | 1/2 | 0.15 MP | 569 (×0.28) | 8.980 | 26.78 | 62,971 | 1.22 MB | 42/70 |
   | | 1/3 | 0.07 MP | 289 (×0.14) | 10.666 | 34.12 | 31,877 | 0.60 MB | 58/70 |
   | Illustration, butterfly (1280², enlarged) | Automatic = Full | 1.64 MP | 1118 | 0.825 | 2.51 | 5,411 | 133 kB | 0/10 |
   | | 3/4 | 0.92 MP | 700 (×0.63) | 0.809 | 2.44 | 4,737 | 109 kB | 0/10 |
   | | 1/2 | 0.41 MP | 507 (×0.45) | 0.821 | 2.47 | 3,793 | 83 kB | 0/10 |
   | | 1/3 | 0.18 MP | 352 (×0.31) | 0.926 | 2.59 | 2,852 | 62 kB | 4/10 |
   | | 1/4 | 0.10 MP | 222 (×0.20) | 1.036 | 3.10 | 2,257 | 48 kB | 4/10 |
   | Logo, NASA (1536 × 1284, enlarged) | Automatic = Full | 1.97 MP | 672 | 0.043 | 0.06 | 1,405 | 31 kB | 0/11 |
   | | 3/4 | 1.11 MP | 490 (×0.73) | 0.075 | 0.30 | 1,436 | 32 kB | 1/11 |
   | | 1/2 | 0.49 MP | 307 (×0.46) | 0.093 | 0.30 | 994 | 25 kB | 1/11 |
   | | 1/3 | 0.22 MP | 209 (×0.31) | 0.200 | 0.39 | 1,059 | 23 kB | 1/11 |
   | | 1/4 | 0.12 MP | 164 (×0.24) | 0.305 | 0.68 | 869 | 19 kB | 1/11 |

   The time does not fall as fast as the pixels: below 1 MP, HQ off no longer drops the costly
   stages, and drawings spend more of their time in the tracing, which follows the outlines. The
   hints are the rounded ranges: 3/4 "about 1.5× faster, little visible loss", 1/2 "about 2–3×
   faster, small details may go", 1/3 "about 3–6× faster, fine details lost", 1/4 "about 4–8×
   faster, main shapes only"; Full size "slower on very large images" (pomegranate: 9.1 s against
   6.6 s automatic). The benchmark's own drawings are too small to reduce (the butterfly is
   256 × 256, the logo 384 × 321): they were enlarged for this measurement.
2. **Preparation shows the result of the chain.** With no section open, the Preparation preview is
   the prepared image (after size reduction, the pixel-art grid when active, and the clean-up), not
   the original; the Image size section shows the image as analyzed (reduced, before the clean-up).
   The other sections keep their own view. · `App.svelte`, `filters.ts`, `inspect.rs` (a layer of
   the analyzed image), locales · e2e: the base image of the tab is the prepared one · output
   unchanged.
3. **Later raster tabs read the Preparation output.** The edge detection (and the base shapes,
   thin strokes and spots that come from its edges) reads the cleaned image. Engine change with a
   precision risk (the clean-up may move sub-pixel edges or lose faint ones; the noise model of the
   thresholds and position variances was measured on the uncleaned image). Behind
   `--experiment edges_on_cleaned=true` first (the cleaned image computed once and shared with the
   palette); measured on the full benchmark (`eval testdata --baseline testdata/baseline.json
   --jobs 1`, through `safe-run.sh`) and the `edges` / `detect` reports on synthetic ground truth
   (a `--cleaned` switch reads the scenes through the same clean-up): ΔE mean and p95, nodes,
   bytes, SVG/PNG ratio, triage metrics and time, by family. **Adopted as default only** if mean ΔE
   is not worse by more than 0.25 and localization does not meaningfully worsen; then the baseline
   (and the goldens if they change) are updated in a dedicated commit with the deltas. Otherwise it
   stays off, the interface says which image each script reads, and the numbers go to the operator.
   The later tabs' preview, with no section open, is the prepared image. · `crates/core/src/{options.rs,lib.rs}`,
   `crates/cli/src/{edgebench.rs,detectbench.rs,main.rs}`, `docs/ALGORITHM.md`, app, locales ·
   core test (the edges read the cleaned image under the flag) · as stated.
   *Measured; not adopted: it stays off, for the operator's decision.* Under the variant the
   clean-up is computed once and shared with the palette (`RasterStages.cleaned`); the edges, the
   base shapes, the thin strokes and the spots read it, with the noise model of the image before
   it. Benchmark (687 cases, `--jobs 1`, against `testdata/baseline.json`; the default output was
   checked identical to the baseline on the 531 cases of a run cut by a crash):

   | Set | cases | mean ΔE | p95 | nodes | bytes | SVG/PNG | salient ΔE | salient lost | seams |
   |---|---|---|---|---|---|---|---|---|---|
   | all | 687 | 1.5895 → 1.5889 (−0.0006) | −0.009 | −0.01 % | +0.16 % | 1.081 → 1.082 | 0.000 | −0.03 pt | −0.2 % |
   | emblems | 36 | 2.1370 → 2.1426 (+0.0056) | +0.017 | +0.26 % | +0.30 % | 1.125 → 1.129 | +0.005 | −0.27 pt | −0.5 % |
   | flags | 60 | 0.3640 → 0.3641 | 0.000 | −0.66 % | −0.86 % | 0.304 → 0.302 | −0.002 | 0 | −90 % (of very few) |
   | icons | 66 | 0.8656 → 0.8657 | −0.004 | −0.53 % | −0.85 % | 0.312 → 0.311 | 0.000 | 0 | +33 % (of very few) |
   | illustrations | 108 | 0.4881 → 0.4868 (−0.0014) | −0.002 | −0.66 % | +0.02 % | 0.450 → 0.451 | −0.001 | +0.14 pt | −0.1 % |
   | lettering | 36 | 0.6743 → 0.6730 (−0.0013) | −0.014 | +0.01 % | −0.03 % | 0.664 → 0.663 | −0.020 | −0.15 pt | −13 % |
   | logos | 90 | 0.5120 → 0.5093 (−0.0027) | −0.050 | −0.75 % | −0.33 % | 0.314 → 0.311 | −0.005 | 0 | −9.7 % |
   | photos | 156 | 4.5276 → 4.5259 (−0.0017) | −0.009 | −0.01 % | +0.16 % | 3.152 → 3.159 | +0.001 | −0.02 pt | −0.2 % |
   | pictograms | 30 | 0.3449 → 0.3447 | 0.000 | +1.02 % | +0.65 % | 0.132 → 0.132 | +0.004 | 0 | 0 |
   | signatures, drawings, synthetic, pixel art | 105 | within ±0.016 | ≤ +0.075 | ≤ ±0.22 % | ≤ ±0.2 % | = | ≤ +0.31 | ≤ 0 | ≤ 0 |

   By variant the mean ΔE moves by −0.0015 to +0.0003; 579 cases change, the worst by +0.207
   (great seal @half), the best by −0.103 (IBM @half). Time, against the same day's default run on
   the 531 common cases: −0.2 % overall (photos −1.9 %: one clean-up instead of two; drawings
   +0.3 to +3.7 %: the planes of the cleaned image are computed in addition; a +2.5 s outlier was
   a machine stall, 121 ms on rerun).

   The benchmark does not see it, but the localization on synthetic ground truth worsens on sharp
   and slightly blurred images (`edges` / `edges --cleaned`):

   | Condition | RMS px | predicted | σ_b | false/MP |
   |---|---|---|---|---|
   | sharp | 0.0057 → **0.0442** | 0.0080 → 0.0082 | 0.04 → 0.11 | 0 → 0 |
   | sharp, 40 dB | 0.0092 → **0.0449** | 0.0104 → 0.0107 | 0.05 → 0.11 | 0 → 0 |
   | sharp, 20 dB | 0.0617 → 0.0575 | 0.0614 → 0.0496 | 0.08 → 0.14 | 50.9 → 0 |
   | blur 0.5 | 0.0056 → **0.0337** | 0.0086 → 0.0088 | 0.50 → 0.44 | 0 → 0 |
   | blur 1 | 0.0070 → **0.0398** | 0.0133 → 0.0137 | 1.00 → 0.93 | 0 → 0 |
   | blur 2 | 0.0220 → **0.0673** | 0.0465 → 0.0416 | 2.01 → 1.87 | 0 → 1.3 |
   | JPEG q90 | 0.0454 → 0.0614 | 0.1133 → 0.1127 | 0.14 → 0.17 | 3.8 → 0 |
   | JPEG q50 | 0.1209 → 0.1174 | 0.1244 → 0.1147 | 0.56 → 0.54 | 366 → **5** |
   | JPEG q30, blur 1 | 0.1819 → 0.1548 | 0.1430 → 0.1272 | 1.19 → 1.10 | 876 → **32** |

   On clean edges the error grows 5–8× and exceeds the predicted variance about fivefold, so the
   tracing would trust the points too much (the variances come from the noise model of the image
   before the clean-up). The bilateral filter bends the edge profile, the localizers and the blur
   estimate are calibrated for Gaussian-blurred steps. On JPEG it helps: the compression false
   points almost vanish. Edge-free images: white noise at 10 codes 55 → 0 points/MP, but upscaled
   noise 38 → 336 and texture 109 → 345; thin strokes lose recall at 0.75 px (88.6 → 82.2 %) and
   2.5 px, and wide strokes give false ones (4 px: 15 → 171). The raster detectors (`detect` /
   `detect --cleaned`) fail on sharp scenes: segments 113/113 → **44/113**, circles 12/12 →
   **0/12**, ellipses 12/12 → **0/12** (sharp, 30 dB: 100/113, 0/12, 1/12); their a contrario
   tests read gradient orientations that the filter flattens. From blur 1 and on JPEG they hold
   (JPEG q30 + blur 1: segments 107 → 112, circle centers 0.122 → 0.049 px), spots without
   structure 0.36 → 1.43 per MP. The traced shapes (targets G) stay at 99.5–100 % because the
   tracing recovers them from the boundaries.

   Decision for the operator: not adopted (localization and the raster detectors regress on
   sharp drawings), kept as `--experiment edges_on_cleaned`; the edges keep reading the image
   before the clean-up. The interface says so: each section of Edges, Shapes and Zones names the
   image it reads ("Reads the image before the clean-up, at the size analyzed" or "the prepared
   image"), and the Clean-up and Edges descriptions say why. Possible follow-up, not done: read
   the cleaned image only on JPEG inputs, where it removes the compression false edges, with
   localization tables calibrated on cleaned profiles.

   **Superseded by research 14 (the linear chain, adopted).** The clean-up's strength is now
   decided from the image (0 for sharp drawings and pixel art, 0.7 for JPEG or grainy images, moved
   by Detail in bands), so sharp drawings are never cleaned and the regressions above do not
   reach them; the cleaned images have their own localization tables. Every stage after the
   clean-up reads the prepared image; `detection.edges.input.image` and `edges_on_cleaned` are
   removed; the Edges input keeps its blur only. Measurements: research 14 §8.1.
4. **JPEG noise tolerance first in Edges.** The "JPEG grain filter" section becomes the first
   section of the Edges tab, renamed "JPEG noise tolerance" (FR « Tolérance au bruit JPEG »), help:
   "On a JPEG, makes edges harder to detect in areas of compression noise." (FR « Sur un JPEG, rend
   plus difficile la détection de contours dans les zones de bruit de compression. »). Its
   relevance once edges read the cleaned image (double filtering?) is measured with and without it
   on the JPEG variants; keep, retune or remove is proposed to the operator, nothing removed
   without approval. · `filters.ts`, `DetectionPanel.svelte`, locales · unit test of the order,
   e2e · output unchanged.
   *Done; measured, kept for the operator's decision.* Benchmark with the tolerance off
   (`detection.edges.localThresholds: false`) on the JPEG variants and the clean variant (the
   photos are JPEG sources), 345 cases; the 254 cases of the JPEG variants and the photos:

   | Edges read | mean ΔE | p95 | nodes | bytes | SVG/PNG | time |
   |---|---|---|---|---|---|---|
   | the image before the clean-up (today) | 1.7516 → 1.7453 (−0.0063) | −0.032 | +3.65 % | +3.75 % | 1.299 → 1.344 | +25 % |
   | the cleaned image (variant) | 1.7511 → 1.7463 (−0.0048) | −0.029 | +3.19 % | +3.37 % | 1.300 → 1.340 | +26 % |

   (Photos alone, today's reading: ΔE −0.019, nodes +3.7 %, time +27 %; jpeg35: nodes +5.6 %,
   time +41 %. Non-JPEG cases do not change.) The tolerance does what its name says: it keeps
   compression noise from making edges, hence lighter and faster results, at a cost in fidelity
   of 0.005–0.019 ΔE, a twentieth of a just-noticeable difference. It is not redundant with the
   clean-up: with the edges on the cleaned image it acts almost as much. Proposal: **keep it**, on
   by default; a retune (a lower raise in the tiles) would trade some of the size for the small
   fidelity gain, not worth it for now. Nothing removed.
5. **Verification.** `scripts/check.sh` passes; golden native = WASM; e2e updated (size choices,
   Preparation base image, JPEG section first in Edges); screenshots in
   `/mnt/data/dev-out/vectorizer/screens/preparation/` (`SCREENSHOTS_DIR`); benchmark
   bit-identical for items 1, 2 and 4 (only item 3, if adopted, changes the output).
   *Done.* The steps of `scripts/check.sh` were run one by one (its benchmark at `--jobs 1`, one
   category at a time: the workstation crashed twice during long runs): format, clippy, constants,
   Rust tests, TS types up to date, the benchmark **identical on all 687 cases** (every field of
   `testdata/baseline.json` but the times), WASM build, golden test (6 SVGs identical native and
   WASM), app check, lint, unit tests (45), build, e2e (Chromium and Firefox, 16 tests, among them
   `preparation.spec.ts`: the prepared image under the closed sections, the size choices and their
   disabling, the reduction kept at the full size, the JPEG section first in Edges, the image each
   section reads). Screenshots: `/mnt/data/dev-out/vectorizer/screens/preparation/`
   (`preparation-*`, and the tour `ui-*`). The reef photo opens by a drop event in the e2e test:
   Firefox does not receive a file chosen through a detached input under Playwright.
