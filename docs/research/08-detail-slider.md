# 08 — The Detail slider: a measured fidelity/size curve

Round 4, item 3 (docs/UI.md §7). The Simple tab's single **Detail** slider (0–100 %) should go from
the lightest SVG to the most detailed one, each position being a point of a measured Pareto front of
fidelity (ΔE mean, p95) against size (nodes, bytes), with every automatic setting of
docs/ALGORITHM.md §20.1 optimized jointly. This note gives the measured front, the anchor table, the
held-out check, the recommended mapping, the HQ comparison and the risks. Nothing is wired yet.

**Recommendation.** Ten anchors (table in §4) from 88 kB to 5.4 MB per case on average (nodes ×64
between the ends), interpolated linearly in the slider position (geometrically for the minimum
area). The default position, 60 %, is anchor A6: against today's defaults on the 651 cases, mean ΔE
**1.693 → 1.566** (−7.5 %), p95 **4.99 → 4.82**, for **+5.7 %** bytes and +16 % nodes (mean
ln(nodes) +0.05); better on both the photos and the other images, and on the held-out sources.
Measured size grows and ΔE falls at every anchor and every midpoint between anchors.

## 1. Corpus and method

- **Corpus.** The benchmark of 651 cases: 85 ground-truth SVGs × 6 variants, 3 engravings (clean
  only), and 23 photos × 6 variants (21 CC0 photos added in item 1, `461da29`; the photo is its own
  reference for its degraded variants). "Other" below = the 513 non-photo cases, "photo" = 138.
- **Held out.** One source in three by a hash of its path (all variants of a source on the same
  side): 42 sources, 247 cases (11 of the 23 photos). Every search ran on the 69 training sources
  (404 cases) only; the held-out cases were scored once, on the final anchors.
- **Settings searched** (the automatic settings of §20.1 that move the output; the others have a
  flat response, research/07 §3, or are not size/fidelity choices): the three uses of today's
  Detail, measured apart with the new switches `--experiment detail_k0=…, detail_merge=…,
  detail_tolerance=…` (initial color count 8 + 40·d; color merging threshold (12 − 8·d)/100 Oklab;
  tracing tolerance 0.35 + 0.9·(1 − d) px; d allowed from −1 to 1.5), Min area (1…64 px),
  Smoothness, Geometry, Scale, Clean-up strength, and the switches of the costly stages (ellipses,
  symmetries, repeats) and the quality modes.
- **Objective.** J_k = mean ΔE + k · mean ln(nodes) (research/07 §2), each case weighing the same.
  One point of the front per k: coordinate descent from today's defaults, each round evaluating
  every ±1 grid step of every setting and the combination of the improving ones; two chains warm
  started along k (k = 0.25 → 0.15 → 0.1 → 0.06 toward the heavy end, 0.4 → 0.6 → 1 → 1.6 → 2.5 → 4
  toward the light end). About 500 configurations were scored, each a full release run (one process
  per source and configuration, driver kept outside the repository).
- **Front.** The anchors were then chosen along the front so that every setting moves monotonically
  from one anchor to the next (needed for a smooth interpolation), and scored on all 651 cases with
  the midpoint between each pair of anchors.

## 2. One-at-a-time responses (from today's defaults, all 651 cases)

ΔE mean / mean ln(nodes) / total MB, other and photo families (today: other 0.775 / 5.31 / 19.2,
photo 5.104 / 11.50 / 456):

