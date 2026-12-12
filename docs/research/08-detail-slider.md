# 08 — The Detail slider: a measured fidelity/size curve

Round 4, item 3 (docs/UI.md §7). The Simple tab's single **Detail** slider (0–100 %) should go from
the lightest SVG to the most detailed one, each position being a point of a measured Pareto front of
fidelity (ΔE mean, p95) against size (nodes, bytes), with every automatic setting of
docs/ALGORITHM.md §20.1 optimized jointly. This note gives the measured front, the anchor table, the
held-out check, the recommended mapping, the HQ comparison and the risks. Nothing is wired yet.

**Revised after review: see §8** (default A6′ with Clean-up 0.7 and a fractional Min area
4.5; SVG/PNG-24 size ratio; HQ memory cap; wired in §8.5).

**Recommendation (first version).** Ten anchors (table in §4) from 88 kB to 5.4 MB per case on average (nodes ×64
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

## 8. Revision after review (items 3b, 3c, 3d)

The operator's decisions on the first version: protect thin strokes cheaply (a large recalibration is
left to the detail triage, docs/UI.md §3.2), make the minimum area fractional, add the size of the
input as a lossless PNG-24 as a size reference beside nodes and bytes, and set a coherent memory
limit for HQ.

### 8.1 Size against a PNG-24

`eval` now reports, per case, **SVG bytes / bytes of the input encoded as a lossless PNG** (RGB, or
RGBA when the input has transparency; the `image` crate's PNG encoder with its default compression
and adaptive filtering, deterministic), with its mean, median, p95 and the share of cases above 1
per family, variant and overall, in the console, `report.json` and `index.html`; the comparison
with a baseline gives the change of the median and of the share above 1, the time and the cases worse
by more than 10 %. The principle (docs/ALGORITHM.md §20.3): a vectorization simplifies, so its SVG is
expected to be lighter than the PNG of the same image; a ratio above 1 means the SVG describes the
image's texture rather than its drawing. The reference is the input as given: a noisy input makes a
large PNG, so the `noise` variant has a low ratio (median 0.04 today) and the ratio compares images
of the same variant best.

Median ratio (share of cases above 1) per category, today and at three anchors:

| Category | cases | today | A0 (0 %) | A6′ (60 %) | A9 (100 %) |
|---|---|---|---|---|---|
| pictograms | 30 | 0.140 (0 %) | 0.131 (0 %) | 0.135 (0 %) | 0.185 (7 %) |
| synthetic | 42 | 0.170 (0 %) | 0.137 (0 %) | 0.174 (0 %) | 0.432 (26 %) |
| logos | 90 | 0.227 (10 %) | 0.146 (2 %) | 0.211 (8 %) | 0.620 (42 %) |
| icons | 66 | 0.232 (0 %) | 0.187 (0 %) | 0.225 (0 %) | 0.568 (35 %) |
| flags | 60 | 0.235 (8 %) | 0.121 (5 %) | 0.230 (5 %) | 0.382 (20 %) |
| illustrations | 108 | 0.267 (4 %) | 0.116 (0 %) | 0.373 (6 %) | 1.301 (61 %) |
| pixel art | 18 | 0.300 (0 %) | 0.300 (0 %) | 0.300 (0 %) | 0.300 (0 %) |
| lettering | 36 | 0.387 (28 %) | 0.321 (8 %) | 0.344 (19 %) | 0.624 (33 %) |
| signatures | 24 | 0.447 (21 %) | 0.375 (17 %) | 0.422 (17 %) | 0.435 (21 %) |
| emblems | 36 | 1.125 (56 %) | 0.368 (6 %) | 0.999 (47 %) | 4.957 (75 %) |
| photos | 138 | 2.797 (93 %) | 0.270 (0 %) | 3.352 (97 %) | 18.823 (100 %) |
| drawings | 3 | 3.426 (100 %) | 1.192 (67 %) | 3.065 (100 %) | 9.005 (100 %) |

- At the default the median stays well below 1 for logos (0.21), icons (0.23), illustrations (0.37)
  and lettering (0.34); emblems sit at 1.0, as today.
