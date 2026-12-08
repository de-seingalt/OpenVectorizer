# 07 — Image type (Logo / Illustration / Photo): remove it or wire it?

Since P8 (ALGORITHM.md §16) every preset runs the same pipeline with the same settings. This note
measures whether the image type should go, or should drive the automatic settings, and how.

> **Outcome.** The image type was removed as recommended (`Options::preset`, `--preset`, the
> "Image type" filter, `openvectorizer presets` and `eval --per-type`, which depended on the
> types; `eval --options FILE` now applies one set of partial options to every case). The
> features stay in the inspection report (`ImageFeatures`). The tooling of §8 describes the code
> as it was when this note was written.

**Recommendation: remove the image type as a setting.** Per-type default sets beat today's single
default, but a single *retuned* default captures most of that gain without a type; the detector's
mistakes eat half of what remains; and the only large effect (photos) is a file-size trade-off
that belongs to the Detail control, measured on two images. Details and the wiring spec, should the
type be kept anyway, are below.

## 1. Inventory: where `Preset` still has an effect

| Place | What it does | Effect on the SVG |
|---|---|---|
| `crates/core/src/options.rs` `Options::preset: Option<Preset>` | saved setting; `None` = automatic | none: no stage reads it; it is not in the session key (`SessionKey`), so changing it keeps the session |
| `crates/core/src/preset.rs` `choose` | automatic type from main colors, soft-boundary share, thin strokes per MP, pixel art | none: reported only |
| `crates/core/src/inspect.rs` `AnalysisReport::preset`, `Session::auto_preset` | the chosen type, its confidence and features, for the Pre-processing tab | none |
| `crates/core/src/lib.rs` test `automatic_settings_are_the_engine_defaults` | asserts that `preset: Some(Photo)` gives the same bits as automatic | none (checked) |
| `crates/core/src/analysis.rs:4`, `edges/mod.rs:8` | stale doc comments ("Logo and Illustration presets") | — |
| CLI `--preset` (`convert`, `eval`, `perf`) | sets `Options::preset` | none |
| CLI `presets` | detector accuracy on the benchmark (folder = intended type) | — |
| CLI `perf --golden` (`scripts/golden-wasm.sh`) | hashes each golden scene for the three presets | three equal hashes per scene |
| App `PreprocessingPanel.svelte`, `filters.ts` | "Image type" filter, *required*, Auto / Logo / Illustration / Photo, with its features | none; the hint says the type "selects the defaults of the interface", but no code reads `options.preset` |
| App `locales/*.json`, `engine/index.ts` (`preset: null`), `e2e/smoke.spec.ts` | strings, default, an e2e test of the toggle | — |

**Measured:** `eval` with `--preset logo`, `illustration` and `photo` on the 515 benchmark cases plus
4 photo tiles (§2) gives **byte-identical SVGs in all 519 cases**, and identical metrics to
automatic.

## 2. Method

- **Corpus.** The benchmark (`testdata`, 515 cases: 90 sources × variants) plus four 480 × 480 tiles
  cut from the two photos (`earth-center`, `earth-edge`, `wave-left`, `wave-right`; temporary, not
  committed). Families by the intended type of the folder (`intended_preset` in `bench.rs`):
  **logo** 366 cases (logos, icons, flags, pictograms, lettering, signatures, pixel art, synthetic),
  **illustration** 147 (illustrations/emoji, emblems, drawings), **photo** 6 (2 photos + 4 tiles).
  No photo-like synthetic scene exists in the repo (the `perf` scenes are flat shapes with noise).
- **Metrics.** Per case: ΔE mean and p95 (Oklab × 100), nodes, SVG bytes. Per family: means of ΔE
  and p95, totals of nodes and bytes, and the geometric mean of nodes.
- **Objective.** J_k = mean ΔE + k · mean ln(nodes). The log makes a doubling cost the same on a
  50-node icon and on a 100 000-node photo, so large images do not dominate. **k = 0.25** is the
  trade-off today's defaults already encode: on the whole benchmark, Detail 0.45 → 0.6 → 0.75 buys
  ΔE at 0.62 and 0.30 per unit of ln(nodes), and Min area 8 → 4 → 2 at 0.26 and 0.13: today's
  Detail is optimal for k in 0.30–0.62 and today's Min area for k in 0.13–0.26, so k ≈ 0.25 sits
  where both are close to optimal (a doubling of nodes is then worth 0.17 ΔE).
  Results are also given for k = 0.1 and 0.5.