| Setting | other | photo | Reading |
|---|---|---|---|
| merge d = 0 | 0.941 / 5.18 / 16.3 | 6.124 / 10.74 / 238 | the main lever for photos, both ways |
| merge d = 1.0 | 0.752 / 5.64 / 23.8 | 4.610 / 12.02 / 694 | saturates from 1.25: the threshold falls under the source merging (0.035) |
| Min area 1 | 0.774 / 5.82 / 70.2 | 4.469 / 12.73 / 1957 | the heavy end for photos only |
| Min area 16 | 0.805 / 5.22 / 14.4 | 5.589 / 11.11 / 322 | |
| k0 d = 0 / 1.5 | 0.818 / 0.769 | 5.316 / 5.047 | weak |
| tolerance d = 0 / 1.25 | 0.777 / 0.765 | 5.112 / 5.068 | weak; 1.25 costs +31 % bytes on other |
| Smoothness 0.1 | 0.767 | 5.085 | small gain everywhere |
| Geometry 0.25 | 0.771 | 5.095 | small gain on other |
| Clean-up 0.7 / 1.0 | 0.776 / 0.796 | 5.106 / 5.182 | lighter (−9 % / −22 % photo bytes) |
| Fast / Precise | 0.776 / 0.775 | 5.114 / 5.104 | no benchmark image reaches the 4 MP cap |
| ellipses, symmetries, repeats off | ±0.001 | 0 | quality-neutral; costly-stage switches belong to HQ, not to the slider |

## 3. The front (training sources)

Optima of the descent (J on the 404 training cases):

| k | Detail k0 | merge | tolerance | Min area | Smoothness | Geometry | Scale | Clean-up |
|---|---|---|---|---|---|---|---|---|
| 4 | 0.2 | −1.0 | 0.2 | 48 | 0.25 | 0.25 | 0.75 | 1.0 |
| 2.5 | 0 | 0 | 0.2 | 48 | 0.25 | 0.25 | 0.75 | 1.0 |
| 1.6 | 0 | 0.2 | 0.2 | 24 | 0.25 | 0.25 | 0.75 | 1.0 |
| 1.0 | 0.2 | 0.8 | 0.4 | 12 | 0.25 | 0.25 | 0.75 | 1.0 |
| 0.6 | 0.2 | 1.25 | 0.4 | 6 | 0.25 | 0.25 | 0.75 | 1.0 |
| 0.4 | 0.2 | 1.25 | 0.4 | 4 | 0.25 | 0.25 | 0.3 | 1.0 |
| 0.25 | 0.4 | 1.25 | 0.6 | 3 | 0.25 | 0.25 | 0.3 | 0.7 |
| 0.15 | 0.4 | 1.25 | 1.0 | 2 | 0.1 | 0.25 | 0.15 | 0.7 |
| 0.1 | 0.8 | 1.0 | 1.25 | 1 | 0.1 | 0.25 | 0.5 | 0.7 |
| 0.06 (stopped after 2 rounds) | 1.25 | 1.25 | 1.25 | 1 | 0.1 | 0.25 | 0.15 | 0.5 |
| *today* | 0.6 | 0.6 | 0.6 | 4 | 0.4 | 0.5 | 0.3 | 0.3 |

- **Geometry 0.25 at every k**, Smoothness 0.25 (0.1 at the heavy end): research/07 found the same;
  they are global retunings, not slider settings, but cost nothing to carry in the table.
- **The three parts of Detail move differently.** Color merging goes the whole way (−1 → 1.25), the
  tolerance stays tight (0.2–0.4, i.e. 1.07–0.89 px) until the heavy end, the initial color count
  stays low (16 seeds) until the heavy end. Today's single Detail ties them together, which is why
  splitting them pays.
- **Light end: Clean-up 1.0 and Scale 0.75** simplify colors and small regions for free; the
  lightest points reach Min area 48 and a merging threshold of 0.20 Oklab.
- **Heavy end: the grid limits.** Min area 1, the most seeds and the tightest tolerance; the heavy
  chain was stopped at k = 0.06 since every lever sat at its bound (further weight would need more
  than 64 palette sources).

## 4. Anchor table and the mapping (all 651 cases)

Parts of Detail translated into engine values: seeds = 8 + 40·d, merging threshold = (12 − 8·d)
Oklab ×100, tolerance = 0.35 + 0.9·(1 − d) px. Every setting is monotone from A0 to A9.

