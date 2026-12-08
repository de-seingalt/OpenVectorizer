# Étude préalable — Vectoriseur hors ligne (2026-11-26)

## 1. Objectif

Un vectoriseur **open source, multiplateforme et hors ligne**, au moteur solide et à l'interface moderne et simple, qui fasse **mieux et plus simple** que les outils open source de vectorisation actuels, et que les développeurs puissent intégrer facilement à leurs propres logiciels (licence MIT).

## 2. Algorithmes open source

### Traceurs existants
| Projet | Licence | Intérêt |
|---|---|---|
| **VTracer / visioncortex** (Rust) | MIT / Apache | **Meilleure base permissive.** Couleur, WASM, très actif (nov. 2026). Nouveau mode « hierarchical cutout » à frontières partagées. Manques : coins, primitives. |
| Potrace (C) | GPL-2 | Excellent en noir et blanc (coins, Bézier). La couleur passe par empilement, avec halos. La GPL contamine l'ensemble. |
| AutoTrace (C) | GPL-2 | Actif, fait aussi la ligne centrale, mais sortie bruitée. |
| ImageTracer.js | Domaine public | Simple, sortie « molle », abandonné. |
| SVGcode (PWA de Google) | GPL-2 | Référence pour une PWA hors ligne. Qualité faible : Potrace couche par couche. |
| Kopf-Lischinski (pixel art) | portages MIT (JS, Python) | Mode « pixel art » optionnel. |

### Apprentissage automatique
- DiffVG, LIVE, StarVector, OmniSVG, LayerTracer, SuperSVG : soit trop lents (optimisation de plusieurs minutes sur GPU), soit génératifs et imprécis, ce qui donne des hallucinations. Aucun n'est utilisable en temps réel sur CPU ou en WASM.
- **Usage réaliste** : du prétraitement via ONNX Runtime (WebGPU ou WASM sur le web, natif sur ordinateur), par exemple un agrandissement ×2 à ×4 avec Real-ESRGAN (BSD-3) pour les petits logos et les JPEG dégradés.

### Briques de base (licences permissives)
- **Quantification des couleurs** : k-means en Oklab (`kmeans-colors`, `quantette`, `exoquant`). Éviter libimagequant, qui est sous GPL ou licence commerciale.
- **Lissage et segmentation** : filtre bilatéral, mean-shift, watershed, à coder en Rust (la version WASM d'OpenCV est lourde).
- **Ajustement de courbes** : **kurbo** (Rust, Apache/MIT) et l'algorithme de Schneider.
- **Primitives** :
  - droites par moindres carrés ;
  - cercles (méthodes de Kåsa, Pratt ou Taubin) ;
  - ellipses (méthode de Fitzgibbon) ;
  - choix entre candidats par coût « erreur + complexité » (principe MDL).

### Où se situe l'écart de qualité (par ordre d'importance)
1. Topologie à frontières partagées (carte planaire).
2. Placement sous-pixel des bords à partir de l'anticrénelage.
3. Détection robuste des coins.
4. Ajustement de primitives et régularisation : alignement horizontal et vertical, rayons égaux.
5. Palette intelligente : absorber les pixels d'anticrénelage au lieu de créer des couleurs.

## 3. Pipeline cible (cœur Rust, natif et WASM)

1. Décodage (crate `image`), avec agrandissement ONNX en option et lissage préservant les bords.
2. Palette : k-means en Oklab, K automatique (fusion selon ΔE et surface), pixels d'anticrénelage rattachés à la région la plus proche.
3. Nettoyage des étiquettes : suppression des taches, îlots, filtre de mode.
4. **Carte planaire** : frontières entre régions, et jonctions là où se rencontrent au moins 3 régions (ou 2 régions et le bord de l'image).
5. **Bords sous-pixel** : passage à 50 % entre les deux couleurs voisines, ou maximum du gradient.
6. Coins : angle et courbure, plus comparaison des erreurs d'ajustement.
7. Primitives par segment : droite, puis arc, puis ellipse, puis cubique. Régularisation globale ensuite.
8. Export SVG : chaque frontière est ajustée une seule fois et réutilisée par les deux régions voisines. Modes cutout et stacked, gap filler, export DXF et PDF plus tard.

## 4. Plateforme : Godot ou autre ?

**Godot 4.7 est déconseillé** pour cet outil :
- pas de rendu SVG vectoriel conservé : ThorVG ne fait que rastériser, il faut donc re-rastériser à chaque zoom ;
- Rust sur le web via gdext encore expérimental (Rust nightly et emscripten épinglé) ;
- export web de 20 à 40 Mo, et en-têtes COOP/COEP probablement requis avec GDExtension ;
- pas de boîte de dialogue de fichiers native sur le web, presse-papiers peu fiable ;
- fichiers `.tscn` fragiles à éditer pour un agent, et une API moins connue des modèles de langage.

Godot reste excellent pour un jeu, mais pas pour un outil dont la sortie est nativement un format web.

**Recommandation :**
- **Cœur** : une crate Rust sans interface (`vectorizer-core`), exposée de trois façons :
  - une **CLI**, pour les tests de non-régression utilisables par les agents ;
  - **wasm-bindgen**, pour le web (exécuté dans un Web Worker) ;
  - un lien direct dans **Tauri 2**.
- **Interface** : TypeScript avec Svelte (ou React). L'aperçu SVG est rendu par le navigateur :
  - zoom net à l'infini ;
  - superposition avant/après en CSS ;
  - édition de la palette par modification directe des `fill` dans le DOM.
- **Distribution** :
  - une webapp statique (PWA hors ligne) ;
  - une application de bureau Tauri, de 3 à 15 Mo (portable sous Windows, AppImage sous Linux) ;
  - la CLI.
- **Plan B** : egui/eframe, 100 % Rust, mais aperçu rastérisé par resvg et interface moins soignée.

## 5. Pistes pour le développement agentique
- **Monorepo** :
  - `crates/core` : le moteur ;
  - `crates/cli` ;
  - `crates/wasm` ;
  - `app/` : l'interface Svelte ;
  - `src-tauri/` : l'enveloppe de bureau ;
  - `testdata/` : le corpus d'images.
- **Boucle de mesure objective** :
  - rastériser le SVG produit avec resvg et le comparer à l'image source (SSIM, ΔE, IoU par région) ;
  - mesurer aussi le nombre de nœuds et la taille du fichier ;
  - suivre l'évolution sur un corpus figé (logos, icônes, JPEG dégradés, pixel art, captures d'écran).

  Les agents itèrent ainsi sur l'algorithme avec un score, et non « à l'œil ».
- **Instantanés de référence** (golden snapshots) des SVG avec `insta`. Côté interface : Vitest et Playwright en mode headless, avec captures d'écran.
- **Un module par étape du pipeline**, chacun avec une interface claire et des tests unitaires. Cela permet de faire travailler des agents en parallèle, via git worktrees.
- **CLAUDE.md**, intégration continue GitHub Actions (cargo test, clippy, wasm-pack, build Tauri multiplateforme), et publication web sur GitHub Pages (avec `coi-serviceworker` si les threads sont nécessaires).
- **Étapes jalonnées** :
  - **M0** : démo VTracer en WASM, plus l'interface de comparaison ;
  - **M1** : carte planaire et frontières partagées ;
  - **M2** : bords sous-pixel et coins ;
  - **M3** : primitives et régularisation ;
  - **M4** : édition de la palette et des régions ;
  - **M5** : exports DXF et PDF, agrandissement ONNX.