- **Photos pass 1 between A2 and A3 (about 27 % of the slider)**: median 0.64 at A2, 0.83 at the
  midpoint, 1.14 at A3; 3.35 at the default (today 2.80) and 18.8 at A9. Engravings are above 1
  everywhere but A0. The non-photo cases stay well below 1 in median up to A8 (0.32); at A9
  illustrations reach 1.30 and emblems 4.96. So the upper half of the slider is a photo regime where the SVG is heavier
  than the PNG; the default is already there for photos, as today's default is. A photo default
  below 1 would sit at about 25 %, with photo ΔE about 6.3 instead of 4.6: a choice for the
  detail triage and the image-type-free design to revisit, not changed here.

### 8.2 Thin strokes: the cheap protective change

The strokes regress mostly through the clean-up at 1.0 (one-at-a-time from today: Clean-up 1.0
alone makes 77 cases worse by >10 % and >0.05, 0.7 makes 27). At the default, Clean-up 1.0 → 0.7
and Min area 4 → 4.5 (fractional, §8.3, to give back part of the size):

| Default | ΔE mean | p95 | nodes | SVG MB | SVG/PNG median | > 1 | worse >10 % (and >0.05) | other ΔE / p95 / MB | photo ΔE / p95 / MB |
|---|---|---|---|---|---|---|---|---|---|
| today | 1.693 | 4.99 | 22.33 M | 475 | 0.377 | 28 % | — | 0.775 / 2.51 / 19 | 5.104 / 14.20 / 456 |
| A6 (first version) | 1.566 | 4.82 | 25.92 M | 502 | 0.389 | 27 % | 88 (61) | 0.728 / 2.32 / 17 | 4.681 / 14.11 / 485 |
| A6 + Clean-up 0.5 | 1.550 | 4.86 | 31.04 M | 596 | 0.442 | 29 % | 44 (32) | 0.718 / 2.36 / 20 | 4.646 / 14.13 / 576 |
| A6 + Clean-up 0.7 | 1.540 | 4.81 | 29.18 M | 563 | 0.405 | 29 % | 53 (35) | 0.710 / 2.33 / 19 | 4.626 / 14.06 / 544 |
| A6 + Clean-up 0.7, merge 1.0 | 1.555 | 4.84 | 28.28 M | 547 | 0.398 | 28 % | 52 (34) | 0.716 / 2.36 / 19 | 4.672 / 14.06 / 529 |
| A6 + Clean-up 0.7, Min area 5 | 1.562 | 4.91 | 26.12 M | 504 | 0.393 | 27 % | 53 (37) | 0.715 / 2.34 / 17 | 4.711 / 14.46 / 487 |
| **A6′ = A6 + Clean-up 0.7, Min area 4.5** | **1.542** | **4.82** | 28.16 M | 543 | 0.393 | 28 % | **51 (35)** | 0.711 / 2.33 / 18 | 4.634 / 14.08 / 525 |

A6′ is the new default: ΔE −8.9 % and p95 −0.17 against today; non-photo images are lighter than
today (18 MB against 19, nodes −1 %) and better (0.711 against 0.775); photos gain 0.47 ΔE for
+15 % bytes; the cases worse by more than 10 % and 0.05 fall from 61 to **35 of 513** non-photo
cases (none among the photos), 51 by the plain 10 % rule. The ≤ 15 target is not reached; as
decided, the rest is left to the detail triage. Held out (14 of the 35 are held-out cases):

| | train (404): ΔE / p95 / nodes / MB / SVG/PNG median | held out (247) | held-out other (181) | held-out photo (66) |
|---|---|---|---|---|
| today | 1.465 / 4.25 / 9.18 M / 195 / 0.329 | 2.066 / 6.20 / 13.16 M / 280 / 0.525 | 0.818 / 2.77 / 8 MB / 0.297 | 5.489 / 15.59 / 272 MB / 3.04 |
| A6′ | 1.325 / 4.06 / 11.68 M / 224 / 0.341 | **1.899 / 6.07** / 16.47 M / 319 / 0.529 | 0.749 / 2.65 / 7 MB / 0.323 | 5.050 / 15.45 / 312 MB / 3.56 |