| Anchor (slider) | Seeds | Merge (ΔE) | Tolerance (px) | Min area | Smooth. | Scale | Clean-up |
|---|---|---|---|---|---|---|---|
| A0 (0 %) | 8 | 20 | 1.07 | 48 | 0.25 | 0.75 | 1.0 |
| A1 (10 %) | 8 | 16 | 1.07 | 32 | 0.25 | 0.75 | 1.0 |
| A2 (20 %) | 8 | 12 | 1.07 | 24 | 0.25 | 0.75 | 1.0 |
| A3 (30 %) | 16 | 8.8 | 1.07 | 16 | 0.25 | 0.75 | 1.0 |
| A4 (40 %) | 16 | 5.6 | 0.89 | 12 | 0.25 | 0.75 | 1.0 |
| A5 (50 %) | 16 | 2 | 0.89 | 6 | 0.25 | 0.5 | 1.0 |
| **A6 (60 %, default)** | 16 | 2 | 0.89 | 4 | 0.25 | 0.3 | 1.0 |
| A7 (70 %) | 24 | 2 | 0.71 | 3 | 0.25 | 0.3 | 0.7 |
| A8 (80 %) | 24 | 2 | 0.35 | 2 | 0.1 | 0.15 | 0.7 |
| A9 (100 %) | 48 | 2 | 0.13 | 1 | 0.1 | 0.15 | 0.5 |

Geometry 0.25 at every anchor. Today: 32 seeds, merge 7.2, tolerance 0.71 px, Min area 4,
Smoothness 0.4, Geometry 0.5, Scale 0.3, Clean-up 0.3. A merging threshold of 2 is under the source
merging (3.5): no agglomeration beyond the sources.

Measured (all 651 cases; "M" = the interpolated midpoint between two anchors):

| Point | ΔE mean | p95 | mean ln(nodes) | SVG MB | other ΔE / p95 | photo ΔE / p95 |
|---|---|---|---|---|---|---|
| A0 | 2.936 | 8.28 | 5.819 | 58 | 1.491 / 4.93 | 8.305 / 20.74 |
| M01 | 2.761 | 7.89 | 5.898 | 65 | 1.409 / 4.75 | 7.790 / 19.58 |
| A1 | 2.583 | 7.40 | 5.943 | 73 | 1.264 / 4.31 | 7.487 / 18.89 |
| M12 | 2.434 | 6.95 | 6.007 | 90 | 1.187 / 3.97 | 7.069 / 18.04 |
| A2 | 2.252 | 6.61 | 6.077 | 113 | 1.056 / 3.69 | 6.695 / 17.49 |
| M23 | 2.057 | 6.04 | 6.181 | 149 | 0.928 / 3.17 | 6.253 / 16.72 |
| A3 | 1.925 | 5.63 | 6.271 | 194 | 0.873 / 2.81 | 5.834 / 16.09 |
| M34 | 1.840 | 5.45 | 6.349 | 242 | 0.832 / 2.67 | 5.584 / 15.82 |
| A4 | 1.749 | 5.34 | 6.433 | 296 | 0.798 / 2.59 | 5.285 / 15.55 |
| M45 | 1.639 | 5.10 | 6.558 | 394 | 0.754 / 2.41 | 4.929 / 15.12 |
| A5 | 1.605 | 4.98 | 6.603 | 429 | 0.741 / 2.36 | 4.815 / 14.74 |
| *today* | *1.693* | *4.99* | *6.624* | *475* | *0.775 / 2.51* | *5.104 / 14.20* |
| M56 | 1.587 | 4.91 | 6.632 | 455 | 0.735 / 2.33 | 4.757 / 14.48 |
| **A6** | **1.566** | **4.82** | **6.676** | **502** | **0.728 / 2.32** | **4.681 / 14.11** |
| M67 | 1.515 | 4.68 | 6.799 | 664 | 0.713 / 2.30 | 4.494 / 13.53 |
| A7 | 1.489 | 4.63 | 6.864 | 770 | 0.705 / 2.29 | 4.403 / 13.35 |
| M78 | 1.438 | 4.40 | 7.018 | 1113 | 0.692 / 2.24 | 4.209 / 12.42 |
| A8 | 1.435 | 4.38 | 7.040 | 1162 | 0.691 / 2.22 | 4.200 / 12.39 |
| M89 | 1.318 | 3.92 | 7.657 | 3064 | 0.692 / 2.26 | 3.643 / 10.09 |
| A9 | 1.300 | 3.87 | 7.837 | 3541 | 0.691 / 2.27 | 3.561 / 9.82 |