- **Search.** One-at-a-time sweep from the defaults over every setting of `Options` with an automatic
  value (Detail, Smoothness, Min area, Max colors, Geometry, Scale, Denoise, corner mode, noise and
  edge-threshold factors), then coordinate descent per family on the six that matter (Detail
  0.3…1, Smoothness 0.1…0.55, Min area 1…16, Geometry 0…0.75, Scale 0…0.5, Denoise 0…1), three
  rounds (each round: every value of every setting from the current point, then the best combined
  move, kept if it beats the best single move). Every evaluation is a full release run of the 519
  cases with `eval --per-type FILE --type-from folder --report-only` (about 300 runs in all,
  12 to 14 in parallel).
- **Policies.** A: today's single default. A\*: one global set, found by the same descent on all
  519 cases. B: per-type sets, type from the folder (oracle). C: the same sets, type from the
  detector (85.2 % right on these 519 cases). D: settings interpolated between the logo and
  illustration sets by a continuous score of the features (photo set when the detector says photo).
  "Worse" counts cases whose ΔE exceeds A's by more than 10 % (and, in the second column, also by
  more than 0.05 absolute: on cases near ΔE 0.3, 10 % is a few hundredths).
- Everything is in-sample: the sets are fitted on the same cases they are scored on. Gains are
  optimistic by an unknown amount; the comparison between policies shares that bias.

## 3. One-at-a-time sweep (from the defaults)

Settings with **no use as a per-type default**:

- **Noise factor, edge-threshold factor** (×0.5 … ×2): |ΔE| ≤ 0.009 and nodes within 1 % in every
  family. The calibration holds; nothing to set per type.
- **Max colors**: the automatic palette never exceeds 12 colors where it matters; a cap of 6 costs
  ΔE +0.59 on illustrations and +0.28 on photos, and saves only 3 % of nodes on logos.
- **Corner mode**: All sharp costs ΔE +0.45 (logos) and +0.34 (illustrations), p95 +2.5; All round
  costs +0.02 to +0.09 and +10–14 % bytes. Automatic stays.

The levers are Detail, Min area and Denoise, then Smoothness, Scale and Geometry (ΔE change from
the default, nodes change):

| Setting | logo | illustration | photo |
|---|---|---|---|
| Detail 0.3 | +0.002, −8 % | +0.148, −7 % | +0.181, −25 % |
| Detail 1.0 | +0.050, +145 % | −0.204, +18 % | −0.414, +97 % |
| Min area 1 | +0.002, +158 % | −0.007, +327 % | −1.130, +364 % |
| Min area 8 | +0.005, −11 % | +0.034, −22 % | +0.387, −26 % |
| Denoise 0 | −0.003, +7 % | −0.012, +14 % | −0.039, +26 % |
| Denoise 0.7 | −0.003, −7 % | +0.004, −4 % | −0.026, −3 % |
| Smoothness 0.1 | −0.008, +2 % | −0.009, +2 % | −0.032, +4 % |
| Geometry 0 | +0.018, +4 % | +0.001, +2 % | −0.028, +1 % |
| Scale 0 | −0.006, +3 % | −0.007, +1 % | −0.006, +0 % |

Logos barely react to Detail (ΔE ±0.002 between 0.3 and 0.6); illustrations and photos gain from
more detail; only photos gain from keeping the smallest regions.

## 4. Per-type optimal settings

Coordinate descent, type from the folder (values that differ from today's default in bold; today:
Detail 0.6, Smoothness 0.4, Min area 4, Geometry 0.5, Scale 0.3, Denoise 0.3 automatic):

