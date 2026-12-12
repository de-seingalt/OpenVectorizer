# 11 — Detail triage: diagnosis of today's default and plan

Phase B1 of the detail triage. The triage metrics of [10-perception.md](10-perception.md) §4
(docs/ALGORITHM.md §20.4) measured on today's default (Detail 60 %, anchor A6′) over the benchmark
and the new cases, the defects located on the triage maps and error heatmaps, their causes in the
pipeline with numbers, then the design and ordered plan of phases B2–B6. **Nothing in the engine
changed in B1**: the 651 existing cases are bit-identical to the baseline (ΔE, p95, PSNR, paths,
nodes, bytes).

## 1. Corpus and method

- **Benchmark**: the 651 cases of the baseline plus 36 new ones (687): three synthetic scenes with
  exact truth (`testdata/synthetic/08-water-gradient-spots.svg`: a shallow linear ramp, four disjoint
  yellow spots of one hue of radius 2 to 8, orange, red and magenta spots; `09-radial-gradient-spots`:
  a steeper radial ramp with spots of radius 1.5 to 7 in five hues; `10-sky-shared-hue`: a
  three-stop sky over a dark ground with six red spots of one hue on both) and three photographs
  (`colorful-underwater-landscape-of-a-coral-reef`: reef, small vivid fish, water gradient;
  `coral-reef-underwarer-photo`: a large smooth water gradient with small fish;
  `hot-air-balloon-in-blue-sky-unsplash`: a sky gradient with a small multicolored balloon), public
  domain and CC0, through `scripts/fetch_commons.py` (credits in `testdata/corpus/COMMONS.md`), each
  with the six variants.
- **Metrics**: seams per megapixel, salient zones lost and their ΔE, colorfulness kept (output /
  source), with ΔE, p95, nodes and bytes. `eval --jobs 2`, release build, under `safe-run.sh`.
- **Probes** (measurement only, no new switch): the existing experiment switches and options on the
  six photos and three synthetic scenes of most interest (clean variant): more initial colors
  (`--experiment detail_k0=1.0`, 48 seeds instead of 16), no color merging (`detail_merge=1.5`),
  Detail 100 % and 30 %, minimum area 1, clean-up 0.

## 2. Today's values

Whole benchmark, default settings (687 cases; "lost" is the mean share of salient zones lost over the
cases with zones; "color" the mean colorfulness ratio over colorful sources):

| Family | cases | ΔE | p95 | seams / MP | salient ΔE | lost | color |
|---|---|---|---|---|---|---|---|
| photos | 156 | 4.528 | 13.54 | 22,519 | 6.99 | 23.0 % | 0.855 |
| synthetic | 60 | 0.676 | 2.04 | 14,658 | 4.25 | 16.9 % | 0.981 |
| emblems | 36 | 2.137 | 10.10 | 249 | 3.49 | 11.1 % | 0.947 |
| drawings | 3 | 9.166 | 34.72 | 362 | 6.20 | 12.7 % | — |
| signatures | 24 | 1.146 | 6.19 | 23 | 3.35 | 9.7 % | — |
| lettering | 36 | 0.674 | 2.10 | 11 | 3.23 | 6.7 % | 0.843 |
| logos | 90 | 0.512 | 1.21 | 126 | 0.62 | 1.9 % | 0.978 |
| illustrations | 108 | 0.488 | 1.50 | 3,952 | 1.11 | 0.5 % | 0.985 |
| icons, flags, pictograms, pixel art | 174 | ≤ 0.87 | ≤ 1.64 | ≤ 14 | ≤ 1.18 | 0 % | ≥ 0.987 |
| **overall** | **687** | **1.590** | **4.88** | **7,049** | **3.11** | **9.1 %** | **0.936** |

By variant, the share of salient zones lost is 5.2 % clean, 5.4 % JPEG 75, 7.9 % JPEG 35, 5.6 %
noise, 12.4 % blur and 18.2 % half size; seams are highest on noise (14,402 / MP: the noise is
posterized into speckle boundaries) and on illustrations with gradients (3,952).

New cases, clean variant:

| Case | ΔE | p95 | nodes | seams / MP | salient zones lost | salient ΔE | color |
|---|---|---|---|---|---|---|---|
| reef (`colorful-underwater…`) | 6.78 | 17.21 | 202,411 | 3,868 | 19 / 70 | 8.72 | 0.79 |
| water gradient (`coral-reef-underwarer…`) | 2.23 | 5.56 | 40,651 | 24,722 | 1 / 22 | 4.86 | 0.99 |
| balloon in sky | 1.58 | 2.77 | 5,783 | 18,275 | 2 / 7 | 2.94 | 0.95 |
| 08 water gradient + spots | 1.16 | 2.23 | 237 | 26,998 | 2 / 7 | 4.65 | 0.99 |
| 09 radial gradient + spots | 1.03 | 1.93 | 417 | 51,553 | 2 / 6 | 3.62 | 0.98 |
| 10 sky + shared red | 0.96 | 2.36 | 367 | 36,979 | 0 / 6 (half: 6 / 6) | 0.61 | 0.99 |

Every clean photo of the corpus is duller than its source: colorfulness ratio from 0.74 (oyster
shells, goose, black squirrel) to 0.99 (the water gradient), median 0.85.

## 3. What the maps show

- **Reef** (heatmap and triage map, clean). The SVG has **13 colors**; the six most chromatic are
  all blues and cyans of the water (chroma 7.8–11.3); **no pink entry exists**: the pink and red corals are
  drawn in a dull brownish pink (`#9e6557`, `#6d3b2d`). The heatmap is brightest exactly on the pink
  coral heads and the magenta reflection (ΔE 10–15). Over the pixels of the source, the 1 % most
  chromatic keep **45 %** of their chroma (16.8 → 7.5), the 10 % most chromatic 64 %. The small
  zones lost (magenta on the map) are purple and pink bits of coral and reflections; the yellow fish
  are kept.
- **Balloon**. **10 colors, 8 of them blues of the sky** (7 posterization contours across the sky,
  red on the map); the red, yellow and purple stripes of the balloon share **2 colors**, a dark
  `#442e37` and a tan `#9b7947`. The stripes lost are salient zones; the overall colorfulness barely
  moves (0.95) because the balloon is small: the dulling is local.
- **Water gradient**. 13 colors, all water and reef tones; the smooth water carries 6 to 8 contours
  (24,722 seams / MP), the small dark fish are kept.
- **Synthetic spots**. In 08 the orange spot is drawn yellow and the red one magenta (the palette has
  one yellow and one magenta for six spots of four hues); in 09 the blue spots are drawn purple and
  the teal one green. In 10 the six red spots share one red (`#e12931`), as wished, because red is
  far from every sky color. Every gradient is cut into 8 to 11 bands.
- **10-sky at half size** (all six spots lost, 45 nodes): the 240 × 120 image is **taken for pixel
  art** (`--pixel-art off` gives 12 colors and the spots back in red). A false detection of the
  pixel-art grid on a smooth gradient, independent of the triage; to be fixed on its own.

## 4. Causes in the pipeline

### 4.1 The palette is driven by pixel counts, with few seeds (the main cause of lost and dulled colors)

