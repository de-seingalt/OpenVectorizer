# Use cases and benchmark coverage

Frequency estimated from the common uses of vectorization (printing, cutting, engraving, web):
★★★ very common, ★★ common, ★ occasional.

| # | Use case | Freq. | Concrete example | What is hard | Corpus |
|---|---|---|---|---|---|
| 1 | **Logo to re-vectorize** | ★★★ | Logo grabbed as a low-resolution JPEG from a website, to print on a T-shirt, a vehicle or a sign | JPEG artifacts, low resolution, flat areas to rebuild, sharp corners, perfect circles | `logos/` × all variants |
| 2 | **Lettering and typography** | ★★★ | Typographic logo, shop sign, poster text | Thin serifs, small point sizes, counters (inside of "o", "e"), script joins | `lettering/`, script logos (`coca-cola`, `disney`, `kellogg-s`, `ford`) |
| 3 | **Emblems, coats of arms, seals** | ★★ | Club crest, municipal coat of arms, association badge | Very many small details, many colours, symmetry | `emblems/` |
| 4 | **Hand drawing / sketch** | ★★ | Ink drawing, scanned or photographed, to turn into an illustration | Hatching, variable stroke width, paper grain | `drawings/` (engravings), `illustrations/fluent-*-high-contrast` |
| 5 | **Signature, handwriting** | ★★ | Signature digitized for a document, handwritten lettering for an invitation card | Thin continuous strokes, loops, variable pressure | `signatures/`, `lettering/handwritten-note` |
| 6 | **Cutting / engraving / stamp** (vinyl, laser, CNC, embroidery) | ★★ | Stencil, sticker, laser engraving, rubber stamp | Pure black and white, closed outlines, no micro-shapes, clean arcs | `pictograms/`, `illustrations/fluent-*-high-contrast` |
| 7 | **Illustration / clipart / mascot** | ★★ | Character, mascot, flat illustration for a website | Many colours, gradients, transparency, outlines | `illustrations/` |
| 8 | **Icons and pictograms** | ★★ | Recreate an icon for an interface or for signage | Constant-width strokes, rounded caps, grid | `icons/` |
| 9 | **Pixel art / sprite** | ★ | Enlarge a game sprite without blur | Keep exact squares, no smoothing | `pixelart/` |
| 10 | **Diagram / chart / screenshot** | ★ | Redo a chart or a diagram from a screenshot | Perfect straight lines, alignments, exact colours | `synthetic/07-chart`, `synthetic/` |
| 11 | **Photo → poster effect** | ★ | Poster effect, stylized illustration from a photo | Colour reduction, gradients, useful detail vs noise | `photos/` |
| 12 | **Flags and official symbols** | ★ | Flag for a presentation or a map | Crisp flat areas, stars, small details | `flags/` |

## Simulated degradations
Each reference SVG is tested clean and degraded: `jpeg75`, `jpeg35` (logo from the web), `half` (low resolution),
`blur` (scan, blurry photo) and `noise` (photo of a print). The raster images (`drawings/`, `photos/`) have no
vector ground truth: they serve as real-world cases, compared against themselves.

## Known gaps (to be filled)
- **Real-world photos of logos** (sign photographed in perspective, logo on a T-shirt). Hard to find in the public domain.
- **Photographed pencil sketches** (shadows, uneven paper).
- **UI screenshots** (anti-aliased interface text, ClearType).
- **Non-Latin text** (Arabic, CJK, Cyrillic).
