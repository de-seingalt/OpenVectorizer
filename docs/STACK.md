# Technical stack — decisions (validated on 26/11/2026)

| Layer | Choice | Why |
|---|---|---|
| Engine | **Rust** (`crates/core`) | Fast, safe, strict compiler; compiles natively and to WebAssembly. |
| Web bridge | **wasm-bindgen** + **ts-rs** | TypeScript types are generated from Rust: the UI and the engine cannot drift apart. |
| UI | **Svelte 5 + strict TypeScript** | Concise, readable, well mastered by agents. |
| Components | **shadcn-svelte** (Bits UI) + **Tailwind CSS 4** + **Lucide** | Accessible, consistent components; light/dark theme. |
| SVG preview | The browser itself | Crisp vector rendering at any zoom, with nothing to reimplement. |
| Desktop | **Tauri 2** | Lightweight app (a few MB), native file dialogs. |
| Engine in Tauri | **Same WASM as the web** | A single code path; a multithreaded native engine remains possible later behind the same interface. |
| Quality | `crates/eval` (resvg + Oklab ΔE) | An objective score to improve the algorithm without judging "by eye". |
| Tests | cargo test, Vitest, Playwright | Everything runs headless, in CI as well as locally. |
| Licence | **MIT** | Short and permissive: any project, open source or proprietary, can embed the engine; **no GPL code**. |

Ruled out: Godot (no vector SVG rendering, heavy on the web, Rust on the web experimental), egui (rasterized preview,
less polished rendering), Dioxus/Leptos (young, few components), Electron (×10 in size).

## Distribution
| Platform | Format | Note |
|---|---|---|
| Linux | **AppImage** (portable) | One file: `chmod +x`, then run. |
| Windows | **Portable `.exe`** (+ NSIS installer) | Requires WebView2, present on Windows 10/11. Unsigned: SmartScreen warning on first launch. |
| macOS | Universal `.dmg` | Low priority; neither signed nor notarized (right-click → Open). |
| Web | Static site on **GitHub Pages** | Works offline once loaded (PWA planned). |

Each platform is built on its own OS in GitHub Actions, triggered by a `vX.Y.Z` tag.