**Remaining regressed cases at A6′** (worse than today by >10 % and >0.05 ΔE), input for the detail
triage:

- logos (9): `mercedes-benz-free-logo@jpeg75` 0.29 → 0.41; `kellogg-s-logo@blur` 0.55 → 0.62,
  `@half` 0.54 → 0.61; `volkswagen-logo-2019@noise` 0.37 → 0.50; `ford-logo-vector@jpeg35` 0.64 →
  0.72; `nasa-logo@half` 0.78 → 0.88; `ibm-logo@half` 0.95 → 1.22, `@jpeg35` 0.39 → 0.46, `@jpeg75`
  0.28 → 0.37.
- icons (7): `lucide-settings@jpeg35` 1.04 → 1.37, `@noise` 1.28 → 1.42; `phosphor-camera-duotone@half`
  1.58 → 1.78; `lucide-house@blur` 1.23 → 1.37, `@jpeg35` 0.56 → 0.65; `phosphor-rocket-duotone@noise`
  1.26 → 2.11; `phosphor-tree-fill@jpeg75` 0.43 → 0.49.
- illustrations (5): `noto-1f4a1@blur` 0.37 → 0.44; `fluent-guitar-high-contrast@jpeg75` 0.14 → 0.43;
  `fluent-bicycle-flat@blur` 0.40 → 0.59; `fluent-cat_face-flat@half` 0.31 → 0.41;
  `fluent-owl-high-contrast@jpeg35` 0.40 → 0.46.
- flags (4): `us@noise` 0.72 → 0.81; `np@jpeg35` 0.20 → 0.28; `ch@jpeg35` 0.34 → 0.40; `kr@half`
  0.43 → 0.67.
- lettering (4): `small-text@jpeg35` 0.69 → 1.01; `script-cafe@blur` 0.40 → 0.53;
  `serif-headline@half` 0.78 → 1.16; `emblem-badge@jpeg35` 0.35 → 0.44.
- emblems (2): `great-seal-of-the-united-states-obverse@noise` 2.46 → 2.72;
  `coat-of-arms-of-germany@blur` 1.90 → 2.41.
- pictograms (2): `apple-logo-black@jpeg75` 0.24 → 0.39; `radiation-warning-symbol@blur` 0.23 → 0.34.
- synthetic (2): `04-thin-lines@half` 1.09 → 1.62; `07-chart@blur` 0.41 → 0.54.

Nearly all are degraded inputs (JPEG, half size, blur, noise) with thin dark strokes, narrow gaps or
small text: the merged colors and the stronger clean-up thin them out.

### 8.3 Fractional minimum area and the revised anchors

`minAreaPx` is now a real number (`e042f0e`): the regions
smaller than its whole part merge as before, and of the regions of exactly its whole part, the
fractional share closest in color to the neighbor they touch most merge too. Whole values are
bit-identical (651 cases). The anchor table of §4 is unchanged except A6 → A6′ (Clean-up 0.7, Min
area 4.5); the midpoints now interpolate the minimum area geometrically without rounding. Every
column, all 651 cases (time: CPU seconds summed over the cases, measured under varying load: a
rough guide only):