- **Monotone**: from A0 to A9, through every midpoint, mean ln(nodes) and bytes grow and mean ΔE
  falls (p95 too, except a 0.05 rise of non-photo p95 between A8 and A9).
- **The curve is the trade-off.** The steps are largest at the light end (A0 → A3: ΔE −1.0 for
  ×3.3 bytes); past A8 only the photos gain (other ΔE flat at 0.69) while bytes triple.
- **Default (60 % = A6)**: no regression in either family at a similar size (+5.7 % bytes). The
  midpoint M56 (55 %) is lighter than today (455 MB, ln(nodes) +0.01) with ΔE 1.587, p95 4.91,
  better than today in both families except photo p95 (14.48 against 14.20).
- **Positions.** A0–A6 every 10 %, A7 at 70 %, A8 at 80 %, A9 at 100 %: the 80–100 % range is the
  photo regime (Min area 2 → 1, bytes ×3). Min area is interpolated geometrically and rounded, so
  between 80 % and 100 % it jumps from 2 to 1 at about 85 %; a fractional minimum area (or
  interpolating in bytes rather than in position) would smooth that part.

### Default against today, per category (all 651 cases)

| Category | cases | ΔE today → A6 | p95 | nodes |
|---|---|---|---|---|
| illustrations | 108 | 0.769 → **0.511** | 2.53 → 1.59 | 37 797 → 53 725 |
| photos | 138 | 5.104 → **4.681** | 14.20 → 14.11 | 21.47 M → 25.11 M |
| drawings | 3 | 9.316 → 9.161 | 35.22 → 34.57 | 287 513 → 272 621 |
| icons | 66 | 0.898 → 0.890 | 1.65 → 1.57 | 3 981 → 3 623 |
| signatures | 24 | 1.166 → 1.154 | 6.20 → 6.11 | 8 827 → 8 888 |
| emblems | 36 | 2.173 → 2.189 | 10.22 → 10.15 | 439 793 → 390 793 |
| pictograms | 30 | 0.337 → 0.347 | 0.36 → 0.38 | 1 913 → 1 880 |
| flags | 60 | 0.362 → 0.374 | 0.52 → 0.55 | 10 453 → 9 428 |
| logos | 90 | 0.506 → 0.519 | 1.10 → 1.19 | 49 275 → 41 218 |
| synthetic | 42 | 0.453 → 0.472 | 1.63 → 1.68 | 2 678 → 2 590 |
| lettering | 36 | 0.665 → 0.699 | 1.95 → 2.05 | 21 603 → 17 592 |
| pixel art | 18 | 0.043 → 0.043 | 0.23 → 0.23 | 2 646 → 2 646 |

The gain comes from illustrations (gradients and shading: no color agglomeration) and photos; logos,
lettering, flags and synthetic shapes lose 0.01–0.03 ΔE while getting 10–20 % lighter. Cases worse
by more than 10 % and 0.05: 60 of 513 non-photo cases (103 better) and 1 of 138 photos (49
better). The largest: `serif-headline@jpeg35` 0.24 → 0.55, `fluent-guitar-high-contrast@jpeg75`
0.14 → 0.44, `serif-headline@half` 0.78 → 1.18, `small-text@jpeg35` 0.69 → 1.13,
`04-thin-lines@half` 1.09 → 1.57, `coat-of-arms-of-germany@blur` 1.90 → 2.38: thin dark strokes on
JPEG or reduced inputs, which the stronger clean-up (1.0 instead of 0.3) and the merged colors
thin out.

