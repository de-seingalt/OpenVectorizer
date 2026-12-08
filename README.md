# OpenVectorizer

Convertissez vos images (PNG, JPG, WebP, GIF, BMP) en **SVG propres**, **hors ligne** : rien n'est envoyé sur
un serveur. Disponible en application web et en application de bureau portable (Linux, Windows, macOS).

**Objectif** : un vectoriseur open source au moteur solide, à l'interface moderne et simple, qui fasse mieux et
plus simplement que les outils open source de vectorisation actuels, et que les développeurs peuvent intégrer
facilement à leurs propres logiciels (moteur Rust, utilisable en natif ou en WebAssembly).

> 🚧 En développement actif. Le moteur est un algorithme propre au projet, décrit dans
> [docs/ALGORITHME.md](docs/ALGORITHME.md), pour les trois types d'image (Logo, Illustration, Photo) ;
> VTracer, qui lui a servi de point de départ, n'est plus utilisé (voir [la feuille de route](docs/ROADMAP.md)).

## Utiliser
- **Web** : https://de-seingalt.github.io/OpenVectorizer/
- **Bureau** : téléchargez la dernière version dans [Releases](https://github.com/de-seingalt/OpenVectorizer/releases)
  - Linux : `OpenVectorizer_*.AppImage` → `chmod +x` puis double-clic
  - Windows : `OpenVectorizer_*_portable.exe` → double-clic, aucune installation
  - macOS : `.dmg`
- **Ligne de commande** : `openvectorizer convert logo.png -o logo.svg`
  (`openvectorizer score ref.png a.svg b.svg` mesure des SVG de n'importe quel outil contre l'image de départ :
  [comparaison avec les vectoriseurs open source](docs/COMPARAISON.md))

## Développer
Prérequis : Rust (stable), Node 22+ avec pnpm (`corepack enable pnpm`), et
`cargo install wasm-bindgen-cli --version 0.2.130 --locked`.
Pour l'application de bureau sous Linux (Ubuntu/Debian) :
```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

```sh
cd app && pnpm install
pnpm dev                 # interface web : http://localhost:5173
pnpm tauri dev           # application de bureau
cd .. && scripts/check.sh   # toutes les vérifications de la CI
```

Architecture et conventions : [CLAUDE.md](CLAUDE.md) · Choix techniques : [docs/STACK.md](docs/STACK.md)

## Licence
[MIT](LICENSE) : utilisable librement dans tout projet, libre ou propriétaire, en gardant la mention de copyright.
