# User interface — design note

How the interface follows the pipeline. The engine stages (A to J) are described in
[ALGORITHM.md](ALGORITHM.md); the settings in `crates/core/src/options.rs`.

## 1. Principle

The pipeline works in three steps, and the interface shows the same three:

| Step | What it does | Engine stages |
|---|---|---|
| **1. Analysis** | Raster analysis and processing: input classification (JPEG, pixel art, small, transparent), noise model, detection scale, local thresholds, busyness, clean-up (bilateral denoise) | A, B, the analysis part of C, clean-up (§4, §5.4, §12.2) |
| **2. Tracing** | Sub-pixel edges, raster primitives, palette and posterization, association of the boundaries with the edges, first vector tracing with its geometry | C, D, E, F, F″, G, H, I (§5–§11) |
| **3. Refinement** | Fine filters: corners (sharp or rounded, radius), small details blended into larger areas (topology repair, small-region merging, minimum area), seams | F′, corner decisions of G, §3.5, §8.2, §8.3 |

By default everything is automatic and the user sees a single, simple panel. Advanced users open one
tab per step: its detailed settings, a view to check what the step produced, and the manual choice of
which traces and guides of that step to keep or drop.

## 2. Default view (Settings tab)

Automatic processing, a few intuitive choices, each a single control:

- **Image type** (`preset`): Logo, Illustration, Photo.
- **Detail** (`detail`): fewer or more colors and shapes.
- **Colors** (`maxColors`): automatic, or a maximum number.
- **Corners** (`corners.mode`): automatic, all sharp, all rounded.
- **Quality / speed** (`quality`).

Today the Settings tab still carries every setting (clean-up, geometry, scale, palette editor, corner
and guide editing, the "Advanced" group). Each moves to its step tab as that tab is delivered (§4);
the default view keeps only the five controls above and the export.

## 3. Step tabs

### 3.1 Step 1 — Analysis (delivered)

Purpose: check that the raster analysis is right and see how strong its algorithms are. Nothing in
this tab changes the result.

**Summary** (`AnalysisReport`, `Session::analysis_report`):

- Input: source size and analyzed size (reduced to the pixel cap of the quality mode, §12.5); badges
  JPEG, pixel art (grid cell), small image, transparency; the JPEG block ratio and its significance
  against their thresholds (§4.1); detection scale σ₀.
- Noise model (§4.3): per channel, the mean noise over the image (local factor included) and the range
  of the noise level function; alpha noise; the floor (0.5 or 2 levels); the local factor of the 64 px
  tiles (median, min–max).
- Edges (§5.4–§5.7): points kept / candidates, chains, strength E (median, p90), blur σ_b (median, p90),
  global threshold factor (M2), tiles with raised thresholds (P7), stroke flanks / crowded / fallback
  points, thin strokes and blobs.
- Clean-up: the setting used, share of pixels changed, mean and largest change.
- Busyness (§12.2): busy tiles, largest κ, and whether the tracing reads it (an engine variant, off by
  default).
- Timings of the stages of step 1 with their parts, the total up to the regions, and the engine's
  memory.

**Layers**, drawn over the image in the existing viewer (same zoom and pan; compare split, original
only or layer only; opacity; optional dimming of the image under the layer):

| Layer | Grid | Shows |
|---|---|---|
| Original | — | the image as given |
| Cleaned image | pixel, RGBA | output of the clean-up |
| Removed by the clean-up | pixel, RGBA | original − cleaned, ×8 around mid gray |
| Noise | pixel, heat | local noise (levels): level function × tile factor, floor included |
| JPEG blocks | 8 px block, heat | steps across each block's boundaries over steps inside (source image) |
| Busyness | 32 px tile, heat | κ_loc; clear where not busy |
| Local thresholds | 32 px tile, heat (log) | threshold factor where above the global one |
| Edge points | pixel, heat (log) | sub-pixel edge points by strength |
| Edge blur | pixel, heat | edge points by blur σ_b |
| Edge status | pixel, classes | boundary points on a real edge or a posterization edge (§9.3) |
| Thin strokes and spots | pixel, classes | ridge center points, blob outlines |

Each layer has a short explanation, a legend with its scale and unit, and its cost. Layers are only
computed while the tab is open, on demand, from the analysis the worker already holds
(`Analysis.report()`, `Analysis.layer(kind)`, `block_layer()` in `crates/wasm`): normal vectorization is
not slowed down and its output is unchanged. A layer is one byte per cell (four for RGBA), copied out
of the WASM memory and freed at once; the noise map is computed in two passes rather than kept, so
opening the tab does not grow the WASM memory.

**Manual choices (later)**: force the input class (JPEG on or off, pixel art on or off), and paint areas
where the clean-up is stronger, weaker or off. Neither exists in the engine yet.

### 3.2 Step 2 — Tracing

Settings, moved from the Settings tab: Detail (`detail`), Colors (`maxColors`, `paletteEdit`: the
palette editor), Geometry (`geometry`), Scale as a geometric tolerance (`scale`), cut-out shapes
(`stacking`).

Views: edge chains; the palette and the label map (posterization) over the image; the boundaries by
status (real or posterization edge, already a step 1 layer, moved here); the guides.

Manual choices: the guides of the tracing, by kind — lines, arcs, circles, ellipses, symmetries,
repetitions, alignments (`line`, `arc`, `circle`, `ellipse`, `symmetry`, `repeat`, `align`) and the
primitives measured on the raster (`segment`, `corner`, `junction`): turn a followed guide off
(`disabledGuides`) or force a candidate (`forcedGuides`), with a filter by kind and by status
(followed, forced, off, candidate). This is the "Show guides" tool of today, filtered to these kinds.

### 3.3 Step 3 — Refinement

Settings, moved from the Settings tab: corners (`corners.mode`, `sharpCount`, `radius`, minimum
corner angle `smoothness`), Scale as the size under which small regions merge with their neighbor
(`scale`, §3.5), minimum area (`minAreaPx`), seam filling (`fillGaps`).

Views: corners (sharp, rounded, edited); the regions created or merged by the repair (strokes
reconnected, spots restored, blend bands merged); the small regions merged by Scale.

Manual choices: per-corner edits (`corners.edits`: sharp or rounded, radius; by group); the repair
guides (`stroke`, `blob`): turn one off to undo its overlay (§8.2); later, keep a single small region
from being merged.

## 4. Order of delivery

1. **Step 1 — Analysis tab** (this change): summary and layers, read-only.
2. **Step 2 — Tracing tab**: its settings moved, the guide list filtered by kind, the posterization
   and edge-chain views.
3. **Step 3 — Refinement tab**: corner and repair tools moved, the repair and merge views.
4. **Simple default view**: once every setting has a home in a step tab, the Settings tab is reduced
   to the five controls of §2.
5. Manual choices of step 1, when the engine accepts them.

## 5. Conventions

- One tab per step, in pipeline order, after the Settings tab; on a narrow screen the panels go under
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
