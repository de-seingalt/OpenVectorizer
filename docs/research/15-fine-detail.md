# 15 — Fine detail and the clean-up: noise or significant detail?

A study of the operator's input of 2026-12-15, after the linear chain of research 14 was adopted:

1. Cleaning clean graphics turned out better (phosphor rocket 1.25 → 0.33 ΔE): there is no rule
   "sharp drawings are never cleaned"; measured results decide.
2. A clean-up erases fine details; the engine must tell noise from significant detail. On the
   sailboats photo a too-strong clean-up makes the shrouds disappear. Idea: a light local AI model
   that recognizes what the image is made of and sets the automatic settings coherently.
3. The precision drop of the JPEG-texture relevance on the chain (42 %) is fine tuning.

With the open points of research 14 §8.1: the three engravings lose salient zones when cleaned at
0.7, and seven clean graphics have their antialiasing read as noise of 3–10 codes.

**Nothing in the engine changed.** The measurements come from a dev command in `crates/cli`
(`finedetail`, `crates/cli/src/finebench.rs`) and a switch of the `eval --pre-clean` harness
(`FINE_PROTECT`, `FINE_PROTECT_MODE`), both on the worktree branch only (§8). The note ends with an
ordered plan for approval (§7).

**Summary.**

- The Preparation clean-up is **not** what removes the sailboat's rigging at the default: it keeps
  89–95 % of the thin ridges of the boat and 97 % of their contrast at 0.7 (82–91 %, 93 % at 1.0).
  The rigging is lost in the **vector** stages, and much more at the light end of Detail (§1.2).
- Across the benchmark, the clean-up costs the **faint** thin lines (line contrast under 0.05 L):
  photos keep 49 % of them at 0.7 and 34 % at 1.0; the strong ones hold (§1.3).
- No single signal measured before the clean-up separates noise ridges from real thin lines on
  photos (best AUC 0.67–0.75, length); on noisy graphics contrast and the a contrario test do
  (AUC 0.94–0.96); on JPEG none does (0.55–0.62) (§2).
- Protecting the ridges from the clean-up (keeping the input there, or smoothing along them) does not
  improve the benchmark (§3).
- A **two-level noise signal** (noise measured away from strong steps, and at the clipped levels)
  separates the noisy graphics from the clean ones **without error** on the benchmark (85 / 85 each
  side), recognizes the engravings and the antialiased icons as clean, and finds the eleven noisy
  black-and-white drawings the noise model misses (§4).
- A local AI model: technically possible (TEED, 58 k parameters, MIT weights; or a tiny classifier
  we train ourselves), but nothing it would decide is shown to be missing from the measured
  signatures, its determinism costs a hand-written runtime, and research 07 measured that an image
  type adds little and that its mistakes cost more than no type. **Not recommended now**; a
  measured trial as a dev-only comparison is proposed (§5).

## 1. Where the thin structures are lost

### 1.1 Method

`openvectorizer finedetail` runs, for each case, the engine's own edge detection (Steger ridges
included, §5.7 of ALGORITHM.md) on the input with its own analysis, then on the input cleaned at
0.5, 0.7 and 1.0 with the noise model of the image before the clean-up (what the chain does).
Reference ridge points: those of the clean render for a degraded variant of a ground-truth SVG
(or of the clean photo for a degraded photo), those of the input itself otherwise. Per case:

- **recall**: share of the reference ridge points with a ridge point of the cleaned image within
  one pixel;
- **contrast kept**: median over the reference points of the line contrast after / before, the
  line contrast being L at the center minus the mean of L 2 px away on both sides, along the
  ridge normal (Oklab L, composited over white);
- **faint**: the same on the points whose line contrast is under 0.05 L (about the bilateral color
  scale σ_c = 0.05 at 0.7, 0.065 at 1.0);
- edge points and chains of 8 points or more, against the input.

### 1.2 The sailboats

`testdata/corpus/photos/sunset-key-and-sailboats-florida-2025.jpg` (960 × 500, recognized as JPEG:
cleaned at 1.0 / 0.7 / 0.5 in the light / middle / detailed bands). Region of the schooner's masts
and rigging (x 520–640, y 235–322): 401 ridge points, 223 of them in chains that pass the a contrario
gate of §2 ("significant").

Raster, after the clean-up:

| Strength | recall | recall (significant) | contrast kept | contrast kept (significant) |
|---|---|---|---|---|
| 0.35 | 0.91 | 0.94 | 0.99 | 0.99 |
| 0.5 | 0.91 | 0.94 | 0.98 | 0.98 |
| 0.7 (default) | 0.89 | 0.95 | 0.97 | 0.98 |
| 1.0 (light band) | 0.82 | 0.91 | 0.93 | 0.95 |

Vector output (the SVG rendered at the source size, ridges detected on the render, recall and
contrast of the same reference points; ΔE against the source):

| Run | ΔE | nodes | recall | recall (significant) | contrast kept (significant) | salient lost |
|---|---|---|---|---|---|---|
| default (Detail 0.6, clean-up 0.7) | 3.90 | 135,798 | 0.61 | 0.72 | 0.75 | 0 / 25 |
| default, no clean-up | 3.95 | 155,913 | 0.62 | 0.68 | 0.75 | 0 |
| default, clean-up 1.0 | 4.03 | 135,144 | 0.55 | 0.66 | 0.80 | 1 |
| light (Detail 0.2, clean-up 1.0) | 6.71 | 13,027 | 0.39 | 0.52 | 0.70 | 5 |
| light, clean-up 0.7 | 6.07 | 21,108 | 0.30 | 0.40 | 0.69 | 5 |
| detailed (Detail 0.9, clean-up 0.5) | 2.95 | 509,432 | 0.70 | 0.72 | 0.87 | 0 |

Reading: the clean-up at the default keeps the boat's thin ridges (0.95 of the significant ones);
the vector output keeps 0.72 of them **with or without** the clean-up (0.68 without). At the light
end of Detail the output keeps half, and a gentler clean-up there does not help (0.40 at 0.7 against
0.52 at 1.0: the stronger clean-up gives the palette cleaner, longer regions). What removes the
rigging is the vector side of Detail, §1.4. The masts and booms survive at every Detail; the
rigging lines go first (crops of the source, the prepared images and the renders were read as
images; not committed).

### 1.3 The benchmark

Means over the cases (687-case benchmark minus pixel art, variants clean, JPEG q75 and q35, noise;
446 cases). Columns: recall · contrast kept, all reference points then faint ones; edge chains of
8 points or more against the input.

