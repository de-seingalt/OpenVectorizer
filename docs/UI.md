# User interface — design note

How the interface follows the pipeline. The engine stages (A to J) are described in
[ALGORITHM.md](ALGORITHM.md); the settings in `crates/core/src/options.rs`.

## 1. Principle

The pipeline works in three steps, and the interface shows the same three:

| Step | What it does | Engine stages |
|---|---|---|
| **1. Pre-processing** | The treatments applied to the raster before it is traced, each a *filter*: image type, input classification (JPEG, pixel art, small, transparent), noise model, clean-up (bilateral denoise), edge detection, local thresholds, thin strokes and spots, base shapes (stage D detectors and guide arena), busyness, similar-color zones | A, B, C, D, clean-up (§4–§7, §12.2) |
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
setting with an automatic choice is `null` (`Option<T>` in Rust) when automatic: `preset`, `denoise`,
`preprocessing.jpeg`, `preprocessing.noiseScale`, `preprocessing.edgeThreshold`; the inspection report
(`AnalysisReport`) returns the values the engine resolved (`preset` with its confidence,
`cleanup.strength`, `jpeg`, `noise.scale`, `edges.manualFactor`). The other settings are plain values
whose automatic value is the engine's default (`DEFAULT_OPTIONS`, mirroring `Options::default()`);
switches that are on by default (a filter of step 1) count as manual when turned off. Every default
is automatic, and the automatic defaults reproduce the engine's output bit for bit.

## 2. Simple tab

Automatic processing, a few intuitive choices, each a single control with its reset to automatic:

- **Quality / speed** (`quality`).
- **Detail** (`detail`): fewer or more colors and shapes.
- **Colors** (`maxColors`): automatic, or a maximum number; the palette editor.
- **Corners** (`corners.mode`, `sharpCount`, `radius`): automatic, all sharp, all rounded; corner editing.

The image type and the clean-up moved to the Pre-processing tab (§3.1). Geometry, Scale, the guides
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
| Image type | required: every image has a type | `preset`: auto, Logo, Illustration, Photo | type chosen, confidence, main colors, soft boundaries, thin strokes per MP | original |
| Input classification | required: every later filter reads the input class | `preprocessing.jpeg`: auto / yes / no; `pixelArt`: look for a grid (off: never pixel art) | badges JPEG, pixel art (cell), small, transparent; JPEG ratio and significance against their thresholds; σ₀ | map: JPEG blocks (source image) |
| Noise model | required: every threshold is in units of noise | `noiseScale`: auto (×1) or ×¼…×4 | per channel mean and range, alpha, floor, local factor of the 64 px tiles | map: local noise |
| Clean-up | optional (off: strength 0) | `denoise`: auto (30 %) or 0…100 % | pixels changed, mean and largest change | raster with the filter applied, before/after split; alternative: what it removed (×8) |
| Edge detection | required: shapes, boundary status and repair read the edges | `edgeThreshold`: auto (×1, the calibrated factor) or ×¼…×4 | points / candidates, chains, strength, blur, threshold factor, stroke flanks · crowded · fallback | edge points by strength; alternatives: blur, boundary status |
| Local thresholds | optional, JPEG only (inactive otherwise) | `localThresholds` | raised tiles, threshold factor | map: raised tiles |
| Thin strokes and spots | optional | `strokes` (ridges and blobs) | strokes, their points, spots | ridge points and spot outlines |
| Base shapes | optional | `shapes.enabled`, `shapes.minSignificance` (0…50), `shapes.kinds` (segment, corner, arc, circle, ellipse, junction) | per kind: kept / found · followed; the selected shape (kind, status, significance, size) | vectors over the dimmed image |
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
- the image type and the input classification change no pixel: the original (and the JPEG block map,
  which is what the JPEG detection reads).

**What a disabled or overridden filter does to the pipeline** (the vectorization runs again; the
worker *renews* its session, keeping the stages a change does not reach, `Session::renew`):

- Image type: no effect on the output today (every preset is traced alike since P8, ALGORITHM.md
  §16); it is reported and saved. Auto chooses from the main colors, the share of soft boundaries and
  the thin strokes per megapixel (`crates/core/src/preset.rs`); `openvectorizer presets` measures it
  on the benchmark, where each folder has an intended type (85.6 % of the 515 cases, 88.9 % of the
  clean ones; the main confusion is flat emoji taken for logos). The benchmark itself runs with the
  preset on automatic, which changes nothing in its output.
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
faithful to the source while drawing clean geometry; corners and junctions anchor the corners and the
meeting points; blobs feed the repair of step 3 (dots restored). The guides list of step 2 will show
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
primitives measured on the raster (`segment`, `corner`, `junction`): turn a followed guide off
(`disabledGuides`) or force a candidate (`forcedGuides`), with a filter by kind and by status
(followed, forced, off, candidate). This is the "Show guides" tool of today, filtered to these kinds.

### 3.3 Step 3 — Refinement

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