| k | Type | Detail | Smoothness | Min area | Geometry | Scale | Denoise |
|---|---|---|---|---|---|---|---|
| 0.1 | Logo | **0.3** | **0.1** | **3** | **0.25** | **0.15** | **0** |
| 0.1 | Illustration | **1.0** | **0.25** | **2** | **0.25** | **0** | **0.5** |
| 0.25 | Logo | **0.3** | **0.1** | **8** | **0.25** | **0.5** | **0** |
| 0.25 | Illustration | **1.0** | **0.25** | 4 | **0.25** | **0** | **0.5** |
| 0.5 | Logo | **0.3** | **0.25** | **8** | **0.25** | **0.5** | **0** |
| 0.5 | Illustration | **0.9** | **0.25** | **8** | **0.25** | **0.15** | **0.5** |
| 0.1–0.5 | Photo | **1.0** | **0.1** | **1** | **0** | **0** | **0.15** |
| 0.25 | *A\*: one global set* | **1.0** | **0.25** | **6** | **0.25** | 0.3 | **0.7** |

Observations:

- **What differs between types is Detail and Min area** (and Denoise, whose response is flat for
  logos: 0 and 0.7 are within 0.003 ΔE). Smoothness 0.1–0.25 and Geometry 0.25 win in *every*
  family: those are global default questions, not type questions.
- **The photo set does not move with k between 0.1 and 0.5**: more detail, keep every region. At
  k = 1 the photo optimum falls back near today's defaults (Min area 1 would cost +1.6 in ln(nodes)
  for −1.13 ΔE). The photo "optimum" is a size budget, not a property of photos.
- **Per-image optima scatter more than per-type optima.** With everything else at default, the
  best Detail per case is 0.3 for 206 logo cases but 1.0 for 75; for illustrations 54 cases want
  1.0 and 25 want 0.3. Min area and Denoise scatter likewise. The correlation of the per-case best
  Detail with any single feature (colors, soft share, busyness, strokes) is weak, |r| ≤ 0.27; best
  Min area with main colors, r = 0.44.

## 5. Policies on the whole benchmark (k = 0.25 sets)

| Family | Policy | ΔE mean | ΔE p95 | Nodes | SVG MB | Worse >10 % (and >0.05) | Better >10 % | J₀.₂₅ |
|---|---|---|---|---|---|---|---|---|
| logo (366) | A today | 0.590 | 1.533 | 105 671 | 2.51 | — | — | 1.819 |
| | A\* global | 0.588 | 1.566 | 98 826 | 2.33 | 43 (30) | 43 | 1.815 |
| | B oracle | 0.580 | 1.517 | 91 147 | 1.96 | 41 (26) | 62 | 1.786 |
| | C detector | 0.579 | 1.509 | 92 556 | 2.01 | 41 (26) | 63 | 1.787 |
| | D features | 0.579 | 1.515 | 97 201 | 2.13 | 37 (22) | 57 | 1.792 |
| illustration (147) | A today | 1.288 | 5.080 | 765 101 | 16.8 | — | — | 2.889 |
| | A\* global | 1.095 | 4.421 | 702 817 | 16.1 | 6 (2) | 65 | 2.748 |
| | B oracle | 1.066 | 4.291 | 861 039 | 19.8 | 4 (2) | 77 | 2.742 |
| | C detector | 1.129 | 4.626 | 1 150 893 | 25.1 | 25 (23) | 59 | 2.778 |
| | D features | 1.099 | 4.472 | 1 138 282 | 24.5 | 8 (7) | 59 | 2.768 |
| photo (6) | A today | 4.825 | 15.149 | 472 024 | 10.4 | — | — | 7.575 |
| | A\* global | 4.666 | 16.740 | 709 531 | 15.3 | 0 | 0 | 7.508 |
| | B oracle | 2.528 | 6.573 | 5 085 249 | 101.2 | 0 | 6 | 5.896 |
| | C detector | 3.529 | 11.352 | 3 788 239 | 76.1 | 0 | 5 | 6.662 |
| **all (519)** | A today | 0.837 | 2.695 | 1 342 796 | 29.7 | — | — | 2.189 |
| | A\* global | 0.779 | 2.550 | 1 511 174 | 33.7 | 49 (32) | 108 | 2.145 |
| | B oracle | 0.740 | 2.361 | 6 037 435 | 123.0 | 45 (28) | 145 | 2.105 |
| | C detector | 0.769 | 2.506 | 5 031 688 | 103.3 | 66 (49) | 127 | 2.124 |
| | D features | 0.760 | 2.467 | 5 023 722 | 102.8 | 45 (29) | 121 | 2.125 |
| | best of the 6 sets per case (bound) | 0.694 | 2.214 | 8 079 531 | 163.9 | 8 (4) | 218 | 2.052 |

