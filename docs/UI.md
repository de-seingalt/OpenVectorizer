# User interface — design note

How the interface follows the pipeline. The engine stages (A to J) are described in
[ALGORITHM.md](ALGORITHM.md); the settings in `crates/core/src/options.rs`.

## 1. Principle

The pipeline works in three steps, and the interface shows the same three:

| Step | What it does | Engine stages |
|---|---|---|
| **1. Pre-processing** | The treatments applied to the raster before it is traced, each a *filter*: input classification (JPEG, pixel art, small, transparent), noise model, clean-up (bilateral denoise), edge detection, local thresholds, thin strokes and spots, base shapes (stage D detectors and guide arena), busyness, similar-color zones | A, B, C, D, clean-up (§4–§7, §12.2) |
| **2. Tracing** | Sub-pixel edges, raster primitives, palette and posterization, association of the boundaries with the edges, first vector tracing with its geometry | C, D, E, F, F″, G, H, I (§5–§11) |
| **3. Refinement** | Fine filters: corners (sharp or rounded, radius), small details blended into larger areas (topology repair, small-region merging, minimum area), seams | F′, corner decisions of G, §3.5, §8.2, §8.3 |

By default everything is automatic and the user sees a single, simple panel. Advanced users open one
tab per step: its detailed settings, a view to check what the step produced, and the manual choice of
which traces and guides of that step to keep or drop. The tabs read **Simple**, **Pre-processing**,
then (later) **Tracing** and **Refinement**.

**Automatic by default, every setting overridable.** The engine always chooses every setting itself;
each one can be set by hand, and a setting changed by hand shows a small "Auto" reset control
(`AutoReset.svelte`) that brings it back to the automatic value it displays. While a setting is on
automatic, the same place shows "Auto: value", the value the engine resolved. In the options, a
setting with an automatic choice is `null` (`Option<T>` in Rust) when automatic: `denoise`,
`preprocessing.jpeg`, `preprocessing.noiseScale`, `preprocessing.edgeThreshold`; the inspection report
(`AnalysisReport`) returns the values the engine resolved (`cleanup.strength`, `jpeg`, `noise.scale`,
`edges.manualFactor`). The other settings are plain values
whose automatic value is the engine's default (`DEFAULT_OPTIONS`, mirroring `Options::default()`);
switches that are on by default (a filter of step 1) count as manual when turned off. Every default
is automatic, and the automatic defaults reproduce the engine's output bit for bit.

## 2. Simple tab

Automatic processing, a few intuitive choices, each a single control with its reset to automatic:

- **Quality / speed** (`quality`).
- **Detail** (`detail`): fewer or more colors and shapes.
- **Colors** (`maxColors`): automatic, or a maximum number; the palette editor.
- **Corners** (`corners.mode`, `sharpCount`, `radius`): automatic, all sharp, all rounded; corner editing.

The clean-up moved to the Pre-processing tab (§3.1); the image type was removed (it changed no output, docs/research/07). Geometry, Scale, the guides
and the other fine settings wait in the collapsed "Advanced" group until the Tracing and Refinement
tabs exist (§4); the Simple tab then keeps only the controls above and the export.

## 3. Step tabs

### 3.1 Step 1 — Pre-processing (delivered)

Purpose: prepare the raster for the tracing, and let the user check and tune each treatment. Each
treatment is a **filter**: the tab lists them in pipeline order, each with a switch (optional
filters) or a badge saying why it cannot be turned off (required filters) or that it only measures
(inspection filters), a one-line result in its header, and, once selected, its description, its own
results, its own settings and its view. A dot marks a filter whose settings were changed by hand;
"Reset to automatic" puts the filter back. A compact summary sits on top (sizes, reduction to the
pixel cap, time of step 1, engine memory) and the stage timings at the bottom.