| Point | ΔE mean | p95 | nodes | SVG MB | SVG/PNG-24 median | > 1 | worse >10 % (and >0.05) | time s |
|---|---|---|---|---|---|---|---|---|
| today | 1.693 | 4.99 | 22.33 M | 475 | 0.377 | 28 % | 0 (0) | 331 |
| A0 | 2.936 | 8.28 | 2.63 M | 58 | 0.191 | 2 % | 436 (409) | 269 |
| M01 | 2.762 | 7.89 | 2.98 M | 65 | 0.206 | 3 % | 425 (398) | 180 |
| A1 | 2.583 | 7.40 | 3.38 M | 73 | 0.223 | 3 % | 413 (385) | 286 |
| M12 | 2.432 | 6.94 | 4.21 M | 90 | 0.237 | 4 % | 405 (373) | 190 |
| A2 | 2.252 | 6.61 | 5.40 M | 113 | 0.269 | 6 % | 389 (356) | 303 |
| M23 | 2.054 | 6.03 | 7.20 M | 149 | 0.279 | 12 % | 361 (325) | 209 |
| A3 | 1.925 | 5.63 | 9.51 M | 194 | 0.289 | 16 % | 326 (286) | 336 |
| M34 | 1.836 | 5.44 | 11.98 M | 243 | 0.308 | 20 % | 245 (201) | 231 |
| A4 | 1.749 | 5.34 | 14.85 M | 296 | 0.332 | 22 % | 195 (151) | 372 |
| M45 | 1.640 | 5.11 | 20.14 M | 391 | 0.360 | 25 % | 149 (96) | 257 |
| A5 | 1.605 | 4.98 | 22.19 M | 429 | 0.373 | 26 % | 123 (76) | 412 |
| M56 | 1.582 | 4.93 | 24.19 M | 467 | 0.372 | 26 % | 89 (56) | 272 |
| **A6′ (default)** | 1.542 | 4.82 | 28.16 M | 543 | 0.393 | 28 % | 51 (35) | 257 |
| M67 | 1.505 | 4.68 | 34.03 M | 661 | 0.427 | 29 % | 51 (35) | 280 |
| A7 | 1.489 | 4.63 | 39.30 M | 770 | 0.463 | 31 % | 54 (35) | 513 |
| M78 | 1.442 | 4.41 | 50.45 M | 995 | 0.471 | 33 % | 55 (35) | 317 |
| A8 | 1.435 | 4.38 | 57.09 M | 1162 | 0.496 | 35 % | 54 (36) | 586 |
| M89 | 1.336 | 4.00 | 110.76 M | 2294 | 0.755 | 44 % | 59 (42) | 443 |
| A9 | 1.300 | 3.87 | 169.01 M | 3541 | 1.160 | 52 % | 69 (55) | 1147 |

- Monotone at every anchor and midpoint in nodes, bytes and median SVG/PNG, and decreasing in ΔE
  and p95. Between A8 and A9 the size now grows smoothly (1162 → 1696 → 2294 → 2900 → 3541 MB at 0,
  ¼, ½, ¾ and 1 of the way) instead of jumping at the rounding of the minimum area.
- "Worse by >10 %" counts against today's default, so it is large at the light end by design (A0
  simplifies on purpose).

### 8.4 HQ: a memory-coherent pixel cap

Peak memory and quality against the pixel cap, `quality precise` (every stage), on the four large
photos; native = max resident set of `openvectorizer convert` (`/usr/bin/time`), best of two
runs at `nice 19`:

| Photo (MP) | 2 Mi px | 4 Mi px | 6 Mi px | 8 Mi px |
|---|---|---|---|---|
| butterfly (2.7) | 3.83 / 7.54, 232 MB, 1.5 s | 3.86 / 7.67, 301 MB, 2.0 s | = 4 Mi px | = 4 Mi px |
| iguana (9.8) | 4.47 / 10.36, 594 MB, 3.8 s | 3.72 / 8.15, 1119 MB, 6.9 s | 3.66 / 7.73, 1414 MB, 9.6 s | 3.79 / 7.47, 1634 MB, 12.5 s |
| door (11.7) | 4.80 / 12.66, **850 MB**, 8.4 s | 4.25 / 10.19, 1797 MB, 18.5 s | 3.86 / 8.63, 2549 MB, 27.5 s | 3.68 / 7.99, 3132 MB, 35.0 s |
| pomegranate (6.0) | 3.46 / 7.06, 308 MB, 4.0 s | 3.36 / 6.70, 605 MB, 7.4 s | 3.86 / 7.23, 734 MB, 9.6 s (full size) | = 6 Mi px |

(ΔE mean / p95, peak memory, time.) WASM (node, the same engine, linear memory after the
vectorization of the door): **752 MiB at 2 Mi px, 1607 MiB at 4 Mi px, 2281 MiB at 6 Mi px**
(process 958 / 1859 / 2639 MiB): the browser needs about as much as the native build.