The same policies with the sets found at k = 0.1 and k = 0.5 (all 519 cases):

| k | Policy | ΔE mean | ΔE p95 | Nodes | SVG MB | Worse >10 % (and >0.05) |
|---|---|---|---|---|---|---|
| 0.1 | B oracle | 0.720 | 2.290 | 6 622 613 | 135.7 | 25 (14) |
| 0.1 | C detector | 0.746 | 2.420 | 5 736 318 | 118.6 | 46 (35) |
| 0.5 | B oracle | 0.767 | 2.500 | 5 868 504 | 118.8 | 50 (29) |
| 0.5 | C detector | 0.797 | 2.635 | 4 799 928 | 97.9 | 76 (52) |

**Reading.**

- **Without the photos** (513 cases), J₀.₂₅ is A 2.126, A\* 2.082, C 2.071, B 2.060, best per case
  2.007. Of the gap between today and the per-case bound, a single retuned default closes 37 %, the
  detector-typed sets 46 %, the oracle-typed sets 55 %. Over a retuned default, the detected type
  adds 0.011 J, through fewer nodes (geometric mean −7 % on logos, −2 % on illustrations), not
  through color: non-photo ΔE is 0.737 with C against 0.733 with A\*. And C has more regressions
  than A\* (49 cases worse by >10 % and >0.05, against 32).
- **Cost of the detector's mistakes** (77 of 519 cases typed differently from the folder): the 61
  illustration cases typed logo or photo average ΔE 0.880 under C, against 0.727 under B and 0.807
  *today*: on its mistakes the type makes the result worse than no type. The 6 illustration cases
  typed photo (degraded variants of the two most detailed coats of arms) receive the photo set and inflate illustration bytes from
  19.8 to 25.1 MB. Three of the four photo tiles are typed illustration and lose most of the photo
  gain (photo family ΔE 3.53 instead of 2.53).
- **Photos.** The photo set halves ΔE (4.83 → 2.53, p95 15.1 → 6.6) but multiplies nodes by 10.8
  and the SVG size by 9.7: the Earth photo (0.92 MP) goes from 4.6 MB to 40 MB and 2 million nodes,
  far beyond what an editor or a browser handles comfortably. With A or A\*, nothing comparable happens. This is a choice of size, which only
  the user can make.
- **D** (features → settings, continuous): the best rule found, a score log(main colors) + 2 ×
  soft share mapped linearly between the logo set and the illustration set, fitted in-sample, reaches
  J 2.125: the same as C. With the features the detector reads, interpolation does not beat the
  discrete type; the per-image scatter of §4 is not explained by them.

## 6. Is a visible image type useful to users?

- **Today it misleads.** It is the first filter of step 1, marked *required*, with a manual choice
  that changes nothing. A user who switches Logo → Photo expects a different result and gets the
  same bits.
- **If wired, it would duplicate the Simple tab.** What a type sets is Detail and Min area (and a
  little Denoise, Scale, Smoothness). Detail is already the Simple tab's main control, with a name
  that predicts its effect ("fewer or more colors and shapes"); "Photo" would mean "Detail high and
  keep small regions", which users can see and steer on the Detail slider. Two controls that move
  the same settings make "Auto" ambiguous: is Detail on auto when it follows the type, or only when
  the type is also on auto?
- **The type poorly predicts what an image needs.** Within one family the best Detail ranges over
  the whole scale (§4); a logo with gradients wants Detail 1.0, a flat emoji 0.3. A label tied to
  the content ("this is a logo") gives the user a wrong mental model of what the settings do.
- **What the detector measures is still useful as information**: main colors, soft boundaries and
  thin strokes explain why a result is heavy; they can stay in the inspection report.

## 7. Recommendation

**Remove the image type setting**; keep the measured features as inspection only.