| Filter | Role | Settings (automatic first) | Results shown | View |
|---|---|---|---|---|
| Input classification | required: every later filter reads the input class | `preprocessing.jpeg`: auto / yes / no; `pixelArt`: look for a grid (off: never pixel art) | badges JPEG, pixel art (cell), small, transparent; JPEG ratio and significance against their thresholds; σ₀; what the image is made of (main colors, soft boundaries, thin strokes per MP: information only) | map: JPEG blocks (source image) |
| Noise model | required: every threshold is in units of noise | `noiseScale`: auto (×1) or ×¼…×4 | per channel mean and range, alpha, floor, local factor of the 64 px tiles | map: local noise |
| Clean-up | optional (off: strength 0) | `denoise`: auto (30 %) or 0…100 % | pixels changed, mean and largest change | raster with the filter applied, before/after split; alternative: what it removed (×8) |
| Edge detection | required: shapes, boundary status and repair read the edges | `edgeThreshold`: auto (×1, the calibrated factor) or ×¼…×4 | points / candidates, chains, strength, blur, threshold factor, stroke flanks · crowded · fallback | edge points by strength; alternatives: blur, boundary status |
| Local thresholds | optional, JPEG only (inactive otherwise) | `localThresholds` | raised tiles, threshold factor | map: raised tiles |
| Thin strokes and spots | optional | `strokes` (ridges and blobs) | strokes, their points, spots | ridge points and spot outlines |
| Base shapes | optional | `shapes.enabled`, `shapes.minSignificance` (0…50), `shapes.kinds` (segment, arc, circle, ellipse, junction) | per kind: kept / found · followed; the selected shape (kind, status, significance, size) | vectors over the dimmed image |
| Busyness | inspection: the tracing does not read it | — | busy tiles, largest κ | map: κ per tile |
| Similar-color zones | inspection: changes no result | hue tolerance, gray chroma, smallest zone (not engine options) | zone count; legend of the hue families (share, zones) | map: zones painted by family |

**Choice of view per filter.** What helps tune a filter depends on what it outputs:

- filters that output **vector data** draw it over the image, which is dimmed so the vectors read: the
  base shapes are SVG paths, each clickable to inspect it, colored by kind; solid and thick when the
  last tracing followed it, solid when kept as a guide, dashed gray when the settings dropped it. An
  eye per kind hides that kind from the overlay without changing the result.
- filters that output **a modified raster** (the clean-up) show it against the original with the
  before/after split, so the change is judged where it happens; the difference map is the
  alternative for subtle changes.
- filters that **measure** something per pixel or per tile (noise, JPEG blocks, raised thresholds,
  busyness, edge points, zones) show it as a map over the image, with its legend, unit and cost. Edge
  points stay a map (one byte per pixel): there are up to millions of them.
- the input classification changes no pixel: the original (and the JPEG block map,
  which is what the JPEG detection reads).

**What a disabled or overridden filter does to the pipeline** (the vectorization runs again; the
worker *renews* its session, keeping the stages a change does not reach, `Session::renew`):

- JPEG forced on or off: noise floor (2 or 0.5 levels), local thresholds, compression echoes dropped
  from the edges, localization tables. Pixel art off: thin strokes and the repair of stage F′ run.
- Noise factor: every noise level and floor of the model is multiplied, so every threshold expressed
  in units of noise moves with it. Edge threshold factor: multiplies the calibrated factor of the
  thresholds (M2). Both rebuild the analysis from stage A.
- Clean-up off: the palette and the coverage are measured on the original (the analysis and edges are
  kept).
- Local thresholds off: the global threshold factor applies everywhere (edges and later run again).
- Thin strokes and spots off: no ridge detection, no blob detection; the repair still merges blend
  bands but reconnects no stroke and restores no dot, and the small-region merge no longer protects
  them.
- Base shapes off: stage D runs only the blob detector (when the previous filter is on) and no
  junction is placed: the tracing follows only the patterns it finds on the boundaries. A kind off, or
  a minimum significance, drops shapes from the guide arena before the repair and the tracing (the
  analysis, edges and detections are kept; junctions have no NFA and ignore the minimum). On simple
  logos the tracing's own region shapes often find the same circles and lines, so the output may not
  change.

**How base shapes relate to later steps.** They are the guides of the tracing (step 2): segments,
arcs, circles and ellipses that a boundary snaps to when they fit (§7.3), which keeps the result
faithful to the source while drawing clean geometry; junctions anchor the meeting points; blobs feed the repair of step 3 (dots restored). The guides list of step 2 will show
the same shapes with their status per tracing.

**Similar-color zones** (`crates/core/src/zones.rs`, inspection only). Each pixel's hue and chroma in
Oklab's a/b plane, lightness left out; pixels under the gray chroma are one neutral family. Hues are
grouped by leader clustering of their histogram (most frequent first; a hue joins the nearest family
within the tolerance, else starts one); zones are the 4-connected components of one family; zones
under the smallest area join the neighbor they share the longest border with. Measured on the cleaned
image. Later uses (not wired): a prior for the palette (merging shades of one hue family into one
color with a gradient instead of bands), a test for posterization edges (a boundary inside one zone
is shading, not a drawn edge, §9.3), and a guide for the Tracing tab's "flat colors" mode.