## 5. Held-out sources

Scored once, after the anchors were fixed (train: 404 cases, held out: 247; ΔE / p95 / mean
ln(nodes)):

| Point | train | held out | held-out other (181 cases) | held-out photo (66 cases) |
|---|---|---|---|---|
| today | 1.465 / 4.25 / 6.32 | 2.066 / 6.20 / 7.13 | 0.818 / 2.77 / 5.46 | 5.489 / 15.59 / 11.70 |
| A0 | 2.698 / 7.80 / 5.53 | 3.325 / 9.06 / 6.29 | 1.465 / 4.51 / 5.12 | 8.425 / 21.56 / 9.50 |
| A2 | 2.003 / 5.96 / 5.78 | 2.659 / 7.68 / 6.56 | 1.069 / 3.63 / 5.19 | 7.017 / 18.79 / 10.33 |
| A4 | 1.492 / 4.46 / 6.13 | 2.170 / 6.77 / 6.92 | 0.846 / 2.94 / 5.32 | 5.800 / 17.28 / 11.31 |
| A5 | 1.372 / 4.18 / 6.28 | 1.985 / 6.29 / 7.13 | 0.782 / 2.66 / 5.43 | 5.284 / 16.26 / 11.77 |
| **A6** | 1.343 / 4.07 / 6.35 | **1.931 / 6.04 / 7.20** | **0.766 / 2.60 / 5.48** | **5.123 / 15.49 / 11.91** |
| A7 | 1.276 / 3.92 / 6.54 | 1.837 / 5.80 / 7.39 | 0.740 / 2.57 / 5.59 | 4.847 / 14.68 / 12.32 |
| A8 | 1.232 / 3.73 / 6.72 | 1.766 / 5.43 / 7.55 | 0.725 / 2.46 / 5.69 | 4.620 / 13.57 / 12.66 |
| A9 | 1.129 / 3.32 / 7.52 | 1.579 / 4.77 / 8.36 | 0.726 / 2.59 / 6.42 | 3.918 / 10.73 / 13.67 |

On the held-out sources the
default A6 improves on today by ΔE −0.135 (−6.5 %), p95 −0.16, at mean ln(nodes) +0.07: the same
size of gain as on the training sources (−0.122, −0.18, +0.03). The ordering of the anchors and the
monotone size hold on both sides. The in-sample bias is therefore small at the default; the held-out
set is still drawn from the same families and the same degradations.

## 6. HQ on or off

**Benchmark (all images ≤ 1.4 MP).** Fast (1 MP cap, no free ellipses, symmetries or repeats,
no erf localizer) against Balanced (4 MP): ΔE 0.776 against 0.775 on other, 5.114 against 5.104 on
photos, −8 % photo bytes (the three portrait photos are reduced). Precise = Balanced (no image
reaches 4 MP). The costly stages cost no measurable quality here.

**Time** (`perf`, 2 MP scenes, best of 3, `nice 19` on a loaded machine): Fast 466 / 617 / 529 /
716 ms, Balanced 703 / 1101 / 841 / 1204 ms (sharp / blurred noisy / JPEG / noisy JPEG): Balanced
costs 1.5–1.8× Fast. Along the slider (benchmark CPU time per photo case, under load, relative
only): A0 1.5 s, A6 2.4 s (today 2.0 s), A8 3.8 s, A9 7.8 s; non-photo cases are flat.

**Large photos** (default settings, best of 3 runs, peak memory; ΔE against the full-size photo):

