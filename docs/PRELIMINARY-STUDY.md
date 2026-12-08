# Preliminary study — offline vectorizer (2026-11-26)

## 1. Goal

An **open-source, cross-platform, offline** vectorizer, with a solid engine and a modern, simple interface, that does **better and more simply** than today's open-source vectorizers, and that developers can easily embed in their own software (MIT licence).

## 2. Open-source algorithms

### Existing tracers
| Project | Licence | Relevance |
|---|---|---|
| **VTracer / visioncortex** (Rust) | MIT / Apache | **Best permissive base.** Colour, WASM, very active (Nov. 2026). New "hierarchical cutout" mode with shared boundaries. Gaps: corners, primitives. |
| Potrace (C) | GPL-2 | Excellent in black and white (corners, Béziers). Colour goes through stacking, with halos. The GPL contaminates the whole. |
| AutoTrace (C) | GPL-2 | Active, also does centrelines, but noisy output. |
| ImageTracer.js | Public domain | Simple, "mushy" output, abandoned. |
| SVGcode (Google's PWA) | GPL-2 | Reference for an offline PWA. Low quality: Potrace layer by layer. |
| Kopf-Lischinski (pixel art) | MIT ports (JS, Python) | Optional "pixel art" mode. |

### Machine learning
- DiffVG, LIVE, StarVector, OmniSVG, LayerTracer, SuperSVG: either too slow (several minutes of optimization on a GPU), or generative and imprecise, which leads to hallucinations. None is usable in real time on a CPU or in WASM.
- **Realistic use**: preprocessing via ONNX Runtime (WebGPU or WASM on the web, native on desktop), for example ×2 to ×4 upscaling with Real-ESRGAN (BSD-3) for small logos and degraded JPEGs.

### Building blocks (permissive licences)
- **Colour quantization**: k-means in Oklab (`kmeans-colors`, `quantette`, `exoquant`). Avoid libimagequant, which is under the GPL or a commercial licence.
- **Smoothing and segmentation**: bilateral filter, mean-shift, watershed, to be written in Rust (the WASM build of OpenCV is heavy).
- **Curve fitting**: **kurbo** (Rust, Apache/MIT) and Schneider's algorithm.
- **Primitives**:
  - lines by least squares;
  - circles (Kåsa, Pratt or Taubin methods);
  - ellipses (Fitzgibbon's method);
  - choice between candidates by an "error + complexity" cost (MDL principle).

### Where the quality gap lies (in order of importance)
1. Shared-boundary topology (planar map).
2. Sub-pixel edge placement from the anti-aliasing.
3. Robust corner detection.
4. Primitive fitting and regularization: horizontal and vertical alignment, equal radii.
5. Smart palette: absorb anti-aliasing pixels instead of creating colours.

## 3. Target pipeline (Rust core, native and WASM)

1. Decoding (`image` crate), with optional ONNX upscaling and edge-preserving smoothing.
2. Palette: k-means in Oklab, automatic K (merging by ΔE and area), anti-aliasing pixels attached to the nearest region.
3. Label cleanup: removal of specks and islets, mode filter.
4. **Planar map**: boundaries between regions, and junctions where at least 3 regions meet (or 2 regions and the image border).
5. **Sub-pixel edges**: 50% crossing between the two neighbouring colours, or gradient maximum.
6. Corners: angle and curvature, plus comparison of the fitting errors.
7. Per-segment primitives: line, then arc, then ellipse, then cubic. Global regularization afterwards.
8. SVG export: each boundary is fitted only once and reused by both neighbouring regions. Cutout and stacked modes, gap filler, DXF and PDF export later.

## 4. Platform: Godot or something else?

**Godot 4.7 is not recommended** for this tool:
- no retained vector SVG rendering: ThorVG only rasterizes, so everything must be re-rasterized at each zoom level;
- Rust on the web via gdext still experimental (nightly Rust and a pinned emscripten);
- a 20 to 40 MB web export, and COOP/COEP headers probably required with GDExtension;
- no native file dialog on the web, unreliable clipboard;
- `.tscn` files are fragile for an agent to edit, and the API is less well known to language models.

Godot remains excellent for a game, but not for a tool whose output is natively a web format.

**Recommendation:**
- **Core**: a Rust crate with no UI (`vectorizer-core`), exposed in three ways:
  - a **CLI**, for non-regression tests that agents can use;
  - **wasm-bindgen**, for the web (run in a Web Worker);
  - a direct link in **Tauri 2**.
- **Interface**: TypeScript with Svelte (or React). The SVG preview is rendered by the browser:
  - infinitely crisp zoom;
  - before/after overlay in CSS;
  - palette editing by directly changing the `fill`s in the DOM.
- **Distribution**:
  - a static web app (offline PWA);
  - a Tauri desktop app, 3 to 15 MB (portable on Windows, AppImage on Linux);
  - the CLI.
- **Plan B**: egui/eframe, 100% Rust, but a preview rasterized by resvg and a less polished interface.

## 5. Ideas for agentic development
- **Monorepo**:
  - `crates/core`: the engine;
  - `crates/cli`;
  - `crates/wasm`;
  - `app/`: the Svelte interface;
  - `src-tauri/`: the desktop shell;
  - `testdata/`: the image corpus.
- **Objective measurement loop**:
  - rasterize the produced SVG with resvg and compare it with the source image (SSIM, ΔE, per-region IoU);
  - also measure the node count and the file size;
  - track progress on a frozen corpus (logos, icons, degraded JPEGs, pixel art, screenshots).

  Agents thus iterate on the algorithm with a score, not "by eye".
- **Golden snapshots** of the SVGs with `insta`. On the UI side: Vitest and Playwright in headless mode, with screenshots.
- **One module per pipeline stage**, each with a clear interface and unit tests. This lets agents work in parallel, via git worktrees.
- **CLAUDE.md**, GitHub Actions continuous integration (cargo test, clippy, wasm-pack, cross-platform Tauri build), and web publishing on GitHub Pages (with `coi-serviceworker` if threads are needed).
- **Milestones**:
  - **M0**: VTracer demo in WASM, plus the comparison interface;
  - **M1**: planar map and shared boundaries;
  - **M2**: sub-pixel edges and corners;
  - **M3**: primitives and regularization;
  - **M4**: palette and region editing;
  - **M5**: DXF and PDF exports, ONNX upscaling.