| Set | n | 0.5 | 0.7 | 1.0 | faint 0.7 | faint 1.0 | long chains 0.7 / 1.0 |
|---|---|---|---|---|---|---|---|
| engravings (clean) | 3 | 0.89 · 0.98 | 0.88 · 0.98 | 0.83 · 0.95 | 0.75 · 0.86 | 0.69 · 0.75 | −1.9 % / −4.1 % |
| photos clean (JPEG sources) | 26 | 0.77 · 0.92 | 0.72 · 0.88 | 0.61 · 0.77 | 0.49 · 0.71 | 0.34 · 0.53 | −12.2 % / −20.8 % |
| photos q75, against the clean photo | 26 | 0.65 / 0.70 · 0.93 | 0.62 / 0.70 · 0.90 | 0.55 / 0.70 · 0.79 | 0.42 · 0.75 | 0.32 · 0.58 | −8.7 % / −16.1 % |
| photos noise, against the clean photo | 26 | 0.73 / 0.77 · 0.93 | 0.70 / 0.77 · 0.90 | 0.62 / 0.77 · 0.78 | 0.47 · 0.75 | 0.36 · 0.57 | −11.3 % / −23.8 % |
| graphics JPEG q35 (cleaned ones) | 49 | 0.53 / 0.56 · 0.93 | 0.52 / 0.56 · 0.91 | 0.50 / 0.56 · 0.86 | 0.36 · 0.84 | 0.35 · 0.70 | −2.5 % / −5.0 % |
| graphics noise (cleaned ones) | 74 | 0.54 / 0.57 · 0.96 | 0.54 / 0.57 · 0.95 | 0.52 / 0.57 · 0.91 | 0.31 · 0.88 | 0.30 · 0.57 | −3.5 % / −7.3 % |
| clean graphics cleaned (7 icons, badge, note) | 7 | 0.42 / 0.43 · 1.00 | 0.41 / 0.43 · 1.00 | 0.40 / 0.43 · 1.00 | 0.29 · 0.46 | 0.29 · 0.40 | −1.0 % / 0 |

(For the degraded variants, "a / b" is the recall after the clean-up / on the degraded input before
it: the clean-up never adds back a truth ridge the degraded input had lost; with the noise model of
the image before the clean-up, the thresholds do not drop.)

**Answer to A.** The bilateral clean-up removes thin structure in proportion to its contrast
relative to σ_c: strong lines (masts, engraving lines, icon strokes) keep 88–100 % of their contrast
and 83–95 % of their ridge points even at 1.0; **faint** lines (under 0.05 L) keep 71–88 % of their
contrast at 0.7 and 53–75 % at 1.0, and on photos half of the faint ridges disappear at 0.7, two
thirds at 1.0. The losses grow with the strength: **1.0, the light band, is where the clean-up
itself becomes a detail filter** (photos: −21 % long chains, ridges 0.61 at 1.0 against 0.72 at
0.7). On the engravings the clean-up keeps 88 % of the hatching ridges and 98 % of their contrast
at 0.7, but their salient zones go (research 14 §8.1: 2 → 3, 0 → 1, 1 → 3): the zones are lost in
the palette, as on the sailboats, not by the ridges.

### 1.4 The vector stages at the light end of Detail

The sailboats again, from the light setting (Detail 0.2), one part of Detail set back to the
value it has at the default (Detail 0.6), the others left at the light values:

| Run | ΔE | nodes | recall (significant) | contrast kept (significant) |
|---|---|---|---|---|
| light (minimum area 24 px, merge 0, k₀ 0, palette smoothing 1.0, clean-up 1.0, Scale 0.75) | 6.71 | 13,027 | 0.52 | 0.70 |
| + clean-up 0.7 | 6.07 | 21,108 | 0.40 | 0.69 |
| + palette smoothing 0.7 | 6.02 | 21,584 | 0.47 | 0.72 |
| + Scale 0.3 | 6.71 | 13,212 | 0.51 | 0.71 |
| + tolerance 0.4 | 6.71 | 13,071 | 0.52 | 0.71 |
| + k₀ 0.2 | 6.53 | 17,161 | 0.36 | 0.65 |
| + merge 1.25 | 5.10 | 30,029 | 0.61 | 0.67 |
| **+ minimum area 4.5 px** | 6.46 | 21,367 | **0.63** | 0.76 |
| default (all parts) | 3.90 | 135,798 | 0.72 | 0.75 |

The rigging is lost at the light end to the **minimum area** (a one-pixel line split into short
regions of a few pixels each falls under 24 px) and to the **color merging** (the line's color joins
the water's); neither the clean-up nor Scale's small-region merges matter. A thinner clean-up even
loses more (0.40), because the stronger one leaves the palette longer, cleaner regions. What
protects a shroud is therefore a **thin-structure guard in the vector stages**: a palette region
that carries a significant ridge (a thin-stroke guide) is not removed by the minimum area and not
merged by color (§7 item 4).

## 2. Signals before the clean-up: noise or significant detail?

### 2.1 Method

Every ridge chain of every degraded case (graphics JPEG q75, q35 and noise; photos the same) is
labeled **real** when at least half its points lie within one pixel of a ridge of the clean image
(the ground-truth render, or the clean photo), **noise** otherwise: 29,452 graphics chains and
301,112 photo chains. Signals, all measured on the input before the clean-up:

| Signal | Definition |
|---|---|
| length | points of the chain |
| contrast | mean \|Steger contrast\| (Oklab L) |
| coherence | mean structure-tensor coherence (λ₁ − λ₂)/(λ₁ + λ₂), gradient σ 1, integration σ 2 |
| a contrario | −log₁₀ NFA = −log₁₀ N_chains − (L/2) log₁₀ H(μ), μ the 10th percentile of the Hessian line response along the chain, H the share of the image's pixels at least as strong (research 13 §4.5, on the line response) |
| SNR | contrast over the noise of L at mid gray, × √length |
| persistence | share of the points with a ridge of the image halved within 2.5 px (research 13 §4.6) |

### 2.2 Separability

Length-weighted AUC (probability that a random point of a real chain has a higher signal than one
of a noise chain; 0.5 = no separation):

| Set | real share of length | length | contrast | coherence | a contrario | SNR | persistence ½ |
|---|---|---|---|---|---|---|---|
| graphics noise | 0.29 | 0.80 | **0.96** | 0.55 | **0.94** | 0.34 | 0.76 |
| graphics JPEG q75 | 0.62 | 0.62 | 0.55 | 0.42 | 0.58 | 0.55 | 0.61 |
| graphics JPEG q35 | 0.55 | 0.62 | 0.59 | 0.45 | 0.57 | 0.59 | 0.60 |
| photos noise | 0.69 | 0.67 | 0.64 | 0.55 | 0.51 | 0.61 | 0.56 |
| photos JPEG q75 | 0.84 | **0.75** | 0.67 | 0.59 | 0.66 | 0.66 | 0.58 |
| photos JPEG q35 | 0.82 | **0.74** | 0.60 | 0.59 | 0.62 | 0.63 | 0.60 |

Selections (length-weighted share of the real chains kept / of the noise chains kept):

| Set | a contrario ≥ 0 (NFA ≤ 1) | NFA ≤ 10⁻² | SNR ≥ 8 and coherence ≥ 0.5 | length ≥ 10 and coherence ≥ 0.6 |
|---|---|---|---|---|
| graphics noise | 0.55 / 0.02 | 0.35 / 0.01 | 0.64 / 0.48 | 0.36 / 0.01 |
| graphics JPEG q35 | 0.67 / 0.54 | 0.44 / 0.34 | 0.71 / 0.78 | 0.41 / 0.33 |
| photos noise | 0.13 / 0.05 | 0.08 / 0.02 | 0.42 / 0.28 | 0.13 / 0.04 |
| photos JPEG q75 | 0.17 / 0.02 | 0.10 / 0.00 | 0.45 / 0.24 | 0.15 / 0.01 |

**Answer to B.**

- **White noise on graphics**: contrast and the a contrario test separate (0.94–0.96): a gate at
  NFA ≤ 1 keeps 2 % of the noise ridges and 55 % of the real ones (the others are short real pieces,
  mostly the blending ridges along edges).
- **JPEG**: nothing separates (0.55–0.62). The false ridges of a compressed graphic are ringing
  parallel to real edges, with real contrast and real coherence; what distinguishes them is their
  position (1–2 px beside a stronger edge, on the 8 × 8 grid), which the engine's JPEG echo rule
  already uses for edges and which no chain-level statistic sees. An "echo" signal for ridges is the
  candidate (§7 item 4).
- **Photos**: weak everywhere (best: length 0.67–0.75). A photo's ridges are mostly real (69–84 %
  of the length), and the noise ridges are short pieces of the same texture. The question "is this
  thin line significant" on a photo is the relevance's (research 13: length, persistence at ¼,
  surround), not a noise test.