| Photo (MP) | Fast (1 MP) | Balanced (4 MP) | Precise (8 MP) | Full resolution |
|---|---|---|---|---|
| butterfly (2.7) | 3.99 / 8.10, 0.8 s, 125 MB, 1.1 MB | 3.86 / 7.67, 1.9 s, 300 MB, 3.2 MB | = Balanced | = Balanced |
| iguana (9.8) | 4.89 / 12.74, 1.9 s, 331 MB, 5.0 MB | 3.72 / 8.15, 6.6 s, 1.1 GB, 15.9 MB | 3.79 / 7.47, 11.6 s, 1.6 GB, 21.5 MB | 3.79 / 7.47, 13.6 s, 1.9 GB, 25.2 MB |
| door (11.7) | 5.50 / 15.57, 4.2 s, 458 MB, 6.9 MB | 4.25 / 10.19, 17.1 s, 1.8 GB, 28.0 MB | 3.68 / 7.99, 32.1 s, 3.1 GB, 49.7 MB | 3.57 / 7.48, 45.5 s, 4.5 GB, 72.7 MB |
| pomegranate (6.0) | 3.70 / 7.62, 2.2 s, 209 MB, 2.3 MB | **3.36 / 6.70**, 6.8 s, 603 MB, 5.4 MB | 3.86 / 7.23, 8.9 s, 733 MB, 6.1 MB | = Precise |

(ΔE mean / p95, time, peak memory, SVG size.)

- More resolution helps p95 on the two largest photos (door 10.2 → 7.5) at 2.7× the time, 2.5× the
  memory and 2.6× the bytes, but the pomegranate is **worse** at full resolution than at 4 MP (ΔE
  3.36 → 3.86): the unexplained full-resolution gap of ALGORITHM.md §12.7 shows up again.
- Memory at full resolution reaches 4.5 GB natively on 11.7 MP: beyond what a browser tab allows.

**Recommendation for item 5.** HQ off (web default): Balanced as today (4 MP cap, every stage),
with the slider as measured; if a time budget is needed, cap the heavy end (positions above 80 %
behave as 80 % on images above 1 MP), since A9 is 3× slower than the default on photos. HQ on
(desktop default): every stage and the 8 MP cap of Precise; full resolution only after the
full-resolution gap is explained (until then it is not reliably better and costs 1.5× more time and
memory than 8 MP). Fast's switches (ellipses, symmetries, repeats, erf) can stay as the reduced
costly stages of HQ off on images above 4 MP, where they buy 3–4× in time.

## 7. Risks and open points

1. **Photo weight.** Photos are 21 % of the cases but, with ΔE about 5 against 0.8, drive most of
   the mean: the anchors favor photo fidelity (no color agglomeration from 50 % up). Logos and
   lettering lose 0.01–0.03 ΔE at the default for 10–20 % fewer nodes; 60 non-photo cases are worse
   by more than 10 % (thin dark strokes on JPEG and reduced inputs, §4). A relative objective (mean
   ln ΔE) or a per-family constraint would shift the default toward logos; Clean-up 1.0 is the first
   suspect for the stroke cases (front points with Clean-up 0.7 exist at a similar size).
2. **One table for every image.** Per-image optima scatter (research/07 §4); the slider lets the
   user move along the curve, but the default is a compromise.
3. **Granularity.** Min area is an integer: between 80 % and 100 % the size jumps (×2.6 bytes from
   M78 to M89). A fractional or area-relative minimum would make the heavy end smoother.
4. **Heavy end bounded by the palette.** At A9 every lever is at its bound (64 sources); heavier
   points need more sources, with the memory cost of photos (ALGORITHM.md §19).
5. **Held out but not independent.** Same families, same degradations, one random split; the 23
   photos are 960 px wide, so the photo regime above 1 MP is measured only on the four large photos
   of §6.
6. **Timings** were taken with the sweeps' processes running or at `nice 19` on a loaded machine;
   ratios are reliable, absolute times are not.
7. **Old saved settings.** Today's `detail: 0.6` must map to the 60 % position (A6), which changes
   their output; manual values of the driven settings must stay manual (item 4).
