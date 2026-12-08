# OpenVectorizer

Turn your images (PNG, JPG, WebP, GIF, BMP) into **clean SVGs**, **offline**: nothing is ever sent to a server.
Available as a web app and as a portable desktop app (Linux, Windows, macOS).

**Goal**: an open-source vectorizer with a solid engine and a modern, simple interface, that does better and more
simply than today's open-source vectorizers, and that developers can easily embed in their own software (Rust
engine, usable natively or as WebAssembly).

> 🚧 Under active development. The engine is the project's own algorithm, described in
> [docs/ALGORITHM.md](docs/ALGORITHM.md), for all three image types (Logo, Illustration, Photo);
> VTracer, which served as its starting point, is no longer used (see [the roadmap](docs/ROADMAP.md)).

## Use it
- **Web**: https://de-seingalt.github.io/OpenVectorizer/
- **Desktop**: download the latest version from [Releases](https://github.com/de-seingalt/OpenVectorizer/releases)
  - Linux: `OpenVectorizer_*.AppImage` → `chmod +x`, then double-click
  - Windows: `OpenVectorizer_*_portable.exe` → double-click, no installation needed
  - macOS: `.dmg`
- **Command line**: `openvectorizer convert logo.png -o logo.svg`
  (`openvectorizer score ref.png a.svg b.svg` scores SVGs from any tool against the source image:
  [comparison with open-source vectorizers](docs/COMPARISON.md))

## Develop
Requirements: Rust (stable), Node 22+ with pnpm (`corepack enable pnpm`), and
`cargo install wasm-bindgen-cli --version 0.2.130 --locked`.
For the desktop app on Linux (Ubuntu/Debian):
```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

```sh
cd app && pnpm install
pnpm dev                 # web interface: http://localhost:5173
pnpm tauri dev           # desktop app
cd .. && scripts/check.sh   # every check the CI runs
```

Architecture and conventions: [CLAUDE.md](CLAUDE.md) · Technical choices: [docs/STACK.md](docs/STACK.md)

## Licence
[MIT](LICENSE): free to use in any project, open source or proprietary, as long as the copyright notice is kept.