- **Coherence** does not separate at all (0.42–0.59): Steger already keeps only elongated ridges,
  so every chain is coherent. **The SNR** fails because the noise at mid gray of a black-and-white
  graphic is the floor (0.5 codes): its noise ridges get huge SNRs (the blind spot of §4).
- **Persistence at ½** helps on noise (0.76) and not on JPEG or photos.

## 3. Structure-preserving clean-up: measured options

### 3.1 Protection by a mask

The mask: the pixels within one pixel of the ridge chains kept by a rule, the ridges detected on
the input before the clean-up (a module before the clean-up in the chain's order: it reads only the
analyzed image and the noise model). Two ways to spare the masked pixels:

- **keep**: the masked pixels keep the input (the clean-up's strength is 0 there);
- **along**: the masked pixels take the mean of the input along the ridge's tangent (±2 px): the
  noise along the line is averaged, the profile across it is kept (a one-dimensional,
  coherence-oriented smoothing, as in coherence-enhancing diffusion, Weickert 1999).

Raster effect at 0.7 / 1.0 (recall · contrast kept, faint points in brackets), mask from the chains
with NFA ≤ 1 (1.4 % of a photo's pixels, 2.8 % of an engraving's, 0.2–0.7 % of a graphic's):

| Set | clean-up | keep | along |
|---|---|---|---|
| photos clean | 0.72 · 0.88 (0.49 · 0.71) / 0.61 · 0.77 | 0.75 · 0.91 (0.52 · 0.74) / 0.66 · 0.83 | not run (rejected by §3.2) |
| engravings | 0.88 · 0.98 / 0.83 · 0.95 | 0.88 · 0.98 / 0.84 · 0.96 | 0.87 · 0.96 / 0.83 · 0.93 |
| graphics noise (cleaned) | 0.54 · 0.95 / 0.52 · 0.91 | 0.55 · 0.97 / 0.55 · 0.96 | not run (rejected by §3.2) |
| sailboat rigging (significant) | 0.95 · 0.98 / 0.91 · 0.95 | **1.00 · 1.00 / 0.99 · 0.99** | 0.78 · 0.93 / 0.84 · 0.92 |

### 3.2 Benchmark

`eval --pre-clean auto --jobs 1 --report-only` (446 cases: every category but pixel art, variants
clean, JPEG q75, q35 and noise), each protection against the same harness without it (same
strengths, same noise model). Change of mean ΔE · p95 · nodes · salient zones lost (sum):

| Set | n | keep, every ridge | keep, NFA ≤ 1 | along, every ridge |
|---|---|---|---|---|
| all | 447 | +0.0051 · +0.033 · +3.9 % · 560 → 589 | −0.0007 · +0.005 · +0.3 % · 560 → 581 | +0.0166 · +0.051 · −1.8 % · 560 → 600 |
| engravings | 3 | +0.0627 · +0.42 · +4.1 % · 6 → 6 | +0.0074 · +0.06 · −0.8 % · 6 → 9 | +0.7066 · +1.35 · +1.2 % · 6 → 4 |
| graphics JPEG q35 | 85 | −0.0005 · +0.003 · +2.3 % | −0.0007 · +0.001 · −1.1 % | +0.0116 · +0.039 · −0.2 % |
| graphics JPEG q75 | 85 | +0.0010 · +0.007 · −1.5 % | +0.0008 · +0.005 · −2.0 % | +0.0102 · +0.038 · +2.2 % |
| graphics noise | 85 | −0.0031 · −0.002 · +2.5 % | −0.0063 · −0.008 · +2.2 % | +0.0101 · +0.032 · +5.5 % |
| photos clean | 26 | +0.0172 · +0.13 · +5.2 % · 109 → 111 | +0.0118 · +0.04 · +0.2 % · 109 → 112 | +0.0539 · +0.13 · −0.7 % · 109 → 116 |
| photos JPEG q35 | 26 | −0.0015 · +0.04 · +1.9 % | +0.0005 · +0.05 · +0.2 % | +0.0071 · +0.11 · −3.6 % |
| photos JPEG q75 | 26 | +0.0193 · +0.12 · +4.9 % | −0.0023 · −0.01 · +0.4 % | −0.0023 · +0.00 · −0.3 % |
| photos noise | 26 | +0.0541 · +0.20 · +3.7 % · 99 → 122 | −0.0030 · +0.00 · +0.4 % · 99 → 104 | +0.0362 · +0.12 · −3.1 % · 99 → 102 |

None is a gain. Keeping the input on every ridge brings the noise back as specks (photos noise
+0.054, more salient zones lost); with the a contrario gate the protected lines are the strong ones,
which the clean-up already keeps, and the result is neutral (−0.0007) but for the clean photos
(+0.012) and the engravings (+0.007, 6 → 9 zones lost). Smoothing along the lines is worse
everywhere (+0.017; engravings +0.71: crossing hatching has no single tangent, and a 5 px average
shortens the lines' ends). On the sailboats the keep mask restores every significant rigging point
on the prepared image (1.00 at 0.7, 0.99 at 1.0), and the SVG does not keep more of them (0.68
against 0.72 at the default, 0.55 against 0.52 at the light end): the vector stages decide (§1.4).

### 3.3 Cost

`perf` (2 MP scenes, release, one run): the ridges of the edge stage cost 25–37 ms, the clean-up
44–203 ms on the images it cleans. A protection mask before the clean-up is a Hessian of the
smoothed L plane (already computed by the analysis for σ₀), the ridge test and chaining: about
30–50 ms at 2 MP, one byte per pixel (2 MB), computed once with the raster stages (it depends on the
image and the noise model, not on Detail, so a Detail move inside a band does not rerun it); the
masked clean-up costs nothing more. The two-level noise signal is one pass over the luma and one
over 8 × 8 tiles: a few ms per MP, less than the noise model itself (65–85 ms at 2 MP). Memory: one
luma plane, freed after the measurement.

**Answer to C.** A protection mask from the ridges is cheap and keeps the raster contrast of the
protected lines, but the benchmark does not reward it: kept noisy pixels make specks (photos noise
+0.054 with every ridge), and the significant ridges that a gate selects are the strong lines the
clean-up already keeps. The faint lines the clean-up erases are exactly those no pre-clean signal
can call significant on a photo (§2). Spatially varying strength by a coherence map has the same
limit (coherence does not separate, §2.2). What does act on detail is **the strength itself**:
the 1.0 of the light band is where the clean-up becomes a detail filter (§1.3). Licenses: all the
options above are textbook methods (bilateral, structure tensor, Steger, oriented averaging,
Weickert's coherence-enhancing diffusion) implemented from the papers; OpenCV's `ximgproc` guided
and domain-transform filters were looked at only as references, nothing is copied.

## 4. The two-level noise model

### 4.1 Why antialiasing reads as noise

The noise model (ALGORITHM §4.3) uses the pixels whose gradient is below the median and whose 3 × 3
neighborhood does not touch 0 or 255. On a black-and-white or flat-color drawing almost every pixel
is pure black, pure white or a flat fill: the clipped ones are left out, the flat ones give a zero
response, and the remaining "flat, unclipped" samples are the antialiased pixels of the outlines,
whose Immerkær response is the outline's curvature. The engravings are the extreme case: their
hatching is the texture the estimator samples (9–54 codes). Conversely, uniform noise on pure black
and white is clipped to one side and every sample touches 0 or 255: the model reads its floor
(0.5 codes) on eleven of the noisy graphics (research 14 §3.4).

### 4.2 Two signals that read the noise where it is

Both measured on the luma of the analyzed image, before the clean-up (`two_level_noise`):

- **far**: the Immerkær MAD over the pixels more than 2 px from a strong step (a luma difference of
  40 codes or more between neighbors), unclipped: the noise of the flat areas, without the
  outlines' antialiasing or the hatching;
- **clip**: the median standard deviation of the 8 × 8 tiles that lie at a clipped level (every
  value ≤ 40 or ≥ 215) and hold no strong step: noise clipped against black or white.

| Set | noise at mid gray (today) | max(far, clip): min · median · max | ≥ 3 codes |
|---|---|---|---|
| graphics clean | 0.5 (7 at 3.0–5.2, badge 3.9, note 10.4) | 0 · 0 · **1.35** | 0 / 85 |
| graphics JPEG q75 / q35 | 0.5 / 2.0 | 0 · 0 · 2.97 / 0 · 0 · 2.22 | 0 / 85 |
| graphics noise | 10.3 (11 at 0.5–2.4) | **3.44** · 5.44 · 6.67 | **85 / 85** |
| engravings | 9.0 · 29.7 · 53.7 | 0 · 0 · 0.74 | 0 / 3 |
| photos clean (JPEG sources) | 2.5 | 0.25 · 2.27 · 6.11 | 10 / 26 |
| photos noise | 11.1 | 3.95 · 6.67 · 7.66 | 26 / 26 |

The two-level signal separates the noisy graphics from the clean ones with a margin of 2 codes and
no error; it finds the eleven noisy black-and-white drawings (3.2–3.6 codes); it reads the
icons' antialiasing and the engravings' hatching as clean (0–1.35).

### 4.3 Which images should be cleaned, then

The noise rule of research 14 cleans the seven antialiased graphics and the engravings **by
accident** (their structure read as noise). Their effect, before → after the chain (baselines):

| Case | ΔE | nodes | salient lost |
|---|---|---|---|
| phosphor rocket (duotone) | 1.252 → **0.329** | 66 → 78 | 0 → 0 |
| lucide bike, heart, house, settings | ±0.03 | ±2 | 0 |
| emblem badge, handwritten note | +0.013, −0.002 | +2, −19 | 0 |
| Alice (engraving) | 9.108 → 9.274 | −4 % | 2 → 3 / 6 |
| Cheshire cat | 11.323 → 11.254 | +4 % | 0 → 1 / 1 |
| Dürer's rhinoceros | 7.066 → 6.945 | −7 % | 1 → 3 / 21 |

The rocket's gain is a **palette** effect, not an edge one: with the Preparation clean-up off and
the palette's own smoothing raised from 0.7 to 1.0 (`denoise`), the rocket reaches 0.333 (66 → 77
nodes), the same as the chain's 0.329. Its duotone layer is a light tint whose antialiased rim the
palette, smoothed once, takes for a color of its own; smoothed twice it merges into the tint. The
six other antialiased graphics move by ±0.03 either way, and the engravings trade ΔE (−0.07 to
+0.17) against salient zones (3 → 7 lost of 28).

**Answer to D.** The noise model needs two levels: noise **where the image is flat** (far from
its steps) and **where it is clipped**; the antialiasing of outlines and the hatching of an
engraving are structure, not noise. With the two-level signal the clean-up rule decides from noise
that exists: it adds the eleven missed noisy drawings (research 14 measured their family gain at
−0.007 ΔE for −26 % nodes) and stops cleaning the antialiased icons and the engravings; the
rocket's gain, being a palette effect (above), is kept by the palette, where it belongs. The
operator's rule of measured results deciding holds: the rule change is accepted only if the
benchmark says so (§7 item 2).

## 5. A light local AI model

### 5.1 What it would decide

| Decision | Hand-crafted signal today | What a model could add | Evidence |
|---|---|---|---|
| Is the image damaged (JPEG, noise)? | JPEG block test, noise model, two-level noise (§4) | nothing measured: the two-level signal has no error on the benchmark | §4.2 |
| Image type (photo, drawing, logo, engraving, pixel art) | features of research 07 (main colors, soft boundaries, thin strokes, pixel grid) | a learned type | research 07: per-type settings beat a retuned single default by 0.011 J; the detector's mistakes cost more than no type; the type predicts poorly what an image needs |
| Which thin lines matter (shrouds, hatching) | ridges, a contrario, persistence, relevance (research 13) | a learned "important line" map | §1–§2: the shrouds are lost in the vector stages, not the clean-up; on photos the pre-clean signals are weak, but a learned edge map is trained on natural-image boundaries (BSDS, BIPED), not on rigging or hatching |
| Segmentation into objects | none | object masks (SAM family) | objects are not what the tracing lacks; thin lines are |

### 5.2 Candidates (web research, licenses checked 2026-12-15)

| Task | Model | Params | Weights (fp32 / int8) | Code license | Weights and data | Verdict |
|---|---|---|---|---|---|---|
| edges | **TEED** (Soria et al. 2023) | 58 k | 0.23 / 0.06 MB | MIT | weights MIT; trained on BIPED (CC BY-NC 4.0), whose authors release the trained checkpoints under MIT | usable; the only learned edge model that is permissive and small |
| edges | DexiNed | ~35 M | ~140 MB | MIT | as TEED | too large |
| edges | PiDiNet | < 1 M | ~3 MB | MIT text plus "research purpose only, contact for commercial use" | ambiguous | not usable |
| edges | LDC | ~0.7 M | ~3 MB | no license file | — | not usable |
| edges | RCF; HED | ~15 M | ~60 MB | CC BY-NC-SA; the usual HED port is GPL-3.0 | — | not usable |
| lines | M-LSD tiny | ~0.6 M | ~2.4 MB | Apache-2.0 | weights unlicensed separately, Wireframe data | straight segments only |
| type | MobileNetV3-small, SqueezeNet, ShuffleNetV2 | 1.2–2.5 M | 5–10 MB (fp32) | BSD-3 | ImageNet-trained weights: license unresolved | retrain on our own data |
| type, zero-shot | MobileCLIP-S0 | 11 M (image) | ~46 MB | MIT | model terms "research purposes" only | not usable |
| type, zero-shot | TinyCLIP 8M | 8 M (image) | ~32 MB | MIT | weights MIT; web-scraped training data | usable with caveat; heavy for a PWA |
| segmentation | MobileSAM, EfficientSAM-Ti, SlimSAM | ~10 M | ~40 MB | Apache-2.0 | SA-1B derived (research-only dataset) | heavy, off-target |
| denoising | DnCNN / FFDNet | ~0.5 M | ~2 MB | MIT | DIV2K is academic-use | heavy at full resolution |

### 5.3 Runtime, determinism, size

- **Runtimes** in pure Rust for wasm32: tract (Apache/MIT, broad ONNX), rten (Apache/MIT, most ONNX
  operators, simd128), candle (Apache-2.0, limited ONNX import), burn (Apache-2.0, ONNX to Rust
  code at build time, ndarray backend in no_std); wonnx is archived. onnxruntime-web is 10–12 MB of
  WASM (24 MB with WebGPU) and not bit-identical across backends.
- **Determinism**: the golden test requires native = WASM bit for bit. WASM float arithmetic and
  non-relaxed simd128 are IEEE-exact; the risks are the reduction order of the runtimes' per-target
  kernels (tract, rten and ORT use different kernels on x86 and WASM), threading, and transcendental
  functions (platform libm natively). A bit-identical model needs **our own fixed-order
  inference in core** (single thread, no FMA, `libm`-style functions as the engine already uses in
  `num::math`), or integer (int8 × int8 → i32) inference. TEED is about ten small convolutions: a
  hand-written fixed-order version is a few hundred lines.
- **Weights in a pure core**: `include_bytes!` (0.06–0.23 MB for TEED; float weights compress by
  10–20 % only), or bytes passed by the host as an option (the PWA caches them; the core stays free
  of I/O).
- **Speed** (estimates; no published figure): TEED at 2 MP is tens of GMAC, 0.5–3 s single-thread
  WASM with simd128 — as much as the whole vectorization of a 2 MP drawing (0.4–1.2 s, research 14
  §8.1); a classifier on a 224 px thumbnail, 10–50 ms.
- **Learned edge maps are thick and uncalibrated** (HED's are about 10 px wide), a 1 px line may come
  out as two boundaries, and they are trained on urban and natural photos, not on logos, engravings
  or pixel art. No published evidence shows TEED beating ridge detectors on 1 px lines in noise.

### 5.4 Recommendation on the AI idea

**Not now.** Each decision the model would take is either already taken without error by a
measured signal (damage: §4), shown to be of little value (image type: research 07), or misplaced
(the shrouds are lost in the vector stages, which a pre-clean model does not reach). The costs are
real: a hand-written deterministic runtime in core, 0.5–3 s per 2 MP image for an edge model, a
model to maintain, and the domain shift of photo-trained weights on graphics. The hand-crafted route
is measurable, explainable in the interface ("Automatic: 0.7, JPEG compression"), and fits the
operator's rule that every automatic setting shows its reason.

A **measured trial** is proposed instead, outside the engine (§7 item 6): run TEED (MIT weights,
dev-only, in the CLI) on the benchmark and the sailboats and compare its map with the Steger ridges
as a protection mask and as a relevance cue, on the separability test of §2. If it beats the
hand-crafted signals by a margin that the benchmark rewards, a deterministic in-core version can be
planned; otherwise the question is closed with numbers.

## 6. Answers in short

- **A.** At the default (0.7) the clean-up keeps strong thin lines (contrast 88–100 %) and loses
  faint ones (photos: half the faint ridges); at 1.0 (light band) it is a detail filter (photos −21 %
  long chains). The sailboat rigging is lost in the vector stages, not the clean-up.
- **B.** Before the clean-up, contrast and the a contrario test separate noise ridges on noisy
  graphics (AUC 0.94–0.96); nothing separates JPEG ringing (0.55–0.62) or photo texture (≤ 0.75).
- **C.** Ridge protection (keep or along-the-line smoothing) is cheap but not rewarded by the
  benchmark; the lever is the strength of the light band and the vector side of Detail.
- **D.** Two-level noise (far from steps, at clipped levels) separates noisy from clean graphics
  without error, fixes the blind spot and the antialiasing/hatching misreading.
- **E.** Feasible (TEED, MIT, 58 k parameters; deterministic only with our own runtime), not
  justified by any measurement; a dev-only trial first.

## 7. Plan (approved; items 1–4 carried out, §9)

Each item: goal · files · tests · acceptance. Engine items through `eval --baseline` (`--jobs 1`,
by category, `scripts/safe-run.sh`), `cargo test`, clippy and the golden test; a new baseline only
in its own commit when an item is accepted. Every acceptance reports per family ΔE, p95, nodes,
bytes, SVG/PNG-24 ratio, salient zones lost, and the **sailboat thin-structure check**:
`finedetail --files …sailboats… --roi 520,235,640,322 --vectorize`, recall of the significant ridge
points of the rigging in the rendered SVG at Detail 0.2, 0.6 and 0.9 (today 0.52 / 0.72 / 0.72) and
on the prepared image at the strength of each band (today 0.91 / 0.95 / 0.94).

Order rationale: item 1 changes no output and gives every later item its signals and its check;
item 2 is the noise-model fix the study measured without error, and decides the antialiased
graphics and the engravings by the benchmark; item 3 keeps the rocket's gain where it comes from;
item 4 is the shroud fix, where the shrouds are lost; item 5 is the operator's point 3 (JPEG texture
precision), with the one signal §2 found missing; item 6 settles the AI question with numbers.

1. **Pre-clean signals in the signature (display only).** Goal: `raster::cleanup::Signature` gets
   the two-level noise (far from steps, at clipped levels, §4.2), shown in Preparation › Clean-up
   beside the noise at mid gray, with the reason. · `crates/core/src/raster/cleanup.rs` (or
   `raster/noise.rs` for the estimator), `inspect.rs` (`CleanupReport`), generated TS, locales,
   docs/ALGORITHM.md §4.3, §4.5; `finedetail` kept as a dev command (the `FINE_PROTECT` switch
   removed) · tests: a flat logo with antialiasing → 0 codes; the same with uniform ±16 noise →
   ≥ 3 codes (clipped levels); a gray image with Gaussian noise σ 10 → 8–12 codes; deterministic;
   constants tagged · acceptance: SVG unchanged on all 687 cases; the engine's values equal
   `finedetail`'s on every case (max(far, clip): clean graphics ≤ 1.35, noisy graphics ≥ 3.44).
2. **The noise rule on the two-level signal** (experiment `two_level_noise`, off). Goal: the base
   strength reads "JPEG flag, or max(far, clip) ≥ 3 codes" instead of the noise at mid gray.
   Effect expected: the eleven noisy black-and-white drawings cleaned, the seven antialiased
   graphics and the three engravings not cleaned. Measured as three variants, the benchmark
   deciding (operator's rule 1): (a) today; (b) the two-level rule; (c) the two-level rule, and
   flat-color drawings (top-16 share ≥ 0.98, crisp steps ≥ 0.7, research 14 §3.4) cleaned at a
   strength swept 0.35–0.7 on the training sources, held-out scored once. · `raster/cleanup.rs`,
   `options.rs` (experiment) · tests: the three signatures of item 1 give 0 / 0.7 / 0.7 ·
   acceptance: mean ΔE not worse, no family worse than +0.05, graphics noise ΔE ≤ today − 0.005
   with nodes −20 % or better on the eleven, engravings' salient zones lost back to ≤ 3 of 28
   (7 today, 3 before research 14), the rocket as item 3 says; adoption with its own baseline commit.
3. **The rocket's gain in the palette.** Goal: the double smoothing that fixes antialiased duotone
   rims (§4.3: palette smoothing 1.0 alone gives 0.333) obtained from the palette's own smoothing
   when item 2 stops the Preparation clean-up on such images: re-measure the palette column of the
   Detail table (`Driven::denoise`, 0.7 at the default) on the uncleaned graphics with research 08's
   protocol (training sources, J_k at the slope of the front, held-out once). · `options.rs`
   (`SLIDER` denoise column), `app/src/lib/engine/slider.ts` · tests: the slider table tests ·
   acceptance: rocket ≤ 0.40 ΔE; clean graphics family not worse than today; J_k of the held-out
   sources not worse than the current column.
4. **A thin-structure guard in the vector stages** (experiment `stroke_guard`, off). Goal: §1.4: a
   palette region that carries a significant thin-stroke ridge (the Steger guide already detected on
   the prepared image and used by the repair F′; significance by the a contrario gate of §2, NFA ≤
   1) is exempt from the minimum-area removal and from the color merges that would join it to a
   neighbor of another lightness; the line stays at the light end of Detail. · `palette.rs`
   (specks under the minimum area), `repair.rs` (stroke guides), `planar.rs` (small-region merges),
   `options.rs` · tests: a 1 px dark line, 60 px long, on a light noisy gradient survives at
   Detail 0.2; a noise speck does not; determinism · acceptance: sailboat check at Detail 0.2:
   recall of the significant rigging points in the SVG 0.52 → ≥ 0.65, at 0.6: ≥ 0.72; benchmark
   at Detail 0.2 and 0.6: mean ΔE not worse, nodes not above +2 %, salient zones lost not worse,
   bytes and SVG/PNG-24 ratio reported per family; adoption with its own baseline commit.
5. **A JPEG echo signal for ridges and chains** (operator's point 3). Goal: §2.2: the false ridges
   of compressed images are ringing beside stronger edges; a ridge (or a short chain) running
   parallel to a stronger edge 1–2 px away on a recognized JPEG gets an echo flag, read by the
   relevance (research 13 score: the gate) and by item 4's guard (an echo is never protected). ·
   `edges/steger.rs` or `relevance/cues.rs`, `relevance.rs` · tests: a step compressed at q35 → its
   parallel ridges flagged; a real 1 px line 3 px from an edge → not flagged · acceptance:
   separability test of §2 on JPEG graphics AUC ≥ 0.8 (today 0.55–0.62); `relevance --linear-chain`
   texture q35 precision from 42 % toward the 68 % of research 14 §4.1 without losing graphics
   recall (≥ 99.5 % outside the lowest class); benchmark unchanged if only the display reads it.
6. **TEED trial, dev-only** (no engine change, nothing shipped). Goal: §5.4: decide the AI question
   with numbers. A `finedetail --teed weights.onnx` path in the CLI (a pure-Rust ONNX runtime as a
   dev dependency of `crates/cli` only, e.g. tract or rten, Apache/MIT; the MIT weights downloaded by
   a script, never committed) giving a learned line map; compared with the Steger ridges on §2's
   separability (per family) and as item 4's guard on the sailboat check; time per MP natively. ·
   `crates/cli`, `scripts/` · acceptance (to recommend an in-core version): AUC at least 0.1 above
   the best hand-crafted signal on photos and JPEG, sailboat recall at Detail 0.2 above item 4's,
   and an estimated WASM time under 0.3 s at 2 MP; otherwise the question is closed and the trial
   code removed.

## 8. Tooling

- `openvectorizer finedetail [corpus] [--files a.jpg,…] [--filter] [--variants] --out rows.jsonl
  [--chains chains.csv] [--rule all|nfa:K|snr:K:C] [--roi x0,y0,x1,y1] [--vectorize] [--dump DIR]
  [--strengths …]`: per case the signature, the two-level noise, the ridges before and after each
  strength (plain, protected `p`, along `a`), and with `--vectorize` the SVG at several Detail
  settings and Detail parts; per chain the signals of §2 with their truth label.
- `FINE_PROTECT=rule [FINE_PROTECT_MODE=along] openvectorizer eval --pre-clean auto …`: the harness
  of research 14 with the protection of §3.

`finedetail` is kept as a dev command (the sailboat check of every item of §7; `--detail-only`
runs only the engine at Detail 0.2, 0.6 and 0.9, `--experiment` sets engine variants); the
`FINE_PROTECT` switch of `eval` is removed (§9.1).

## 9. Implementation (items 1–4 of §7, and research 13 items 5–6 remeasured)

Benchmark runs: `eval --jobs 1 --report-only`, by category, through `scripts/safe-run.sh`. ΔE and
p95 are differences of the means, nodes and bytes relative changes, SVG/PNG the median of the
SVG / PNG-24 size ratio, "salient lost" the sum over the cases. Sailboat check: `finedetail
--files …sunset-key-and-sailboats… --variants clean --roi 520,235,640,322 --vectorize
--detail-only`, recall of the rigging's significant ridge points in the rendered SVG.

### 9.1 Item 1: the two-level noise in the signature (adopted; no output change)

`raster::two_level` measures far and clip (§4.2) on the luma of the analyzed image, as integers
and order statistics (deterministic; one pass over the luma, one over the 8 × 8 tiles). The
clean-up's `Signature` carries it, the inspection report gives it (`CleanupReport.noiseFar`,
`noiseClipped`), and Preparation › Clean-up shows it under Technical details ("Noise away from
edges", "Noise in pure blacks and whites"). `finedetail` reads the engine's values; `chain` writes
them per case.

- The engine's values equal the study's estimator bit for bit on all 687 cases but the 18 pixel-art
  ones, which the engine measures on its image of one pixel per cell (they are never cleaned).
  max(far, clip): clean graphics 0–1.35, noisy graphics 3.21–6.67 (85 / 85 at ≥ 3), engravings
  0–0.74, as §4.2.
- Not measured in §4.2: four reduced graphics read 6.5–11.9 codes at their clipped levels (three
  transparent logos and a small icon: the halving leaves soft antialiasing in tiles without a
  40-code step), and 12 of 26 reduced photos read ≥ 3 (dark tiles holding texture).
- Benchmark identical to `testdata/baseline.json` on all 687 cases (every field but the times).

### 9.2 Item 2: the noise rule (three variants; not adopted)

Variant (b), the plan's rule (JPEG, or max(far, clip) ≥ 3), against today (43 cases change):

| Set | n | changed | ΔE | p95 | nodes | bytes | SVG/PNG | salient lost |
|---|---|---|---|---|---|---|---|---|
| all | 687 | 43 | +0.0028 | +0.009 | −1.2 % | −1.1 % | 0.423 → 0.423 | 1255 → 1268 |
| drawings | 3 | 3 | +0.0086 | +0.490 | +6.2 % | +5.6 % | 3.107 → 3.065 | 7 → 3 |
| graphics | 510 | 22 | +0.0019 | +0.007 | 0.0 % | 0.0 % | 0.284 → 0.284 | 270 → 270 |
| photos | 156 | 18 | +0.0062 | +0.007 | −1.3 % | −1.2 % | 2.684 → 2.670 | 978 → 995 |

The eleven noisy black-and-white graphics are now cleaned, and gain nothing (+0.0002 on graphics
noise, nodes −0.0 %: they have few nodes already); the seven antialiased graphics are no longer
cleaned (±0.03 each, but the phosphor rocket 0.33 → 1.25); the engravings regain their salient zones
(7 → 3) but two of three lose ΔE (Cheshire +0.07, Dürer +0.12; Alice −0.17). The photos decide
against it: eight blurred photos are now cleaned (photos blur +0.034 ΔE, −11.6 % nodes), their
clipped tiles hold dark texture, not noise; two photos with real grain (noise at mid gray 6.9 and
9.0 codes) read far < 1.3 and are no longer cleaned (+0.21, +0.04). **Rejected.**

Variant (c), (b) plus the flat-color drawings (top-16 share ≥ 0.98, crisp steps ≥ 0.7) cleaned at
0.35 / 0.5 / 0.7 (measured on the veto below, graphics clean, half and JPEG; 56 cases change):
without the rocket, +0.0010 / +0.0022 / +0.0019 ΔE per changed case for −1.2 / −0.9 / +1.4 %
nodes and one more salient zone lost; J_k (k = 0.43) on the training sources 2.7136 → 2.7125 /
2.7133 / 2.7123, a gain made of the rocket alone. **Rejected**: flat-color drawings are not cleaned.

Variant (v), a departure from the plan measured on (b)'s cases: the noise at mid gray, **vetoed**
when max(far, clip) is under 0.45 codes (the estimator's second step): the image has no measurable
noise in its flat areas nor at its clipped levels, so what the model reads is its structure. It
changes exactly the seven antialiased graphics and two engravings (Alice, Cheshire); Dürer's
rhinoceros (0.74) and every photo keep today's rule. Alone: +0.0012 ΔE overall (drawings −0.032,
salient lost 7 → 5; graphics clean +0.0107, the rocket).

### 9.3 Item 3: the rocket's gain in the palette (with the veto; not adopted)

The palette's own smoothing at the default raised for every uncleaned graphic (the `denoise`
column at Detail 0.6, 0.7 → 0.85 or 1.0; graphics clean, blur and half under the veto, 253 cases):

| Smoothing | training ΔE / J_k | held-out ΔE / J_k | nodes | salient lost | rocket |
|---|---|---|---|---|---|
| 0.7 (today) | 0.6858 / 2.9408 | 0.8145 / 3.1802 | | 168 | 1.252 |
| 0.85 | 0.6995 / 2.9497 | 0.8369 / 3.2006 | −4.8 % | 190 | 0.332 |
| 1.0 | 0.7067 / 2.9533 | 0.8476 / 3.2063 | −6.7 % | 186 | 0.333 |

A stronger column is worse on both sets: the rocket's need is not the uncleaned graphics' need.
What the rocket shares with the other vetoed images is the signal itself (antialiasing read as
grain), so the smoothing is raised **only on the vetoed images** (`vetoed_smoothing=k`, the
column + k while automatic). On the nine vetoed cases (training: Cheshire, bike, heart, house;
held-out: Alice, settings, rocket, badge, note), sum of ΔE: veto alone 12.204 / 11.443, +0.15
12.115 / 10.592, +0.3 12.213 / 10.607; +0.15 is the best on both. Veto + 0.15 against today:

| Set | n | changed | ΔE | p95 | nodes | bytes | SVG/PNG | salient lost |
|---|---|---|---|---|---|---|---|---|
| all | 687 | 9 | −0.0002 | +0.001 | 0.0 % | −0.0 % | 0.423 → 0.423 | 1255 → 1254 |
| drawings | 3 | 2 | −0.0083 | +0.285 | +0.4 % | −0.2 % | 3.107 → 3.107 | 7 → 6 |
| graphics | 510 | 7 | −0.0002 | −0.000 | 0.0 % | 0.0 % | 0.284 → 0.284 | 270 → 270 |

The rocket 0.332 (≤ 0.40), the clean graphics −0.0012. Against the acceptance of §7 items 2–3:
mean ΔE better and no family worse, but graphics noise is not 0.005 better (the eleven are neutral
under every variant) and the engravings keep 6 salient zones lost of 28 (target ≤ 3: only (b)
reaches it, at +0.12 ΔE on Dürer). The gain (−0.0002) is within the noise of the benchmark: **not
adopted**, the three switches stay experiments (`two_level_noise`, `two_level_veto`,
`vetoed_smoothing`), for the operator (§9.6).

### 9.4 Item 4: the thin-structure guard (`stroke_guard`; not adopted)

The guard: the pixels within 1 px of the center points of the significant thin strokes (the
Steger chains of the prepared image, NFA ≤ 1 by the line-response histogram the ridge search now
keeps, median width ≤ 3 px). As built, after the measurements below:

1. a region holding a guarded pixel is spared by the minimum area **down to the minimum area of
   the default Detail** (4.5 px);
2. where Detail merges colors more than at the default (the merge part under its default), a
   guarded pixel whose group differs from its own lightness by more than 0.05 L takes the group
   nearest to its color, when that group lies on the stroke's side.

So the default and the detailed end are unchanged, and the light end draws a thin stroke as the
default would. Sailboat (recall of the significant rigging points; ΔE; nodes):

| Variant | Detail 0.2 | Detail 0.6 | Detail 0.9 |
|---|---|---|---|
| today | 0.520 · 6.709 · 13,027 | 0.717 · 3.903 · 135,798 | 0.722 · 2.948 · 509,432 |
| spared by the minimum area, centers only | 0.583 · 6.682 · 14,500 | 0.749 · 3.884 · 139,789 | 0.735 · 2.946 · 510,850 |
| + group of the source colors kept apart | no change (every source of the light palette holds guarded pixels) | | |
| centers ± 1 px, no floor | 0.673 · 6.656 · 16,666 | 0.753 · 3.852 · 154,114 | 0.762 · 2.940 · 516,939 |
| centers ± 1 px, NFA gate 10⁻³ | 0.605 · 6.693 · 14,111 | 0.771 · 3.888 · 141,141 | 0.740 · 2.945 · 512,154 |
| centers ± 1 px, chains ≥ 20 points | 0.525 · 6.707 · 13,028 | 0.717 | 0.722 |
| ± 1 px, floor 4.5 px | 0.592 · 6.671 · 14,092 | unchanged | unchanged |
| **± 1 px, floor 4.5 px, colors (as built)** | **0.695** · 6.670 · 14,056 | **unchanged** (0.717) | **unchanged** (0.722) |
| the colors at every Detail | 0.695 | 0.677 | 0.722 |

The rigging is made of short, modestly significant chains (a length gate of 20 points removes the
whole effect), the same kind as a photo's texture ridges: without the floor, the guard costs the
photos +16.7 % nodes at the default for −0.050 ΔE (dJ +0.017 at k = 0.43, a worse front than
Detail's).

Benchmark at Detail 0.2 (all 687 cases), guard against none:

| Set | n | changed | ΔE | p95 | nodes | bytes | SVG/PNG | salient lost |
|---|---|---|---|---|---|---|---|---|
| all | 687 | 378 | −0.0164 | −0.067 | +5.5 % | +5.4 % | 0.265 → 0.269 | 2911 → 2818 |
| drawings | 3 | 3 | −0.1883 | −0.994 | +6.5 % | +6.1 % | 1.932 → 1.995 | 9 → 5 |
| graphics | 510 | 219 | −0.0084 | −0.024 | +5.2 % | +5.0 % | 0.177 → 0.184 | 528 → 505 |
| photos | 156 | 156 | −0.0413 | −0.199 | +5.5 % | +5.4 % | 0.486 → 0.528 | 2374 → 2308 |
| pixel art | 18 | 0 | 0 | 0 | 0 | 0 | | 0 → 0 |

Thin-line icons (lucide, 66 cases): 10 change, +0.0011 ΔE, +2.3 % nodes; the thin-lines synthetic
scene −0.0010. Acceptance of §7 item 4: the sailboat targets hold (0.695 ≥ 0.65; 0.717 and 0.722
unchanged), mean ΔE and salient zones are better, but **nodes +5.5 % against +2 % allowed**: at the
light end's slope (k = 2.0) the trade is worse than moving Detail (dJ ≈ +0.09). **Not adopted**;
the switch stays an experiment.

### 9.5 Research 13 items 5–6 remeasured on the guard (report only)

Photos and drawings (159 cases) against today; `relevance_trace` at its defaults (R_min 0.35,
split 1.0, k_s 1, k_a 4) and at R_min 0.5:

| Variant | ΔE | p95 | nodes | bytes | SVG/PNG | salient lost | Alice | Cheshire | Dürer |
|---|---|---|---|---|---|---|---|---|---|
| relevance_trace | +0.0336 | +0.115 | −11.5 % | −7.5 % | 2.688 → 2.576 | 985 → 1012 | +0.212 | +0.191 | +0.120 |
| + stroke_guard | identical (0 cases differ) | | | | | | | | |
| + guard, hatching kept out of detail | +0.0324 | +0.108 | −11.2 % | −7.2 % | 2.688 → 2.581 | 985 → 1012 | +0.209 | +0.188 | +0.116 |
| + guard, hatching kept (full relevance) | +0.0321 | +0.107 | −11.1 % | −7.2 % | 2.688 → 2.579 | 985 → 1010 | +0.203 | +0.184 | +0.114 |
| R_min 0.5 | +0.0460 | +0.168 | −15.1 % | −9.6 % | 2.688 → 2.533 | 985 → 1025 | +0.246 | +0.283 | +0.143 |
| R_min 0.5, guard, hatching | +0.0442 | +0.159 | −14.6 % | −9.2 % | 2.688 → 2.533 | 985 → 1022 | +0.239 | +0.279 | +0.139 |

(Photos alone at the defaults: +0.0309 ΔE, −11.6 % nodes; with guard and hatching kept +0.0295,
−11.1 %.)

- The guard as built (§9.4) acts only under the default Detail, so at the default it changes
  nothing under `relevance_trace` (its benchmark with the guard on equals the one without, and the
  default benchmark with only the guard on equals today's on all 159 cases).
- Reading the guard in the tracing instead (`stroke_hatching`: an edge chain with half its points
  on the guard is a stroke's flank) does not stop the engravings' loss: they are `sparse` (no
  detail class), so their loss is in the simplified class, and even full relevance for the flanks
  recovers 0.004–0.009 of their 0.12–0.21. **The engravings' loss is not on their thin strokes**:
  it is on the boundaries the hatching's posterization draws between the strokes (regions of
  mixed ink and paper), which no stroke detector marks. Research 13 item 7 should look there.
- Nothing adopted; `relevance_trace` stays an experiment, off.

### 9.6 Open decisions

1. The noise rule: today's (no change), or `two_level_veto` with `vetoed_smoothing=0.15`
   (−0.0002 ΔE, drawings −0.008, the rocket kept at 0.33): within the noise; not adopted.
2. The guard at the light end: −0.016 ΔE and 93 fewer salient zones lost for +5.5 % nodes at
   Detail 0.2 (sailboat rigging 0.52 → 0.70). It is outside the +2 % budget of §7; adopting it
   would mean accepting the light end as "simpler, but the strokes stay".
3. The engravings under `relevance_trace`: the cue is not their strokes (§9.5).