Inspections are computed only while the tab is open, on demand, from the analysis the worker already
holds (`Analysis.report()`, `layer(kind)`, `shapes()`, `zones(settings)`, `block_layer()` in
`crates/wasm`): normal vectorization is not slowed down and its output is unchanged. A map is one byte
per cell (four for RGBA), copied out of the WASM memory and freed at once.

### 3.2 Step 2 — Tracing

Settings, moved from the Simple tab's Advanced group: Geometry (`geometry`), Scale as a geometric
tolerance (`scale`), cut-out shapes (`stacking`). Detail and Colors stay in the Simple tab, with the
palette editor here as well.

Views: edge chains; the palette and the label map (posterization) over the image; the boundaries by
status (real or posterization edge, a view of the edge detection filter of step 1 today); the guides.

Manual choices: the guides of the tracing, by kind — lines, arcs, circles, ellipses, symmetries,
repetitions, alignments (`line`, `arc`, `circle`, `ellipse`, `symmetry`, `repeat`, `align`) and the
primitives measured on the raster (`segment`, `junction`): turn a followed guide off
(`disabledGuides`) or force a candidate (`forcedGuides`), with a filter by kind and by status
(followed, forced, off, candidate). This is the "Show guides" tool of today, filtered to these kinds.

### 3.3 Step 3 — Refinement

Corners and junctions between color regions are where vectorizers usually deform shapes and lose
detail; they will get a dedicated design. Corners only exist once there is a vector tracing: the
raster corner detector of stage D was removed (ALGORITHM.md §6.2).

Settings: the fine corner settings (`sharpCount`, `radius`, per-corner edits, minimum corner angle
`smoothness`; the corner mode stays in the Simple tab), Scale as the size under which small regions merge with their neighbor
(`scale`, §3.5), minimum area (`minAreaPx`), seam filling (`fillGaps`).

Views: corners (sharp, rounded, edited); the regions created or merged by the repair (strokes
reconnected, spots restored, blend bands merged); the small regions merged by Scale.

Manual choices: per-corner edits (`corners.edits`: sharp or rounded, radius; by group); the repair
guides (`stroke`, `blob`): turn one off to undo its overlay (§8.2); later, keep a single small region
from being merged.

## 4. Order of delivery

1. **Step 1 — Pre-processing tab**: the filters, their results, settings, switches and views; image
   type on automatic; the Simple tab with its reset-to-automatic controls.
2. **Step 2 — Tracing tab**: its settings moved, the guide list filtered by kind, the posterization
   and edge-chain views.
3. **Step 3 — Refinement tab**: corner and repair tools moved, the repair and merge views.
4. **Simple tab, final**: once every setting has a home in a step tab, the "Advanced" group of the
   Simple tab goes.
5. Step 1, later: paint areas where the clean-up is stronger, weaker or off.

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
   default, Tracing/Refinement content is described in §3.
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
   cards moved out.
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
   than 10 %.*
5. **Pixel art**: grid (automatic, robust to fake pixel art; manual square + "Snap grid from
   selection"), one pixel per cell, color merging, shapes on the grid, Rounding 0–100 %, other
   stages skipped and their settings disabled in the UI; synthetic tests; new baseline in its own
   commit. · `crates/core/src/pixel`, `synth/pixel.rs`, `lib.rs`, wasm, Pre-processing card,
   Viewer grid tool · `pixel/tests.rs`; e2e: square + snap draws a grid on a generated image ·
   only pixel-art cases change. *Engine done: `9852054`, baseline `506c787` (18 cases changed,
   497 bit-identical). UI pending.*
6. **Remove raster corner detection** (detector, Förstner, guide kind, options/UI/strings, their
   calibration tables), the tracer's own corners untouched; baseline in its own commit. ·
   `detect/`, `calib/`, `guide.rs`, app · detect tests, old settings with corner edits load ·
   *Done: `707e157`, baseline `252a096` (108 cases changed: mean ΔE 0.8044 → 0.8045, p95 2.594 →
   2.598, nodes +0.01 %).*
7. **Junctions and the followed status** not shown in Pre-processing or Guide detection (still
   computed); noted for the Tracing tab with the dedicated design of corners and junctions. ·
   panels, `inspect.rs`, `docs/UI.md` · e2e: no junction kind in Guide detection.
8. **Docs**: `docs/UI.md` (structure, filters/scripts, previews, relevance and detail triage),
   `docs/ALGORITHM.md` (presets removed, pixel art, corners removed, future work), README,
   CLAUDE.md.
9. **Verification**: `scripts/check.sh` on the committed tree; e2e extended; screenshots
   `round3-*.png`.