1. Drop `Options::preset` (serde ignores the unknown `preset` field of saved settings: old files
   still load), `--preset`, the "Image type" filter and its strings, and the per-preset loop of
   `perf --golden`; keep `Session::preset_features` (renamed, e.g. `image_features`) in the
   inspection report. Keep `openvectorizer presets` only if the features stay in use; otherwise
   remove it with `preset.rs`. Fix the stale comments in `analysis.rs` and `edges/mod.rs`.
2. **Retune the single default separately** (a validated engine change with its own baseline
   commit): the k = 0.25 global set is Detail 1.0, Smoothness 0.25, Min area 6, Geometry 0.25,
   Scale 0.3, Denoise 0.7, for ΔE 0.837 → 0.779, p95 2.695 → 2.550, nodes +12.5 %, size +13.5 %.
   The Smoothness and Geometry changes win in every family and are the safest part; Detail 1.0 needs
   a look at the logo regressions (43 cases worse by >10 %).
3. **Photos: make size the user's choice.** Let the high end of the Detail slider reach the photo
   regime (Detail 1 with Min area 1–2); the Detail label can say what it costs. If an automatic
   nudge is wanted later, the detector's photo signal could *suggest* raising Detail with the
   expected size, rather than switch settings silently. Any photo conclusion rests on two source
   images (6 cases: the 2 photos and 4 crops of them); gather at least 20 royalty-free
   photos before tuning anything for photos.

**Risks of the recommendation.** A real photo-specific gain exists (ΔE −48 % at ×10 size) and
removing the type removes the obvious place to offer it; it moves to the Detail control. The
measurements are in-sample on a benchmark dominated by logos and emoji (366 + 108 of 519 cases), so
a retuned default is fitted to them; and the objective's k is a judgment, though the conclusions do
not change between k = 0.1 and 0.5.

### If the type is kept and wired anyway (policy C)

- **Settings per type** (k = 0.25):

  ```json
  {
    "logo":         { "detail": 0.3, "smoothness": 0.1,  "minAreaPx": 8, "geometry": 0.25, "scale": 0.5, "denoise": 0.0 },
    "illustration": { "detail": 1.0, "smoothness": 0.25, "minAreaPx": 4, "geometry": 0.25, "scale": 0.0, "denoise": 0.5 },
    "photo":        { "detail": 1.0, "smoothness": 0.1,  "minAreaPx": 1, "geometry": 0.0,  "scale": 0.0, "denoise": 0.15 }
  }
  ```

  (`eval --per-type` reads this file as is.) Before adopting the photo row, cap its size, e.g.
  Min area 2 (ΔE 4.33, nodes ×1.8 from the one-at-a-time sweep) instead of 1.
- **Options.** Detail, Smoothness, Min area, Geometry and Scale become `Option<…>` like Denoise:
  `None` = the value of the resolved type (manual type, else detected). The analysis report returns
  the resolved values, and the Simple tab shows "Auto: value" from them; a manual Detail stays
  manual when the type changes.
- **Order of computation.** The features read the palette and the topology, which depend on Detail,
  Min area and Denoise: detect the type on a session built with fixed reference settings (today's
  defaults), then renew the session with the type's settings (palette, repair and topology run a
  second time when they differ: the cost of `eval --per-type --type-from detector`). Never re-detect
  from the type's own settings (the choice could oscillate).
- **Expected effect** vs today: ΔE −8 % (0.837 → 0.769), p95 −7 %, but 66 cases worse by >10 %
  and the SVG size ×3.5 on this benchmark, from the photo set. Against a retuned single default,
  the same ΔE on the 513 non-photo cases (0.737 against 0.733) with 2–7 % fewer nodes.

## 8. Tooling

`openvectorizer eval` gained:

- `--per-type FILE`: a JSON file of partial options (camelCase, as the app saves them) keyed
  `logo`, `illustration`, `photo`, merged over the other options for the cases of that type.
- `--type-from folder|detector` (default `detector`): the type of a case from its benchmark folder
  (oracle) or from the engine's automatic choice; the report records it per case (`preset`).
- `--report-only`: writes only `report.json` (no SVG, input or heatmap per case), for sweeps.

With no `--per-type` the output is unchanged (benchmark +0.000), and an empty `{}` file gives the
same metrics as automatic for both type sources. The sweep drivers (coordinate descent over
`--per-type` files, run in parallel) were kept outside the repository.