`palette.rs`: a weighted k-means in Oklab over a 15-bit histogram. At the default the initial count
is k0 = 8 + 40 × 0.2 = **16 seeds** (the k0 part of anchor A6′ is 0.2), seeded k-means++-style by
weight × distance², each center then the weighted **mean** of its members. With 16 entries, the
largest areas take most of them (8 of 10 for the balloon's sky), and a small vivid zone either gets
no seed or shares one with a neighbor in color space, whose weighted mean is duller and of another
hue category (red + magenta → magenta, orange + yellow → yellow, §2.3 of note 10: averaging colors
of different hues lowers chroma). Probe, 9 cases, clean:

| Setting | ΔE | p95 | nodes | seams / MP | salient ΔE | lost | color |
|---|---|---|---|---|---|---|---|
| default (16 seeds) | 2.451 | 6.87 | 480,116 | 23,794 | 4.52 | 16.1 % | 0.921 |
| 48 seeds (`detail_k0=1.0`) | 2.223 | 6.52 | 611,667 (+27 %) | 25,752 (+8 %) | 3.22 | **1.7 %** | 0.938 |
| Detail 100 % | 1.852 | 4.69 | 2,610,610 (×5.4) | 25,815 | 3.03 | 1.0 % | 0.942 |
| Detail 30 % | 3.796 | 10.05 | 198,519 | **7,819** | 7.04 | **38.5 %** | 0.891 |
| minimum area 1 | 2.214 | 5.78 | 1,595,445 (×3.3) | 23,952 | 4.41 | 16.5 % | 0.922 |
| clean-up 0 | 2.446 | 7.00 | 614,859 | 28,024 | 4.51 | 17.3 % | 0.924 |
| no merging (`detail_merge=1.5`) | identical to the default | | | | | | |

48 seeds remove almost all the losses (16.1 → 1.7 %; the reef 19 → 9 of 70, its 1 % most chromatic
pixels keep 78 % of their chroma instead of 45 %, and a pink `#a43c5c` appears), but for 27 % more
nodes and 8 % more seams: more entries go to every area, the bands of the gradients included.
Smaller areas (minimum area 1) and no clean-up do not help the salient zones: **the loss happens in
the palette, not in the clean-up of small regions**.

### 4.2 Textured areas weigh less than flat ones

Edge (non-flat) pixels weigh 0.2 in the k-means (`EDGE_WEIGHT`), so that anti-aliasing does not
create colors. On the reef, the pink and red pixels (hue 330°–30°, chroma ≥ 8) are 8.6 % of the image
but only **17 % of them are flat** (coral texture), so they carry 5.5 % of the k-means weight, against
the calm water whose pixels are flat. Vivid textured areas lose seeds to smooth ones.

### 4.3 Small clusters are filtered as noise or blends

`remove_spurious` drops a cluster under `max(min area, pixels / 10,000)` pixels: 61 px on a
960 × 640 photo, so a color present only in a few small zones cannot survive as a source; and a
cluster made mostly of edge pixels whose color lies between two heavier ones in sRGB (`is_blend`) is
dropped as anti-aliasing: an orange spot between yellow and red, a teal between green and blue, is
exactly that geometry. Both filters protect against false colors and need an exemption for salient
zones rather than a looser threshold.

### 4.4 One knob merges both gradients and details

At the default the color-merging threshold, (12 − 8 × 1.25) / 100 = 0.02, is below the source
merging of 0.035 already applied, so it is inactive (no-merging probe identical). Lower on the
slider it grows (0.088 at 30 %): fewer bands (seams −67 %) but every small zone merges as readily
(lost 16 → 38.5 %, color 0.92 → 0.89). The merging is by color distance alone: it cannot tell a band
of a ramp from a vivid spot. The triage must merge by *kind*: posterization steps of smooth areas
freely, salient colors never.

### 4.5 Gradients are posterized by construction and protected afterwards

A k-means over a ramp partitions it into Voronoi bands: each band boundary is a seam (8 to 11 bands
on the synthetic ramps, 6 to 8 on the water, 7 on the balloon's sky). The engine already knows these
boundaries: F″ gives them the *posterization* status (no matched edge point; 28.9 % of the boundary
length of the clean variant). F′ explicitly keeps them: "thin neighbors are not targets" of the
blend-band repair, added to stop the bands of a gradient merging into each other (ALGORITHM.md §8.2).
Removing seams by more bands is not possible (note 10 §2.4); flattening is. Its fidelity cost,
measured on the sources (pixels of the sky's hue family): the balloon's sky as **one flat color**
costs mean ΔE 7.0 over the sky (p95 15.4), as two flat colors 3.9, as **one linear gradient 2.0**;
the water gradient (top 250 rows) 8.9 flat, 4.6 for two colors, and a linear gradient does not fit
it (8.8: the light falls off radially from the surface). Flat backgrounds therefore trade ΔE for
seams; gradients (linear, then radial) remove most of that cost.

### 4.6 Summary

| Defect | Main cause | Measured |
|---|---|---|
| bands in smooth areas | k-means on a ramp; posterization boundaries kept by F′ | 7 to 11 contours per ramp; 22,519 seams / MP on photos |
| small vivid zones lost or recolored | 16 seeds by pixel count; mean centers; texture weighted 0.2; small/blend clusters dropped | 23 % of salient zones lost on photos; 48 seeds: 16.1 → 1.7 % on the probe |
| dulled image | mean centers of mixed clusters; no vivid entry | photo colorfulness 0.855; reef top-1 % chroma kept 45 % |
| spots lost at half size (one case) | pixel art falsely detected | `--pixel-art off` restores them |

## 5. Design and plan of the next phases

Grounded in note 10 §5. Each phase: its own branch commits, engine changes measured on the
multi-column table (ΔE, p95, nodes, bytes, seams, salient lost and ΔE, colorfulness) against the
B1 baseline, new baseline in its own commit. Detail stays the single control; manual settings still
win. Order chosen so that each phase is measurable alone.

### B2 — Detail importance map (analysis only, output unchanged)

- **Goal**: a per-region priority in 0..1 combining the existing analyses: center–surround pop-out
  (the model of the metric, computed on the analyzed image), visibility (contrast × min(area,
  critical area), Riccò), persistence (the zone exists at the next pyramid level), isolation
  (similar zones nearby: texture), figure (small, enclosed by one region), the edge relevance of its
  boundaries (`relevance.rs`), and a smooth-area flag (posterization boundaries, source spread under
  the seam criterion), with the hue families of `zones.rs`. Plus the salient-zone groups (same hue
  family and similar lightness) and their vivid representative colors.
- **Files**: new `crates/core/src/triage.rs` (pure, deterministic, f64, no I/O), `lib.rs` (Session
  cache: computed once with the analysis), `inspect.rs` and the WASM API (a "Detail importance" view
  in Guide detection), `docs/ALGORITHM.md` (new §7.5), docs/UI.md.
- **Tests**: synthetic scenes 08–10: every spot is a salient zone of high priority, the ramps are
  smooth areas of priority 0, the shared-hue spots form one group whose representative is within one
  JND of the true color; determinism; native = WASM golden.
- **Acceptance**: benchmark bit-identical; the map on the reef, balloon and water shows the fish,
  sponges, stripes and corals as high priority and the water/sky as smooth areas; analysis time
  +≤ 5 % on 2 MP (`perf`).
- **Risks**: cost of multi-scale statistics on 4 MP (integral images, a few planes: within the memory
  estimate, recheck `perf --memory`); texture/detail ambiguity on busy photos.

### B3 — Smooth areas: flat, without seams

- **Goal**: regions of one smooth area and one hue family merge into one flat region (area-weighted
  mean color) while the area's color range stays within a flattening tolerance driven by Detail;
  beyond it, the area is cut at its strongest internal change into as few parts as needed. F′'s
  "thin neighbors are not targets" rule is lifted inside smooth areas. Linear, then radial, SVG
  gradients per smooth area are a later option (B3b), with their own switch, once the flat version is
  measured.
- **Files**: `palette.rs` (or a new merge pass after labeling), `repair.rs`, `triage.rs`,
  `options.rs` (the flattening tolerance in `Driven`, monotone), `docs/ALGORITHM.md` §8 and §20.
- **Tests**: ramps of 08–10 become one region per hue family; a real edge across a ramp (10's ground)
  is kept; a two-hue sky keeps its hue boundary; manual override of the tolerance wins.
- **Acceptance**: seams / MP −80 % on the synthetic ramps and −50 % on the photos at the default;
  salient zones lost not worse; nodes not higher; ΔE allowed to rise on gradient cases only, the
  rise reported per family (the operator decides on the numbers: about +1 to +2 ΔE on the balloon
  and water photos if flat, much less with B3b); non-gradient families within ±0.01 ΔE.
- **Risks**: fidelity cost on photos where gradients carry the volume (skin, fruit): the persistence
  and hue-family constraints, and the tolerance, must keep shading of objects (only the *ground*,
  large and low-priority, flattens by default); the eval gate (`--max-regression 0.25` on the mean)
  may need an explicit, documented exception for this phase.

### B4 — Salient details: their colors and their protection

- **Goal**: each salient-zone group reserves a palette entry with its vivid representative (median
  hue and lightness, upper-quartile chroma of the interior pixels) before the k-means; the k-means
  fits the remaining entries with the weight of the dominant flat areas capped; `remove_spurious`
  never drops a reserved entry; the minimum area, speck removal, the F′ small-region merge and the
  blend-band repair skip zones whose priority is above the current minimum, down to a contrast ×
  area floor.
- **Files**: `palette.rs`, `repair.rs`, `triage.rs`, `docs/ALGORITHM.md` §8.1 and §20.
- **Tests**: 08 and 09: every spot drawn in its own hue (orange stays orange, red red, blue blue,
  teal teal); 10: one red for all six spots; a texture of many similar specks does not reserve
  entries; a 1 px gray rule between black and white still kept and a blur band still merged
  (existing F′ tests).
- **Acceptance**: salient zones lost on photos from 23 % to ≤ 8 %, on the probe ≤ 3 %; photo
  colorfulness ratio ≥ 0.92; nodes +≤ 10 % at the default (against +27 % for 48 seeds); mean ΔE not
  worse on any family by more than 0.02.
- **Risks**: JPEG ringing and noise taken for salient zones (the 3×3 smoothing and the spread floor
  limit it; check the JPEG 35 and noise variants); more colors near textures; reserved entries on
  photos with hundreds of small zones (cap the groups by priority).

### B5 — The Detail slider drives the triage

- **Goal**: Detail sets the minimum priority kept and the flattening tolerance (replacing part of
  the k0/merge anchors); the default position chooses them from the image's measured features
  (share of smooth area, number and strength of salient zones, texture) to give the best triage for
  the image; lower Detail raises the minimum priority (stricter triage) but always keeps the top
  details (the strongest salient group and the most relevant guides); higher Detail lowers it.
- **Files**: `options.rs` (`Driven`, `SLIDER`, new anchors measured like research/08), `triage.rs`,
  `app/src/lib/engine/slider.ts` mirror and its test, generated TS types, `DEFAULT_OPTIONS`,
  docs/UI.md §2, docs/ALGORITHM.md §20.
- **Tests**: the table stays monotone (size grows with Detail); manual values win; the top-priority
  zones are present at Detail 0; old settings load.
- **Acceptance**: a new fidelity/size front including the triage metrics, at every anchor at least
  as good as today's on seams and salient loss at equal bytes; the default not worse than B4's on
  any triage metric; e2e of the slider unchanged in behavior.
- **Risks**: the per-image default makes the slider position mean different things on different
  images (documented, shown as "Auto" values in the step tabs); the UI agent's work on the Simple tab
  must be coordinated (only the mirror table and strings move).

### B6 — Verification per step

- After each of B2–B5: full benchmark against the previous baseline (all columns, per family and
  variant), the triage maps of the reef, balloon, water and synthetic scenes inspected, `perf` and
  `perf --memory` on 2–4 MP photos, the golden native = WASM test, `scripts/check.sh`; baseline in a
  separate commit listing what changed. The false pixel-art detection of `10-sky@half` (§3) is fixed
  separately, before B3, so that it does not blur the measurements.

## 6. Decisions for the operator

1. **ΔE versus seams.** A flat background removes the seams but raises ΔE on gradient images (one
   flat sky: mean ΔE about 7 over the sky, against about 1.6 for today's whole banded image); one
   linear gradient about 2.0 over the sky, close to today's error without any seam. Proposed: flat at the default with a tolerance that keeps object shading,
   then gradients (B3b) as soon as B3 is measured.
2. **The eval gate.** B3 may need its regression gate measured per family (gradients excepted)
   rather than on the overall mean.
3. **Priority of B4 over B3.** The salient-color fix (B4) is the larger gain on the measured numbers
   (23 % of zones lost, colorfulness 0.855 on photos) and does not trade fidelity: it could go first.