**Rule** (operator): the HQ cap is the largest cap whose peak memory stays ≤ 1 GB [budget] for the
worst image and that is not worse in quality than the next smaller cap. **Result: 2 Mi px** (door
850 MB native, 752 MiB WASM; 4 Mi px already needs 1.8 GB native and 1.6 GiB in WASM). Quality at
2 Mi px is not worse than at 1 Mi px (iguana 4.47 against 4.89 at the Fast cap, door 4.80 against
5.50).

**The rule conflicts with today's web default**: Balanced (4 Mi px) itself exceeds 1 GB on two of the
four photos (1.1 and 1.8 GB native, 1.6 GiB WASM), so an HQ cap of 2 Mi px would make HQ *on* trace
large photos at a lower resolution than HQ *off*. **Applied (deviation, to be confirmed):** HQ off
keeps today's Balanced budget (4 Mi px, as instructed) and drops the costly stages of the Fast mode
(free ellipses, symmetries, repeats, erf localization) on images above 1 Mi px, which cost no
measurable quality on the benchmark (§2) and save 1.5–1.8× in time; HQ on keeps every stage at the
same 4 Mi px cap, the largest that is not below HQ off. No cap above 4 Mi px is offered (the desktop
app's doubled caps go), since every larger cap breaks the memory budget further. Lowering both to
2 Mi px is the operator's call: it would meet the 1 GB budget at a cost of ΔE +0.75 on the iguana
and +0.55 on the door.

**Memory per megapixel is excessive and follows the output, not the pixels**: the peak tracks the
node count far more than the pixel count (about 1.4–1.8 kB of peak per output node: door 2 Mi px
850 MB for 639 k nodes, iguana 4 Mi px 1119 MB for 635 k nodes, butterfly 2.7 MP 301 MB for 135 k
nodes). The consumers measured in P8 (ALGORITHM.md §12.7, a 3.7 MP photo): analysis 166 MB, topology
357 MB, then the fitting loop up to 1.2 GB, of which about 210 MB is the span memo; the fitting loop
keeps the points and the memo of every boundary until the end. The heavy slider positions raise the
memory with the nodes (A9 has 6× the nodes of A6′). To address later: free each boundary's points
and memo once it is fitted, and cap the memo; not done in this round.

### 8.5 Wired (items 4–7b)

The engine reads the anchor table (docs/ALGORITHM.md §20.2). At the default it reproduces the
measured A6′ on every case (651 of 651 identical before the HQ budget and the pixel-art trigger
were added). Final default against the previous baseline (all 651 cases; time is the CPU time
summed over the cases at `--jobs 2`, a rough guide):

| | ΔE mean | p95 | nodes | SVG MB | SVG/PNG-24 median | > 1 | worse >10 % (and >0.05) | time s |
|---|---|---|---|---|---|---|---|---|
| previous default | 1.693 | 4.99 | 22.33 M | 475 | 0.377 | 28 % | — | 230 |
| slider at 60 % (HQ off) | **1.543** | **4.82** | 28.19 M | 544 | 0.393 | 28 % | 52 (36) | 254 |

Two changes beyond A6′:

- **HQ off on large images.** The three photos analyzed above 1 Mi px (15 cases) skip the free
  ellipses, symmetries, repeats and the erf localizer: ΔE −0.003 to 0, bytes +0.1 to +0.3 %. At the
  same 4 Mi px cap, the time saved on the 2 MP `perf` scenes is 2–5 % only (sharp 708 → 694 ms,
  noisy 1111 → 1054, JPEG 848 → 812, noisy JPEG 1217 → 1169); the 1.5–1.8× of the former Fast mode
  came from its 1 Mi px cap.
- **Pixel art on small images.** With the side test alone (≤ 64 px), 16 small antialiased icons
  of the benchmark (`@half` icons at 64 px, the synthetic small icon) became pixel art: p95 +2 to
  +17 each, ΔE up to +2.6. Their distinct opaque colors (94 to 2191) separate them from sprites, so
  the automatic trigger also requires at most 64 colors [taste]. Two synthetic cases stay pixel art
  (`06-small-icon` clean, 35 colors: ΔE +0.015, p95 −1.39; at half size, 24 px: ΔE +0.26), with
  larger files (+350 % and +520 % on files of a few hundred bytes).
