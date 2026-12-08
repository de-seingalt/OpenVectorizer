# Feuille de route

Le score de référence est `testdata/baseline.json` (ΔE moyen, p95, nombre de nœuds).
Chaque étape doit l'améliorer, ou au moins ne pas le dégrader.

## M0 — Socle (fait)
- [x] Moteur Rust avec VTracer comme base (`crates/core/src/baseline.rs`, retiré en P8)
- [x] Banc d'évaluation (`openvectorizer eval`) + corpus synthétique + cartes d'erreur
- [x] Interface : dépôt/collage/ouverture, comparaison avant/après avec curseur, zoom/déplacement, réglages, export SVG
- [x] Tauri 2, CI, publication web et binaires
- [x] Banc d'essai : 32 SVG de référence × 6 dégradations (JPEG, basse résolution, flou, bruit) + rapport HTML
- [ ] Compléter le corpus : images réelles libres de droits (photos, captures, pixel art, texte)
- [ ] Interface responsive (mobile : panneau de réglages sous l'aperçu, en tiroir)
- [ ] PWA (service worker) pour un usage web hors ligne

## M1 — Palette et carte planaire (frontières partagées)
- [x] Quantification k-means en Oklab, nombre de couleurs automatique (fusion selon ΔE et surface) — `palette.rs`
- [x] Pixels d'anticrénelage rattachés à la région voisine, et non transformés en nouvelles couleurs
- [x] Nettoyage des étiquettes (taches, îlots) — ΔE 3,28 → 1,71, p95 17,7 → 7,5
- [x] Graphe planaire : chaque frontière entre deux régions est stockée une seule fois, avec ses jonctions — `planar.rs`
- [x] Écriture SVG à partir du graphe : modes découpé (cutout) et empilé, sans jour entre couleurs ; ajustement Bézier (Schneider) + coins — `fit.rs`. ΔE 1,71 → 1,31, p95 7,5 → 5,0 ; VTracer ne sert plus qu'au préréglage Photo
- [x] Interface : palette affichée et nombre de couleurs réglable (automatique ou 2 à 32) ; noms accessibles pour tous les curseurs

- [x] Éditeur de palette : teintes d'origine regroupées en couleurs de sortie ; glisser une teinte vers une autre couleur, dans le vide (nouvelle couleur), fusionner deux couleurs, changer une couleur ; réglette du nombre maximal de couleurs
- [ ] Palette : retirer une couleur du résultat (transparence), afficher la sélection dans l'aperçu

## M2 — Bords sous-pixel et coins
- [x] Bords placés au point de transition à 50 % entre couleurs voisines (anticrénelage) ; tangentes de découpe sur une fenêtre large et pas de facettes droites dans les courbes : fin des ondulations
- [x] Jonctions placées entre les pixels (moyenne des points des arêtes qui s'y rejoignent)
- [x] Coins : écart au sommet théorique (droites ajustées de part et d'autre), sommet placé entre les pixels,
      rayon ajusté et rayon max (moitié des côtés), arcs tangents ; les coins du cadre de l'image sont ignorés
- [x] Outil **Coins** : auto / tous vifs / tous ronds, curseur « nombre de coins vifs » classés par écart,
      rayon relatif −100..100
- [x] Coins coin par coin : repères dans l'aperçu (clic = sélection, double-clic = vif/arrondi), rayon en px,
      retouches retrouvées par la position du sommet à chaque tracé (`corners.edits`)
- [x] Groupes de coins : coins d'un même contour fermé de même angle (carré, pointes d'étoile), retouchés ensemble
      par défaut. Les groupes de formes géométriques et de symétries viendront avec M3
- [x] Bords sous-pixel mesurés avec les teintes sources du groupe (une teinte fusionnée ne fausse plus la position)

## M3 — Géométrie ✅
- [x] Droites : parties droites détectées (écart ≤ 0,45 px, pas de courbure systématique, ≥ 6 px, pas un morceau
      d'arc), tracées en segments, les courbes voisines leur sont tangentes ; coins du cadre toujours vifs
- [x] Raccords : entre deux droites, arc de cercle tangent aux deux (rayon ajusté aux points, écart ≤ 0,5 px),
      les droites s'arrêtent aux points de contact
- [x] Rayons égaux : rayons de raccord proches (4 % ou 0,3 px) égalisés sur toute l'image (deuxième passe)
- [x] Curseur **Géométrie** (0 = tracé brut … 100 %) : dose raccords, cercles, ellipses et symétries
- [x] **Guides** affichés dans l'aperçu (droites, arcs, cercles, ellipses, axes de symétrie) ; un clic en désactive
      un (le tracé l'ignore), retrouvé par type et position à chaque tracé (`disabledGuides`)
- [x] Guides **candidats** (trouvés avec une tolérance plus large que le réglage) : affichés en pointillés, un clic
      les **force** (`forcedGuides`)
- [x] Arcs libres : une portion courbe qui suit un cercle (centre sur la médiatrice de ses extrémités, écart ≤ la
      tolérance des arcs, ≥ 25°, tangentes imposées respectées à 4° près) devient cet arc ; guide « Arc »
- [x] Formes entières (contours isolés) : cercle (Kåsa) et ellipse (Fitzgibbon / Halíř-Flusser) exacts si l'écart
      reste ≤ 0,6 px (RMS ≤ 0,22) ; le cercle l'emporte à qualité égale. Réglage « Cercles et ellipses exacts ».
      Rectangles, polygones et étoiles : coins vifs + droites
- [x] Cercles et ellipses sur le **contour complet d'une région**, même coupé par plusieurs couleurs : chaque morceau
      devient la portion exacte de la forme entre ses jonctions (qui ne bougent pas) ; à conflit, la meilleure forme
- [x] Choix « tracé ou forme » forme par forme : guides désactivables / forçables
- [x] Symétries des formes isolées : axe miroir par le centroïde et rotation d'ordre 2..12, contour remplacé par la
      moyenne de ses images (écart ≤ 0,7 px) ; coins candidats reportés sur leurs images, décision « auto » commune
      à un groupe de coins (majorité) ; pointes aiguës vives si leur rayon ajusté ≤ 1 px
- [x] Formes répétées : formes isolées de même aire et périmètre (5 %), superposables par rotation (Procrustes,
      écart ≤ 0,8 px) remplacées par leur forme moyenne replacée sur chacune ; guide « Répétition » par copie
- [x] Coins et géométrie unifiés : un arrondi tangent entre deux droites est un coin (sommet = intersection des
      droites) ; vif = droites prolongées, rayon = arc tangent aux droites, inclus dans « tous vifs » et le compte
- [x] Coins dessinés par leurs deux côtés près du sommet (vert vif, orange arrondi, bleu retouché) ; poignée sur l'arc
      du coin sélectionné, à faire glisser pour régler le rayon (jusqu'au sommet : vif)
- [x] Symétries et répétitions des formes non isolées : contour complet d'une région (plusieurs morceaux) régularisé
      en entier, chaque morceau reprend sa part, jonctions fixes (fondu sur 4 points) ; tolérance plafonnée à 1,5 % du
      périmètre (petites taches) ; pré-test sur le profil radial (sans effet sur le résultat, temps inchangé)
- [x] Alignement : droites et côtés de coins presque horizontaux/verticaux (dérive ≤ 0,3 px) rendus exacts

## Retours de test (après M3)
- [x] Zoom (molette, boutons) annulé aussitôt : corrigé
- [x] Rendu net à tout zoom : le résultat est tracé dans la page (plus d'`<img>` agrandie)
- [x] Liserés entre formes voisines : trait de la couleur de la forme du dessous sous chaque jointure (« Combler les
      jointures », actif par défaut)
- [x] Nettoyage des artefacts de compression (JPEG) : filtre bilatéral en Oklab avant l'analyse des couleurs, curseur
      « Nettoyage » (30 % par défaut : p95 −0,04, −28 % de nœuds ; les images bruitées et JPEG en profitent)
- [ ] Dégradés : zones à variation de couleur régulière fusionnées en une forme à dégradé linéaire ou radial (opacité
      comprise)

## M3bis — Géométrie fiable (détection hybride)
- [x] Carte de netteté des bords (gradient de Scharr en Oklab) : indice 2·G/C par morceau de frontière (~1 vrai bord,
      ~2/B frontière de bandes d'un dégradé) ; sous 0,45 la frontière est molle : tracé libre, aucune géométrie
- [x] Vérification contre les points mesurés : un morceau qui a reçu de la géométrie et s'écarte des points de plus de
      la tolérance + 0,6 px est retracé librement (sans ses guides) ; les pointes voulues vives sont excusées
- [x] Réglage « Échelle » : tolérance + jusqu'à 2 % de la taille (droites, arrondis, arcs, cercles, symétries,
      répétitions, vérification) ; un contour fermé doit faire le tour de sa forme (périmètres à 15 %) ; un arc de forme
      prend le chemin de la longueur du morceau ; la vérification refuse aussi les détours (tracé trop long)
- [x] Repères globaux : segments presque alignés de toute l'image (même interrompus, extrémités à ≤ 0,5 px) placés
      exactement sur une droite commune ; sommet de deux repères = leur intersection ; deux bords côte à côte (trait
      fin) ne sont jamais fusionnés ; guide « Alignement »
- Les deux points restants (cercles communs, parallèles, concentriques ; position de Devernay) sont repris par
  l'algorithme sur mesure ci-dessous (modèle « sur repère », régularisation, bords sous-pixel).

## Algorithme sur mesure (docs/ALGORITHME.md)
Conception validée après quatre tournées de relecture (docs/ALGORITHME.md, synthèses dans docs/recherche/).
Construction en phases, chacune fermée par des tests chiffrés (§16).
- [x] P0 — Boîte à outils : fonctions mathématiques déterministes portées de `libm` (≤ 1 ulp, mêmes bits en natif et
      en WASM), interdiction des fonctions de `std` et des `HashMap` dans le moteur (règles clippy), PCG32, tri total,
      plans d'image, rastériseur de couverture exacte, générateur de scènes à vérité terrain (formes, coins arrondis,
      traits, dégradés, flou, bruit, agrandissement), filtre de débruitage par tables, WASM avec `simd128`
- [x] P1 — Analyse raster : Oklab et jacobien, modèle de bruit mesuré sur les valeurs codées (courbe libre par classe,
      médiane groupée, pixels écrêtés exclus, carte locale par tuiles), classification (JPEG, pixel art, petite image,
      transparence), gaussiennes par rangées en anneau (mêmes bits avec ou sans SIMD), noyau discret de Lindeberg sous
      σ = 0,8, pyramide en une passe, commande `openvectorizer analyze` (classes, bruit, chronomètres sur le corpus).
      Mesures : bruit gaussien à 10 % près ; JPEG 60 % détectés pour 2 % de fausses alarmes ; pixel art 3/3 ;
      ~80 ms/MP en natif pour les étapes A–B
- [x] P2 — Bords sous-pixel (module `edges/`, pas encore branché au tracé) : tenseur couleur blanchi sur les canaux
      codés à variance stabilisée, suppression des non-maxima rangée par rangée, tuiles plates sautées, seuils par la
      loi exacte de la plus grande valeur propre, bruit remesuré sur la plus petite, chaînage et hystérésis, flou par
      point, trois localisateurs choisis par variance prédite (Devernay, surface partielle, ajustement d'une marche
      floue), variance et σ_sys par point, traits fins (Steger, largeur par surface partielle), tables de calibration
      générées (`openvectorizer calibrate`), rapport `openvectorizer edges`.
      Mesures (scènes synthétiques, erreur RMS de position) : net 0,006 px ; 30 dB 0,023 px ; 20 dB 0,062 px (cible
      0,05 : tenue à partir de 22 dB) ; flou 1 px 0,007 px ; JPEG q50 + flou 1 : 0,119 px (cible 0,15). Flou retrouvé
      à 6 % près ou mieux (0,09 px sur un bord net). Fausses détections : 55 points par MP sur un bruit de 10 codes,
      0 sur un dégradé ; échec sur du bruit fort compressé en JPEG (10⁵ points par MP). JPEG reconnus : 51 %, les
      autres gardent leurs échos. Étape C : 88 à 220 ms pour 2 MP en natif ; ~95 Mo au pic avec l'analyse raster
- [x] P3 — Bord réel / bord de postérisation dans le pipeline actuel (module `assoc`, remplace `soft_edge.rs` et le
      seuil SOFT_EDGE) : étapes A–C sur l'image source pour Logo et Illustration, appariement des points de bord à
      chaque frontière (distance, normale, contraste contre les couleurs locales, Mahalanobis à χ²₃ 99 %,
      programmation dynamique monotone), statut par sous-morceau, aucune géométrie sur les bords de postérisation ;
      rastériseur SVG de `core` et mesure des coutures (`openvectorizer seams`) ; batterie « dégradés », « coutures »
      et traits de 3–4 px en tests. Estimation du bruit deux fois plus rapide, aux mêmes bits.
      Mesures : benchmark ΔE 0,9271 (référence 0,9278), p95 2,935 (2,936), nœuds +0,5 %, aucune image dégradée de
      plus de 10 % (pire +8,9 %) ; frontières classées bord réel : 88 % (net) à 95 % (dégradées). Dégradés : aucune
      craquelure de bande classée bord réel, contours à 98,5–99,3 %. Coutures avec le trait de comblement : 0,011 et 0,017
      (1×), 0,004 et 0,001 (4×), contre 0,07 à 0,09 sans. Positions des points de bord à la place de la couverture :
      ΔE −2 % mais 10 images dégradées de plus de 10 %, non retenu. Temps : +50 % à 2 MP (925 → 1 420 ms), dont
      ~110 ms d'étape A et ~340 ms d'étape C
- [x] P4 — Détecteurs de primitives et arène de repères (module `detect`, branché dans `vectorize`, repères exportés
      comme **candidats** : le tracé ne les suit pas encore) : coniques entières d'abord (cercle Hyper + Levenberg-Marquardt
      de Chernov, ellipse Halíř-Flusser + distance d'Eberly), segments par croissance (écart maximal de Šidák avec la
      variance de la droite), validation a contrario (masque 2×2), fusion des fragments ; coins par paires de branches,
      sommet par intersection pondérée, vif ou arrondi par un modèle du lieu observé flou (tables `corner_locus` et
      `corner_sigma` générées par `calibrate`) ; Förstner aux extrémités ; regroupement d'arcs ; taches (laplacien
      normalisé sur la pyramide) ; jonctions topologiques typées (L, T, Y, flèche, X) ; fusion des doublons ; nouveaux
      types de guides Segment, Coin, Jonction, Tache dans l'interface ; rapport `openvectorizer detect`.
      Mesures (12 scènes de 256 px par condition) : net — segments 100 %, extrémités 0,016 px ; coins 100 %, 0,006 px,
      vif/arrondi 100 %, rayon 0,3 % ; cercles et ellipses 0,001 px, axes 0,00 %, angle 0,00°. 20 dB — segments 98 %,
      extrémités 0,60 px (cible 0,5), coins 94 % et vif/arrondi 94,3 % (cible 95 %). JPEG q50 + flou 1 — segments 98 %,
      coins 93 %, 0,16 px, vif/arrondi 96 %, rayon 3 %, cercles 0,08 px, ellipses 0,02 px ; extrémités 2,6 px (cible 1 px,
      non tenue : congés de 130–140° jugés vifs). Fausses détections : 0 par MP sur bruit, bruit JPEG et dégradés ; 1,0 sur
      bruit agrandi et 1,9 sur texture (taches, cible ≤ 1 non tenue) ; 0,36 en moyenne. Benchmark inchangé (ΔE 0,927,
      p95 2,935, nœuds identiques). Temps : +75 ms à 2 MP (665 ms au total), ~40 Mo transitoires. Restent pour P5a : table
      de correspondance des anciens types et test de migration des éditions (≥ 95 %)
- [x] P5a — Critère unique et segmentation optimale (module `trace`, **tracé par défaut** de Logo et Illustration ;
      l'ancien reste mesurable par `--experiment tracer=legacy`) : variance par point (point de bord là où la couverture
      n'est pas mesurable), κ_c exact sur portée finie (M5), zone morte sous τ_perc (ρ recalibré à 0,0033), λ entre G-AIC et
      G-MDL, programmation dynamique exacte par bornes de Jensen (M6) sur droites, arcs (moments de blocs centrés, Pratt
      par Newton), Béziers (Schneider) et modèle « sur repère » (segments, arcs, cercles et ellipses de l'arène, terme
      d'Occam, support hors morceau), vérification et budget de couleur, repères suivis marqués « suivi » dans
      l'interface, migration des éditions (Line → Segment, Arc → Arc ou coin arrondi, par la clé ou le tracé du repère,
      `openvectorizer migrate`), cache `Session` / `Analysis` des étapes A–F″ dans le worker (libéré par `free()`).
      Mesures : benchmark ΔE 0,8684 (référence 0,9271, −6,3 %), p95 2,806 (2,935), nœuds +23 %, 28 images dégradées de
      plus de 10 % ; M6 : 4,3 M évaluations exactes au lieu de 14,3 M pour le même résultat. Batterie : « lignes
      interrompues » 0,004 px, « ellipse non suivie » 0,100 / 0,043 px (réussis) ; « petit détail » : encoche de
      0,5 τ_perc enjambée, **mais celle de 2 τ_perc aussi (non réussi)**. Migration : 99,4 % des éditions de l'ancien tracé retrouvées (cible 95 %). Temps : 707 ms au lieu de 663 ms à 2 MP
      (tracé 164 contre 124 ms), étape de tracé du benchmark +34 %.
      Restent pour P5b : pontage, ellipses libres, SDM, ajustement conjoint G1, mémo des portées (R7)
- [x] P5b — Ellipses libres dans la segmentation (Halíř-Flusser par moments de blocs, distance de Sampson : M9
      adoptée), réajustement robuste des droites et arcs qui dérivent dans la zone morte, pontage, SDM des Béziers,
      ajustement conjoint par paramétrage (jonctions et coins déplacés là où leurs primitives se rencontrent,
      primitives réajustées par les extrémités fixes ; pas de LM conjoint ni de complément de Schur), mémo des
      portées (R7) dans `Session`, cibles G mesurées par `openvectorizer detect`, temps de G–J par image dans `eval`
      (`--retrace` : second tracé avec le mémo, vérifié au bit près).
      Mesures : benchmark ΔE 0,8584 (P5a 0,8684, ancien tracé 0,9271), p95 2,761 (2,806), nœuds 1 595 876 :
      −10,6 % par rapport à P5a mais **encore +10,2 % par rapport à l'ancien tracé (cible non atteinte)** ;
      images dégradées de plus de 10 % par rapport à l'ancien tracé : 14 au lieu de 28. Batterie : « petit détail »
      **réussi** (encoche de 2 τ_perc conservée à 1,595 px sur 1,61, côté à 0,01 px ; plus d'inclinaison près d'une
      encoche de 3 px). Cibles G : 99,5 % net, 94,9 % en JPEG q50 + flou 1 (cibles 90 et 75 %). Relance de G–J :
      médiane 21 ms, p95 106 ms, mais 2 gravures au-delà de 300 ms (2,0 et 1,4 s, surtout les répétitions et
      symétries de l'ancien code). Étape de tracé du benchmark 21,3 s (P5a 17,5 s, ancien 13,4 s : non tenu).
      Restent pour P6a : ajustement conjoint complet (repères partagés, G1, Schur), M7, nœuds, vitesse
- [x] P6a — Régularisation globale (étape I, `trace::relations`) : parallèles, orthogonales et axes dans une classe
      d'orientations, colinéaires, centres communs et rayons égaux (cercles entiers compris), repère raster suivi par
      plusieurs frontières traité comme un seul élément ; critère ΔJ_eff + 2 ln(n_type + 1) < λq, glouton, résolution
      par classes (union-find), précision bornée par une erreur commune de 0,08 px. Symétries et répétitions des formes
      isolées recodées (`regular::`, candidats par les moments d'aire, verdict χ² et Šidák sous les variances des points,
      moyenne pondérée) ; copies tracées une fois et écrites en `<use>` ; topologie gardée dans `Session` ; cibles I
      dans `openvectorizer detect`, batterie « symétrie » et « simplification progressive ».
      Mesures : benchmark ΔE 0,8267 (P5b 0,8584, −3,7 %), p95 2,697 (2,761), nœuds 1 584 003 (−0,7 % ; **encore
      +9,4 % par rapport à l'ancien tracé**), taille des SVG −0,3 % (33,35 Mo) ; images dégradées de plus de 10 % par
      rapport à l'ancien tracé : 12 (P5b 14). Cibles I : 99,3 % net, 76,4 % en JPEG q50 + flou 1 (cibles 90 et 75 %),
      1,4 % de relations accidentelles. Batterie : « symétrie » et « simplification progressive » (corrélation de rang
      −1,0) réussies. Relance de G–J : médiane 21 ms, p95 104 ms ; gravures 1,1 s et 0,9 s (P5b 2,0 et 1,4 s :
      **cible de 300 ms non tenue**). Écarts : relations au second ordre sans zone morte, symétries jugées sans zone
      morte, contours de régions à plusieurs frontières encore régularisés par l'ancien code, pas de LM ni de Schur,
      M7 et M8 non traitées.
      Restent pour P6b et après : vitesse de la segmentation sur les gravures, nœuds, tangence et symétries entre
      primitives, répétitions de régions non isolées en `<use>`
- [x] P6b — Réparation de topologie F′ (module `repair`, surcouches réversibles sur la carte d'étiquettes, dans `Session`) :
      traits de Steger reconnectés ou recréés, taches insérées, zones de mélange (échos JPEG, anneaux de flou,
      anti-crénelage pris pour une couleur) rendues à leurs voisines, acceptées par un critère de couleur qui compare la
      source au rendu par couverture ; nouveau guide « Trait fin » (désactivable : la surcouche est retirée et la
      topologie reconstruite) ; fusion des petites zones sous le τ_perc de leur voisine principale dans G–J ; cibles F′
      dans `openvectorizer detect` ; batterie « petit élément voisin » et « formes fines » en tests.
      Mesures : benchmark ΔE 0,8057 (P6a 0,8267, −2,5 %), p95 2,598 (2,697), nœuds 1 153 673 (−27,2 % ; −20,4 % par
      rapport à l'ancien tracé **sans F′** ; P8 : à F′ égal, **+10,9 %**, cible non atteinte), taille des SVG 25,47 Mo (−23,7 % ; ancien tracé 32,30 Mo) ; images
      dégradées de plus de 10 % par rapport à l’ancien tracé : 10 (P6a 12), une par rapport à P6a. Batterie « petit
      élément voisin » réussie (Échelle 0 à 1, net et flou). **Cibles F′ non tenues** : 79,5 % net (cible 100 % ; traits
      de 0,75 et 1 px encore coupés, points de 2 px perdus), 55,3 % en JPEG q50 + flou 1 (cible 95 % ; traits épais
      postérisés en plusieurs teintes) ; largeur 0,10 px net (cible 0,2), 1,9 px en JPEG (cible 0,4). Relance de G–J :
      médiane 17 ms, p95 92 ms ; gravures 0,94 et 0,84 s (**cible de 300 ms non tenue**).
      Écarts : coupe le long d'une chaîne de bord et fusion des fragments non faites, pas d'entrées de palette dérivées,
      traits des images transparentes non réparés, critère de couleur sur le rendu par couverture.
      Restent pour P7 : vitesse de G–J sur les gravures, traits multi-teintes en JPEG, points de 2 px (taches à petite
      échelle), traits par l'opacité
- [x] P7 — Seuils locaux, réglage Qualité/temps, SIMD, débruitage (détail au §12.6 de docs/ALGORITHME.md) :
      seuils locaux des bords sur les JPEG (médiane de λ+ par tuile de 32 px contre celle du modèle) ; réglage
      **Qualité/temps** Rapide / Équilibré / Précis dans le moteur et l'interface, plafond de pixels (1, 4, 8 Mi px sur
      le web, doublés sur le bureau) au-delà duquel tout le pipeline tourne sur l'image réduite par surfaces, SVG remis
      à l'échelle ; conversions de couleur une fois par couleur, palette et débruitage réécrits aux mêmes bits ; test
      doré natif = WASM (`scripts/golden-wasm.sh`, dans `check.sh`) ; commande `openvectorizer perf` (scènes de 2 MP,
      `--caps`, `--jpeg-case`) et `scripts/perf-wasm.mjs`.
      Mesures (2 MP, meilleur de 5, WASM SIMD) : nette 957 → **717 ms**, floue + bruit 1 403 → 1 117 ms, JPEG
      1 137 → 891 ms, bruit + JPEG 3 298 → 1 196 ms (**critère ≤ 1,2 s tenu** ; scalaire 845 à 1 411 ms ; Rapide 445
      à 670 ms ; natif 577 à 1 073 ms). Faux points d'un bruit enregistré en JPEG : ~10⁵ → 5 087 par MP. Benchmark
      ΔE 0,8061 (P6b 0,8057), p95 2,600 (2,598), nœuds 1 128 959 (−2,1 %), SVG 25,12 Mo (−1,3 %) ; 12 images
      dégradées de plus de 10 % par rapport à l'ancien tracé (12 aussi pour P6b au même critère). Rapide : ΔE +0,001,
      nœuds +1,7 %. Mêmes SVG en natif, WASM `simd128` et WASM scalaire (WebKitGTK non vérifié).
      **Non tenus ou non adoptés** : relance de G–J sur les gravures 0,82 et 0,75 s (cible 300 ms ; médiane 14 ms,
      p95 70 ms) ; M11 (débruitage indexé sur le bruit) mesurée sans gain, non adoptée ; M10 (complexité locale)
      réussit le cas « adaptation locale » mais coûte ΔE +0,035 sur le benchmark : éteinte ; cas « artefacts JPEG » :
      aucune zone parasite, mais ΔE 0,42 contre 0,04 pour le PNG (critère ≤ 1,1 × non tenu, décalage de couleur des
      aplats) ; Précis sans méthode d'ellipse propre.
      Restent pour P8 : vitesse de G–J sur les gravures, discriminant de texture pour M10, traits JPEG multi-teintes,
      points de 2 px, traits par l'opacité, analyse par point des photos
- [x] P8 — Retrait de l'ancien code, préréglage Photo, comparaison avec les vectoriseurs open source (§12.7, bilan au §19).
      Ancien tracé mesuré une dernière fois (code de P7, avec F′) : ΔE 0,909, 1 018 148 nœuds ; le −20,4 % de P6b
      comparait le nouveau tracé avec F′ à l'ancien sans F′ (F′ retire ~29 % des nœuds aux deux tracés). Retirés, aux
      mêmes SVG près au bit : l'ancien tracé (`align.rs`, `repeat.rs`, ajustement de M1–M3 hors coins et congés,
      ancienne symétrie radiale), seize interrupteurs de variantes, la commande `migrate`. Contours de régions par la
      symétrie statistique (ΔE 0,8061 → 0,8044). Les 282 constantes du moteur portent leur nature (`\[taste]`,
      `\[budget]`…), vérifiée par `scripts/check-constants.mjs` dans `check.sh` et la CI. Préréglage Photo par le
      nouveau pipeline, **VTracer retiré** : Terre 3,43 / p95 12,2 / 4,6 Mo / 1,7 s contre VTracer 3,33 / 13,3 /
      6,1 Mo / 2,4 s, Hokusai 5,48 / 15,6 / 1,2 Mo contre 5,06 / 21,8 / 3,2 Mo (meilleur à taille égale) ; tous les
      réglages et le cache en Photo. Palette jusqu'à 64 sources (16 MP sans plafond ΔE 2,11 → 1,44, à 1 Mi px 0,92 →
      0,83 ; benchmark inchangé). Commande `openvectorizer score` et protocole de comparaison avec les vectoriseurs
      open source (`docs/COMPARAISON.md`).
      Mesures : benchmark ΔE 0,8044, p95 2,594, nœuds 1 128 121, SVG 25,12 Mo ; 2 MP WASM SIMD 0,72 à 1,20 s ; test
      doré sur les trois préréglages (15 SVG).
      **Non tenus** : nœuds +10,8 % et 12 images dégradées de plus de 10 % par rapport à l'ancien tracé ; mémoire sur
      les photos (1,26 Go à 3,7 MP pour 300 Mo visés à 4 MP) ; relance de G–J sur les gravures (0,94 s) ; cibles F′ ;
      écart inexpliqué à 16 MP sans plafond ; comparaison avec les vectoriseurs open source non exécutée

## M4 — Édition
- [ ] Palette : opacité, exclure une couleur (transparence), sélection visible dans l'aperçu
- [ ] Outil **Fond** : retrait automatique, bascule par région (masque) ou par couleur
- [ ] Outil **Régions** : clic sur une région → recolorer, fusionner avec le voisin de plus longue frontière,
      répartir entre les voisins (transformée de distance)
- [ ] Brouillon (annuler / appliquer), annuler/rétablir global ; une retouche n'efface que celles des étapes suivantes

## M5 — Exports et prétraitement
- [ ] Préréglages Général / Édition / Découpe ; style (remplissage, contours, arêtes), groupement, taille
- [ ] Tolérance 0,3 / 0,1 / 0,03 / 0,01 px ; formes natives (`<circle>`, `<rect>`) ; gap filler 2 px
- [ ] PDF, EPS, DXF (lignes et arcs), PNG
- [ ] Agrandissement ×2/×4 par IA (Real-ESRGAN via ONNX Runtime) pour les petites images
- [ ] Mode pixel art (Kopf-Lischinski, portage MIT)
