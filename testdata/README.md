# Benchmark

```sh
cargo run --release -p openvectorizer-cli -- eval testdata --baseline testdata/baseline.json
xdg-open target/eval/index.html     # visual report: input / SVG / error map, worst to best
```

## Principle
Each **reference SVG** is rendered to an image: that is the ground truth. **Degraded variants** of this rendering
are fed to the engine, and the resulting SVG is always compared with the **clean** rendering. This is the real-world
case of a user who supplies a damaged logo and expects the crisp logo back.

| Variant | Simulates |
|---|---|
| `clean` | perfect image |
| `jpeg75` / `jpeg35` | web / heavy JPEG compression |
| `half` | low-resolution image (half size); the SVG must match the full-size reference |
| `blur` | blur (scan, softened screenshot) |
| `noise` | noise (photo of a print, sensor) |

Metrics: mean ΔE and p95 (perceptual colour difference, Oklab ×100; < 1 invisible, > 5 obvious), node count
(ease of editing). The report is broken down by category and by variant.

## Contents
The corpus covers the use cases described in [docs/USE-CASES.md](../docs/USE-CASES.md):
90 sources, i.e. 515 cases once the degradations are applied (about 1 min in release).

| Folder | Contents |
|---|---|
| `synthetic/` | test shapes, thin strokes, adjacent colours, small icon, chart |
| `corpus/logos/` | 15 logos (script lettering, stripes, negative space, gradients, illustration logo) |
| `corpus/emblems/` | 6 highly detailed coats of arms and seals |
| `corpus/lettering/` | 6 typographic compositions (script, handwritten, condensed, Didone, small text, badge) |
| `corpus/signatures/` | 4 handwritten signatures |
| `corpus/pictograms/` | 5 black-and-white pictograms (cutting, stencil) |
| `corpus/illustrations/` | 18 emojis (flat colours, gradients, black-and-white line art) |
| `corpus/icons/` | 11 icons (outline, filled, two-tone) |
| `corpus/flags/` | 10 flags |
| `corpus/pixelart/` | 3 sprites |
| `corpus/drawings/`, `corpus/photos/` | real engravings and photos (no vector ground truth) |
| `fonts/` | OFL fonts used to render `lettering/` |

Provenance and licences: [corpus/SOURCES.md](corpus/SOURCES.md). Everything can be rebuilt with `scripts/fetch-corpus.sh`.

- Adding a case = dropping in a file. For an SVG, the root element must have `width` and `height`.
- Real images: only royalty-free images, with their source in `images/SOURCES.md`.
  **No personal or confidential images**: the repository is public.
- `baseline.json` is the reference. It is regenerated deliberately, in a dedicated commit, when an improvement
  is validated: `cp target/eval/report.json testdata/baseline.json`.
- Filtering: `--filter flags`, `--variants clean,jpeg35`.
