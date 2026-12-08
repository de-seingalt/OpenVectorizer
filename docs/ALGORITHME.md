# Algorithme de vectorisation sur mesure — document de conception

**Version 4.1** : intègre quatre tournées de relecture indépendante (rigueur mathématique, faisabilité Rust/WASM, couverture des objectifs et robustesse), puis les pistes de la relecture finale (§18). Les synthèses de recherche qui alimentent ce document sont dans [`docs/recherche/`](recherche/) (en anglais) ; un renvoi `[R1 §2.3]` désigne la synthèse 01, section 2.3. Un glossaire (annexe A) et un exemple complet (annexe B) aident à la lecture. Les pistes d'amélioration proposées après la dernière relecture (mathématiques et optimisation Rust) sont détaillées dans [`docs/recherche/06-pistes-amelioration.md`](recherche/06-pistes-amelioration.md), notées M1–M11 et R1–R11 ; le §18 dit lesquelles sont adoptées et lesquelles restent à trancher par la mesure.

---

## 0. Objet et principes

### 0.1 Le constat

Le moteur actuel trace les contours d'une image **postérisée** (k-means dans Oklab) puis y ajoute des couches de correction : coins par RDP, cercles et ellipses sur les contours, symétries, alignements, vérification. Rien n'est mesuré sur l'image raster elle-même, sauf une netteté de bord (Scharr) et une position sous-pixel par couverture. Conséquences observées lors des tests :

- des géométries « hallucinées » sur les dégradés (les frontières entre bandes de couleur sont des artefacts de la postérisation, pas des bords réels) ;
- de petites géométries trouvées, mais pas les grandes lignes ni les grands cercles ;
- des lignes colinéaires interrompues par d'autres formes, non unifiées ;
- des repères d'ellipse trouvés mais non suivis ;
- des artefacts JPEG qui trompent la palette ;
- des coutures claires ou sombres entre formes voisines ;
- une cinquantaine de constantes réglées à la main, sans lien avec le bruit réel de l'image.

### 0.2 L'idée directrice

On sépare deux questions que le moteur actuel confond :

1. **Topologie** : quelles zones de couleur existent, lesquelles se touchent, où sont les jonctions. La postérisation y répond bien ; on la garde, et on la **répare** là où le raster la contredit (traits fins, petits points, §8.2).
2. **Géométrie** : où passe exactement chaque frontière et quelle forme simple elle suit (droite, arc, ellipse, coin vif ou arrondi). On y répond **sur l'image raster**, à plusieurs échelles, avec des détecteurs dont les seuils découlent d'un modèle de bruit mesuré.

Les détections raster deviennent des **repères** (« guides ») : segments, coins, jonctions, arcs, cercles, ellipses, taches, traits fins, chacun avec une position, une incertitude, une échelle et un score de signification. Le tracé de chaque frontière de zone est ensuite une courbe lisse (Bézier) qui, à l'approche d'un repère, **devient** la primitive du repère, y compris quand ce repère traverse plusieurs frontières. Le tracé final est une suite de droites, d'arcs de cercle, d'arcs d'ellipse et de Béziers, tangents entre eux sauf aux coins.

### 0.3 Les règles de conception

1. **Un seul critère de décision** (§3). « Est-ce une droite ? », « ce coin est-il arrondi ? », « ces deux traits sont-ils alignés ? » se tranchent tous de la même manière : résidus pondérés par l'incertitude réelle + coût de description des paramètres (longueur de description minimale, MDL). La signification statistique d'un repère raster (NFA, approche a contrario) sert à **détecter**, pas à décider du tracé.
2. **Les seuils viennent de l'image.** Le bruit est estimé sur l'image ; les seuils de détection en découlent pour une probabilité de fausse alarme fixée. Ils varient localement.
3. **La simplicité est une préférence explicite et dosable.** A priori par type de primitive et échelle de perception réglable : un détail plus petit que cette échelle ne casse ni une symétrie, ni une droite, ni une ellipse (§3.5).
4. **Tout est recodé en Rust, sans bibliothèque de traitement d'image ni de calcul.** On s'inspire de code permissif (MIT, BSD, Apache) en le citant ; pour le code GPL/AGPL ou sans licence, on implémente uniquement depuis l'article (§15).
5. **Déterministe, borné, mesurable.** Même entrée, mêmes réglages → même SVG au bit près, en natif comme en WASM (§14.4). Chaque étape a une borne de coût explicite (§14.3) et une vérité terrain synthétique avec un critère chiffré (§13).

### 0.4 Ce qui change et ce qui reste

**Reste** : les options et la sortie (`Output { svg, stats, palette, corners, guides }`), la palette k-means Oklab éditable, les composantes connexes, les cycles en arêtes inter-pixels (crack edges), les frontières partagées découpées aux jonctions, la stratégie anti-couture (§8.3), le benchmark de 515 cas.

**Change** :
- l'intérieur de `fit.rs`, `shape.rs`, `align.rs`, `edges.rs` et une partie de `planar.rs` ;
- un étage de détection raster est ajouté ;
- l'interface gagne des types de repères (Coin, Jonction, Trait, Tache), un réglage Qualité/temps, et une table de correspondance des anciens réglages (§12.4) ;
- les éditions enregistrées (coins, repères forcés ou désactivés) sont conservées par une règle de migration testée (§7.3).

**Périmètre** : le nouveau pipeline vise d'abord les préréglages Logo et Illustration. Le préréglage Photo garde son chemin actuel (VTracer) jusqu'à ce que le nouveau pipeline le batte sur le corpus photo (phase P8). **P8** : c'est fait, les trois préréglages passent par le nouveau pipeline et VTracer est retiré (§12.7).

---

## 1. Vue d'ensemble

```
 image RGBA8 ──► classification d'entrée (pixel art ? petite image ? JPEG ? transparence ?)
   │
   ├─(A) Oklab, modèle de bruit (fonction de niveau, propagée par pixel), détection JPEG
   │
   ├─(B) Plans à σ₀ par bandes + pyramide (budget qualité/temps)
   │       │
   │       ├─(C) Bords sous-pixel couleur (Di Zenzo généralisé + Canny/Devernay),
   │       │     chaînes orientées ; par point : flou, position finale, variance ;
   │       │     traits fins (Steger)
   │       │
   │       └─(D) Primitives sur les chaînes : segments, coins & jonctions, arrondis,
   │             arcs / cercles / ellipses, taches ──► (E) GRAPHE DE REPÈRES
   │
   ├─(F) Postérisation (existante) → zones, frontières partagées, jonctions
   │       └─(F′) Réparation de topologie guidée par les repères (traits, points, fusions)
   │
   ├─(F″) Association frontière ↔ bords : points mesurés, statut « bord réel » ou
   │      « bord de postérisation » par sous-morceau
   │
   │   ─ ─ ─ ─ ─ ─ (tout ce qui précède est mis en cache, §14.6) ─ ─ ─ ─ ─ ─
   │
   ├─(G) Segmentation optimale de chaque frontière (programmation dynamique, §3),
   │     modèle « sur repère » partagé entre frontières
   ├─(H) Ajustement conjoint, contraintes G1 aux jonctions lisses
   ├─(I) Régularisation globale : colinéarités, parallèles, rayons, symétries, répétitions
   └─(J) Vérification, émission SVG (L, A, C ; anti-couture ; <use> pour les répétitions)
```

Déplacer un curseur de Géométrie, Échelle ou Lissage, éditer un coin ou un repère ne relance que G–J.

---

## 2. Conventions

- **Coordonnées.** Le pixel (i, j) couvre le carré [i, i+1] × [j, j+1] de l'espace SVG ; son centre est en (i + ½, j + ½). Toute la géométrie est exprimée dans cet espace. Les plans d'image sont indexés par pixel ; la conversion indice → SVG est une seule fonction, testée.
- **Pyramide.** Le niveau o + 1 s'obtient par un flou gaussien (σ = 1 px du niveau o) puis un moyennage de blocs 2×2, en une seule passe (§18.1, R4). Le centre du pixel i du niveau o est en x_SVG = 2^o (i + ½). Le noyau combiné ajoute une variance de σ² + ¼ = 1,25 px² du niveau o (le moyennage discret de deux pixels vaut ¼), soit 1,25 · 4^o px² de l'image d'origine ; la pyramide l'enregistre pour la sélection d'échelle. Une erreur de convention décalerait tous les bords grossiers de 0,25 à 0,5 px [R1 §4.4].
- **Couleur.** Détection dans **Oklab** (L ∈ [0, 1] ; ΔE ≈ distance euclidienne ; seuil de visibilité ≈ 0,02). Matrices dans [R1 §1.3]. Pour la palette, la couleur est **dé-prémultipliée** ; l'alpha est traité à part (§4.4).
- **Échelles.** σ en pixels de l'image d'origine ; t = σ² ; g_σ gaussienne normalisée.
- **Précision.** f32 pour les plans ; f64 pour les ajustements géométriques et toutes les accumulations [R5 §3.4].
- **Notation.** B(n, k, p) = Σ_{j≥k} C(n, j) p^j (1−p)^{n−j} (queue binomiale) ; NFA = nombre de tests × probabilité sous le modèle de fond ; z_q = quantile q de la loi normale.

---

## 3. Le critère de décision unique

Toutes les décisions des étapes D (choix vif/arrondi, cercle/ellipse), G (segmentation), H et I (relations) utilisent ce critère. Il est exprimé en unités de χ², c'est-à-dire −2 × log-vraisemblance.

### 3.1 Variance d'un point

Chaque point de frontière p_i porte une variance normale :

  v_i = var_n,i + σ_sys²

- **var_n,i** : variance due au bruit de l'image, calculée par point (§5.6).
- **σ_sys** : erreur systématique résiduelle du localisateur, **mesurée** sur la vérité terrain synthétique (§13.1) et tabulée par méthode de localisation et par flou σ_b. Ordre attendu : 0,02 à 0,05 px. Sans ce plancher, une image nette donnerait var_n ≈ (0,003 px)², et le moindre biais de quelques centièmes de pixel compterait pour des centaines d'unités de χ² : toutes les droites et tous les arcs seraient rejetés au profit de Béziers. Les biais **connus** (table de Devernay, biais de courbure κs²/2) sont soustraits de la position et ne sont pas ajoutés à la variance.

### 3.2 Corrélation des points

Deux points voisins d'une chaîne partagent le bruit à travers le noyau de dérivation. Avec l'analyse par profil normal (§5.1), le lissage **le long** du bord est σ₀ ; l'autocorrélation le long du bord est ρ(Δ) = exp(−Δ²/(4σ₀²)) et le facteur d'inflation est

  κ_c = Σ_k ρ(k·Δs) ≈ 2√π · σ₀ / Δs  (≈ 3,5 à σ₀ = 1, Δs = 1 px)

où Δs est l'espacement moyen des points, constant par frontière. Partout :

- résidu effectif **J_eff = (1/κ_c) Σ_i ρ_i(d_i)**, où ρ_i est la perte du §3.5 (ρ_i = d_i²/v_i quand l'échelle de perception est nulle) ;
- covariances des paramètres ajustés multipliées par κ_c ;
- nombre d'échantillons indépendants n_eff = n / κ_c.

Pour les localisateurs par fenêtre (surface partielle, erf, §5.5), κ_c est tabulé par simulation. Pour les points de repli issus de la couverture et lissés (§9.1), un filtre linéaire de réponse h corrèle les voisins : κ_c = (Σh)²/Σh², calculé exactement. Il est tabulé avec la variance de couverture, dont les erreurs de quantification sont elles aussi corrélées (marches d'escalier périodiques).

### 3.3 Coût total

Pour une frontière découpée en morceaux k de modèles m_k, aux ruptures b :

  E = Σ_k [ J_eff,k + λ · c(m_k) + λ · π(m_k) ] + Σ_b [ λ_b + λ · δ_coin(b) ]

- **c(m)** : nombre de degrés de liberté de forme d'un morceau entre deux ruptures, déduction faite du glissement tangentiel des extrémités. Droite 2, arc de cercle 3, arc d'ellipse 5, Bézier libre 6, Bézier aux deux tangentes imposées 2, morceau « sur repère » 0 (§10.2).
- **π(m)** : a priori de simplicité, en unités de λ. Droite 0, arc 0,5, ellipse 1, Bézier 1,5 par défaut, réglé par Géométrie (§12.4) et calibré sur le corpus.
- **λ_b = 2 ln N_c** : coût de description de la position d'une rupture choisie parmi N_c candidates. Sans ce coût, les critères de type AIC sur-segmentent.
- **δ_coin(b)** = 1 si la rupture est un coin (tangentes indépendantes), 0 si la jonction est lisse (G1, une tangente partagée).
- **λ** : pénalité par paramètre, entre l'AIC géométrique de Kanatani (λ = 2) et le MDL géométrique (λ = 2 ln(L/σ̄), plus conservateur, qui préfère le modèle dégénéré) [R3 §3, R4 §1.3]. Ici L est la diagonale de la boîte englobante de la frontière et σ̄ = √médiane(v_i), **sans** l'échelle de perception : Géométrie et Échelle restent indépendants. Exemple : L = 512 px, σ̄ = 0,03 px donne λ ≈ 19,5. Le réglage Géométrie interpole de 2 à λ_MDL.

La famille est hybride : λ va de l'AIC au MDL, tandis que λ_b et le coût de choix des relations (§11.2) sont des longueurs de code MDL pures. Conséquence assumée : avec Géométrie = 0 (λ = 2), aucune relation à q = 1 ne peut être acceptée dès que n_type ≥ 2 (2 ln 3 > 2), et les ruptures coûtent plus que les paramètres. « Géométrie = 0 » signifie donc « fidélité, sans régularisation ». Les deux extrémités du curseur sont testées.

### 3.4 Tests entre modèles emboîtés

Toute comparaison d'un modèle simple (k paramètres) à un modèle plus riche (k + Δk) se fait par

  ΔJ_eff = J_eff,simple − J_eff,riche  comparé à  λ · Δk (+ coûts de rupture et de choix)

Les deux modèles sont évalués sur les **mêmes points**, avec la même perte et les mêmes zones exclues.

- droite contre arc : Δk = 1 ;
- cercle contre ellipse : Δk = 2 ;
- coin vif contre arrondi : Δk = 1 ;
- jonction lisse contre coin : Δk = 1 ;
- relation entre primitives (§11) : Δk = q, degrés de liberté retirés, plus le coût de choix 2 ln(n_type + 1).

Il n'existe pas d'autre règle (pas de « (A − B)/σ < 2 », pas de χ² à 99 % ici et à 95 % ailleurs). Les fenêtres de regroupement (2–4°, 3–5 %) servent seulement à générer des candidats.

**Écart maximal.** On note z_S = z_{1−α/(2 n_eff)} (correction de Šidák, α = 10⁻²) ; la même valeur sert au pontage (§3.5). Quand une portée est rejetée parce qu'un point s'écarte trop, le seuil tient compte du nombre de points : τ_max,i = τ_perc + z_S · √v_i. Cela donne z ≈ 3,9 pour n_eff = 100 et 4,4 pour n_eff = 1000. Un seuil fixe de 3σ rejetterait à tort 14 % des droites justes de 200 points (n_eff ≈ 57).

### 3.5 Préférer la forme simple : échelle de perception et pontage

C'est la règle « tricher et préférer la forme la plus simple en laissant de côté les détails trop petits ». Elle agit par trois mécanismes.

1. **Zone morte sous la perception.** Chaque **forme** (zone de couleur, ou repère partagé entre plusieurs zones) reçoit une échelle de perception τ_perc = min(ρ_éch · D, τ_abs). Ici D = min(diagonale de la boîte englobante, 20 × épaisseur), où l'épaisseur vaut 2 × aire / périmètre (le rayon pour un disque, la largeur pour un trait). Ainsi un trait long et fin ne reçoit pas une tolérance de l'ordre de sa largeur. ρ_éch ∈ [0 ; 0,01] vient du réglage Échelle et τ_abs = 4 px est un plafond absolu. Tous les morceaux d'une même forme partagent la même valeur ; une frontière partagée par deux formes prend la plus petite des deux. Avec Échelle = 0,3 par défaut, une forme de 300 px reçoit τ_perc ≈ 1,3 px. La perte par point est une **zone morte** :

   ρ_i(d) = max(0, |d| − τ_perc)² / v_i

   Un écart inférieur à τ_perc coûte exactement 0, quel que soit le nombre de points concernés : seule la pénalité λ·Δk départage alors les modèles, et le plus simple gagne. Les points dans la zone morte sont marqués **tolérés**.

   La zone morte sert à **évaluer** un modèle, pas à en fixer les paramètres : à l'intérieur de la bande, la perte est plate et le minimum n'est pas unique, si bien qu'une primitive pourrait dériver jusqu'à τ_perc des données. Les paramètres d'un modèle sont donc toujours ceux des moindres carrés ordinaires pondérés ; la zone morte calcule ensuite le coût à ces paramètres. Tout réajustement robuste (pontage) ajoute un petit terme η·d²/v_i (η = 10⁻³) qui rend la solution unique.
2. **Pontage des petits détails.** Un détail plus marqué mais petit (encoche, bosse, excroissance) peut être enjambé. La perte devient tronquée : ρ_i = min(max(0, |d| − τ_perc)²/v_i, z_S²). Une série contiguë de points pontés est admise si trois conditions sont réunies :
   - l'aire entre la primitive et les points est ≤ (2 τ_perc)² ;
   - la longueur pontée totale est ≤ β · longueur de la portée (β = 10 % × Échelle) ;
   - le détail **ne décrit pas un objet distinct**. Sont protégés : une tache, un trait fin, une zone fermée, ou tout repère dont le support se trouve surtout hors de la série pontée. C'est ce qui protège le point d'un « i » posé près d'une grande forme. En revanche, les coins, segments et arcs qui ne décrivent que le détail lui-même (les flancs d'une encoche) disparaissent avec lui : sinon, sur une image nette, aucune encoche ne serait jamais pontée.

   Chaque série pontée coûte 2 λ_b (ses deux extrémités). Le calcul suit le §10.1 : coût ordinaire en O(1) d'abord, puis réajustement tronqué borné, uniquement là où il sert.
3. **Petites zones.** Une zone entièrement contenue dans la bande de tolérance d'une primitive (largeur τ_perc) est fusionnée avec sa voisine, sauf si elle décrit un objet distinct au sens du point 2. Ces fusions dépendent du réglage Échelle : elles se font dans G–J, sur une copie de la topologie, et non dans l'étape mise en cache (§14.6).

**Budget de couleur.** Les points tolérés et pontés sont exemptés de la vérification point par point (§12.3), mais pas sans limite. Par forme, l'aire qui change de zone à cause de ces écarts doit rester ≤ 2 % × Échelle de l'aire de la forme. Au-delà, la forme est retracée une seule fois avec τ_perc divisé par deux ; il n'y a pas de boucle.

Avec Échelle = 0 : τ_perc = 0, β = 0, fidélité pure. Un test vérifie que le nombre de nœuds décroît quand Échelle va de 0 à 1 (tendance : corrélation de rang ≤ −0,9, sans exiger une décroissance stricte à chaque pas).

**Calibré en P5a** : ρ_éch ∈ [0 ; 0,0033] au lieu de [0 ; 0,01] (§10.6 : à la valeur du document, la zone morte coûtait 3,7 % de ΔE sur le benchmark sans réduire le nombre de nœuds). Le budget de couleur est en place (§10.6) ; le pontage est en place depuis P5b (§10.7, presque inactif à cette valeur de ρ) ; la fusion des petites zones est en place depuis P6b (§8.2), avec le τ de la voisine principale.

### 3.6 Rôle des NFA

Le nombre de fausses alarmes (approche a contrario de Desolneux, Moisan et Morel) répond à la question « cette structure existe-t-elle vraiment dans l'image, ou est-elle due au hasard ? ». Il sert à **retenir** un repère raster (NFA ≤ ε = 1). Il **n'entre pas** dans E :

- un NFA est une borne de probabilité, non bornée, pas une vraisemblance ;
- les points de bord qui ont produit le repère sont déjà dans J, donc les compter deux fois serait une erreur.

Un repère agit sur le tracé par ce qu'il **offre** à la segmentation : des ruptures candidates, un modèle candidat sur sa portée (« sur repère », §10.2), et un modèle imposé quand l'utilisateur le force.

---

## 4. Étape A — Préparation et modèle de bruit

### 4.1 Classification de l'entrée

Avant tout calcul :

- **JPEG** : rapport entre la marche moyenne de luminance au travers des frontières de blocs 8×8 et la marche moyenne ailleurs, en ne comptant que les marches situées dans des régions qui varient (la marche et ses deux voisines le long de la ligne sont faibles, et les voisines ne sont pas nulles). Le décodage JPEG laisse des discontinuités aux frontières de blocs partout où l'image varie (dégradés, oscillations autour des bords), alors qu'un bord du dessin tombé sur la grille sépare deux aplats. Seuil 1,10, mesuré sur le benchmark (P1) : 60 % des JPEG détectés, 2 % de fausses alarmes. En P2, les scènes synthétiques ont montré que ce rapport seul prend 27 % des disques floutés pour des JPEG (peu de pixels qui varient, donc un rapport très dispersé). On exige en plus que l'écart entre les deux moyennes dépasse 4 erreurs types : 5 % de disques floutés pris à tort, 0,9 % de fausses alarmes sur le benchmark, mais seulement 51 % des JPEG détectés. Deux méthodes essayées ont été écartées : la marche aux frontières sans condition (89 % détectés, mais 10 % de fausses alarmes sur les icônes et drapeaux calés sur une grille de 8 px), et le regroupement des coefficients DCT sur les multiples d'un pas de quantification (inexploitable sur les logos aplatis sur blanc, dont l'écrêtage à 255 déplace les coefficients). Le drapeau pilote le plancher de bruit, le retrait des échos de compression (§5.4) et le σ_sys propre au JPEG (§5.6). Un JPEG non reconnu garde donc ses échos : c'est la principale faiblesse mesurée de l'étape C.
- **Pixel art** : grille native d'au moins 2 px, la plus grande période c telle qu'au moins 98 % des changements de couleur, dans les deux directions, tombent sur une même phase modulo c ; peu de couleurs. L'exigence d'une grille d'au moins 2 px évite de prendre pour du pixel art un logo simplement crénelé. Mesuré en P1 : les trois images de pixel art du corpus sont reconnues (grille de 20 px), plus le drapeau suisse, dont tous les bords tombent sur une grille de 9 px : sans dommage, ce sont des rectangles exacts. Première version : avertissement dans l'interface et traitement à la résolution native, sans flou, en polygones exacts sur les arêtes inter-pixels. Un vrai mode pixel art (à la Kopf-Lischinski) est une étape ultérieure, après vérification du brevet signalé [R5 §2].
- **Petite image** (côté < 128 px) : σ₀ = 0,7 avec le noyau gaussien discret de Lindeberg (le noyau échantillonné est faux sous 0,8), estimation de bruit globale. Taille minimale supportée : 16 px.
- **Transparence** : présence d'un alpha non constant (§4.4).
- **Grande image** : au-delà du plafond du mode (§12.5), la classification et l'estimation du bruit se font sur l'image d'origine, avant réduction.

### 4.2 Conversion

sRGB 8 bits → linéaire → LMS → racine cubique → Oklab, en f32, un plan par canal (L, a, b). Les plans sont stockés séparément (structure de tableaux) pour les filtres séparables et le SIMD [R5 §3.4].

### 4.3 Modèle de bruit

Le bruit de l'image n'est ni uniforme ni indépendant d'un canal à l'autre dans Oklab. Les trois canaux mélangent les mêmes valeurs LMS, et les zones sombres sont environ deux fois plus bruitées après la racine cubique. On l'estime donc là où il est le plus simple, sur les valeurs sRGB codées, puis on le propage [revue math. B1].

1. **Fonction de niveau de bruit** par canal, mesurée sur les valeurs codées (codes / 255), là où vivent la quantification, le JPEG et le bruit des scanners. On calcule les réponses d'Immerkær r = I ∗ N, avec N = [[1, −2, 1], [−2, 4, −2], [1, −2, 1]] et Σ N² = 36, qui annule les structures lisses (y compris un dégradé sRGB linéaire). On ne garde que les pixels dont le gradient est sous sa médiane, pour exclure les bords (ce masquage ne biaise pas l'estimation), et pas ceux dont le voisinage 3×3 touche 0 ou 255, où le bruit est écrêté (un fond blanc n'a pas de bruit mesurable, quel que soit le bruit de l'image). On les regroupe par valeur locale (16 classes). Par classe, l'écart-type robuste vaut MAD/(0,6745 · 6), avec une **médiane de données groupées** : les réponses d'une image 8 bits sont des nombres entiers de codes, et leur médiane brute avance par crans de 30 % pour un bruit d'un code. Les classes sont ensuite lissées (σ² pondéré par les effectifs sur trois classes voisines) et interpolées linéairement entre leurs valeurs moyennes. Il n'y a **pas de modèle paramétrique** : la loi α·I + β, valable en lumière linéaire pour un capteur, ne décrit ni le bruit codé (JPEG, scanner) ni l'effet d'une courbe de ton, et elle sous-estimait d'un tiers le bruit de la variante bruitée du benchmark (P1). Le bruit en lumière linéaire s'en déduit par la pente de la courbe de décodage, exacte au premier ordre. La corrélation entre canaux due au dématriçage des photos est négligée (covariance diagonale) ; c'est une approximation assumée, mesurable par les produits croisés des réponses d'Immerkær si elle s'avère gênante. Mesures P1 : bruit gaussien de loi α·I + β en lumière linéaire retrouvé à moins de 10 % ; bruit uniforme ±16 codes lu 8 % trop haut (le facteur 0,6745 vaut pour une loi gaussienne) ; images propres au plancher. **P3** : les réponses, moyennes 3×3 et tests d'écrêtage sont calculés rangée par rangée, chaque rangée source une seule fois, avec les mêmes opérations dans le même ordre (mêmes bits, testé) : 160 → 80 ms à 2 MP.
2. **Planchers** : 0,5/255 en sRGB codé (2/255 en JPEG), ramenés en lumière linéaire par la dérivée de la courbe de transfert sRGB au niveau du pixel. Sans plancher, un aplat numérique donnerait un bruit nul et une sensibilité infinie.
3. **Propagation par pixel** : Σ_n(x) = J(x) · diag(σ²(I_c(x))) · J(x)ᵀ, où J(x) est le jacobien 3×3 de la conversion lumière linéaire → Oklab au pixel x. Les valeurs LMS sont bornées à ≥ 10⁻⁴ avant dérivation, car la racine cubique a une dérivée infinie en 0.
4. **Carte locale** : le même estimateur sur des tuiles (au moins 256 pixels plats par tuile, sinon valeur globale), interpolées bilinéairement. Elle capte les variations que la fonction de niveau ne décrit pas, comme le grain d'un scan.
5. **Image analysée** : la détection de bords (étapes B à E) travaille sur l'image **non débruitée**, car le modèle de bruit n'est valable que sur elle ; son propre lissage σ₀ fait office de débruitage. Le débruitage bilatéral (réglage Nettoyage) ne sert qu'à la postérisation.

### 4.4 Alpha

Si l'alpha n'est pas constant, il forme un canal à part, avec son propre bruit et un plancher de 0,5/255. Un canal constant est retiré du calcul, faute de quoi son poids serait infini. La frontière avec le transparent est le croisement à 50 % d'alpha. Ce bord prime sur le bord de couleur au même endroit : les pixels de bord semi-transparents prémultipliés créent sinon un faux liseré coloré. En pratique (P2) : la couleur sous un pixel transparent est arbitraire (souvent celle de la forme voisine), donc la détection et la localisation lisent les couleurs **prémultipliées**, le contraste Oklab d'un point est pondéré par l'opacité, la marche d'alpha est stockée à part et compte comme un contraste (un côté transparent vaut une marche entière), et la normale pointe vers le côté opaque. La zone transparente est une entrée « aucune » de la palette. Les remplissages semi-transparents (ombres, halos) sont hors du périmètre de cette version : ils sont traités comme des couleurs opaques mélangées au fond.

---

## 5. Étapes B et C — Bords sous-pixel en couleur

C'est le socle. Méthode : Canny/Devernay dans la variante de Grompone von Gioi et Randall (IPOL 2017, code AGPL, donc implémentée depuis l'article), appliquée à un gradient couleur de Di Zenzo généralisé [R1 §1–3, R5 §1.1].

### 5.1 Organisation du calcul (coût et mémoire)

Une pile complète de dérivées à plusieurs échelles en pleine résolution coûterait environ 3 milliards de multiplications-additions à 2 MP, soit plusieurs secondes en WASM [revue ingé. B1]. On organise donc le calcul ainsi :

- **Plans pleine résolution à une seule échelle σ₀** (1, ou 0,7 pour les petites images), calculés **rangée par rangée** : les dérivées des canaux avancent ensemble, et le tenseur ne vit que dans un anneau de trois rangées, sur lequel passe la NMS (R3 : la « bande » est devenue trois rangées). Il n'en sort que les maxima locaux (pixel, axe, λ+ et ses deux voisins, tenseur), 36 octets par candidat. On **garde** en pleine résolution les plans source (sRGB et Oklab) et les trois plans Oklab lissés à σ₀ (sans dérivées) : le contraste des points et les traits fins en ont besoin après le chaînage global.
- **Pyramide** (§2) pour les grandes échelles : chaque niveau coûte le quart du précédent. On y détecte les structures larges, floues ou peu contrastées : grandes lignes, grands cercles, taches, traits épais.
- **Analyse par point**, après le chaînage global : flou, relocalisation finale et variance se calculent pour chaque point sur une **petite fenêtre de pixels bruts**, lue le long de l'axe dominant sans interpolation (R5, adopté) : k le long de l'axe (en travers du bord), i le long de l'autre axe de l'image. Les canaux de localisation y sont projetés sur un seul scalaire, la différence de couleur entre les deux côtés pondérée par le bruit (filtre adapté) : son bruit vaut 1 et sa marche vaut le rapport signal/bruit. Le profil est lissé à σ₀ le long de i, puis dérivé le long de k aux échelles voulues : pour un bord droit, c'est exactement la dérivée gaussienne 2D. Un bord dont la normale fait l'angle φ avec l'axe y paraît 1/cos φ plus large. Tous les localisateurs lisent cette fenêtre : les plans lissés ne servent qu'au contraste Oklab et aux traits fins.

### 5.2 Gradient couleur généralisé

Dérivées gaussiennes séparables à σ₀ : noyaux renormalisés (Σ g = 1, Σ x·g′(x) = −1), bords par réflexion, rayon ⌈4σ⌉ [R1 §1.1]. Tenseur de Di Zenzo **blanchi par le bruit** :

  G = ∇Sᵀ ∇S,  g_ij = Σ_c ∂_i S_c · ∂_j S_c,  S_c(v) = Σ_{u<v} 1/σ_c(u)
  λ± = ½ [ (g11 + g22) ± √((g11 − g22)² + 4 g12²) ]

**Espace de détection (M1, adopté en P2).** Les plans S_c sont les canaux sRGB codés, passés par une table de 256 valeurs qui **stabilise la variance** : σ_c(u) est le bruit mesuré au code u (§4.3), et le bruit de S vaut 1 partout où la fonction de niveau le décrit. Le tenseur des dérivées de S est donc blanchi sans calcul par pixel. La méthode d'origine (dérivées Oklab ramenées en lumière linéaire par le jacobien inverse du pixel, puis divisées par le bruit du pixel : G = ∇Lᵀ Σ_n⁻¹ ∇L) reste disponible pour comparaison. Elle a deux défauts mesurés : le poids 1/σ, lu au code brut du pixel, est corrélé au bruit lui-même dans les zones sombres (1 300 faux points par MP à 20 dB, contre 50) ; et il varie en travers d'un bord contrasté, ce qui déplace le maximum (jusqu'à 0,6 px sur un bord isoluminant flouté de 0,5 px). Chiffres au §18.2.

- **Canaux actifs** C : 3 ; 1 si l'image est grise (R = G = B partout : un seul canal porte tout) ; un de plus si l'alpha n'est pas constant (§4.4).
- **Force** E = √λ+, en unités de bruit.
- **Normale orientée** n : vecteur propre de λ+ (forme stable du §14.7, sans angle), de signe choisi pour que n · ∇L_L > 0. Sur un bord isoluminant (|∂_n L| sous 10 % du contraste), on prend le plus fort de a et b.
- **Indicateur de jonction** ρ = λ−/λ+ : proche de 0 sur un bord simple, grand près d'un coin ou d'une jonction.
- **Contraste par point** en Oklab non pondéré, calculé aux seuls maxima par différences centrées des plans Oklab lissés. Pour un bord en marche floue, Δ_c = √(2π) · s · ∂_n L_c, avec s² = σ₀² + ⅓ + 1⁄12 + σ_b² (la différence centrée et le pixel ajoutent leur variance ; σ_b : §5.5), corrigé de la distance du pixel au bord.
- **Variance du gradient sous le bruit** σ_g² = Σ_x k′(x)² · Σ_y k(y)², calculée sur les noyaux discrets réels. La valeur continue 1/(8πσ⁴) est fausse de 4 % à σ = 0,8.
- On ne lisse pas le tenseur (échelle d'intégration nulle) pour la localisation.

### 5.3 Suppression des non-maxima et position initiale

**NMS sur l'axe dominant** (variante IPOL), déterminé par θ :

- si |cos θ| ≥ |sin θ|, le point est un maximum si E(x−1, y) < E(x, y) ≥ E(x+1, y) ;
- sinon, test vertical équivalent.

L'inégalité stricte d'un côté départage les plateaux de façon déterministe.

**Correction de Devernay** le long de cet axe :

  η = ½ (a − c) / (a − 2b + c),  a = E(p − d), b = E(p), c = E(p + d)

- η = 0 si a − 2b + c = 0 ;
- |η| ≤ ½ ;
- biais résiduel tabulé par simulation et soustrait [R1 §3.1].

Mesuré en P2 : sur une marche nette anti-crénelée alignée sur la grille, la parabole sur E est **exacte** quel que soit le noyau de dérivation antisymétrique (a − 2b + c ne dépend pas de la couverture α du pixel de bord, et η = ½ − α : c'est la formule de la surface partielle). Le biais ne vient que de l'obliquité : au plus 0,03 px, pour une pente de ½ à ¾. La table est indexée par (flou, pente, |η|) et impaire en η. La variante sur ln λ+ (M4) est exacte pour un profil gaussien mais biaisée de 0,04 px sur ces marches nettes : non retenue (§18.2).

R1 est appliqué : axe dominant ⇔ g11 ≥ g22, comparaison sur λ+, rien d'enregistré sous le seuil bas, normale calculée aux seuls maxima. R2 aussi, dans sa forme exacte la plus simple : une tuile 8×8 dont tous les octets, ainsi que ceux des tuiles voisines à portée du noyau, sont identiques a des dérivées exactement nulles et est sautée (80 % des tuiles d'un logo de 2 MP ; environ −15 % sur le temps de l'étape C ; résultat identique au bit près, testé). La borne générale par étendue n'ajouterait que les tuiles dont l'étendue est sous un code.

### 5.4 Seuils et chaînage

Après blanchiment, en zone plate, trace(G)/σ_g² suit une loi χ² à 2C degrés de liberté (C = nombre de canaux actifs). Pour un nombre pair de degrés,

  P(χ²_{2C} > x) = e^{−x/2} Σ_{i<C} (x/2)^i / i!

Les seuils haut H et bas L correspondent à p_H = 10⁻⁵ et p_L = 10⁻² par pixel. Ils sont calculés une fois par (C, p), par bissection sur le logarithme de la queue. Le test sur λ+ ≤ trace est conservateur (d'un facteur ≈ 2,6 à 10⁻²).

**Loi exacte de λ+ (M3, adopté).** Pour C = 3, la densité jointe des valeurs propres du tenseur, ¼ (λ₁ − λ₂) e^{−(λ₁+λ₂)/2}, s'intègre en

  P(λ+/σ_g² > x) = x e^{−x/2} + e^{−x}

(vérifiée par simulation sur 4·10⁵ tirages, dans les tests). Pour C = 1, le tenseur est de rang 1 et λ+ est la trace : e^{−x/2}. Ces deux formes remplacent la table simulée. Pour C = 4 (alpha), il n'y a pas de forme élémentaire : on garde la borne par la trace.

**Échelle du bruit mesurée sur l'image (M2, adopté sous une autre forme).** Le modèle de bruit du §4.3 est mesuré en haute fréquence : il sous-estime un bruit corrélé (image agrandie, texture, JPEG). On mesure donc le bruit dans la statistique elle-même, mais sur la **plus petite** valeur propre λ− = trace − λ+. Un bord, un dégradé ou le pied d'un bord font varier tous les canaux dans une seule direction : ils ajoutent un terme de rang 1 au tenseur et laissent λ− au bruit. Pour C = 3, la même densité jointe donne P(λ−/σ_g² > x) = e^{−x} : λ− suit une loi exponentielle de moyenne 1 (vérifié par simulation). Le facteur d'échelle est la médiane de λ− sur l'image (un pixel sur quatre, zéros exacts exclus), divisée par ln 2 ; il multiplie les deux seuils et les variances de position (§5.6), et ne descend jamais sous 1 (le plancher de bruit est voulu). Les quantiles bas de trace(G), prévus au départ, ne conviennent pas : sur un logo propre, les seuls pixels non nuls sont les pieds des bords, et leurs quantiles ne disent rien du bruit. Mesuré : facteur 1,01 sur du bruit blanc, 31 sur du bruit agrandi ×2, 270 sur une texture ; les faux points passent de 83 000 à 12 700 par MP sur l'ensemble des images sans bord (le reste vient d'un seul cas, ci-dessous). Pour C ≠ 3, le facteur reste à 1. **P7** : un facteur local, lu sur λ+ par tuile, s'y ajoute sur les images reconnues comme JPEG (§12.6).

**Plancher perceptif** : un point n'est gardé que si |Δ| ≥ ΔE_min = 0,02 (réglé par Détail). Cela écarte les bords statistiquement réels mais invisibles. Le contraste dépend du flou, connu seulement après le chaînage : on écarte d'abord les points sous ΔE_min/4 en supposant le bord net, puis on applique le plancher avec le flou mesuré (un point écarté coupe sa chaîne).

**Rampes.** Un dégradé raide dépasse les seuils partout, et la quantification y crée des maxima locaux qui ne sont pas des bords. Deux règles les écartent (P2) : un point dont la réponse ne retombe pas d'un côté (plus de 70 % du maximum à 3 et à 6 px) est sur une rampe ; un bord dont le flou mesuré dépasse 4 σ₀ n'est pas un bord de ce niveau et revient à la pyramide. Sans elles, la formule du contraste, qui suppose une marche, prend une rampe pour un bord très flou et très contrasté.

**Artefacts JPEG** (image reconnue comme JPEG, §4.1). Le plancher perceptif ne suffit pas contre les échos : à qualité 50, ils dépassent ΔE_min et donnent 7 500 faux points par MP autour des formes. Deux règles par chaîne :
- **écho** : un point dont le contraste est sous le quart de celui du bord le plus fort de son macrobloc 16×16 (la quantification ne résonne que dans les blocs que traverse un bord fort) ; une chaîne faite pour plus de la moitié d'échos est retirée (370 faux points par MP restants) ;
- **frontière de bloc** : chaîne dont 80 % des points longent une ligne de la grille de 8 px (à moins de 0,75 px) avec un contraste sous 3 ΔE_min.
Le prix : dans un JPEG, un vrai bord faible collé à un bord quatre fois plus contrasté est perdu pour l'étape C.

**Chaînage** [R1 §7.1] :
- voisinage 5×5 ;
- lien A → B si g(A)·g(B) > 0 et AB · g(A)^⊥ > 0 (le côté sombre reste du même côté) ;
- au plus un successeur et un prédécesseur par point ;
- pour l'indépendance à l'ordre de parcours, liens triés par longueur quantifiée au 1/16 de pixel (tri par paquets, linéaire) puis par indice, et acceptés gloutonnement ;
- un lien B → A est refusé si A → B existe (pas de boucle de deux points) ;
- le chaînage se fait sur la liste globale des points, triée par rangée puis colonne : un index du début de chaque rangée tient lieu de plan (R9).

**Hystérésis** le long des chaînes : une chaîne survit si un point dépasse H ; les points sous L la coupent. Les extrémités près des jonctions (le gradient y est indéfini) gardent leur tangente pour l'étape D.

**Validation des chaînes** (optionnelle, non faite en P2 : elle viendra avec les NFA de l'étape D) : NFA = N_chaînes · H(μ)^{n_eff}, où μ est le gradient minimal le long de la chaîne et H(μ) = P(|∇| ≥ μ) la distribution empirique sur l'image. Les points d'une chaîne ont été sélectionnés par la NMS, donc le modèle de fond est optimiste : ε se calibre sur des images de bruit.

### 5.5 Analyse par point : flou, localisation finale

Sur la fenêtre de chaque point (§5.1), en deux passes : le profil et le flou, puis la position.

1. **Flou σ_b**, par forme fermée sur deux échelles. Pour une marche de flou t₀, le gradient vérifie E²(t) ∝ h²/(t₀ + t). Avec deux échelles t₁ < t₂ et R = E²(t₁)/E²(t₂) :
   t₀ = (t₂ − R·t₁)/(R − 1).
   Ici t₁ = σ₀², t₂ = 4σ₀², et E est le sommet de la dérivée du profil le long de l'axe (sommet d'une parabole sur ln E). Le long de l'axe, t₀ vaut (1⁄12 + σ_b²)/cos²φ + σ₀² tan²φ : le pixel compte pour 1⁄12, et le lissage le long de i élargit un bord oblique. Pour éviter le biais d'un rapport moyenné à faible rapport signal/bruit, on moyenne d'abord E²(t₁) et E²(t₂) sur la portion droite de la chaîne autour du point (8 points de chaque côté, tant que la normale tourne de moins de 20°), puis on applique la formule une fois. Les points dont la fenêtre contient un autre bord sont exclus. Une table (flou vrai → estimation brute, par σ₀) corrige les noyaux discrets. Le maximum γ = ½ n'est pas calculé.
   Mesuré (P2) : σ_b = 0,5 ; 1 ; 2 retrouvés à 0,03 ; 0,02 ; 0,02 px près. Sur un bord net, l'estimation moyenne est 0,04 px et son erreur quadratique 0,09 px : σ_b² est connu à ±0,01 px², mais la racine amplifie près de zéro, et un bord aligné sur la grille à mi-pixel ne se distingue pas d'un flou de 0,29 px. Le générateur de scènes floutait avec une gaussienne échantillonnée, fausse sous 0,8 px (0,46 pour 0,5 demandé) : il utilise maintenant le noyau discret de Lindeberg.
2. **Échelle de localisation.** En P2, le niveau de pleine résolution localise toujours à σ₀ en travers du bord (Devernay, surface partielle) ; l'ajustement erf suit le flou par sa fenêtre et son modèle. σ_loc = max(σ₀, σ_b/2) ne servirait qu'au-delà de σ_b = 2σ₀, où l'ajustement erf est de toute façon choisi. Au-delà de 4σ₀, le point revient à la pyramide (§5.4).
   Sur un bord courbe, le lissage et le flou optique tirent le point vers le centre de courbure de κ(σ₀² + σ_b²)/2 pour Devernay, de κσ_b²/2 pour les deux autres (qui modélisent la courbure). La lecture le long de l'axe (R5) ajoute pour Devernay un terme de sens opposé, κ s² tan²φ : le long de l'axe, la normale d'un bord courbe tourne vers l'axe, et le maximum de la dérivée le suit. Les deux termes sont soustraits ; κ vient du cercle passant par le point et ses voisins à trois points de distance sur la chaîne, borné à 0,3 px⁻¹. Le résidu, κ(r₀ + r₁σ_b²) par localisateur, est tabulé sur des disques de 4 à 35 px de rayon (r₀ = 0,16 ; −0,06 ; 0,08 px² pour Devernay, surface partielle, erf).
3. **Localisateur** : celui dont la variance totale prédite, var_n + σ_sys² (§3.1), est la plus petite ; à égalité, le moins coûteux. C'est le critère du §3 appliqué au choix de la méthode ; les seuils fixes sur σ_b et sur le JPEG ne sont plus que des conditions de validité.
   - **Devernay** sur la dérivée du profil à σ₀ (parabole sur E, table de biais du §5.3). Le maximum est cherché à ±2 px du pixel détecté, car la détection a eu lieu dans un autre espace.
   - **Effet de surface partielle** (Trujillo-Pino 2013), si σ_b < 0,7 px et pas de JPEG : sur trois colonnes de pixels bruts de 2m + 1 rangées, la somme d'une colonne donne la position moyenne du bord dans cette colonne, ȳ = ((2m + 1)(A + B)/2 − S)/(A − B), et les trois positions donnent la parabole a + b·i + c·i² (a = ȳ₀ − c/12). A et B sont lus sur les deux rangées au-delà de la fenêtre ; m suit la pente et le flou (2 à 4 pour un bord net). La somme est insensible au flou tant que la transition tient dans la fenêtre, mais elle additionne le bruit de toutes ses rangées : variance ≈ 8/SNR² pour m = 2, contre 0,8/SNR² pour Devernay. La surface partielle n'est donc choisie que sur les images propres (SNR ≳ 150).
   - **Ajustement d'une marche floue** B + (A − B)·Φ((k − a − b·i − c·i²)·cos φ/s) par Gauss-Newton sur (a, b, c, A, B), au plus 4 itérations, sur les pixels bruts de 5 à 9 colonnes. La largeur s² = σ_b² + 1⁄12 est fixée par le flou de la portion droite (la boîte du pixel remplace l'intégration du modèle sur sa surface, exacte jusqu'au quatrième moment) ; Φ est lue dans une table. Le nombre de colonnes est le plus petit qui donne une erreur prédite sous 0,03 px : plus de colonnes moyennent plus de bruit, mais arrondissent les coins et corrèlent les voisins. C'est le meilleur localisateur dès que le bord est flou ou bruité.
   Un localisateur qui échoue (fenêtre traversée par un autre bord, côtés non plats, divergence) laisse la place à Devernay, et le point est marqué.
4. **Espace de localisation** : on détecte dans l'espace stabilisé, et la position finale se calcule sur les canaux sRGB gamma. C'est là que les moteurs SVG anti-crénèlent, et le croisement à 50 % reproduit alors le raster. **Confirmé en P2** sur des scènes mélangées en sRGB gamma : 0,006 px (net) et 0,007 px (flou 1) en sRGB gamma, contre 0,042 et 0,142 px en Oklab. Sur des scènes mélangées en lumière linéaire (flou optique), aucun des deux espaces n'est le bon : 0,089 et 0,088 px en sRGB gamma, 0,070 et 0,118 px en Oklab. L'interrupteur reste ; une localisation en lumière linéaire pour les photos est à mesurer en P8.
5. **JPEG** : l'hypothèse de départ (localiser sur L seul, à cause du sous-échantillonnage de la chrominance) est **infirmée par la mesure**. Sur JPEG qualité 50 flouté de 1 px, les trois canaux donnent 0,119 px contre 0,150 px sur L seul ; avec une chrominance sous-échantillonnée 4:2:0 (simulée : moyennée par blocs 2×2 et répétée), 0,131 contre 0,159 px. La projection adaptée pondère déjà chaque canal par son contraste et son bruit. On localise donc sur les trois canaux ; l'interrupteur reste.

### 5.6 Variance par point

Pour l'estimateur de Devernay à σ₀, avec s² = σ₀² + σ_b² + 1⁄12 [R1 §7.2, adapté ; algèbre vérifiée par la revue] :

  var_n = (3/8) · (1/SNR²) · (s/σ₀)⁶,  SNR² = Σ_c Δ_c² / σ_c²

Le SNR est calculé sur les canaux de **localisation** (sRGB gamma), avec leur bruit mesuré aux couleurs des deux côtés : c'est la marche du scalaire projeté. Pour la surface partielle, la variance est la propagation du bruit dans la formule fermée ; pour l'ajustement erf, le terme (JᵀJ)⁻¹ de la position, l'ajustement se faisant sur les pixels bruts, de bruit 1. Toutes sont multipliées par le facteur d'échelle du bruit mesuré sur l'image (§5.4).

**Mesuré en P2** (bords droits bruités à 25 dB, covariances de la même scène sans bruit soustraites) :

| Localisateur | variance mesurée / prédite | longueur de corrélation ℓ (κ_c = ℓ/Δs) | σ_sys à σ_b = 0 ; 0,5 ; 1 ; 2 (px) |
|---|---|---|---|
| Devernay | 1,63 | 2,2 px | 0,007 ; 0,007 ; 0,011 ; 0,033 |
| Surface partielle | 0,95 | 1,4 px | 0,005 ; 0,013 ; 0,032 ; 0,111 |
| Ajustement erf | 0,81 | 5,6 px | 0,019 ; 0,014 ; 0,012 ; 0,054 |

- La formule de Devernay sous-estime l'écart-type de 28 % (risque n° 3 du §17) : le rapport est tabulé et appliqué. Après correction, l'erreur mesurée suit la prédiction à 1 % près là où le bruit domine (0,0231 px pour 0,0233 à 30 dB ; 0,0617 pour 0,0614 à 20 dB).
- La longueur de corrélation de Devernay est 2,2 px, et non 2√π σ₀ = 3,5 px (§3.2) : les valeurs mesurées sont tabulées par localisateur et servent à κ_c, stocké par chaîne avec l'espacement moyen de ses points.
- **JPEG** : la compression déplace les bords d'une façon que le bruit ne décrit pas (0,12 px à qualité 50 pour 0,02 px prédit), et la qualité d'une image décodée n'est pas connue. Un σ_sys propre aux images reconnues comme JPEG est donc calibré à qualité 50 (0,11 px pour l'ajustement erf, 0,16 px pour Devernay) : prudent à haute qualité (0,11 prédit pour 0,045 mesuré à qualité 90).

Chaque point stocke : position, normale orientée, contraste Δ (Oklab), marche d'alpha, force E, σ_b, σ_loc, var_n, σ_sys, ρ, identifiant de chaîne, estimation brute du flou, localisateur, drapeaux (sans profil, repli, fenêtre encombrée, flanc de trait). Stockage en structure de tableaux dans l'ordre des chaînes, 74 octets par point.

### 5.7 Traits fins (Steger)

Un trait de largeur W ≲ 3–4 px donne deux bords trop proches pour être localisés séparément. On le détecte comme une **crête** (ligne centrale + largeur) selon Steger 1998. Le code de référence est GPL, donc on part de l'article [R1 §6]. Calcul sur L seul, aux niveaux de pyramide utiles :

- hessienne, vecteur propre n de la plus grande |valeur propre| ;
- t = −(r_x n_x + r_y n_y)/(r_xx n_x² + 2 r_xy n_x n_y + r_yy n_y²) ;
- point de crête si |t n_x| ≤ ½ et |t n_y| ≤ ½ ;
- sélection d'échelle par N_γ = t^{4γ}(L_pp² − L_qq²)², avec γ = ¾. La forme t^{2γ} de [R1 §4.3] est fausse : elle sélectionne t₀/3. Le résultat t_sel = t₀ ne vaut que pour un profil gaussien ; la table de correction absorbe le cas d'une barre plate ;
- largeur et décalage corrigés par une table (largeur, asymétrie) → (largeur vraie, décalage), construite par simulation du profil analytique.

**Choix entre crête et paire de bords** : déterministe, selon la largeur corrigée. On traite le trait comme une crête si W < c · σ_loc, où c est tabulé par simulation : c'est la largeur à laquelle l'erreur de localisation à deux bords égale celle de la crête. Comparer les deux réponses normalisées n'aurait pas de sens, car elles n'ont pas la même unité.

**Réalisé et mesuré en P2.**
- Niveau 0 seulement : hessienne par différences à trois points sur L lissé à σ₀, seuils à 2,58 et 4,42 écarts-types du bruit de la hessienne (p_L et p_H bilatéraux, bruit de L propagé par le jacobien, facteur d'échelle du §5.4), chaînage au plus court avec un lien de chaque côté de la normale. La normalisation N_γ est calculée et testée (exposant 4γ), mais la sélection entre niveaux de pyramide attend les taches et les traits larges (P4).
- **Largeur** : la table de Steger (écart des deux flancs → largeur) est mal conditionnée sous 2σ, où l'écart des flancs ne dépend presque plus de la largeur : 0,6 px d'erreur quadratique sur des traits de 1 à 3 px. La largeur vient donc de l'**effet de surface partielle** sur les pixels bruts de L : sur une colonne en travers du trait, Σ (valeur − côté) = largeur × contraste quel que soit le flou, et le contraste est la valeur extrême dès qu'un pixel est entièrement couvert. Erreur : 0,22 à 0,30 px de 1 à 2 px de large. Sous 1,5 px, largeur et contraste ne sont pas séparables (0,37 px à 0,75 px de large) : la largeur est alors une borne supérieure. La table de Steger ne sert plus qu'au décalage du centre vers le flanc faible.
- **Centre** : 0,05 à 0,10 px d'erreur quadratique de 2 à 0,75 px de large.
- **Fausse crête de mélange** : entre deux couleurs de clarté voisine, la clarté de leur mélange (anti-crénelage en sRGB gamma) sort de l'intervalle des deux, et une crête de L longe le bord. Une crête dont le contraste de L est sous la moitié du contraste Oklab d'un point de bord situé à moins de 0,6 px est retirée.
- **Seuil crête / paire de bords** : c = 2,4 (σ₀ = 1) et 2,9 (σ₀ = 0,7), mesuré : à 2 px, les flancs déduits de la crête sont à 0,19 px et les deux bords à 0,31 px ; à 3 px, 0,18 contre 0,085 px.
- **Limites** : le calcul sur L seul manque les traits de même clarté que leur fond (rappel de 88 à 91 % sur des couleurs tirées au hasard, plus de 95 % sur des traits sombres sur fond clair) ; quelques points de crête parasites subsistent sur les traits de 3 à 4 px (2 % de leur longueur) et sur le bruit (190 points par MP pour un bruit de 10 codes). Les points de bord situés sur les flancs d'une crête retenue sont marqués.

**Mesuré en P3 (paires de bords des traits fins).** Là où le rappel des crêtes s'effondre (2,5 à 4 px), les deux flancs sont bien trouvés comme bords : sur des traits verticaux sombres sur fond clair, un point par rangée sur chaque flanc, à 0,06 px (3 px), 0,03 px (3,5 px) et 0,01 px (4 px) en image nette, 0,14 ; 0,07 et 0,03 px avec un flou de 0,7 px et un bruit de 2 codes (l'écart est surtout un biais : les deux fenêtres se tirent l'une l'autre). Plus fin, les flancs restent détectés mais déplacés et atténués : 0,15 et 0,26 px à 2 px de large (contraste 88 %), 0,74 et 0,33 px à 1 px (contraste 58 %). L'association en tient compte (§9.2).

Le repère « Trait » contraint les deux frontières de la zone fine à rester parallèles, et peut créer cette zone si la postérisation l'a perdue (§8.2). L'émission en trait SVG (`stroke`) viendra plus tard.

---

## 6. Étape D — Détecteurs de primitives

Ils travaillent sur les chaînes de C (ordonnées, sous-pixel, pondérées) selon le principe d'EDLines/EDCircles, dont le code des auteurs est sous MIT [R2 §1.2, R5 §1.2]. Toutes leurs décisions de modèle suivent le §3.4.

### 6.1 Segments de droite

1. **Croissance le long d'une chaîne** : ajustement par moindres carrés totaux pondérés (w_i = 1/v_i), puis extension tant que le point suivant reste sous τ_max (§3.4), et réajustement.
2. **Ajustement** : centroïde pondéré, matrice de dispersion, direction = vecteur propre de λmax. Covariances : var(φ) = κ_c / Σ w_i t_i² et var(décalage au centroïde) = κ_c / W, soit une incertitude en sablier [R2 §1.5].
3. **Validation a contrario** : NFA = N⁴ · B(n, k, 1/8), où k compte les points dont l'orientation est à moins de 22,5° de la normale. Comme LSD, les orientations utilisées ici viennent du masque 2×2, qui minimise la dépendance entre voisins [R2 §1.1]. Elles sont calculées aux points de la chaîne sur l'image source légèrement lissée (σ = 0,6, comme LSD), et **pas** sur le plan de dérivées à σ₀, dont les voisins sont trop corrélés. La longueur minimale est alors ≈ 12 px à 512². ε se calibre sur des images de bruit et d'aplats JPEG.
4. **Grandes lignes interrompues** : ce cas (« lignes coupées par d'autres formes ») passe par la relation de colinéarité de l'étape I (§11), **pas** par la fusion de D. La fusion de D ne réunit que des fragments d'un même bord séparés par une lacune de détection : test de Mahalanobis sur (θ, ρ), les deux droites étant exprimées au même point de référence (entre les segments), avec Δθ ramené dans (−π, π]. Puis test du trou NFA(union) < NFA(s₁) · NFA(s₂), avec le nombre de paires testées explicitement compté [R2 §1.6].
5. **Hough** : seulement en secours, pour des alignements très lointains (règles, grilles), par vote à noyau elliptique tiré des covariances. L'idée vient de KHT ; on ne prend que l'article, le code étant GPL.

### 6.2 Coins et jonctions

- **Topologiques** (exacts) : coins de pixels où au moins 3 étiquettes de zones se rencontrent (étape F). L'ordre m est le nombre de frontières incidentes.
- **Géométriques** (raster) : nécessaires pour les coins en L, qui ne séparent que 2 zones et sont donc invisibles en topologie. On calcule l'opérateur de Förstner **localement**, sur des fenêtres autour des candidats (points à fort ρ, extrémités de chaînes). Sous le bruit, avec des échantillons corrélés, la trace de M suit approximativement (n_px/n_w) · σ_g² · χ²_{2C·n_w} (approximation de Satterthwaite), où n_px est le nombre de pixels de la fenêtre (Σw pour une fenêtre pondérée) et n_w ≈ A/(2πσ₀²) son nombre d'échantillons effectifs (A = (Σw)²/Σw² pour une fenêtre pondérée). Le seuil s'en déduit ; il est vérifié par simulation. La rondeur doit vérifier q = 4 det M / (tr M)² > 0,5. Position par
  x̂ = (Σ w_i g_i g_iᵀ)⁻¹ Σ w_i g_i g_iᵀ x_i, covariance σ̂² M⁻¹ [R2 §3.2].
  Le même système avec les tangentes donne le **centre d'un arrondi**.
- **Position d'un coin** : intersection, pondérée par les covariances, des primitives ajustées sur chaque branche, en excluant les points à moins de 2σ_loc + σ_b du sommet (zone où l'anti-crénelage mélange les zones). Le maximum de Harris n'est jamais utilisé comme position : il est biaisé vers l'intérieur.
- **Typage** L, T, Y, flèche, X d'après les angles des branches [R2 §3.5].

### 6.3 Vif ou arrondi

**Géométrie du congé** [R2 §4.1] : sommet virtuel V, angle intérieur φ, bissectrice intérieure b, directions des branches u_k :

  C(r) = V + (r / sin(φ/2)) · b,  T_k = V + (r / tan(φ/2)) · u_k,  flèche h = r (1/sin(φ/2) − 1)

**Ajustement** : on minimise la distance des points à la courbe composite droite–arc–droite. Elle est continue en r, ce que ne serait pas une affectation des points qui change avec r. Ce n'est pas garanti unimodal : on encadre sur une grille de 16 valeurs, puis recherche dorée.

**Décision** : un coin vif flou n'est pas un coin vif géométrique, car le lieu des points de bord d'un coin vif flouté est lui-même arrondi, de 0,3 à 1 px. Comparer un coin géométrique à un congé géométrique ferait donc gagner le congé à chaque fois. On compare plutôt deux **modèles du lieu observé** :
- coin vif convolué par le flou total s (s² = σ_loc² + σ_b²), dont le lieu, à l'échelle s près, ne dépend que de φ : une table en φ ;
- congé de rayon r convolué par le même flou : une table en (φ, r/s).

Arrondi si ΔJ_eff > λ · 1 (§3.4). Le rayon minimal détectable découle alors du flou, au lieu d'être fixé à la main. Une variante plus simple, utilisée en mode Rapide, exclut des deux ajustements les points à moins de 2σ_loc + σ_b du sommet.

**Contrôle multi-échelle** : pour un coin vif, κ_max · σ_eff = c(φ) est constant, la table c(φ) étant faite par simulation ; pour un arrondi, κ_max ≈ 1/r. Ce contrôle produit des candidats et un diagnostic, pas la décision. Les éditions de l'utilisateur (vif imposé, rayon glissé à la souris) priment toujours.

### 6.4 Arcs, cercles, ellipses

Les chaînes sont découpées en arcs convexes, aux coins et aux inflexions. Pour chaque arc [R3 §1–3] :

- **Cercle** : ajustement algébrique *Hyper* (Al-Sharadqah & Chernov 2009, sans biais du second ordre), puis Levenberg-Marquardt dans le paramétrage de Chernov (A, B, C, D, contrainte B² + C² − 4AD = 1 éliminée). Ce paramétrage traite proprement la limite « droite » (R → ∞), là où un LM en (centre, rayon) est mal conditionné.
- **Ellipse** :
  - Halíř & Flusser 1998 après normalisation de Hartley : problème propre 3×3, toujours une ellipse ;
  - garde-fous : nombre de conditionnement de S₃, itération inverse si les valeurs propres sont proches, repli sur le cercle si aucun vecteur ne vérifie 4ac − b² > 0 ;
  - en mode Précis, hyper-renormalisation de Kanatani (nombre d'itérations fixe, arrêt déterministe), avec repli sur Halíř–Flusser si le résultat est une hyperbole ;
  - raffinement géométrique par la distance point–ellipse d'Eberly (bissection garantie). Si a ≈ b, φ est indéfini et on bascule sur le modèle cercle.
- **Étendue** : c'est une précaution de conditionnement, pas une règle de décision. Un cercle libre exige un arc ≥ 25–30°, une ellipse libre ≥ 120°, car en dessous la variance du rayon explose (en 1/Δ⁴). Un arc plus court peut toujours suivre un repère cercle ou ellipse établi ailleurs : c'est le modèle « sur repère » (§10.2), sans limite d'étendue.
- **Test des séries** sur le signe des résidus : de longues séries de même signe révèlent un mauvais modèle (superellipse, rectangle arrondi pris pour une ellipse), même si le résidu total est faible.

**Regroupement d'arcs** (un cercle coupé par d'autres formes), à la Fornaciari 2014 :
- convexités compatibles ;
- centres compatibles (Mahalanobis, ou cordes parallèles : leurs milieux sont alignés avec le centre) ;
- ajustement conjoint ;
- validation par NFA : fraction du périmètre soutenue par des points bien orientés ;
- union-find contre les doublons [R3 §2.2–2.4].

Les paires sont cherchées par grille spatiale des centres, avec un plafond par arc (§14.3).

### 6.5 Taches (blobs)

Laplacien normalisé t(L_xx + L_yy) et déterminant de la hessienne t²(L_xx L_yy − L_xy²) sur les niveaux de pyramide, sur L. On cherche les extrema dans (x, y, t). Pour un disque de rayon r, l'extremum est à σ = r/√2, ce qui donne le rayon directement. Raffinement par interpolation quadratique 3D [R3 §4.1]. Usage :

- repères Cercle pour les petits points que l'ajustement de contour ne traite pas bien ;
- insertion d'une zone que la postérisation a perdue (§8.2).

Les trames (points réguliers à une même échelle) et MSER/MSCR viendront plus tard.

### 6.6 Réalisé et mesuré en P4

Module `detect/` (`openvectorizer detect` pour les mesures). Branché dans `vectorize` après l'étape C : les repères sont exportés comme **candidats**, le tracé ne les lit pas encore. λ est partout le λ_MDL du §3.3 (L : étendue de la primitive, σ̄ : médiane de √v de ses points), ce qui préfère le modèle simple.

**Ordre.** (1) Coniques entières d'abord : chaque morceau de chaîne non expliqué est ajusté (cercle, ellipse) et, s'il est significatif, réclame ses points ; sans cela, sur un JPEG, la croissance tolérante coupait les cercles et les ellipses en cordes (q50 flou 1 : 1 ellipse sur 8 retrouvée au lieu de 8). (2) Segments sur les points restants. (3) Coins. (4) Arcs sur ce qui reste (congés exclus), puis regroupement de tous les arcs. (5) Un segment posé sur une conique trouvée est absorbé (test « sur repère » 0 paramètre contre droite libre, 2 λ). (6) Taches. (7) Jonctions après la postérisation.

**Écarts au document, imposés par la mesure.**
- **Croissance des segments** : le point suivant est comparé à la droite courante avec la variance v_i **plus celle de la droite à son abscisse** (le sablier κ(1/W + s²/Σws²)). Sans ce terme, une droite courte extrapolée sur un bord bruité s'arrête bien avant sa fin (20 dB : extrémités à 3,1 px RMS ; 0,6 px avec ce terme et les corrections suivantes). Les bouts que la droite finale n'explique pas sont rognés.
- **Orientation canonique** : sur un bord faible et bruité, la normale d'un fragment de chaîne peut se retourner avec son contraste (orientation tirée de a ou b). Chaque segment est orienté par sa paire de couleurs (contraste moyen sur un axe fixe), et le décompte a contrario prend l'orientation de chaque morceau de chaîne. Sans cela, les fragments d'un même côté ne fusionnaient pas (30 dB : extrémités à 2,9 px RMS au lieu de 0,54).
- **Fusion** : test de Mahalanobis sur (θ, ρ) puis test du trou NFA, sans test point par point de la droite réunie (il refusait des fusions justes). Après la fusion, chaque segment passe le test droite contre arc (Δk = 1) : sur un JPEG, la tolérance (σ_sys de 0,16 px) laisse pousser des cordes de 15 à 20 px sur les cercles.
- **Vif ou arrondi** : modèle du lieu observé tabulé par `calibrate` (table `corner_locus` en (φ, r/s), φ de 30° à 150°, médiane de 9 coins par case, s mesuré sur les points). Le lieu d'un coin vif flou n'est pas exactement un arc : son écart RMS au modèle (`corner_sigma`, 0,31 s à 30°, 0,08 s à 90°, 0,01 s à 150°) est ajouté à la variance des points de la zone, comme σ_sys pour un bord droit. Sans lui, des coins vifs nets étaient déclarés arrondis (r ≈ 1 px) : vif/arrondi juste à 84 % au lieu de 100 %. La zone est l'ensemble des points de bord à portée du sommet **dans le secteur** des deux branches (à 1,5 px près) : les échos JPEG au-delà du sommet tiraient le rayon vers 0. Un coin vif extrême (> 150°) n'est pas tabulé (le rayon y est indéterminé).
- **Förstner** : seulement aux paires d'extrémités de chaînes proches dont l'une porte déjà une primitive (le cas « branche trop courte ») ; sur du bruit compressé en JPEG, les paires quelconques donnaient 1 750 faux coins par MP.
- **Cercles et ellipses** : comme prévu (Hyper, LM de Chernov au jacobien analytique, Halíř–Flusser, raffinement d'Eberly). Le test des séries ne rejette un modèle que si le résidu dépasse aussi le bruit (sinon les biais systématiques d'une image nette le feraient rejeter partout). Regroupement : candidats par grilles des centres et des extrémités (≤ 16 par arc, ≤ 10⁶ tests), filtre rapide (médiane des écarts de quelques points de l'un au modèle de l'autre ≤ max(3 px, 0,35 r)), ajustement conjoint, Δk = k₁ + k₂ − k. Un cercle est « entier » au-delà de 300° couverts.
- **Taches** : échelles σ = 2^{k/2} sur le niveau ⌊k/2⌋ (1 ou √2 pixel du niveau), rayon ≥ 2 px. Le bruit de Λ est mesuré sur l'image (1,4826 × médiane de |Λ|) en plus du modèle blanc. Trois tests ajoutés : tache isolée (l'anneau à 2r diffère du centre d'au moins la moitié du contraste, dans les 8 directions) ; pas d'arête d'un seul côté ni le long d'un axe (crêtes du laplacien le long d'un bord ou d'un trait fin) ; rapport tr²/det < 6,25 (ρ = 4, taches rondes seulement : avec ρ = 10, 40 fausses taches sur les traits fins d'une scène de 2 MP) ; en JPEG, tache sous le quart du contraste d'un bord voisin = écho.
- **Jonctions topologiques** : coins de pixels où 3 ou 4 étiquettes se rencontrent, gardés s'il y a des points d'au moins deux chaînes à 5 px (les jonctions de bandes de dégradé n'en ont pas), position par intersection pondérée des branches (segments finissant ou passant là), type L/T/Y/flèche/X.
- **Multi-échelle** : les bords n'existent qu'au niveau 0 (P2), la fusion du §7.2 sert donc aux doublons (coins, cercles, taches de deux niveaux).

**Mesures** : §13.1. **Temps** : §14.2.

---

## 7. Étape E — Le graphe de repères

### 7.1 Structure interne

| Champ | Contenu |
|---|---|
| type | Segment, Coin, Jonction, Arc, Cercle, Ellipse, Trait, Tache ; plus les relations Symétrie, Répétition, Alignement produites en I |
| géométrie | droite (θ, ρ) + extrémités ; cercle (C, r) + étendue ; ellipse (C, a, b, φ) + étendue ; coin : sommet, branches, rayon ; trait : ligne centrale + largeur |
| covariance | des paramètres (déjà multipliée par κ_c) |
| échelle | σ de détection (niveau de pyramide) |
| signification | −log₁₀ NFA (détection et affichage seulement) |
| support | chaînes de bords qui le soutiennent, et frontières qu'il touche |

Les repères sont stockés dans une arène (`Vec` + indices `u32`) avec une grille spatiale. Le type exporté vers l'interface (`guide::Guide`, généré en TypeScript) reste un objet de transfert séparé : type, point clé, statut, tracé SVG.

### 7.2 Fusion multi-échelle et statut

Deux repères de même type sont fusionnés si le test §3.4 l'accepte (Δk = nombre de paramètres). Comme deux détections d'un même objet partagent une partie de leurs points, la covariance de leur différence est Σ₁ + Σ₂ − 2Σ₁₂ ; l'ignorer rendrait la fusion trop facile, ce qui est sans gravité pour éliminer des doublons, mais le terme croisé est calculé quand les supports sont connus. On garde le mieux déterminé et on réunit les supports. Un repère qui n'existe qu'aux échelles grossières garde sa grande incertitude : il oriente le tracé sans imposer de position fine.

**Statut**, déduit après l'optimisation de G–I :
- **Suivi** : le tracé final l'utilise ;
- **Candidat** : significatif (NFA ≤ 1) mais non retenu ;
- **Forcé** : imposé par l'utilisateur ;
- **Désactivé** : retiré des propositions.

### 7.3 Stabilité des éditions

Les éditions sont mémorisées par type et position, comme aujourd'hui (GUIDE_REACH, CORNER_EDIT_REACH). Le nouveau détecteur déplace légèrement les points clés et introduit de nouveaux types. Il y a deux règles de migration :

- tolérance de recherche proportionnelle à l'incertitude du repère, avec un plancher à la valeur actuelle ;
- correspondance des anciens types vers les nouveaux (Line → Segment, Arc → Arc ou Coin arrondi, etc.).

Un test vérifie que plus de 95 % des éditions enregistrées sur l'ancien pipeline s'appliquent encore, sur tout le benchmark et avec un réglage légèrement modifié.

**Réalisé en P4.** L'arène (`detect::arena`) tient les repères avec géométrie, paramètres et covariance (× κ_c), échelle, −log₁₀ NFA, support (plages de points) et point clé. Fusion par le test du §3.4, avec Σ₁₂ ≈ ½ (W_s/W₁ · Σ₂ + W_s/W₂ · Σ₁) pour des supports partageant un poids W_s (exact pour des moyennes pondérées ; testé : deux coins de supports identiques ne fusionnent pas s'ils diffèrent). L'export vers `guide::Guide` ajoute les types Segment, Coin, Jonction et Tache (les arcs, cercles et ellipses gardent leurs types) ; au plus 1 000 repères, les plus significatifs ; un arc, cercle ou ellipse déjà proposé par l'ancien tracé au même point clé n'est pas répété. Statut : Candidat, ou Désactivé / Forcé si une édition s'y trouve à moins de max(GUIDE_REACH, 3σ du point clé) (première règle de migration) ; un repère forcé est mémorisé mais pas encore suivi. **Reste pour P5a** : la table de correspondance des anciens types (Line → Segment, Arc → Arc ou Coin arrondi) et le test de migration à 95 % sur le benchmark, qui n'ont de sens qu'une fois le tracé branché sur les repères.

**Réalisé en P5a.** Règle de correspondance (`guide::compatible`) : Line → Line, Segment ou Align ; Arc → Arc, Corner (arrondi) ou Circle ; et l'inverse. Une édition s'applique à un repère compatible si sa clé est à moins de GUIDE_REACH de la clé du repère **ou à moins de 1 px de son tracé** (`guide::edit_applies`, sur les chemins des repères) : le tracé segmenté coupe les droites ailleurs que l'ancien, donc leurs milieux bougent, pas leur tracé. Les éditions « désactivé » de type droite ou arc deviennent des interdictions dans la programmation dynamique (une droite ou un arc qui passerait par la clé n'est pas proposé) ; les repères raster suivent la même règle, plus la tolérance de 3σ de leur clé. Mesure (`openvectorizer migrate`, tout le benchmark, 515 cas : chaque repère de l'ancien tracé, suivi ou candidat, tient lieu d'une édition ; tracé segmenté à Géométrie + 0,05) : **99,4 %** des 303 054 éditions retrouvent leur repère (droites 99,8 %, arcs 98,1 %, alignements 98,9 %, cercles 99,3 %, ellipses 99,0 %, symétries 99,7 %, répétitions 100 %) : **cible de 95 % tenue**. La règle « sur le tracé » est indulgente dans les zones denses (une droite voisine à moins de 1 px suffit). Limite connue : une droite désactivée n'est plus proposée par la segmentation, donc plus dessinée en gris ; on la réactive par « Annuler les choix de guides ».

---

## 8. Étape F — Topologie

### 8.1 Postérisation (existante)

Inchangée : débruitage bilatéral dosable, palette k-means Oklab, étiquettes, composantes, cycles d'arêtes inter-pixels, découpage aux jonctions en **frontières partagées**. Chaque frontière entre deux zones est un objet unique, utilisé par les deux contours ; c'est ce qui exclut les trous et les chevauchements géométriques. Le filtre d'aire fixe est complété par la fusion des zones sous la tolérance (§3.5).

### 8.2 Réparation de topologie guidée par les repères (F′)

La postérisation fragmente parfois un trait fin, perd un petit point, fusionne deux formes à 1 px l'une de l'autre ou bouche l'œil d'une lettre. Aucun repère géométrique ne peut corriger cela après coup. On ajoute donc, entre F et G, quatre opérations proposées par les repères :

| Repère | Opération |
|---|---|
| Trait (Steger) sans zone fine correspondante | créer ou reconnecter la zone le long de la ligne centrale, à la largeur mesurée |
| Chaîne de bord significative qui traverse une zone | couper la zone le long de la chaîne |
| Tache sans zone | insérer une zone circulaire |
| Zone fragmentée le long d'une même crête | fusionner les fragments |
| Zone de mélange : bande fine (largeur < 2σ_b + 1 px) le long d'un bord réel, de couleur intermédiaire entre ses deux voisines | la fusionner avec ses voisines (échos JPEG, anti-crénelage pris pour une couleur), quel que soit le réglage Échelle, sauf si elle porte un repère Trait ou si elle est bordée de deux bords significatifs parallèles (vrai filet fin, par exemple un séparateur gris de 1 px entre du blanc et du noir) |

Une opération est acceptée si elle réduit l'écart de couleur entre la carte d'étiquettes et la source (ΔE moyen sur la bande concernée) d'au moins ΔE_min. Ce critère ne dépend d'aucun curseur de G–J, ce qui permet de garder F′ dans le cache (§14.6).

Chaque opération est stockée comme une **surcouche réversible** attachée à son repère. Les surcouches ne commutent pas : elles sont appliquées dans un ordre fixe (par type, puis par identifiant de repère) sur une copie de la carte d'étiquettes, et rejouées dans cet ordre quand l'une d'elles est retirée. Désactiver un repère retire sa surcouche, sans recalculer la postérisation. Dans la première version, les zones et frontières sont ensuite reconstruites globalement à partir de la carte modifiée ; une reconstruction locale est une optimisation ultérieure.

**Couleur d'une zone créée** : l'entrée de palette la plus proche de la couleur mesurée sur ses pixels, si l'écart est sous ΔE_min ; sinon une entrée dérivée, ajoutée à la palette et marquée comme telle dans l'interface.

**Réalisé en P6b** (module `repair`, entre la palette et les jonctions dans `Session::new` ; variante `--experiment repair=false` pour mesurer sans). Les traits de Steger (§5.7) sont désormais calculés pour Logo et Illustration (pas pour le pixel art, qui n'a pas de réparation).

- **Critère de couleur** : non pas l'écart de la carte d'étiquettes à la source, mais l'écart de ce que le tracé dessinera. Le tracé place les frontières par la couverture (§9.1), donc un pixel à moitié couvert par un trait sera rendu comme le mélange des deux couleurs, pas comme l'une d'elles. Pour chaque pixel changé, gain = ΔE(source, couleur actuelle) − ΔE(source, mélange α·encre + (1 − α)·couleur actuelle), α étant la couverture du pixel par le modèle (trait de largeur mesurée, disque de rayon mesuré), mélange en sRGB gamma comme l'anti-crénelage ; l'opération est acceptée si le gain moyen atteint ΔE_min = 0,02. Le critère de la carte d'étiquettes rejetait presque tous les raccords (un pixel gris à 50 % est aussi loin de l'encre que du papier).
- **Traits** (repère Trait, nouveau type de guide « Trait fin » dans l'interface, suivi tant que sa surcouche est appliquée) : le long de la ligne centrale, chemin 4-connexe des pixels traversés (au pas d'un quart de pixel ; un pas diagonal reçoit le pixel de coin le plus proche de la ligne) et pixels dont le centre est dans la largeur mesurée. Deux modes : **reconnecter**, en comblant les trous entre deux pixels de la couleur du trait le long de la ligne, trou par trou ; **créer** le trait entier quand une seule couleur occupe au moins 3/4 de la ligne centrale (trait perdu ou réduit à quelques points), avec l'entrée de palette qui maximise le gain. Le plus grand gain l'emporte. La largeur d'encre d'un trait pâle est sa largeur mesurée × (contraste de clarté mesuré / écart de clarté entre l'encre et le fond). Traits de plus de 3 px (médiane) exclus : ils ont leurs pixels plats. Prolonger un trait au-delà de ses extrémités (premier essai) coûtait les répétitions des étoiles du drapeau américain (186 → 240 nœuds) : seuls les trous intérieurs sont comblés.
- **Taches** (repère Tache de l'arène, marqué suivi quand sa surcouche est appliquée) : disque de rayon mesuré, inséré si les pixels du disque n'ont que la couleur de l'anneau qui l'entoure, avec l'entrée de palette du meilleur gain. Le détecteur ne voit pas les points de moins de 3 px (plus petite échelle σ = 1) : 27 insertions seulement sur tout le benchmark.
- **Zones de mélange** : toute composante mince (chaque pixel touche une autre composante : au plus 2 px de large), d'au plus 4 096 pixels, bordée par au moins deux couleurs ; chaque pixel va à la couleur dont le mélange avec une autre voisine (dans un rayon de 2 px) explique le mieux la source, ou à la voisine seule ; acceptée si le gain moyen (couleur propre contre mélange) atteint ΔE_min. Un vrai filet (gris de 1 px entre blanc et noir) a exactement sa couleur : gain nul, il reste (test). **Les voisines minces ne sont pas des cibles** : sans cette règle, les bandes d'un dégradé fusionnent entre elles (anneau du grand sceau des États-Unis : ΔE +0,07 à +0,11) ; avec elle, ΔE moyen 0,8063 au lieu de 0,8053, mais plus aucune perte sur les dégradés. Trois passes, pour les anneaux successifs d'un bord flou. Ces surcouches ne sont attachées à aucun repère (toujours appliquées). Le critère du document (largeur < 2σ_b + 1, deux bords parallèles) n'est pas utilisé : le critère de couleur protège le filet et la règle des voisines minces protège les dégradés.
- **Non faits** : la coupe d'une zone le long d'une chaîne de bord ; la fusion des fragments d'une même crête comme opération à part (essayée : îlots d'une autre teinte sur la ligne centrale, rattachés si la perte reste sous ΔE_min ; aucun ne passe, retirée ; la reconnexion des traits joint déjà les fragments de même couleur) ; les entrées de palette dérivées (la couleur d'une zone créée est toujours une entrée existante) ; les traits dessinés par l'opacité d'une image transparente (essayés sur la composition sur blanc : neutre sur le benchmark, signature d'Einstein réduite +0,08 ; retirés).
- **Surcouches** : liste ordonnée (traits, taches, mélanges) de pixels et de nouvelles étiquettes, sur la carte avant réparation gardée dans `Session`. Désactiver un guide Trait ou Tache rejoue les autres surcouches sur une copie de cette carte et reconstruit la topologie (globalement) dans `Session::trace` ; test : même SVG qu'un nouveau calcul avec le guide désactivé.
- **Petites zones** (§3.5 point 3), dans G–J : composantes d'épaisseur 2 × aire / périmètre au plus τ_perc de leur **voisine principale** (celle de plus longue frontière commune ; le τ de la zone elle-même, minuscule, ne fusionnerait jamais rien), fusionnées avec elle, sur une copie de la carte, puis topologie reconstruite. Objets distincts protégés : zone à l'intérieur d'une seule autre, zone qui porte un point de Trait ou le centre d'une Tache. Les candidates (épaisseur ≤ 4 px) sont listées une fois dans `Session`. Effet minime au réglage par défaut (452 pixels sur le benchmark) : τ_perc ≤ 0,5 px pour une forme de 500 px à Échelle 0,3, et les bandes de 1 px sont déjà traitées comme zones de mélange.

**Mesures** (`openvectorizer eval`, 515 cas ; pires = images dégradées de plus de 10 % par rapport à l'ancien tracé).

| Variante | ΔE moyen | p95 | nœuds | taille | pires |
|---|---|---|---|---|---|
| Ancien tracé | 0,9271 | 2,935 | 1 448 555 | 32,30 Mo | — |
| P6a (sans F′, `repair=false`) | 0,8267 | 2,697 | 1 584 003 | 33,35 Mo | 12 |
| traits seuls (trous intérieurs) | 0,8259 | 2,694 | 1 573 525 | 33,09 Mo | 12 |
| + zones de mélange, une passe | 0,8073 | 2,603 | 1 159 232 | 25,48 Mo | 10 |
| + mélanges vers des voisines minces aussi | 0,8053 | 2,587 | 1 156 696 | 25,58 Mo | 10 |
| **P6b (défaut : + création des traits, trois passes, petites zones)** | **0,8057** | **2,598** | **1 153 673** | **25,47 Mo** | **10** |

- **Ce qui gagne** : les zones de mélange (échos JPEG, anneaux de flou, anti-crénelage pris pour une couleur) : −2,2 % de ΔE, −26 % de nœuds, −23 % de taille. Les traits apportent peu au benchmark (gravures et photos surtout : rhinocéros de Dürer 7,74 → 7,35, Hokusai 5,79 → 5,48), mais ce sont eux qui servent les cibles F′.
- **Nœuds : 1 153 673, −27,2 % par rapport à P6a et −20,4 % par rapport à l'ancien tracé** (cible de P5b et P6a enfin atteinte) ; **taille des SVG 25,47 Mo, −23,7 % et −21,1 %**.
- **Images dégradées** (par rapport à l'ancien tracé) : 10 au lieu de 12. Sortent les traits fins synthétiques réduits de moitié et le logo IBM en JPEG q35. Restent la signature de Washington réduite (traits dessinés par l'opacité, non réparés), la petite icône synthétique de 48 px (trois variantes) et la caméra de Phosphor (deux), que F′ ne touche pas, et quatre drapeaux à moins de 0,03 d'écart (suisse et canadien réduits, canadien, sud-africain). Par rapport à P6a, une seule image se dégrade de plus de 10 % (drapeau du Népal en JPEG q35, 0,216 → 0,237) ; les pires écarts absolus sont le grand sceau des États-Unis (+0,04 à +0,05, bandes de dégradés) et le logo de la NASA en JPEG q35 (+0,04).

**Cibles F′** (`openvectorizer detect`, 12 scènes de 256 px : six traits droits de 0,75 ; 1 ; 1,5 ; 2 ; 3 ; 4 px et cinq points de 2 ; 3 ; 4 ; 6 ; 8 px de diamètre ; un objet est juste s'il est dessiné par une seule région, sur toute sa longueur, qui ne touche aucun autre objet ; largeur entre les deux flancs au milieu du trait, diamètre par l'aire).

| Condition | F′ | traits | points | taux | largeur RMS | diamètre RMS |
|---|---|---|---|---|---|---|
| net | sans | 50/72 | 48/60 | 74,2 % | 0,066 px | 0,32 px |
| net | **avec** | 57/72 | 48/60 | **79,5 %** | 0,104 px | 0,32 px |
| JPEG q50, flou 1 | sans | 18/72 | 23/60 | 31,1 % | 2,20 px | 1,14 px |
| JPEG q50, flou 1 | **avec** | 27/72 | 46/60 | **55,3 %** | 1,89 px | 0,87 px |

- **Net : 79,5 % (cible 100 %), non tenue.** Les traits de 1,5 à 4 px et les points de 3 à 8 px sont tous justes ; les traits de 0,75 px passent de 0 à 5 sur 12 et ceux de 1 px de 2 à 4 sur 12 (le reste : coupés là où le trait de Steger s'interrompt, ou dessinés en deux teintes) ; les points de 2 px sont toujours perdus (supprimés avec les composantes de moins de 4 pixels et sous l'échelle du détecteur de taches). Largeur 0,104 px RMS (cible 0,2 : tenue).
- **JPEG q50 + flou 1 : 55,3 % (cible 95 %), non tenue**, contre 31,1 % sans F′. Traits de 0,75 px 12/12 (une seule teinte claire sur toute la longueur), 1 px 6/12, 1,5 px 0/12, 2 à 4 px 3/12 ; points de 2 px 12/12 (le flou les agrandit), 3 à 8 px 6 à 10 sur 12. Les traits épais et les points sont postérisés en deux ou trois teintes d'encre (cœur, anneaux, îlots plus foncés) qui ne sont pas des mélanges au sens du critère. Largeur 1,9 px RMS (cible 0,4) pour la même raison. Texte non mesuré (pas de rendu de police dans le générateur).

**Batterie (§13.2)** : « petit élément voisin » (point d'un « i » de 5 px à 2 px d'un grand disque, net puis flou et bruité, Échelle 0 à 1) : **réussi**, une seule région, aire 18,7 et 16,3 px² pour 19,6 ; « formes fines », filet gris de 1 px entre blanc et noir conservé et bande grise d'un bord flou fusionnée : **réussi** ; trait de 0,75 px perdu par la postérisation : dessiné d’un seul tenant sur 125 px pour 122 px de long (bouts arrondis compris), retiré quand on désactive son guide.

**Temps** (natif, un thread, meilleur de trois ; machine bruitée) : relance de G–J médiane 17 ms, p95 92 ms (P6a 21 et 104 ms : moins de régions à tracer) ; avec le mémo, après un changement de Géométrie, 14 et 70 ms. **Gravures : Alice 0,94 s (P6a 1,12 s), rhinocéros de Dürer 0,84 s (0,86 s) : la cible de 300 ms n'est toujours pas tenue.** Les étapes mises en cache s'allongent : traits de Steger dans l'étape C, et réparation (2,8 s sur tout le benchmark, dont 1,2 s pour les photos, surtout les composantes et le critère de couleur des zones de mélange). Une relance qui fusionne de petites zones ou change une surcouche reconstruit la topologie (association comprise), comme un premier tracé.

### 8.3 Coutures

Les liserés clairs ou sombres entre deux formes qui partagent exactement la même frontière viennent du rendu : chaque forme est anti-crénelée séparément, puis composée, si bien que le pixel de bord n'est couvert qu'à environ 75 %. Émettre la frontière une seule fois **ne suffit pas**. On garde donc une stratégie anti-couture explicite :

- par défaut, le trait de comblement actuel (`fillGaps`) ;
- ou le mode empilé, où la forme du dessous déborde sous celle du dessus.

Une mesure la contrôle (§13.2). Le SVG est rendu à 1× et 4× par le rastériseur de couverture de `core` (§14.1), en reproduisant la composition forme par forme des navigateurs, et aussi par un navigateur dans les tests e2e. On compare l'écart de couleur le long des frontières partagées à celui mesuré à l'intérieur des zones voisines, sur la source agrandie de la même façon. Une couture est un excès d'écart localisé sur la frontière.

**Réalisé en P3** (`synth::svg`, `openvectorizer seams`). Pour séparer la couture de l'erreur géométrique, la référence n'est pas la source mais **le même tracé sans couture** : la sortie en mode découpé, dont les chemins pavent le plan, où chaque pixel prend les couleurs des chemins au prorata de l'aire qu'ils couvrent (exact). Le rendu « navigateur » compose la sortie réelle forme par forme (source-over en sRGB gamma, trait de comblement compris, approché par des rectangles et des disques). L'écart Oklab est mesuré sur les pixels couverts en partie par au moins deux chemins. Sur les deux scènes de la batterie (formes sombres adjacentes ; bleu et gris avec liseré), écart moyen / p95 :

| Scène | Échelle | Avec trait de comblement | Sans |
|---|---|---|---|
| Formes sombres adjacentes | 1× | 0,011 / 0,041 | 0,074 / 0,203 |
| | 4× | 0,004 / 0,000 | 0,067 / 0,204 |
| Bleu et gris avec liseré | 1× | 0,017 / 0,026 | 0,086 / 0,150 |
| | 4× | 0,001 / 0,000 | 0,087 / 0,149 |

Le trait de comblement **suffit** au sens du critère (moyenne < ΔE_min = 0,02 aux deux échelles) ; à 1×, le p95 dépasse encore ΔE_min sur les formes sombres (pixels de jonction, où trois formes se rencontrent). Il est gardé tel quel.

---

## 9. Association frontière ↔ bords (F″)

C'est le cœur de l'hybridation : la topologie vient de la postérisation, la géométrie des bords raster.

### 9.1 Points de repli

Pour chaque frontière (zones A | B), la position par couverture mesurée entre les deux teintes est calculée comme aujourd'hui. Elle sert là où aucun bord n'est apparié. Ces points sont lissés par l'opérateur λ|μ de Taubin (λ = 0,33, μ = −0,34, sans rétrécissement), morceau par morceau et sans traverser les coins [R4 §3.1]. Leur variance et leur κ_c sont tabulés par simulation (§3.2).

### 9.2 Appariement

Un point de bord q est apparié à la frontière A | B si trois conditions sont réunies :

1. sa distance à la frontière est inférieure à 2σ_loc + σ_b + 3√var_n(q) ;
2. sa normale est compatible avec celle de la frontière : écart inférieur à 3 écarts-types d'orientation, et même sens A → B. La variance d'orientation d'un point vaut ≈ σ_g²/E² (en unités blanchies), celle de la frontière vient de son ajustement local, κ_c/Σ w t² ;
3. son contraste Δ(q) est compatible avec la **différence de couleur locale** mesurée de part et d'autre de la frontière, à cet endroit : moyenne des pixels source dans une bande de 2–3 px côté A et côté B. On n'utilise pas les couleurs moyennes de la palette : sur un logo rempli d'un dégradé, elles sont loin des couleurs locales, et le vrai contour serait déclassé à tort. La compatibilité se juge par un test de Mahalanobis entre Δ(q) et c_B,local − c_A,local, avec les covariances du bruit, au seuil χ²₃ à 99 % (11,34).

L'appariement se fait par programmation dynamique monotone le long de la frontière, en bande (largeur fixée par la condition 1), pour éviter les croisements.

**Réalisé en P3** (module `assoc`). Chaque craquelure de la frontière (une arête inter-pixels, avec son point de couverture) cherche ses candidats parmi les points de bord à moins de 0,75 px le long de la frontière ; la direction de la frontière est la corde sur ±3 points de couverture (écart-type d'orientation 0,12 rad, plus 1/E² pour le point). Le contraste est jugé avec une covariance élargie : bruit des deux moyennes locales, plus (Δ/E)², 12 % du contraste et le plancher perceptif, sans quoi le test serait absurdement strict sur une image nette. Trois ajouts, imposés par les mesures sur le corpus :

- **Zones minces** (≤ 2 px en travers) : ce peut être un trait ou une **bande de mélange** (anti-crénelage ou flou devenu une couleur de la palette, §8.2). La couleur locale de ce côté a alors deux valeurs possibles, la zone elle-même ou la zone au-delà ; l'une des deux doit passer le test. Et le contraste des flancs d'un trait si mince est atténué (mesuré : 58 % à 1 px, 76 % à 1,5 px, 88 % à 2 px, §5.7) : la différence attendue est ramenée à a·(c_B − c_A), a ∈ [0,5 ; 1]. Sans cela, un côté sur deux des yeux d'un émoji et des filets sombres d'un blason était classé bord de postérisation.
- **Transparence** : le bord d'une zone transparente n'est jamais une bande de dégradé ; tout point qui passe la distance et la normale l'explique (le sens n'est vérifié que si le point porte un saut d'opacité). Entre deux zones d'opacités différentes (le liseré semi-transparent d'une forme floue), un point à saut d'opacité dans le bon sens suffit : les couleurs ne disent rien.
- La programmation dynamique ne cherche pas d'optimum circulaire sur les boucles : sans effet mesurable.

### 9.3 Statut des sous-morceaux

La frontière est découpée en **sous-morceaux** de statut homogène :

- **bord réel** : une série de points appariés ;
- **bord de postérisation** : le reste, typiquement la limite entre deux bandes d'un dégradé.

Des sous-morceaux plus courts que 2σ_loc + σ_b sont absorbés par leurs voisins.

Un bord de postérisation ne reçoit **aucun modèle géométrique** : la segmentation n'y propose que des Béziers, et sa variance est celle de la couverture, élargie. C'est la version principielle de l'ancien seuil SOFT_EDGE, et la réponse aux hallucinations sur les dégradés. Le rendu des dégradés eux-mêmes (`linearGradient`, `radialGradient`) est une étape ultérieure de la feuille de route.

**Réalisé en P3.** Statut **inconnu** pour une craquelure non appariée là où le détecteur est aveugle : à moins de 3σ₀ du cadre (les bords y sont mesurés sur l'image en miroir : normales tournées, points manquants) et le long d'une zone d'au plus 3 px d'épaisseur (la pointe effilée d'une forme perd ses points jusque-là). Elle prend le statut de ses voisines connues (bord réel si l'une l'est) ; une frontière sans aucune craquelure connue n'a aucun indice de bord et reste bord de postérisation. Les sous-morceaux courts sont absorbés jusqu'à 2 (2σ_loc + σ_b), et non 1 : près d'une jonction, d'un coin ou d'un croisement, le détecteur est aveugle sur environ sa fenêtre, de chaque côté.

Dans l'ajusteur actuel (en attendant P5), un sous-morceau bord de postérisation est tracé sans droite, arc ni congé ; une rupture lisse (tangente commune) sépare deux sous-morceaux de statuts différents. Les géométries de forme entière (cercles, ellipses, symétries, répétitions, régularisation des contours) demandent une frontière en majorité bord réel. L'ancien critère (rapport du gradient de Scharr au contraste de la palette, SOFT_EDGE) est retiré.

Mesures (benchmark de 515 cas) : 88 % de la longueur des frontières classée bord réel sur les rendus nets, 93 à 95 % sur les variantes dégradées (le reste : dégradés, photos, gravures à hachures). Batterie « dégradés » (fond en dégradé + formes pleines ; rectangle et cercle remplis de dégradés), nette puis floue et bruitée : aucune des 414 à 628 craquelures de bande par image classée bord réel, 98,5 à 99,3 % des contours en bord réel, aucun repère suivi hors des contours. ΔE moyen 0,9271 contre 0,9278, p95 2,935 contre 2,936.

### 9.4 Position et repères attachés

Sur un bord réel, les points de la frontière sont les points de bord appariés, avec leur variance. Les repères dont le support touche la frontière lui sont attachés, avec leur portée (abscisses de début et de fin le long de la frontière).

**Mesuré en P3, non retenu pour l'instant.** Remplacer, sur les bords réels, le point de couverture par l'intersection du bord apparié avec l'axe de la craquelure, dans l'ajusteur actuel : ΔE 0,9261 mais p95 2,964 (contre 2,936) et 62 images dégradées de plus de 10 % (JPEG +4 %, flou −6 %). Seulement là où la couverture n'est pas mesurable : ΔE 0,9101, p95 2,887, mais 14 images à plus de 10 % ; en excluant aussi le JPEG et les zones minces : ΔE 0,9068 (−2,3 %), p95 2,866, encore 10 images à plus de 10 % (pointes, bords transparents des petites icônes ; le logo IBM passe de 0,73 à 0,08). Les points de couverture restent donc la position en P3 ; le statut seul est utilisé. La question revient en P5a, où chaque point aura sa variance dans le critère du §3.

**Mesuré en P5a, avec la variance de chaque point dans le critère** (tracé segmenté du §10.6, benchmark de 515 cas) : points de couverture partout, ΔE 0,8813 ; point de bord apparié partout où il y en a un, 0,8743 ; point de bord **seulement là où la couverture n'est pas mesurable** (transparence, troisième couleur), 0,8684 : **retenu**. Le point de bord y porte sa variance v = var_n + σ_sys² (+ 0,05² d'écart couleur de palette) ; un point de couverture mesuré prend min(variance du point de bord apparié, 0,01) + 0,05² ; un point de couverture non mesurable sans bord apparié, 1/12 (erreur uniforme sur un pixel) ; un point du cadre, 0,02². Le plafond à 0,01 est nécessaire : sur les flancs d'un trait de 1,5 px, les points de bord ont une variance de 0,78 px², qui ôtait tout poids à des points de couverture exacts. Les repères attachés à une frontière sont ceux dont l'écart des points reste sous τ_perc + 3σ + 0,5 px, sur au moins 6 points consécutifs (§10.6).

---

## 10. Étapes G et H — Segmentation et ajustement des frontières

### 10.1 Programmation dynamique

Pour chaque frontière, on minimise E (§3.3) par programmation dynamique : F[j] = min_{i<j, m} F[i] + coût(i, j, m), avec des pointeurs arrière [R4 §1.2].

**Nœuds** : seulement les ruptures candidates, pas tous les points :
- coins et jonctions (D, F), extrêmes de courbure, extrémités de repères, changements de statut (§9.3) ;
- et, sur une longue portion lisse sans candidat, un nœud tous les 16 points, pour que les Béziers puissent s'y raccorder.

Les marches d'escalier d'une droite discrète ne sont jamais des candidats : le critère des segments maximaux de Lachaud et al. les élimine [R4 §3.2]. Une frontière de N points a ainsi N_c ≈ N/5 à N/16 nœuds.

**Portées admises** : au plus k = 8 intervalles entre nœuds, et fenêtre de W = 200 à 400 points. Frontières fermées ouvertes au coin le plus sûr, avec au plus 2 points de départ.

**Coûts des modèles sur une portée**, tous au même format J ≈ Σ w_i f_i² / (Σ w_i |∇f_i|² / Σ w_i) (somme pondérée des distances carrées, pas une moyenne) :
- droite : λmin de la matrice de dispersion pondérée ;
- les « paramètres des moindres carrés » d'un cercle ou d'une ellipse sont ceux des ajustements algébriques de Pratt et de Taubin : c'est légèrement pessimiste sur les arcs courts, mais appliqué de la même façon à tous les modèles ;
- cercle : résidu algébrique sous la normalisation de Pratt (B² + C² − 4AD = 1), égal au résidu géométrique au premier ordre ;
- ellipse : résidu de Taubin, **seulement** sur les portées qui tournent d'au moins 120° ou qui portent un repère ellipse ;
- Bézier : dans la programmation dynamique, un seul ajustement linéaire aux tangentes imposées (système 2×2 de Schneider, sans itération de Newton). Les tangentes aux nœuds viennent du repère adjacent s'il y en a un, sinon de l'estimateur λ-MST calculé une fois par nœud. Schneider complet et SDM ne tournent que sur les portées retenues.

Droite, cercle et ellipse se calculent en O(1) par sommes préfixes de moments, avec deux précautions numériques :
- coordonnées normalisées par la boîte englobante de la frontière ;
- sommes préfixes **par blocs** de 64 à 256 points, chacun avec son origine locale, combinées par les formules de translation de moments (Pébay). Des moments bruts d'ordre 4 perdraient 6 à 10 chiffres significatifs sur les portées courtes, celles justement où la programmation dynamique tranche.

Un test compare le coût par préfixes au coût direct sur une portée éloignée de l'origine.

**Zone morte** (§3.5) : elle doit peser sur **toutes** les décisions de modèle, pas seulement sur les portées en échec. Elle n'a pas de forme en O(1). On procède en deux temps :
1. **Tri rapide** en O(1) de tous les modèles de chaque portée, avec un coût approché où la variance est gonflée, v_i + (τ_perc/3)². Ce coût sert uniquement à classer.
2. **Coût exact** à zone morte pour les **deux meilleurs modèles** de chaque portée selon ce tri. Il est évalué aux paramètres des moindres carrés ordinaires, en une passe sur les points de la portée (O(n_span)). On l'évalue aussi pour tout modèle de droite, de cercle ou « sur repère » dont l'écart maximal reste sous τ_max, même s'il est mal classé. Le modèle « sur repère » passe toujours par ce coût exact : sa perte à zone morte n'est pas linéaire, donc ses sommes préfixes ne servent qu'au tri rapide.

Le minimum de la programmation dynamique se calcule sur ces coûts exacts. Coût : 10⁴ nœuds × 8 portées × 2 modèles × ~64 points × ~10 opérations ≈ 0,1 G (§14.2).

**Pontage** (§3.5, point 2) : sur les portées où le meilleur modèle simple échoue de peu (écart maximal au-dessus de τ_max sur au plus deux séries courtes), un réajustement par moindres carrés repondérés avec la perte tronquée, en 3 itérations au plus et avec le terme η du §3.5, fournit le coût définitif.

**Élagage (PELT)** : on retire i des candidats si F[i] + coût(i, j) ≥ F[j], où coût(i, j) **exclut** les pénalités (λc, λπ, λ_b). Cette règle n'est valable que si coût(i, k) ≥ coût(i, j) + coût(j, k), ce qui suppose κ_c constant sur la frontière. Ce n'est pas le cas avec les portées infaisables, le pontage ni le coût à zone morte évalué à paramètres fixés. L'élagage est donc désactivé dès que τ_perc > 0 ou qu'un pontage est possible, et les bornes ci-dessus suffisent.

**Budget en unités de travail** : chaque frontière dispose d'un budget compté en évaluations de coût, proportionnel à sa longueur. S'il est épuisé, la frontière est tracée en Béziers seuls, et le cas est compté dans les statistiques. Le budget n'est pas mesuré en temps : le résultat ne doit pas dépendre de la vitesse de la machine.

### 10.2 Modèle « sur repère »

C'est la correction du défaut « repères d'ellipse non suivis ». Chaque repère attaché à une frontière (cercle, ellipse, droite, arc) propose sur sa portée un modèle dont **les paramètres sont ceux du repère**.

**Paramètres hors portée.** Pour chaque morceau de frontière situé dans la portée du repère, les paramètres sont réajustés **sans les points de ce morceau** (une fois par morceau, pas par portée de la programmation dynamique). Si les points hors du morceau représentent moins de la moitié du support du repère, le repère n'est pas proposé sur ce morceau : le modèle libre s'en charge, avec son plein coût. Ce seuil de moitié est une convention qui économise du calcul ; c'est le terme d'Occam ci-dessous qui pénalise, en principe, un soutien faible. Un repère soutenu ailleurs est une vraie prédiction.

**Coût.** L'incertitude du repère est une erreur **commune** à tous les points de la portée. Le coût combine les écarts et un terme d'Occam :

  J_g = r̃ᵀ (κ_c V + A Σ_g Aᵀ)⁻¹ r̃ + min( λ · c(m), ln det(I + Σ_g Aᵀ (κ_c V)⁻¹ A) )

- r̃ : écarts passés par la zone morte du §3.5, la même perte que pour les modèles libres ;
- V = diag(v_i) ;
- A = ∂d/∂p : jacobien des écarts par rapport aux paramètres du repère ;
- Σ_g : covariance des paramètres hors portée.

Le terme d'Occam vaut 0 quand le repère est parfaitement connu, et tend vers le prix λ·c(m) du modèle libre quand son incertitude grandit. Un repère flou ne devient donc jamais un modèle libre gratuit. Le calcul se fait par la formule de Woodbury en O(c³), à partir de sommes préfixes de Aᵀ V⁻¹ A et Aᵀ V⁻¹ r le long du morceau.

Ce modèle n'a ni a priori de simplicité ni limite d'étendue. Un cercle coupé en trois arcs de 40° par d'autres formes est ainsi proposé sur chacun des trois morceaux, chacun étant prédit par les deux autres. Ses paramètres sont ensuite **partagés** à l'étape H (§10.5). Un repère forcé par l'utilisateur rend ce modèle obligatoire sur sa portée ; un repère désactivé ne le propose plus.

### 10.3 Coin ou jonction lisse

À chaque rupture retenue, le test §3.4 tranche, avec Δk = 1 entre « point et tangente partagés » (G1) et « point partagé seul » (coin). Il existe aussi un filtre perceptif, assumé comme tel : un virage de moins de 3 écarts-types d'orientation est toujours lisse. Les coins détectés sur le raster imposent la rupture. Leur type (§6.3) et les éditions de l'utilisateur priment.

### 10.4 Béziers

On part de Schneider (Graphics Gems, licence libre) [R4 §2.1] :
- tangentes d'extrémité données par la primitive voisine ou le repère ; à défaut, par l'estimateur λ-MST ;
- paramétrage par longueur de corde ;
- système 2×2 pour les longueurs de poignées, qui sont imposées positives ;
- reparamétrage de Newton.

**Raffinement par minimisation de la distance au carré** (SDM, Wang-Pottmann-Liu 2006) : convergence quasi-newtonienne, plus robuste que la projection point par point. Références lisibles à porter : `curve-fit-nd` (Blender, BSD-3) et `kurbo::fit` (MIT/Apache).

### 10.5 Ajustement conjoint (H)

Chaque frontière est réajustée d'un bloc par un Levenberg-Marquardt générique (`num::lm`) :
- paramètres mis à l'échelle (px, rad, rayon) ;
- amortissement de Nielsen ;
- nombre maximal d'itérations fixe ;
- critères d'arrêt déterministes.

**Contraintes éliminées par paramétrage** (le plus robuste) :
- Bézier–droite : P1 = J + β·u, avec J sur la droite ;
- Bézier–Bézier G1 : P2^A = J − β_A·d(φ), P1^B = J + β_B·d(φ).

**Contraintes restantes**, comme la tangence droite–cercle en forme signée s(n·C − ρ) − r = 0, où s est fixé par le côté de la droite où se trouve le cercle. Elles sont traitées par complément de Schur : A = JᵀJ + μI est symétrique définie positive et à bande pour une frontière ouverte, donc on fait une factorisation de Cholesky à bande de A, puis on résout le petit système dense (C A⁻¹ Cᵀ) ν = c − C A⁻¹ Jᵀr, et enfin δ = −A⁻¹(Jᵀr + Cᵀν). La matrice KKT complète est indéfinie : une factorisation de Cholesky directe y échouerait. Pour une frontière fermée, le bloc de bouclage est traité par la formule de Woodbury.

**Repères partagés entre frontières** : ils couplent les frontières qui les utilisent. On résout par **composante connexe** du graphe « frontière — repère partagé ». Chaque frontière garde sa matrice à bande, et le complément de Schur porte sur les seuls paramètres partagés : un petit système dense. Une composante est plafonnée à 50 frontières et 200 paramètres partagés ; au-delà, on alterne un nombre fixe de fois entre « paramètres partagés figés, frontières ajustées » et « frontières figées, paramètres partagés ajustés ».

**Jonctions** : les points de jonction entre trois zones ou plus restent fixes pendant H. Ceux qui existent dès la postérisation ont été placés en D par intersection des branches. Ceux qui naissent plus tard (réparation F′, fusion de petites zones) partent du sommet d'arête inter-pixels, sont placés une fois par intersection des primitives ajustées en G, puis figés.

**Pas de seconde segmentation** : G n'est pas relancée après H. Si un repère partagé bouge de plus de τ_max lors de H, les portées concernées sont signalées dans les statistiques ; ce cas sert de test.

La continuité de courbure (G2) n'est pas visée dans la première version.

### 10.6 Réalisé et mesuré en P5a

Module `trace/` (`criterion`, `moments`, `attach`, `segment`), choisi par `Experimental::tracer` (réglage interne, hors interface, `--experiment tracer=legacy|segmented` dans la ligne de commande). Le **tracé segmenté devient le tracé par défaut** de Logo et Illustration ; l'ancien ajusteur reste mesurable (`tracer=legacy`) jusqu'à son retrait en P8.

**Ce qui est fait.**
- Critère du §3 : variance par point (§9.4), κ_c du lissage des points de couverture (trois passes de [1 2 1]/4, noyau binomial à 7 coefficients : ρ_k = C(12, 6+k)/C(12, 6), κ_∞ = 4096/924 = 4,43) et sa version exacte sur portée finie (M5), zone morte sous τ_perc, λ interpolé de G-AIC à G-MDL par Géométrie (L : diagonale de la frontière, σ̄ : racine de la médiane des variances), λ_b = 2 ln(N_c + 1), δ_coin compté pour moitié à chaque bout d'un morceau dont la tangente diffère de celle des données de plus de 3 écarts-types (au moins 0,05 rad), a priori π du §3.3.
- Programmation dynamique par portée entre les **ancres** de l'ancien ajusteur (coins vifs ou arrondis décidés par l'outil Coins, extrémités, changements de statut) : les coins, leurs éditions et les congés imposés restent donc ceux de l'interface actuelle. Nœuds : tous les 8 points, les sauts de courbure (variation du virage de plus de 0,04 rad sur 3 points), les bouts des parties droites (`find_lines`) et des repères attachés. Modèles : droite et arc libres en O(1) par moments de blocs centrés (R6) et cercle de Pratt par Newton sur le polynôme caractéristique (R11), arc libre seulement s'il tourne d'au moins 25° (4 points au moins), Bézier linéaire de Schneider aux tangentes des données (une reparamétrisation de Newton) sur 8 intervalles et 96 points au plus, et modèle « sur repère » (§10.2) sur les segments, arcs, cercles et ellipses de l'arène, avec Woodbury en O(c³) sur des sommes préfixes, terme d'Occam min(λc, ln det(I + ΣAᵀ(κV)⁻¹A)), repère non proposé si plus de la moitié de son support est dans le morceau, sa covariance gonflée de 1/(1 − part) sinon. Un repère forcé gagne sur sa portée ; un repère désactivé n'est pas proposé.
- Tracé : droites ; arcs et arcs de repère en cubiques d'un quart de tour au plus, du côté où passent les points (`Ellipse::arc_through`) ; Schneider complet (Newton, découpage à la tolérance de Détail) pour les Béziers, tangents aux primitives voisines quand le raccord est lisse. Deux primitives se rejoignent à l'intersection de deux droites (à 3 px au plus du nœud), sinon au milieu de leurs projections si elles sont à moins de 0,2 px, sinon par un court segment de raccord ; un arc qui n'atteint pas une extrémité fixe à 0,02 px près y est raccordé par un segment (épingler l'arc déformerait toute une cubique).
- Vérification (§12.3) : une frontière qui s'écarte des points au-delà de la tolérance est retracée une fois avec λ et τ divisés par deux et les variances plafonnées à 0,01 ; puis, en dernier recours, par l'ancien tracé sans géométrie. Budget de couleur (§3.5) : si l'aire tolérée sous τ_perc (écarts au-delà de 2σ) dépasse 2 % × Échelle de l'aire de la forme, au prorata de la longueur de la frontière, elle est retracée une fois avec τ/2.
- Étape D : un arc dont seuls les points des bouts sortent de l'écart de Šidák est réajusté sans eux (jusqu'à trois fois, un dixième de l'arc et au moins 4 points par bout) : les arcs qui rencontrent un autre bord à un coin étaient tous rejetés, et le cercle coupé par des bandes de la batterie n'était pas trouvé.

**Écarts au document, imposés par la mesure.**
- **τ_perc recalibré** : ρ_max = 0,0033 au lieu de 0,01 (Échelle = 1). La zone morte ne réduit pas le nombre de nœuds sur le benchmark (1,680 M à τ = 0, 1,677 M au tiers, 1,680 M à la valeur du document) mais coûte en ΔE : 0,8623 ; 0,8717 ; 0,8939 (mesures intermédiaires, même code). Le tiers est un compromis : la zone morte reste sensible sur les grandes formes et aux réglages Échelle élevés.
- **Dérive dans la zone morte** : les paramètres sont ceux des moindres carrés (§3.5), mais une droite qui **finit** sur une encoche s'incline pour la prendre dans la zone morte : à 2 τ_perc, l'encoche est encore enjambée (cas « petit détail », ci-dessous) et le côté s'incline de 0,6 px près d'une encoche de 3 px. Le pontage avec réajustement robuste et l'ajustement conjoint (P5b) doivent y répondre ; un test des séries sur les résidus (§6.4) en serait une autre parade.
- **Raccords** : la jonction aux projections moyennes (§10.1 ne la précise pas) déformait les pointes de traits fins et les droites des drapeaux ; le raccord par segment coûte des nœuds. Seuil de 0,1 px : ΔE 0,887, nœuds +29,5 % ; 0,2 px : 0,895, +16 % ; 0,3 px : 0,9095, +9 % (mesures intermédiaires) ; 0,2 px retenu.
- **Nœuds** : un nœud tous les 4 points au lieu de 8 ne change pas le résultat (0,8961 contre 0,8939) et coûte du temps.
- **Points sans variance mesurée** : les variances par point de la couverture ne sont pas tabulées par simulation (§9.1) mais posées (§9.4) ; leur κ_c est celui du lissage, pas celui d'une simulation.
- **R7** (mémo des coûts de portée entre deux relances) **non fait** : il suppose le cache `Analysis` en place (fait, §14.6) et un identifiant stable des frontières entre deux tracés ; reporté en P5b, avec le critère « relance G–J ≤ 300 ms ».
- **Pontage, ellipses libres, SDM, ajustement conjoint** : P5b, comme prévu.

**Mesures** (`openvectorizer eval`, 515 cas ; « pire » = image dégradée de plus de 10 %).

| Variante | ΔE moyen | p95 | nœuds | pires / meilleures |
|---|---|---|---|---|
| Référence (ancien tracé) | 0,9271 | 2,935 | 1 448 555 | — |
| **Tracé segmenté (défaut)** | **0,8684** | **2,806** | 1 784 651 (+23,2 %) | 28 / 165 |
| sans κ_c fini (M5) | 0,8694 | 2,808 | 1 783 855 | 29 / 165 |
| tri à variance gonflée, deux meilleurs modèles (au lieu de M6) | 0,8684 | 2,805 | 1 785 011 | 28 / 165 |
| points de couverture partout (§9.4) | 0,8813 | 2,840 | 1 769 858 | 29 / 131 |
| points de bord partout où appariés | 0,8743 | 2,805 | 1 800 363 | 38 / 159 |
| sans le modèle « sur repère » | 0,8721 | 2,805 | 1 779 485 | 32 / 154 |

- **M6 adoptée** : la programmation dynamique est exacte (le coût à zone morte n'est calculé que là où la borne de Jensen peut encore battre le meilleur), pour 4,34 M évaluations exactes sur le benchmark contre 14,28 M avec le tri du §10.1, qui donne ici le même ΔE.
- **M5 adoptée** : κ_c fini, ΔE 0,8684 contre 0,8694.
- **R6, R11 adoptées** : moments de blocs centrés (test : mêmes sommes à 10⁻⁹ près à 3 000 px de l'origine), Pratt par Newton (coût égal au résidu géométrique à 2 % près sur un arc bruité).
- **Pire** : les signatures et icônes réduites de moitié (+0,25 à +0,35 de ΔE : traits fins de 1 à 2 px, dont les points de couverture non mesurables pèsent peu), l'avion de Phosphor (petits congés de 1,5 px enjambés), le logo Ford. **Mieux** : icônes et pictogrammes ronds (−0,5 à −1,2 sur les variantes réduites), logos IBM, Volkswagen, Coca-Cola.
- Pièces tracées (toutes variantes) : 230 000 droites, 70 000 arcs, 109 000 Béziers, 6 900 sur repère ; 3 089 frontières retracées après la vérification, 15 par le budget de couleur ; 8,0 M portées évaluées.

**Batterie (§13.2)**, tests de `synth::complaints` (image nette, puis floue de 0,7 px et bruitée de 2 codes ; ancien tracé entre parenthèses) :
- « lignes interrompues » (droite coupée par trois disques) : écart à la droite commune 0,004 et 0,004 px (0,003 et 0,005) : **réussi**, avec les deux tracés (l'alignement global de l'ancien code, `align`, s'applique aussi) ;
- « ellipse non suivie » (disque coupé par trois bandes ; points des arcs à plus de 7 px des bandes, la zone de leurs coins) : 0,100 et 0,043 px (0,352 et 0,252) : **réussi**, de justesse sur l'image nette ; tous les arcs suivent le cercle de l'arène (arc regroupé), qui n'existait pas avant le rognage des bouts d'arcs ;
- « petit détail » (quadrilatère net sans symétrie, Échelle = 1, τ_perc = 0,81 px ; la symétrisation de l'ancien code effaçait l'encoche d'un rectangle) : encoche de 0,5 τ_perc enjambée (côté à 0,05 px) ; **encoche de 2 τ_perc enjambée aussi : non réussi** (dérive ci-dessus) ; encoche de 3 px conservée (2,99 px), mais le côté s'incline de 0,6 px à son abord.

**Temps** (natif, un thread ; la machine de mesure est bruitée) : scène de 2 MP à 60 formes (`openvectorizer detect`, meilleur de trois), vectorisation complète 707 ms avec le tracé segmenté, dont 164 ms de tracé, contre 663 ms et 124 ms avec l'ancien (+7 % au total). Benchmark (une passe) : étape de tracé 17,7 s sur les 515 cas contre 13,2 s (+34 %). La programmation dynamique n'est pas encore optimisée (moments de blocs translatés à chaque portée ; R7 absent).

**Effet sur l'étape D** (`openvectorizer detect`, rognage des bouts d'arcs de plus de 60°) : inchangé en image nette, floue et à 30 dB ; à 20 dB, extrémités 0,63 px (0,60) et coins 93 % (94 %) ; en JPEG q50 + flou 1, coins trouvés 89 % au lieu de 93 % (cible 85 %) et 12 arcs en trop au lieu de 7 (des arrondis de coins JPEG pris pour des arcs) ; position des coins en JPEG q90 0,078 px au lieu de 0,14. Le cercle coupé de la batterie est regroupé.


### 10.7 Réalisé et mesuré en P5b

**Ce qui est fait.**
- **Planification puis dessin** (`trace::RunPlan`) : chaque frontière est d'abord segmentée (G), puis toutes sont dessinées (H) une fois les jonctions réglées. La vérification et le budget de couleur jugent un premier dessin.
- **Ajustement conjoint par paramétrage** (§10.5, sous-ensemble) : (1) les jonctions entre frontières vont au point le plus proche, au sens des moindres carrés amortis, des primitives (droites, arcs, ellipses, repères) qui y finissent, à 1,5 px au plus et seulement s'il en est plus proche que la jonction (une jonction du cadre reste sur le cadre ; une jonction où finit une frontière non segmentée ne bouge pas) ; (2) les coins vifs entre deux portées d'une même frontière vont de même où leurs deux primitives se rencontrent, sauf si la frontière s'écarte alors de ses points (pointes fines) ; (3) une droite ou un arc libre qui passe encore à côté d'une extrémité fixe est réajusté **par** ce point (droite : axe principal de la dispersion autour du point ; cercle : Gauss-Newton sur le centre, un ou deux points imposés), si l'écart de coût reste sous le prix du raccord qu'il évite (λ·2 + λ_b) et si la primitive ne bouge pas de plus de max(0,2 px ; τ_perc).
- **Réajustement robuste et pontage** (§3.5) : une droite ou un arc dont les moindres carrés échouent (un point au-delà de z_S σ) alors que la zone morte en cache plus de la moitié du résidu est réajusté par moindres carrés repondérés sous la perte tronquée **sans** zone morte (η = 10⁻³, 3 passes), depuis l'ajustement et depuis chacune de ses moitiés, et coûté à ces paramètres. C'est la réponse à la dérive de P5a : une droite qui finit sur une encoche ne peut plus s'y incliner. Le réajustement n'est fait que pour le modèle qui gagne sa portée (la portée est alors rechoisie), ce qui le rend presque gratuit. Le pontage (au plus deux séries, aire ≤ (2τ)², longueur ≤ β·L avec β = 10 % × Échelle, 2 λ_b par série) est en place dans le même coût exact.
- **Ellipses libres** dans la programmation dynamique : Halíř-Flusser à partir des moments de blocs (normalisation par la distance quadratique moyenne au barycentre), résidu au premier ordre (résidu algébrique sur le gradient quadratique moyen) pour le tri, distance de Sampson pour le coût exact (M9, Eberly pour une ellipse aplatie), sur les portées qui tournent d'au moins 120°, avec un rapport des axes ≥ 0,2 et un petit axe ≥ 2 px ; jamais là où le cercle tient déjà sous le surcoût de l'ellipse.
- **SDM** (Wang-Pottmann-Liu) sur les deux longueurs de poignées d'un Bézier aux tangentes imposées, avant tout découpage.
- **Mémo des coûts de portée** (R7, `trace::memo`) : rangé dans `Session`, clé = empreinte FNV-1a des points, variances, tangentes, repères offerts et réglages autres que λ ; deux générations (ce que le dernier tracé a utilisé est gardé pour le suivant, le reste est libéré). `eval --retrace` vérifie qu'un second tracé après un changement de Géométrie donne le même SVG, au bit près, qu'un calcul neuf (513 cas sur 513).
- Mesure des **cibles G** dans `openvectorizer detect` ; temps de G–J par image dans `eval` ; nombre de raccords droits dans le rapport.

**Écarts au document.**
- **Pas de Levenberg-Marquardt conjoint ni de complément de Schur** : les contraintes sont toutes éliminées par paramétrage (point imposé, point de rencontre), frontière par frontière puis jonction par jonction. Les repères partagés entre frontières ne sont pas réajustés ensemble ; la continuité G1 entre deux primitives voisines n'est pas imposée (un Bézier voisin prend leur tangente, comme en P5a). Ces deux points restent pour P6a, avec la régularisation globale qui en a besoin.
- **Pontage presque inactif** : avec ρ = 0,0033 (§3.5), (2τ)² est petit et β·L court ; sans pontage, ΔE 0,8585 au lieu de 0,8584 et nœuds identiques à 0,02 % près.
- **Ellipses libres** : presque neutres sur le benchmark (ΔE 0,8584 contre 0,8599 sans, nœuds −0,2 % ; par rapport à l'ancien tracé, 14 images dégradées au lieu de 17) ; entre les deux variantes, 4 images gagnent et 4 perdent plus de 10 % (guitare de Fluent +0,03, logo Nike flou +0,03, pomme d'Apple +0,01). Gardées pour les ellipses de la batterie et pour P6a.
- **SDM** : sans effet mesurable (−500 nœuds sur 1,6 M) : les Béziers ne sont pas ce qui coûte des nœuds.
- **La programmation dynamique n'est plus exacte au sens de M6** : le coût d'un modèle réajusté robustement peut passer sous sa borne de Jensen ; la borne est alors abaissée et la portée rechoisie.

**Mesures** (`openvectorizer eval`, 515 cas ; « pires » = images dégradées de plus de 10 % par rapport à l'**ancien tracé**).

| Variante | ΔE moyen | p95 | nœuds | pires |
|---|---|---|---|---|
| Ancien tracé | 0,9271 | 2,935 | 1 448 555 | — |
| Tracé segmenté P5a | 0,8684 | 2,806 | 1 784 651 (+23,2 %) | 28 |
| **P5b (défaut)** | **0,8584** | **2,761** | **1 595 876 (+10,2 %)** | **14** |
| sans ajustement conjoint (`joint=false`) | 0,8588 | 2,766 | 1 783 777 (+23,1 %) | 14 |
| sans réajustement robuste (`robust=false`) | 0,8647 | 2,783 | 1 593 708 | 27 |
| sans ellipses libres (`ellipses=false`) | 0,8599 | 2,779 | 1 599 722 | 17 |
| sans SDM (`sdm=false`) | 0,8584 | 2,761 | 1 596 370 | 14 |
| sans pontage (`bridge=false`) | 0,8585 | 2,760 | 1 596 134 | 14 |
| Eberly au lieu de Sampson (`sampson=false`) | 0,8584 | 2,761 | 1 595 919 | 14 |

- **Nœuds** : l'ajustement conjoint retire 188 000 nœuds (−10,5 %) et améliore un peu ΔE (0,8588 → 0,8584) : les raccords droits aux extrémités passent de 151 000 à 61 000. **La cible « pas plus de nœuds que l'ancien tracé » n'est pas atteinte** (+10,2 %). Ce qui reste n'est ni dans les Béziers (SDM et a priori π_Bézier de 1,5 à 0,5 : −3 000 nœuds) ni dans λ (Géométrie 0,5 → 1 : −2 600 nœuds, ΔE 0,872) : ce sont surtout des commandes de droite (armoiries du Royaume-Uni : 13 314 contre 8 532), les petites portées entre ancres voisines (pointes, empattements) et les 77 000 raccords restants, là où la jonction ou l'ancre est à 0,3–0,8 px des primitives qui y finissent sans qu'un point commun les accorde. Imposer les extrémités jusqu'à 0,5 px au lieu de 0,2 retire 44 000 nœuds de plus mais coûte 0,0044 de ΔE et 4 images dégradées : non retenu. Le compromis assumé : à nœuds +10 %, ΔE −7,4 % et p95 −5,9 % par rapport à l'ancien tracé.
- **Images dégradées** : 14 au lieu de 28. Restent les signatures et logos réduits de moitié (traits de 1–2 px, points de couverture non mesurables), le logo IBM en JPEG (rayures fines), la petite icône synthétique, le logo Ford, la caméra de Phosphor, quatre drapeaux (écarts ≤ 0,06). Aucune ne vient d'un apport de P5b (chacune est mesurée avec chaque variante désactivée) ; elles relèvent de la variance des traits fins et de la réparation de topologie (P6b).
- **Correction en chemin** : la vérification suivait mal une frontière ouverte qui se referme par une jonction déplacée (elle partait du dernier segment) et la remplaçait par l'ancien tracé (logo Nike réduit : ΔE 0,585 → 0,255).
- Pièces tracées (toutes variantes) : 222 000 droites, 63 000 arcs, 109 000 Béziers, 6 800 sur repère, 4 000 arcs d'ellipse libres ; 3 200 frontières retracées après la vérification.

**Batterie (§13.2)**, image nette Échelle = 1, τ_perc = 0,81 px :
- « petit détail » : encoche de 0,5 τ_perc enjambée (0,000 px, côté 0,000) ; **2 τ_perc conservée (1,595 px sur 1,61 ; côté 0,010 px) : réussi** ; 3 px conservée (2,992 px), côté **0,000** px au lieu de 0,6 ;
- « lignes interrompues » 0,004 / 0,005 px, « ellipse non suivie » 0,066 / 0,057 px : réussis.

**Cibles G** (`openvectorizer detect`, 12 scènes de 256 px par condition : 113 côtés, 70 arcs (cercles et congés), 12 ellipses ; une primitive est retrouvée si au moins 80 % de sa longueur est tracée par une pièce du bon type ; un cercle ou une ellipse entière tracée par l'ajustement de forme entière de l'ancien code compte pour les deux) : net 99,5 %, 30 dB 100 %, 20 dB 98,5 %, flou 1 97,4 %, flou 2 93,8 %, JPEG q90 95,9 %, JPEG q50 94,9 %, **JPEG q50 + flou 1 94,9 %**, JPEG q30 + flou 1 95,4 % : **cibles tenues** (> 90 % net, > 75 % JPEG). Les manques sont des congés de petit rayon tracés en Bézier.

**Temps** (natif, un thread, meilleur de trois ; machine bruitée) :
- **relance de G–J** (étape de tracé par image, photos exclues) : médiane 21 ms, p95 106 ms ; avec le mémo, après un changement de Géométrie, médiane 18 ms, p95 103 ms. **Cible ≤ 300 ms tenue sauf sur deux gravures** (Alice de Tenniel 2,0 s, rhinocéros de Dürer 1,4 s : 3 000 à 50 000 petites zones ; sur Alice, 0,62 s pour l'unification des répétitions et 0,25 s pour les symétries de l'ancien code, 0,39 s pour les cycles et l'association, 0,53 s pour la segmentation). Le mémo ne gagne que 15 % : la segmentation n'est qu'une partie de G–J ; la construction des cycles et l'association (indépendantes de Géométrie, Échelle et Lissage) pourraient aussi être gardées dans `Session`.
- étape de tracé du benchmark : 21,3 s, contre 17,5 s en P5a et 13,4 s pour l'ancien tracé (**+22 %, objectif de vitesse non atteint**) ; scène de 2 MP : 711 ms dont 179 ms de tracé (P5a 707 et 164 ms ; ancien 659 et 125 ms).

---

## 11. Étape I — Régularisation globale

### 11.1 Relations candidates

| Relation | Génération des candidats | Paramètre partagé |
|---|---|---|
| Colinéarité, y compris de segments éloignés ou interrompus par d'autres formes | regroupement de (θ, ρ) via une grille | la droite |
| Parallélisme, orthogonalité | histogramme de θ mod π, fenêtre 2–4° | θ (ou θ + π/2) |
| Axes horizontal, vertical, 45° | attracteurs de l'histogramme | θ |
| Rayons égaux | regroupement relatif 3–5 % | r |
| Concentricité | centres à moins de 2σ | C |
| Tangence | distance (C, droite) ≈ r | contrainte signée |
| Symétrie miroir ou rotation | corrélation circulaire de la courbure par FFT, énergie des harmoniques de Fourier ; vote d'axes entre zones | appariement de points |
| Répétition | signatures (Hu, descripteurs de Fourier elliptiques), alignement de Procrustes | forme moyenne + transformations |

Les modules actuels `shape.rs` (symétries, profil radial), `repeat.rs` (seaux de tailles, Procrustes) et `align.rs` deviennent des générateurs de candidats.

### 11.2 Acceptation

Une relation qui retire q degrés de liberté en faisant entrer un élément dans une classe (« cette droite rejoint la classe des droites parallèles à θ₁ ») est acceptée si

  ΔJ_eff + 2 ln(n_type + 1) < λ · q

où n_type est le nombre d'éléments de ce type dans l'image (droites pour le parallélisme, arcs pour les rayons égaux). C'est le coût de description du choix de la classe, l'équivalent MDL du nombre de tests d'un NFA : sans lui, parmi des centaines de candidats, beaucoup de relations accidentelles seraient acceptées. Il ne dépend pas des fenêtres de génération. Avec 200 segments et Géométrie = 1 (λ ≈ 19,5), il reste une marge d'environ 9 par élément ; compter par paires (2 ln du nombre de paires ≈ 19,8) aurait interdit toute relation.

Pour une relation qui touche plusieurs frontières, λ est calculé avec L = diagonale de la boîte englobante de l'ensemble des éléments concernés et σ̄ = racine de la médiane de leurs variances.

Les écarts inférieurs à l'échelle de perception sont gratuits grâce à la zone morte (§3.5). Il n'y a donc **pas** de seconde condition sur l'écart maximal, qui contredirait la règle « un détail sous τ_perc n'empêche pas une symétrie ».

**Ordre** : glouton, du ΔJ_eff le plus faible au plus fort. On rejette les relations contradictoires : un cycle parallèle/orthogonal incohérent est détecté par l'union-find avec étiquettes d'angle mod π/2. On réajuste par **composante connexe** du graphe des relations. La symétrie exige au moins 3 éléments appariés : sur les petites formes, elle est souvent accidentelle.

### 11.3 Résolution

- **Relations de même valeur** (parallèle, colinéaire, concentrique, rayon égal, axe, repère partagé) : par élimination. L'union-find donne une variable par classe, puis Levenberg-Marquardt.
- **Autres** (tangence, symétrie, longueurs égales) : par espace nul (QR de Cᵀ, puis Cholesky sur le système réduit) ou par lagrangien augmenté.
- **Par étapes**, à la GlobFit : orientations, puis positions, puis égalités, avec mise à jour des jonctions entre chaque étape.
- Composantes plafonnées à 200 inconnues en dense ; au-delà, résolution par étapes seulement.

### 11.4 Répétitions et `<use>`

Les instances d'une forme répétée sont moyennées dans leur repère canonique : le bruit baisse en 1/√k pour k copies. Elles sont émises comme un tracé maître et des `<use>` avec transformation. Un détecteur de réseau (vecteurs de différence les plus fréquents) aligne les positions sur une grille ou un cercle quand le critère l'accepte.

### 11.5 Réalisé et mesuré en P6a

**Ce qui est fait.**
- **Relations entre primitives** (`trace::relations`), après la segmentation de toutes les frontières (G) et avant leur dessin (H) : orientations (parallèles et orthogonales dans une seule classe modulo π/2, avec deux attracteurs fixes : horizontal-vertical et 45°), puis colinéarité entre droites d'une même direction, puis centres communs (q = 2) et rayons égaux (q = 1, sur ln r, la précision du rayon prise centre fixé pour un cercle déjà concentrique). Éléments : droites et arcs libres des pièces, et chaque repère raster suivi, avec tous ses morceaux, comme **un seul** élément (le « repère partagé » du §11.3). Candidats par voisinage dans la valeur triée (fenêtres 3°, 1,5 px, 4 %, 2 px ; au plus 16 partenaires, §14.3) ; acceptation gloutonne du §11.2, la moins chère d'abord, λ calculé sur la boîte de tous les éléments de la classe et leur variance moyenne ; résolution par élimination (union-find, une valeur par classe, moyenne pondérée par les précisions ; l'autre paramètre suit au premier ordre : le centre d'un arc dont le rayon est imposé, le rayon d'un arc dont le centre l'est). Une pièce fixée par une relation n'est plus réajustée par ses extrémités (P5b) ; une jonction où ne finit qu'une telle droite (avec des Béziers) va dessus. Les cercles entiers des formes isolées (anciens « cercles de forme entière ») entrent dans les mêmes classes. `align.rs` ne tourne plus qu'avec l'ancien tracé.
- **Symétries** (`regular::symmetry`) et **répétitions** (`regular::repeat`) des formes isolées, à la place de `shape::symmetrize` et `repeat::unify` pour le tracé segmenté. Candidats par les moments d'aire : axes principaux (axes miroirs d'une forme anisotrope ; si l'inertie est isotrope, axes par le point le plus loin et le plus proche du centre, et rotations d'ordre 3 à 8), rotation d'ordre 2 toujours ; axe affiné par section dorée sur l'abscisse où il coupe le contour (couples s₀ ± t). Répétitions : seaux de tailles (aire, périmètre à 5 %), moments normalisés à 10 %, rotation par les axes principaux (ou le point le plus loin), puis plus proches points itérés (Procrustes, puis distance point-droite). Acceptation : les distances de chaque point à l'image de son homologue sont jugées sous la variance des deux points (χ² au plus à 3 écarts-types de son espérance, Šidák point par point), avec arrêt dès que le verdict est certain ; un « détail » (point au-delà de Šidák) est admis s'il représente au plus 10 % des points (symétrie) ou 5 % des points et seulement aux coins (répétition). Chaque point accepté va à la moyenne de lui-même et de ses images pondérée par les précisions ; la variance du point baisse en conséquence (de moitié au plus pour une symétrie : les images d'un même contour ne sont pas indépendantes). Les points comparés sont ceux du tracé G : le point de bord apparié là où la couverture n'est pas mesurable (§9.4) ; les points de bord suivent le déplacement.
- **`<use>`** (§11.4) : une copie est tracée par la courbe de son maître déplacée (rotation et translation) ; une région dont le seul contour est une telle copie est écrite `<use href="#uN" fill="…" transform="matrix(…)"/>` d'un chemin partagé dans `<defs>`, s'il fait au moins 96 octets. Le maître est tracé sur la moyenne des copies (bruit en 1/√k). Si la vérification rejette la courbe du maître, ses copies gardent leur courbe explicite.
- **Cache** : `Session` garde aussi la topologie (régions, cycles, frontières avec leurs points, variances, statuts et association) : la relance de G–J ne la reconstruit plus (§14.6). Le rapport d'`eval` donne le temps de chaque partie du tracé et la taille totale des SVG.
- **Cibles I** dans `openvectorizer detect` (scènes de 9 formes à relations connues : rectangle sur les axes, deux rectangles tournés du même angle, un autre, un triangle quelconque, deux disques de même rayon, un anneau concentrique, un disque quelconque) ; batterie « symétrie » et « simplification progressive » en tests.

**Écarts au document, imposés par la mesure.**
- **ΔJ_eff au second ordre, sans zone morte**, à partir de la matrice normale de chaque élément (exacte pour l'angle d'une droite, `(λ₊ − λ₋) sin² δ`, et pour son décalage) : c'est le côté prudent (la zone morte ne ferait que rendre les relations moins chères).
- **Erreur commune** : la précision des paramètres d'un élément est bornée par une erreur de 0,08 px commune à tous ses points (l'erreur systématique du §3.1, corrélée le long d'un bord, que le nombre de points ne moyenne pas) : angle (2√3 σ / L)², décalage σ², chaque paramètre d'un cercle σ². Sans elle, les droites longues et nettes sont si précises que deux côtés parallèles mesurés à 0,002 rad l'un de l'autre ne se rejoignent pas : cibles I 86 % net et 43 % en JPEG q50 + flou 1 ; avec 0,05 px, 99 % et 72 % ; avec 0,08 px, **99 % et 76 %** pour 1,4 % de relations accidentelles, ΔE inchangé à 0,001 près.
- **Symétries et répétitions jugées sans zone morte** (le §3.5 la voudrait aussi ici) : avec elle, des symétries approchées de logos dessinés à la main (Volkswagen, écart réel 0,25 à 0,75 px) sont imposées, et ΔE moyen passe de 0,830 à 0,857. La règle « un détail sous τ_perc ne casse pas une symétrie » tient quand même (batterie ci-dessous) : la moyenne pondérée réduit le détail de moitié, et la zone morte de G efface le reste.
- **Pas de rééchantillonnage régulier** du contour symétrique (celui de l'ancien code, qui rend aussi les coins symétriques) : il perd les statistiques par point et coûte en ΔE (variante `even_symmetry`, tableau ci-dessous). Conséquence : sans image (tests sur cartes d'étiquettes), un petit carré au pixel près peut être tracé tourné de 3° par le placement des coins de l'ancien `prepare` ; il est exact avec `even_symmetry`.
- **Contours de régions à plusieurs frontières** : leurs répétitions et symétries restent celles de l'ancien code (`regularize_regions`, variante `legacy_regions`). La symétrie statistique (`symmetrize_regions`, en place) les accepte trop rarement en JPEG fort : les plumes des armoiries d'Allemagne, des fentes fines que l'ancien code moyenne, passent de ΔE 1,08 à 1,37 en JPEG q35 sans lui. Ce n'est pas le poste coûteux (0,1 s sur les gravures) ; les répétitions de régions non isolées ne sont pas émises en `<use>`.
- **Pas de Levenberg-Marquardt ni de complément de Schur** pour les relations (§11.3) : l'élimination par classes suffit aux relations de même valeur ; tangence, symétrie entre primitives et longueurs égales ne sont pas faites. La continuité G1 reste celle de P5b.
- **M7, M8 non traitées** : pas de terme d'Occam unique ; les a priori de type restent des valeurs de goût (le corpus d'aller-retour n'est pas en place).

**Mesures** (`openvectorizer eval`, 515 cas ; « pires » = images dégradées de plus de 10 % par rapport à l'ancien tracé ; taille = somme des SVG).

| Variante | ΔE moyen | p95 | nœuds | taille | pires |
|---|---|---|---|---|---|
| Ancien tracé | 0,9271 | 2,935 | 1 448 555 | 32,30 Mo | — |
| P5b | 0,8584 | 2,761 | 1 595 876 | 33,46 Mo | 14 |
| **P6a (défaut)** | **0,8267** | **2,697** | **1 584 003** | **33,35 Mo** | **12** |
| sans relations (`relations=false`) | 0,8334 | 2,737 | 1 581 911 | 33,34 Mo | 11 |
| sans symétries (`symmetries=false`) | 0,8265 | 2,699 | 1 583 845 | 33,35 Mo | 12 |
| sans répétitions ni `<use>` (`repeats=false`) | 0,8270 | 2,696 | 1 599 274 | 33,52 Mo | 12 |
| contours de régions par la symétrie statistique (`legacy_regions=false`) | 0,8260 | 2,698 | 1 583 782 | 33,37 Mo | 16 |
| ancien code partout (`legacy_regular=true`) | 0,8526 | 2,736 | 1 597 919 | 33,47 Mo | 14 |
| rééchantillonnage régulier des symétries (`even_symmetry=true`) | 0,8302 | 2,710 | 1 584 173 | 33,37 Mo | 15 |
| pièces fixées réajustées aux extrémités (`keep_regular=false`) | 0,8270 | 2,697 | 1 582 004 | 33,33 Mo | 12 |

- **Ce qui gagne** : remplacer l'ancien code de symétries et répétitions des formes isolées (0,8526 → 0,8267 ; l'ancien moyennait, à des tolérances fixes, des formes qui ne sont pas des copies) et les relations (0,8334 → 0,8267, p95 2,737 → 2,697). Les symétries statistiques sont presque neutres sur le benchmark (elles servent la batterie) ; les répétitions retirent 1 % des nœuds et 0,5 % de la taille, à ΔE égal. Garder les pièces fixées hors du réajustement par les extrémités ne change rien au benchmark, mais il le faut pour les « lignes interrompues » (sinon la droite commune se redéfait).

- **Images dégradées** (par rapport à l'ancien tracé) : 12 au lieu de 14 ; par rapport à P5b, 7 pires et 91 meilleures. Restent la signature réduite de moitié, la petite icône synthétique (trois variantes), le logo IBM en JPEG q35, la caméra de Phosphor, trois drapeaux à moins de 0,03 ; s'y ajoutent les traits fins synthétiques réduits (+0,15) et le drapeau sud-africain (+0,012) ; sortent le logo Ford (deux variantes), le logo IBM en JPEG q75 et deux drapeaux. Mieux : les pictogrammes symétriques et les drapeaux à étoiles (États-Unis : 741 → 186 nœuds, 11,2 → 7,9 ko, ΔE 0,200 → 0,151).
- **Nœuds** : −0,7 % seulement par rapport à P5b ; **encore +9,4 % par rapport à l'ancien tracé**. Les relations ne retirent pas de nœuds (une droite régularisée reste une droite) ; les répétitions en retirent là où il y en a (drapeaux, pictogrammes).
- **Taille du SVG** : 33,35 Mo contre 33,46 Mo (−0,3 %) : **en baisse, mais peu** ; l'ancien tracé, avec moins de nœuds, fait 32,30 Mo.
- Relations acceptées (toutes variantes) : 6 150 parallèles ou orthogonales, 3 970 sur un axe, 1 800 colinéaires, 4 260 rayons égaux, 960 centres communs, pour 193 000 droites et 61 000 arcs ou cercles : peu de chose, l'essentiel des droites n'a pas de partenaire dans sa fenêtre ou ne le rejoint pas sous le critère.

**Cibles I** (`openvectorizer detect`, 12 scènes de 256 px par condition ; une relation est tenue si les paramètres tracés sont égaux à 10⁻⁷ rad ou 10⁻⁶ px près ; « fausses » : relations tenues entre éléments qui n'en ont pas).

| Condition | Parallèles / orthogonales | Axes | Rayons égaux | Centres communs | Taux | Fausses |
|---|---|---|---|---|---|---|
| net | 480/480 | 48/48 | 9/12 | 11/12 | **99,3 %** | 23/1668 |
| net, 20 dB | 463/473 | 47/48 | 9/12 | 10/12 | 97,1 % | 27/1657 |
| flou 1 | 473/473 | 48/48 | 6/9 | 9/11 | 99,1 % | 21/1549 |
| flou 2 | 340/383 | 41/45 | 3/7 | 6/6 | 88,4 % | 13/1145 |
| JPEG q50 | 427/458 | 48/48 | 7/12 | 9/11 | 92,8 % | 20/1621 |
| **JPEG q50 + flou 1** | 323/433 | 45/47 | 5/7 | 6/9 | **76,4 %** | 8/1378 |
| JPEG q30 + flou 1 | 235/413 | 43/48 | 2/6 | 4/7 | 59,9 % | 11/1312 |

Cibles tenues (> 90 % net, > 75 % JPEG q50 + flou 1), la seconde de justesse ; les rayons égaux sont les moins bien tenus (deux disques séparés : leurs rayons mesurés diffèrent souvent de plus que leur précision). Les cibles G restent tenues (99,5 % net, 94,9 % en JPEG q50 + flou 1).

**Batterie (§13.2)** :
- « symétrie » (trapèze symétrique net, Échelle = 1, τ_perc = 0,79 px) : encoche de 0,5 τ_perc **non tracée**, symétrie suivie, contour son propre miroir à 0,08 px près ; encoche de 2 τ_perc **conservée** (1,69 px tracés pour 1,57) : **réussi** ;
- « simplification progressive » (badge synthétique à détails de 0,3 à 4 px) : 96, 95, 91, 85, 80 nœuds pour Échelle = 0 ; 0,25 ; 0,5 ; 0,75 ; 1, corrélation de rang −1,0 : **réussi** ;
- « lignes interrompues » 0,036 / 0,012 px (P5b 0,004 / 0,005 : la droite commune est celle de la relation, l'ancien alignement après coup n'est plus appliqué), « ellipse non suivie » 0,037 / 0,035 px, « petit détail » inchangé : réussis.

**Temps** (natif, un thread, meilleur de trois ; machine bruitée) :
- **relance de G–J** : médiane 21 ms, p95 104 ms ; avec le mémo après un changement de Géométrie, médiane 17 ms, p95 95 ms. **Gravures : Alice 1,12 s (P5b 2,0 s), rhinocéros de Dürer 0,86 s (1,4 s) ; la cible de 300 ms n'est toujours pas tenue sur elles.** Sur Alice, ce qui reste est la segmentation (0,4 s), le dessin de vérification et le dessin (0,3 s), les coins de l'ancien code (0,1 s) ; les symétries et répétitions des formes isolées ne coûtent plus que 0,1 s (0,87 s avant).
- étape de tracé du benchmark : 17,9 s, plus 5,5 s de topologie désormais calculée une fois par `Session` (P5b : 21,3 s pour les deux).

---

## 12. Seuils, adaptation locale et réglages

### 12.1 Bilan des constantes

| Grandeur | Valeur | Nature |
|---|---|---|
| bruit σ_n (fonction de niveau, carte) | mesuré | image |
| flou σ_b | mesuré (§5.5) | image |
| σ_sys | mesuré sur vérité terrain | calibration |
| probabilités p_H, p_L | 10⁻⁵, 10⁻² | probabilité de fausse alarme |
| ε des NFA | 1 (calibré sur images de bruit) | nombre de fausses alarmes |
| précision angulaire des NFA | 22,5° (p = 1/8) | théorie LSD |
| λ | de 2 à 2 ln(L/σ̄) | théorie (G-AIC ↔ G-MDL) |
| a priori de type π | 0 / 0,5 / 1 / 1,5 | goût, calibré sur corpus |
| α de Šidák | 10⁻² | probabilité |
| ΔE_min | 0,02 Oklab | perception |
| étendue min. cercle / ellipse libres | 25–30° / 120° | conditionnement numérique |
| fenêtre de candidats (angles, rayons) | 2–4°, 3–5 % | génération seulement |
| ρ_éch, β, τ_abs | réglage Échelle ; plafond 4 px | utilisateur ; perception |
| z du pontage, budget de couleur | 4 ; 2 % × Échelle | perception, calibré sur corpus |
| écho JPEG ; frontière de bloc (§5.4) | ¼ du bord le plus fort du macrobloc ; 0,75 px de la grille, 3 ΔE_min | modèle de la dégradation, calibré sur synthèse |
| rampe (§5.4) | 70 % du maximum à 3 et 6 px ; flou > 4 σ₀ | limite du niveau de pleine résolution |
| erreur visée de l'ajustement erf (§5.5) | 0,03 px, 5 à 9 colonnes | budget |
| seuil crête / paire de bords (§5.7) | 2,4 σ₀ | calibration |
| tuiles d'activité, anneau de rangées | 8 px, 3 rangées | technique, sans effet sur le résultat |
| tuiles de bruit | 256 px plats min. | technique, **influe** sur les seuils locaux |
| nœuds, fenêtre W, k, plafonds de paires | 1 nœud / 16 points, 200–400, 8, §14.3 | budget, **influe** sur l'optimum quand une portée optimale dépasse la borne |

Il reste des constantes. Chacune est étiquetée selon sa nature : image, théorie, probabilité, perception, calibration ou budget, et celles qui influent sur le résultat sont signalées. **Depuis P8**, l'étiquette est dans le code : chaque constante du moteur porte `\[theory]`, `\[probability]`, `\[perception]`, `\[calibration]`, `\[taste]` (réglée à la main), `\[budget]`, `\[numeric]`, `\[technique]` (sans effet sur le résultat) ou `\[definition]` (constante publiée) en tête de son commentaire, vérifié par `scripts/check-constants.mjs` (décompte au §12.7). Le protocole de calibration (§13.1) fixe celles qui sont marquées « calibration » ou « goût ». Les seules longueurs en pixels qui restent sont le plafond τ_abs et des marges de calcul tirées de σ₀, σ_loc et σ_b.

### 12.2 Adaptation locale

1. **Bruit local** : fonction de niveau + carte de tuiles (§4.3), d'où des seuils de détection locaux.
2. **Flou local** : σ_b par point (§5.5), d'où l'échelle de localisation et la variance.
3. **Complexité locale** κ_loc : longueur de chaînes par unité d'aire, normalisée par la médiane de l'image. Dans les zones chargées (texture, feuillage), λ_local = λ · (1 + log(1 + κ_loc)) : on simplifie davantage et on cherche moins de géométrie. Cette loi est une première proposition, à calibrer sur le corpus (§13).

### 12.3 Vérification (J)

Avant l'émission, chaque frontière est confrontée aux pixels, à l'aide du rastériseur de couverture de `core` :
- l'écart de couleur entre le rendu local et la source, sur la bande de la frontière, doit rester sous ΔE_min, hors des points tolérés et pontés, qui relèvent du budget de couleur par forme (§3.5) ;
- l'écart géométrique doit rester sous τ_max.

En cas d'échec, la frontière est retracée **une seule fois** avec λ divisé par deux, puis émise telle quelle avec un compteur d'échecs dans les statistiques. C'est la généralisation de la vérification actuelle (`Prepared::deviation`).

### 12.4 Réglages utilisateur

| Réglage | Effet | Correspondance avec l'ancien réglage |
|---|---|---|
| **Géométrie** (0–1) | λ de 2 à λ_MDL ; poids de l'a priori de type | même sens ; table de conversion pour les réglages enregistrés et le benchmark |
| **Échelle** (0–1, défaut 0,3) | ρ_éch ∈ [0 ; 0,01], plafond τ_abs, β ∈ [0 ; 10 %] (§3.5) | remplace « relative = 0,02 × échelle » |
| **Détail** | ΔE_min et aire minimale | inchangé dans son sens |
| **Nettoyage** | débruitage bilatéral, pour la postérisation seulement : il agit sur les couleurs et les zones, plus sur la géométrie, que les bords mesurent sur l'image non débruitée (§4.3) | même nom, effet réduit aux couleurs |
| **Lissage** | a priori des Béziers, lissage Taubin des points de repli | inchangé dans son sens |
| **Qualité/temps** (nouveau) | §12.5 | — |
| Coins, repères, palette | éditions par position (§7.3) | migration testée |

### 12.5 Qualité/temps

| Mode | Résolution d'analyse max | Localisateur | Ellipses | Régularisation |
|---|---|---|---|---|
| Rapide | 1 MP | surface partielle ou Devernay | Halíř–Flusser | colinéarité + axes |
| Équilibré (défaut) | 4 MP | surface partielle / erf / Devernay (§5.5) | + LM géométrique | toutes, sauf symétries entre zones |
| Précis | 8 MP | idem | + hyper-renormalisation | toutes |

Au-delà de la résolution d'analyse, **tout le pipeline** tourne sur l'image réduite (flou gaussien puis rééchantillonnage par surfaces), et le SVG est remis à l'échelle. Ce choix borne le temps comme la mémoire ; il a été **validé par le propriétaire du projet**. Les plafonds sont propres à chaque plateforme : ceux du tableau valent pour la version web, et l'application de bureau, qui dispose en principe de plus de puissance de calcul et de mémoire, peut les relever. La classification d'entrée et le bruit sont estimés sur l'image d'origine (§4.1). Les éditions de l'utilisateur sont stockées en coordonnées de l'image d'origine et converties. En mode Précis, une relocalisation par bandes à pleine résolution, autour des seules chaînes trouvées, est une option ultérieure.

Mémoire de pointe visée : Rapide ≤ 100 Mo, Équilibré ≤ 300 Mo (4 MP), Précis ≤ 500 Mo (8 MP), avec un avertissement dans l'interface pour ce dernier.

### 12.6 Réalisé et mesuré en P7

Mesures de temps : `openvectorizer perf` (quatre scènes de 1920 × 1080 à 60 formes : nette ; floue de 0,7 px et bruitée à 3 % ; JPEG q60 ; floue, bruitée et enregistrée en JPEG q50), meilleur de cinq passes, machine peu chargée ; WASM par `scripts/perf-wasm.mjs` (le moteur compilé pour node, avec et sans `simd128`). P6b remesuré dans les mêmes conditions.

| Scène de 2 MP | P6b natif | P7 natif | P6b WASM SIMD | **P7 WASM SIMD** | P7 WASM scalaire | P7 Rapide, WASM SIMD |
|---|---|---|---|---|---|---|
| nette | 767 ms | 577 ms | 957 ms | **717 ms** | 845 ms | 445 ms |
| floue + bruit 3 % | 1 156 ms | 992 ms | 1 403 ms | **1 117 ms** | 1 331 ms | 589 ms |
| JPEG q60 | 914 ms | 718 ms | 1 137 ms | **891 ms** | 1 025 ms | 522 ms |
| bruit + JPEG q50 | 2 768 ms | 1 073 ms | 3 298 ms | **1 196 ms** | 1 411 ms | 670 ms |

**Critère de sortie de P7 (2 MP ≤ 1,2 s en SIMD, Équilibré) : tenu** sur les quatre scènes, de justesse sur la plus bruitée ; l'objectif scalaire (≤ 2,5 s) aussi. Le SIMD de WASM ne gagne que 15 % : les boucles chaudes qui restent lisent des tables (poids du débruitage, couleurs) ou suivent des chaînes. Natif, la scène nette se répartit ainsi : analyse 111 ms (dont bruit 84), bords 69, repères 70, débruitage 29, palette 74, réparation 39, topologie 58, tracé 123. Pic du processus : 212 Mo.

**Optimisations sans changement de résultat** (même SVG au bit près sur les 515 cas, vérifié par comparaison des sorties) :
- conversions sRGB → Oklab (trois racines cubiques) une fois par couleur distincte : une table à adressage direct de 2¹⁶ entrées indexée par la couleur 8 bits (`num::memo`) ; un succès rend la valeur que la fonction a donnée pour cette couleur, donc les mêmes bits quel que soit l'ordre des pixels. Plans Oklab de l'analyse, histogramme et étiquetage de la palette, débruitage. Même chose pour la couleur de palette la plus proche ;
- étiquetage des pixels de bord de la palette : les étiquettes des pixels plats voisins par masques de bits (union horizontale puis verticale) au lieu de parcourir la fenêtre 7 × 7 ; moyenne 3 × 3 du masque des pixels plats en sommes entières séparables. Palette : 199 → 74 ms à 2 MP ;
- débruitage bilatéral (R8) : les décalages de la fenêtre en boucles externes et les pixels d'une suite de tuiles actives en boucle interne ; chaque pixel ajoute ses voisins dans le même ordre (testé contre la boucle pixel par pixel, gardée pour l'alpha variable), sans branche ni dépendance d'un pixel au suivant ; poids nul en fin de table au lieu d'un test. 254 → 205 ms sur la scène bruitée ;
- encodage sRGB (`encode_u8`) : une table de 1 024 entrées donne un code proche, quelques comparaisons le corrigent (testé sur tous les seuils).

L'analyse par point des photos (§14.2) n'a pas été reprise : les scènes ci-dessus n'en ont que 15 000 à 30 000 points.

**Seuils locaux (§5.4, §12.2 point 1).** Le facteur M2 se lit sur λ−, que du bruit d'une seule direction de couleur laisse à zéro : c'est le cas d'un bruit de luminance enregistré en JPEG, dont les blocs sont de vrais motifs de clarté (P2 : 10⁵ faux points par MP). Le tenseur échantillonne maintenant λ+ un pixel sur quatre par tuile de 32 px ; la médiane de chaque tuile, divisée par la médiane de la loi du modèle, donne un facteur local ; le facteur en un point est le plus grand du facteur global et de l'interpolation bilinéaire des tuiles. Il multiplie les deux seuils, les variances de position et le seuil des crêtes de Steger. Il n'est appliqué qu'aux images reconnues comme JPEG : appliqué partout, il relève aussi les tuiles pleines de pieds de bords (petits textes, hachures). Mesures :

| Variante | benchmark ΔE / p95 / nœuds | faux points par MP, bruit 10 codes + JPEG q50 | scène 2 MP bruit + JPEG |
|---|---|---|---|
| sans (P6b) | 0,8057 / 2,598 / 1 153 673 | ~10⁵ | 107 814 points, 2,8 s |
| quantile 0,25, partout | +0,002 / +0,009 / −3,1 % | — | 50 649 points |
| quantile 0,5, partout | +0,014 / +0,048 / −7,1 % | — | 30 815 points |
| quantile 0,25, JPEG seuls | +0,000 / +0,001 / −0,6 % | — | 50 649 points |
| **quantile 0,5, JPEG seuls (retenu)** | **+0,000 / +0,002 / −2,1 %** | **5 087** | **30 815 points, 1,07 s** |

La précision des bords ne bouge pas (`openvectorizer edges` : net 0,0057 px, JPEG q50 + flou 1 0,119 px, rappel 100 %) ; JPEG q50 : 366 faux points par MP (374 en P2), q30 : 876 (899). Les 5 087 points restants par MP font 967 chaînes par MP, dont 166 d'au moins 8 points : la cible « ≤ 1 repère par MP » porte sur l'étape D. Limite : un JPEG non reconnu (49 %) n'en profite pas.

**Réglage Qualité/temps (§12.5).** `Options` gagne `quality` (Rapide, Équilibré, Précis) et `max_pixels` (0 = plafond du mode pour le web : 1, 4 et 8 Mi px, 2²⁰ pixels par « MP »). Au-delà, l'image est réduite par rééchantillonnage par surfaces (moyenne exacte de l'aire couverte, couleurs prémultipliées), et **tout** le pipeline tourne sur la réduction ; le SVG garde les coordonnées réduites sous un `viewBox` à la taille d'origine (`preserveAspectRatio="none"`), coins et repères sont remis à l'échelle et les éditions converties. Rapide retire en plus l'ajustement erf du choix du localisateur, les ellipses libres de la segmentation, les répétitions et les symétries. Équilibré garde tout. **Écarts** : pas de flou gaussien avant la réduction (la moyenne par surfaces filtre déjà ; non mesuré) ; la classification (JPEG) vient de l'image d'origine mais le **bruit est mesuré sur l'image réduite**, celle qu'on analyse, puisque la réduction le moyenne (le pixel art est ignoré au-delà du plafond) ; Précis ne diffère d'Équilibré que par son plafond (ni LM géométrique ni hyper-renormalisation des ellipses). L'interface propose les trois modes (sauf en Photo), avec une aide par mode ; l'application de bureau double les plafonds (2, 8 et 16 Mi px), sans mesure sur WebKitGTK ; l'interface ne réduit plus elle-même qu'au-delà de 16 MP (limite du moteur). Clé de la session : mode et plafond.

Benchmark (images ≤ 1 MP : seules les méthodes diffèrent) : Équilibré et Précis identiques ; Rapide ΔE +0,001, p95 +0,017, nœuds +1,7 %. Réduction (`openvectorizer perf --caps`, scène aléatoire de 160 formes, natif, ΔE contre la scène nette) :

| Image | plafond 1 Mi px | 2 Mi px | 4 Mi px | 8 Mi px | aucun |
|---|---|---|---|---|---|
| 8,3 MP nette : ΔE, temps | 1,10, 0,7 s | 1,09, 1,1 s | 1,14, 2,2 s | 1,43, 3,7 s | 1,43, 3,6 s |
| 8,3 MP floue, bruitée, JPEG | 1,25, 0,9 s | 1,25, 1,6 s | 1,29, 3,0 s | 1,33, 5,7 s | 1,33, 6,2 s |
| 16 MP nette | 0,92, 0,7 s | 0,91, 1,2 s | 1,05, 2,3 s | 1,14, 4,3 s | 2,11, 7,2 s |
| 16 MP floue, bruitée, JPEG | 0,90, 1,1 s | 0,93, 1,7 s | 0,92, 3,1 s | 0,98, 5,8 s | 1,01, 8,2 s |

La réduction ne coûte rien en ΔE sur ces scènes ; c'est même l'inverse : à pleine résolution, la palette de 24 sources au plus et les seuils de taille relatifs (aire minimale d'une couleur au dix-millième de l'image) perdent de petites formes (P8 : c'est la palette, portée à 64 sources, §12.7). Les plafonds par défaut sont donc gardés. La mémoire n'a pas été isolée (le pic du processus, 1,9 Go, inclut le rendu de la scène synthétique en f64).

**SIMD et déterminisme (§13.6, §14.4).** Test doré `scripts/golden-wasm.sh` (lancé par `scripts/check.sh`) : cinq petites scènes (nette, bruitée, JPEG, bruit + JPEG, fond transparent) × Logo et Illustration, hachage FNV-1a du SVG ; **identiques** en natif x86-64, en WASM `simd128` et en WASM scalaire (mesuré une fois avec une compilation sans `simd128`). Le WebView de l'application de bureau (WebKitGTK) n'a pas été vérifié.

**Débruitage indexé sur le bruit (M11) : non adopté.** Benchmark selon la force et le rayon du filtre (ΔE nets / JPEG q35 / bruit, nœuds) : rayon 2 et σ_c 0,03 (défaut) 0,788 / 0,743 / 0,793 ; sans débruitage, 0,778 / 0,732 / 0,817 mais nœuds +19,8 % ; σ_c 0,045 : 0,779 / 0,736 / 0,793, nœuds −2,7 % ; rayon 3 : 0,787 / 0,738 / 0,788 pour deux fois le temps. Le bruit du benchmark (±16 codes) est absorbé par la palette : le relever ou l'indexer sur σ_n ne gagne rien, et le JPEG mal reconnu ne le déclencherait pas. Le cas « artefacts JPEG » (pétales en JPEG q50, `perf --jpeg-case`) donne 14 formes comme le PNG à toutes les forces et aux deux valeurs d'Échelle (aucune zone parasite) ; ΔE 0,42 à 0,44 contre 0,03 à 0,06 pour le PNG, **quelle que soit la force** : le critère « ≤ 1,1 × le PNG » n'est pas tenu, mais l'écart vient du décalage de couleur des aplats par la compression, pas des artefacts. Une approximation séparable du filtre bilatéral (1,6 fois plus rapide) donne ΔE +0,003, nœuds +3,4 % : non retenue. Le réglage Nettoyage garde son sens : pas de table de conversion.

**Complexité locale (§12.2 point 3, M10) : mécanisme fait, non activé.** La loi λ·(1 + log(1 + κ_loc)) ne retire pas la géométrie d'un feuillage : même λ × 10 sur la moitié texturée ne fait passer les repères suivis que de 581 à 457 (les a priori de type favorisent alors les droites). Ce qui marche : un coût en plus de 20·λ·κ_loc pour chaque primitive géométrique (droite, arc, ellipse, repère), avec κ_loc = max(0, d / max(0,047 px⁻¹, médiane) − 1), d la densité de points de bord sur une tuile de 32 px et ses voisines, et pas de forme entière (cercle, symétrie, répétition) pour les formes isolées des zones chargées. Cas « adaptation locale » (feuillage de lignes de niveau à côté du badge de « simplification progressive ») : 26 repères suivis côté feuillage contre 57 côté logo (le logo seul : 55) : **réussi**, testé. Mais sur le benchmark, la densité de bords prend aussi les logos rayés (IBM) et les petits lettrages pour de la texture : ΔE +0,035, p95 +0,075 (nœuds −7,2 %). L'interrupteur `busy` reste donc éteint ; il faut un meilleur discriminant que la densité (longueur et courbure des chaînes) : P8.

**Relance de G–J** (`eval --retrace`) : médiane 14 ms, p95 70 ms ; gravures 0,82 s (Alice) et 0,75 s (Dürer) : **cible de 300 ms toujours non tenue**, rien n'a été fait pour elle (la planification y coûte 273 ms malgré le mémo, la vérification 173 ms, les formes isolées 116 ms).

**Restent** : vitesse de G–J sur les gravures ; traits de JPEG postérisés en plusieurs teintes, points de 2 px, traits par l'opacité (cibles F′) ; analyse par point des photos ; ajustements des ellipses propres à Précis.

### 12.7 Réalisé et mesuré en P8

**Dernières mesures de l'ancien tracé.** Avant son retrait, l'ancien tracé (RDP, Schneider, congés, alignements et symétries de M1–M3, interrupteur `--experiment tracer=legacy`) a été mesuré sur le code de P7, avec et sans la réparation F′ :

| Tracé (code de P7) | ΔE moyen | p95 | nœuds | taille des SVG |
|---|---|---|---|---|
| ancien, sans F′ | 0,9274 | 2,937 | 1 443 355 | 32,12 Mo |
| ancien, avec F′ | **0,9094** | 2,833 | **1 018 148** | 24,33 Mo |
| nouveau, sans F′ | 0,8273 | — | 1 564 505 | 33,12 Mo |
| nouveau, avec F′ (P7) | **0,8061** | 2,600 | **1 128 959** | 25,12 Mo |

**Pourquoi P6b annonçait −20,4 % de nœuds et que l'ancien tracé en fait moins.** F′ agit sur la carte d'étiquettes, **avant** le tracé : il sert les deux tracés (−29,5 % de nœuds pour l'ancien, −27,9 % pour le nouveau). P6b comparait le nouveau tracé avec F′ à la référence de l'ancien tracé mesurée en P6a, sans F′ (1 448 555 nœuds). À F′ égal, le nouveau tracé a **10,9 % de nœuds de plus** et des SVG 3,3 % plus lourds, pour un ΔE meilleur de 11 %. L'excès vient à 97 % des emblèmes (+53 500 nœuds, +13,8 %), des gravures (+32 400, +12,7 %) et des photos (+21 100, +8,9 %) ; les drapeaux (−25,1 %) et les pictogrammes (−33,8 %) en ont moins, le lettrage (+17,1 %) et les signatures (+14,1 %) plus. Le ΔE est meilleur dans toutes les catégories sauf le pixel art (0,476 contre 0,473). Par image : 445 cas meilleurs, 12 dégradés de plus de 10 %. **La cible « moins de nœuds que l'ancien tracé » (P5b) n'est donc pas tenue** ; le chiffre de P6b et de P7 est corrigé dans la feuille de route.

**Retraits.** Sans changement du résultat (les 515 SVG identiques au bit près, vérifié par comparaison des fichiers) :
- l'ancien tracé : `fit_prepared`, `fit_span`, les arcs libres et l'accrochage des congés de `fit.rs`, `align.rs` (alignements), `repeat.rs` (ancien détecteur de répétitions), l'ancienne symétrie radiale de `shape.rs`, `regularize_regions` et `find_symmetry` de `planar.rs` ;
- les interrupteurs des variantes adoptées ou écartées, et leurs chemins de repli : `tracer`, `edge_points`, `finite_kappa`, `jensen`, `on_guide`, `tau_factor`, `robust`, `bridge`, `joint`, `sampson`, `sdm`, `legacy_regular`, `relations`, `even_symmetry`, `keep_regular`, `legacy_regions`. Restent `ellipses`, `repeats`, `symmetries` (que le mode Rapide éteint), `repair` (mesure de F′) et `busy` (M10, éteint) ;
- la commande `openvectorizer migrate` (mesure de la migration des éditions de l'ancien tracé au nouveau, 99,4 % en P5a : il n'y a plus d'ancien tracé à migrer) ;
- le repli « sans géométrie » (Géométrie = 0) passe par `fit::fit_plain` : Béziers et coins seuls, sans arcs ni droites forcées.

**Contours des régions.** Les contours de régions à plusieurs frontières passaient encore par l'ancienne régularisation (§11.5, écart de P6a). Ils passent maintenant par la symétrie statistique de `regular::symmetry` (interrupteur `symmetries`) : ΔE 0,8061 → **0,8044**, p95 2,600 → 2,594, nœuds 1 128 959 → 1 128 121 ; quatre cas dégradés de plus de 10 % (le pire : traits fins bruités, +0,23), neuf meilleurs (IBM flou −0,52). Le défaut des plumes de l'aigle allemand (P6a) ne revient pas.

**Constantes.** Chacune des 282 constantes du moteur (hors portage de `libm`, scènes synthétiques, tables générées et outils de mesure) porte sa nature dans son commentaire, sous la forme `\[nature]` :

| Nature | Sens | Nombre |
|---|---|---|
| `theory` | découle d'un modèle (degrés de liberté, variance d'une boîte, quantile exact) | 26 |
| `probability` | probabilité de fausse alarme ou quantile choisi | 6 |
| `perception` | seuil perceptif (ΔE_min, τ_abs, budget de couleur) | 6 |
| `calibration` | mesurée sur la vérité terrain ou le benchmark, avec la mesure citée | 14 |
| `taste` | **réglée à la main** (seuils de M1–M3, a priori, marges) | 85 |
| `budget` | borne de coût ; peut influer sur le résultat quand elle est atteinte | 49 |
| `numeric` | garde de conditionnement ou de convergence | 28 |
| `technique` | sans effet sur le résultat (tailles de tables et de tuiles, sentinelles) | 49 |
| `definition` | constante publiée (matrices d'Oklab, PCG32, Lanczos, Acklam) | 19 |

`scripts/check-constants.mjs` échoue sur une constante sans nature ; il tourne dans `scripts/check.sh` et en intégration continue. Les 85 constantes « goût » sont la dette qui reste : la moitié environ vient de l'ancien ajusteur (`fit.rs`, toujours utilisé pour les coins, les congés et le repli sans géométrie) et de la palette.

**Préréglage Photo.** Il passait par VTracer. Mesures sur les deux photos du corpus (domaine public), puis sur des images de 2 × 2 photos (natif, ΔE contre la photo) :

| Image | VTracer (préréglage Photo de P7) : ΔE / p95 / taille / temps | nouveau pipeline, réglages par défaut | nouveau, Détail 0,8, aire min. 2 |
|---|---|---|---|
| Terre (Apollo 17), 1 MP | 3,33 / 13,3 / 6,1 Mo / 2,4 s | **3,43 / 12,2 / 4,6 Mo / 1,7 s** | 2,76 / 9,5 / 11,9 Mo |
| Hokusai, 0,6 MP | 5,06 / 21,8 / 3,2 Mo / 2,1 s | **5,48 / 15,6 / 1,2 Mo / 1,4 s** | 4,67 / — / 3,6 Mo |
| Terre ×4, 3,7 MP | 3,35 / 13,3 / 24,4 Mo / 17,1 s, 450 Mo | 3,49 / 12,3 / 19,0 Mo / 6,8 s, **1,26 Go** | — |
| Hokusai ×4, 2,5 MP | 5,15 / 21,6 / 13,6 Mo / 15,3 s | 5,06 / 15,3 / 7,4 Mo / 6,0 s | — |

À taille égale, le nouveau pipeline gagne sur les deux photos (VTracer à Détail 0,3 : Terre 4,31 pour 4,1 Mo, Hokusai 5,90 pour 1,9 Mo ; à Détail 1 : 3,09 pour 8,6 Mo, 4,61 pour 6,7 Mo, contre 3,21 pour 8,8 Mo et 4,68 pour 3,2 Mo), son p95 est nettement meilleur (moins de taches de couleur fausse), et il est deux à trois fois plus rapide. Le nombre de couleurs (64), le plafond de sources, Géométrie 0, le mode Rapide et le Lissage ne changent rien de mesurable sur ces photos ; l'aire minimale et le Détail règlent le compromis fidélité / taille. **Décision : le préréglage Photo passe par le nouveau pipeline, sans réglage propre ; VTracer et sa dépendance sont retirés.** L'interface montre tous les réglages en Photo (Coins, Qualité, cache `Analysis`). WASM (node, SIMD) : Terre 1,9 s, Hokusai 1,7 s, Terre ×4 7,6 s. **Manque : la mémoire.** Terre ×4 monte à 1,26 Go natif (1,4 Go pour le processus node en WASM) : l'analyse prend 166 Mo, la topologie 357 Mo, puis la boucle d'ajustement grandit jusqu'à 1,2 Go, dont ~210 Mo pour le mémo des portées (1,0 Go sans) ; l'objectif « ≤ 300 Mo à 4 MP » (§14.5) n'est pas tenu sur les photos (il l'est sur les scènes de 2 MP : 211 Mo pour le processus). Plafond de 1 Mi px : 406 Mo, ΔE 4,33 ; 2 Mi px : 707 Mo, 3,91. Limite : deux photos seulement dans le corpus.

**Pleine résolution (16 MP, §12.6).** La perte à pleine résolution venait surtout de la palette, limitée à 24 sources : une scène de 160 formes en a davantage, et la palette fusionnait de vraies couleurs. Aucune image du benchmark n'atteint 24 sources (benchmark identique au bit près) ; le plafond passe à **64** (l'éditeur de palette suit). `perf --caps`, ΔE contre la scène nette :

| Image | 1 Mi px | 2 Mi px | 4 Mi px | 8 Mi px | aucun |
|---|---|---|---|---|---|
| 8,3 MP nette (24 → 64 sources) | 1,10 → 1,04 | 1,09 → 1,04 | 1,14 → 0,91 | 1,43 → 1,37 | 1,43 → 1,37 |
| 8,3 MP floue, bruitée, JPEG | 1,25 → 1,08 | 1,25 → 1,08 | 1,29 → 1,12 | 1,33 → 1,11 | 1,33 → 1,11 |
| 16 MP nette | 0,92 → 0,83 | 0,91 → 0,87 | 1,05 → 1,01 | 1,14 → 1,10 | 2,11 → 1,44 |
| 16 MP floue, bruitée, JPEG | 0,90 → 0,86 | 0,93 → 0,89 | 0,92 → 0,88 | 0,98 → 0,94 | 1,01 → 0,97 |

L'aire minimale relative (un dix-millième de l'image) n'y est pour rien (sans elle, même résultat). L'écart restant à 16 MP nette sans plafond (1,44 contre 0,83 à 1 Mi px) n'est **pas expliqué** ; les plafonds par défaut restent donc en place, et la pleine résolution n'est pas conseillée au-delà de 8 MP.

**Comparaison avec un outil propriétaire.** Protocole dans [`COMPARAISON.md`](COMPARAISON.md) : vingt images du domaine public du corpus, mesures du benchmark par la nouvelle commande `openvectorizer score` (n'importe quel SVG contre une image de référence, avec un compte de segments commun à tous les outils), comparaison A/B à l'aveugle. Le service n'a pas été contacté : la comparaison reste à faire par l'opérateur.

**Temps (fin de P8).** `perf`, 2 MP, meilleur de 3 : natif 585 / 999 / 722 / 1 078 ms ; WASM SIMD 724 / 1 124 / 899 / **1 200 ms** (critère ≤ 1,2 s tenu, à la limite). Relance de G–J (`eval --retrace`) : médiane 13 ms, p95 69 ms ; premier tracé : médiane 15 ms, p95 84 ms ; gravures 0,94 s (Alice) et 0,75 s (Dürer) : **cible de 300 ms non tenue**. Test doré : 15 SVG (cinq scènes × trois préréglages) identiques en natif et en WASM.

---

## 13. Validation

### 13.1 Vérité terrain synthétique

C'est le seul moyen de mesurer une précision sous-pixel [R5 §4.2]. Un générateur (tests de `crates/core`) dessine des scènes à paramètres connus :

- **Formes** : droites, polygones aux angles de 30° à 170°, coins arrondis de rayon connu, cercles, ellipses (étendues de 30° à 360°), Béziers, traits de 0,75 à 4 px, points de 2 à 8 px, texte de 8 à 24 px (police sous licence OFL, rendue dans le test), dégradés de fond et dégradés de remplissage.
- **Rendu** : anti-crénelage analytique ou sur-échantillonnage 16×16.
- **Dégradations** : flou σ_b ∈ {0 ; 0,5 ; 1 ; 2}, bruit (SNR de 10 à 40 dB), JPEG qualité {30, 50, 75, 90}, agrandissement au plus proche et bilinéaire, tailles {32, 64, 128, 512, 4096}.

Graines fixes ; images de 256² au plus pour les tests rapides ; le profil de test compile `core` en optimisé (réglé en P2 dans `Cargo.toml` : les 107 tests de `core` prennent moins d'une seconde). Rien n'est stocké dans le dépôt, à part le code.

**Calibration** : ce corpus fixe σ_sys, les tables (Devernay, c(φ), Steger, κ_c), ε et les a priori π. Le corpus de calibration et le corpus de mesure sont distincts (graines différentes). Depuis P2, `openvectorizer calibrate --write` régénère `crates/core/src/calib/tables.rs` en 30 s (graines à partir de 10 000, scènes de 160 px pour σ₀ = 1 et de 112 px pour σ₀ = 0,7) : carte du flou, biais de Devernay, résidu de courbure, σ_sys avec et sans JPEG, rapport de variance, longueur de corrélation, tables de Steger. Chaque mesure utilise les tables des mesures précédentes et l'identité pour les suivantes ; relancer l'outil sur ses propres tables redonne le même fichier.

| Étape | Mesure | Cible (net, SNR ≥ 20 dB) | Cible (JPEG q50, flou 1) |
|---|---|---|---|
| A | erreur sur σ_n | < 10 % | < 25 % |
| C | erreur RMS de position des bords | < 0,05 px | < 0,15 px |
| C | erreur sur σ_b | < 15 % ou < 0,1 px | < 25 % |
| D | segments : rappel, erreur aux extrémités | > 95 %, < 0,5 px | > 85 %, < 1 px |
| D | coins : détection, position, vif/arrondi juste, rayon | > 95 %, < 0,2 px, > 95 %, ± 10 % | > 85 %, < 0,5 px, > 85 %, ± 20 % |
| D | cercles / ellipses (arc ≥ 120°) : centre, axes, angle | < 0,1 px, < 1 %, < 1° | < 0,3 px, < 3 %, < 3° |
| D | **fausses détections** (repères significatifs par MP sur bruit pur, texture, blocs JPEG, dégradés) | ≤ 1 | ≤ 1 |
| F′ | traits fins, texte, points : composantes connexes justes, largeur | 100 %, ± 0,2 px | > 95 %, ± 0,4 px |
| G–I | primitives retrouvées avec le bon type | > 90 % | > 75 % |

**Mesures de l'étape C (P2)**, par `openvectorizer edges` : 12 scènes de 256 px par condition, chacune avec un polygone, un disque, une ellipse et un polygone à coins arrondis de couleurs tirées au hasard (distance sRGB de 0,35 à 0,9 avec le fond). L'erreur est la distance de chaque point détecté au contour exact ; les points à moins de 4 + 2,5 σ_b px d'un coin vif sont détectés mais non mesurés (un coin flouté n'est plus sur son contour). Le rapport signal/bruit est 20 log₁₀(contraste / σ du bruit) pour le bord le plus faible de la scène. Le rappel est de 100 % dans toutes les conditions.

| Condition | Erreur RMS (px) | prédite (px) | σ_b estimé (moyenne ± erreur RMS) | Faux points par MP |
|---|---|---|---|---|
| net | 0,006 | 0,008 | 0,04 ± 0,09 | 0 |
| net, 40 dB | 0,009 | 0,010 | 0,05 ± 0,09 | 0 |
| net, 30 dB | 0,023 | 0,023 | 0,06 ± 0,10 | 10 |
| net, 20 dB | **0,062** | 0,061 | 0,08 ± 0,14 | 51 |
| flou 0,5 | 0,006 | 0,009 | 0,50 ± 0,03 | 0 |
| flou 1 | 0,007 | 0,013 | 1,00 ± 0,02 | 0 |
| flou 2 | 0,022 | 0,047 | 2,01 ± 0,02 | 0 |
| flou 1, 30 dB | 0,034 | 0,031 | 1,00 ± 0,03 | 9 |
| JPEG q90 | 0,045 | 0,113 | 0,14 ± 0,18 | 4 |
| JPEG q50 | 0,121 | 0,124 | 0,56 ± 0,60 | 374 |
| JPEG q50, flou 1 | 0,119 | 0,136 | 1,15 ± 0,20 | 360 |
| JPEG q30, flou 1 | 0,182 | 0,143 | 1,19 ± 0,28 | 899 |
| JPEG q50 4:2:0 simulé, flou 1 | 0,131 | 0,143 | 1,23 ± 0,29 | 240 |

- **Position, cible nette (< 0,05 px)** : tenue jusqu'à 30 dB. À 20 dB exactement, 0,062 px : c'est le plancher du bruit (0,61/SNR pour Devernay à σ₀ = 1, un peu moins pour l'ajustement erf sur 9 colonnes), que la prédiction donne à 1 % près. La cible est tenue à partir de 22 dB environ ; en dessous, c'est la variance par point, exacte, qui compte pour les étapes G et H.
- **Position, cible JPEG q50 + flou 1 (< 0,15 px)** : 0,119 px, tenue. Les images JPEG nettes sont à 0,12 px (les échos restants pèsent sur la moyenne) ; à qualité 30, 0,18 px.
- **Flou (< 15 % ou < 0,1 px ; < 25 % en JPEG)** : 6 %, 2 % et 1 % à σ_b = 0,5 ; 1 ; 2. Sur les bords nets, 0,09 px d'erreur quadratique : sous 0,1 px, de justesse (§5.5). JPEG q50 + flou 1 : 20 %.
- **Fausses détections** (images de 512 px sans aucun bord, par MP) : bruit blanc de 2 codes, 0 ; de 10 codes, 55 points en 16 chaînes dont 1 d'au moins 8 points ; bruit agrandi ×2, 62 points ; texture (bruit de 20 codes flouté à 1,2 px), 109 points ; dégradé, 0 ; dégradé JPEG q50, 0 ; dégradé JPEG q30, 640 points en 175 chaînes, toutes de moins de 8 points. Ces taux sont ceux que fixent p_H et p_L ; la cible « ≤ 1 par MP » porte sur les repères de l'étape D, que les NFA valideront. **Un cas échoue** : du bruit de 10 codes compressé en JPEG q50 donne 10⁵ points par MP. Ses blocs 8×8 sont de vrais motifs contrastés, et le facteur d'échelle (8) ne suffit pas ; il relève des seuils locaux (P7) ou du Nettoyage. **P7** : 5 087 points par MP avec les seuils locaux (§12.6).
- **Traits fins** : §5.7.

**Mesures de l'étape D (P4)**, par `openvectorizer detect` : les mêmes 12 scènes de 256 px par condition (12 polygones, 12 cercles, 12 ellipses, 12 polygones à coins arrondis de rayon 7 à 14 px ; 113 côtés d'au moins 15 px, 113 coins vifs ou arrondis). Un segment est retrouvé s'il couvre la moitié du côté (à 3° et 1,5 px) ; l'erreur aux extrémités est mesurée au sommet (coin vif) ou au point de contact (congé), donc après le rattachement des segments aux coins. Un coin est trouvé à moins de 3 px + r/2 du sommet.

| Condition | Segments : rappel, extrémités RMS | Coins : trouvés, position, vif/arrondi juste, erreur de rayon | Cercles : centre, rayon | Ellipses : trouvées, centre, axes, angle |
|---|---|---|---|---|
| net | 100 %, 0,016 px | 100 %, 0,006 px, 100 %, 0,3 % | 0,001 px, 0,00 % | 12/12, 0,001 px, 0,00 %, 0,00° |
| net, 30 dB | 99 %, 0,54 px | 97 %, 0,024 px, 100 %, 0,8 % | 0,005 px, 0,00 % | 12/12, 0,004 px, 0,01 %, 0,02° |
| net, 20 dB | 98 %, **0,60 px** | **94 %**, 0,072 px, **94,3 %**, 2,2 % | 0,011 px (11/12) | 10/12, 0,013 px, 0,02 %, 0,05° |
| flou 1 | 100 %, 0,026 px | 100 %, 0,010 px, 100 %, 0,4 % | 0,001 px | 12/12, 0,001 px, 0,01 %, 0,00° |
| flou 2 | 99 %, 0,55 px | 98 %, 0,031 px, 100 %, 0,9 % | 0,003 px | 12/12, 0,003 px, 0,02 %, 0,01° |
| JPEG q90 | 98 %, 1,8 px | 97 %, 0,14 px, 95,5 %, 2,1 % | 0,007 px | 12/12, 0,007 px, 0,02 %, 0,03° |
| JPEG q50 | 98 %, 2,8 px | 94 %, 0,18 px, 95,3 %, 3,8 % | 0,025 px | 11/12, 0,25 px, 0,17 %, 0,09° |
| JPEG q50, flou 1 | 98 %, **2,6 px** | 93 %, 0,16 px, 96,2 %, 3,3 % | 0,082 px, 0,06 % | 11/12, 0,022 px, 0,05 %, 0,09° |
| JPEG q30, flou 1 | 97 %, 3,8 px | 94 %, 0,29 px, 96,2 %, 5,8 % | 0,12 px | 8/12, 0,054 px, 0,09 %, 0,17° |

- **Cibles nettes (SNR ≥ 20 dB)** : tenues sans bruit, avec flou, et à 30 dB (sauf les extrémités à 30 dB, 0,54 px pour 0,5). À 20 dB exactement, trois manques : extrémités 0,60 px (cible 0,5), coins trouvés 94 % et vif/arrondi 94,3 % (cible 95 %). Ce sont surtout les coins aigus de la scène de plus faible contraste (le SNR est celui du bord le plus faible) et quelques coins vifs vus arrondis (r ≈ 2 px) : le modèle du lieu est calibré sans bruit.
- **Cibles JPEG q50 + flou 1** : tout est tenu (segments 98 % > 85 %, coins 93 % > 85 %, position 0,16 < 0,5 px, vif/arrondi 96 % > 85 %, rayon 3 % < 20 %, cercles et ellipses très en dessous des seuils) **sauf les extrémités** : 2,6 px RMS pour une cible de 1 px. L'erreur vient de quelques congés de 130 à 140° jugés vifs (leur flèche, 0,6 à 0,8 px, est sous le bruit JPEG de 0,16 px × κ_c) : le segment s'arrête alors au sommet virtuel, à 3 ou 4 px du point de contact, et un petit nombre de segments à moitié trouvés pèse sur la moyenne quadratique.
- **En trop** (sur 12 scènes) : 0 en net et flou ; à 20 dB, 3 segments, 1 arc, 1 tache ; en JPEG q50 + flou 1, 10 segments, 3 coins, 7 arcs (morceaux d'arrondis ou de bords d'échos).
- **Fausses détections** (images de 512 px sans structure, repères par MP) : bruit blanc de 2 et 10 codes, bruit JPEG q50, dégradé et dégradés JPEG q50 et q30 : **0**. Bruit agrandi ×2 : 1,0 (une tache). Texture : **1,9** (des taches) : la cible ≤ 1 n'est pas tenue sur la texture. Moyenne sur les huit types : 0,36 par MP. Aucun segment, coin ou arc faux.

### 13.2 Batterie de cas « défauts signalés »

Un générateur par défaut signalé lors des tests, avec un critère réussi/échoué, exécuté à chaque phase :

| Défaut | Scène | Critère |
|---|---|---|
| Géométrie sur les dégradés | fond en dégradé, forme pleine posée dessus | 0 repère suivi sur les bandes ; contour de la forme suivi |
| Contour d'une forme remplie d'un dégradé | rectangle et cercle en dégradé sur fond uni | repères suivis sur le contour, 0 sur les bandes internes |
| Grandes lignes et cercles manqués | cercle de diamètre 60 % du côté de l'image, contraste ΔE = 0,05, + petits détails | grand cercle suivi |
| Lignes interrompues | une droite coupée par 3 formes | une seule droite partagée (écart < 0,1 px) |
| Ellipse non suivie | cercle coupé par 2 à 4 bandes | un seul cercle partagé par tous les morceaux, à 0,1 px près |
| Coutures | formes sombres adjacentes ; bleu/gris avec liseré | excès d'écart de couleur sur les frontières partagées, par rapport à l'intérieur des zones (définition du §8.3), < ΔE_min, rendu à 1× et 4× |
| Artefacts JPEG | pétales colorés en JPEG q50, à Échelle = 0 et 0,3 | aucune zone parasite (échos supprimés par le plancher perceptif, le débruitage et la fusion des zones de mélange) ; ΔE moyen ≤ 1,1 × celui obtenu sur le PNG |
| Petit détail qui casse la symétrie | forme symétrique **nette**, encoche de profondeur 0,5 τ_perc puis 2 τ_perc | symétrie retrouvée à 0,5 τ_perc ; encoche conservée à 2 τ_perc |
| Formes fines | trait de 300 × 3 px ; texte de 8 px ; filet gris de 1 px entre blanc et noir | largeur du trait à ± 0,2 px ; lettres lisibles, aucun œil bouché ; filet conservé |
| Pixel art | sprite à grille native de 4 px ; logo crénelé sans grille | sprite détecté et averti ; logo **non** classé pixel art |
| Petit élément voisin d'une grande forme | point d'un « i » à 2 px d'un grand cercle | le point est conservé à toute valeur d'Échelle |
| Simplification progressive | logo testé à Échelle = 0 ; 0,25 ; 0,5 ; 0,75 ; 1 | nombre de nœuds en baisse (corrélation de rang ≤ −0,9, §3.5) |
| Icônes sur fond transparent | icônes anti-crénelées sur alpha | aucun liseré ; bord au croisement à 50 % d'alpha, à 0,1 px |
| Adaptation locale | moitié texture, moitié logo | repères suivis par unité d'aire côté texture ≤ 50 % de ceux côté logo ; côté logo, résultat identique à celui du logo seul |

### 13.3 Benchmark de non-régression

Les 515 cas (`openvectorizer eval testdata --baseline testdata/baseline.json`) :

- ΔE moyen ≤ 0,927, p95 ≤ 2,93 (valeurs actuelles) ;
- **par image** : aucune image dégradée de plus de 10 % de ΔE ;
- suivi supplémentaire : nombre de nœuds, taille du SVG, part de la longueur des contours émise en droites, arcs ou ellipses.

Ce benchmark est surtout fait de rendus synthétiques. Il ne suffit pas pour les images réelles, d'où les points 13.4 et 13.5.

### 13.4 Corpus d'aller-retour et images réelles

- Rendus d'icônes et d'emojis sous licence libre (Noto Emoji et Material Symbols, Apache-2.0) à plusieurs résolutions, avec et sans JPEG. On compare au SVG d'origine :
  - distance de Chamfer et de Hausdorff des contours ;
  - précision et rappel des coins à 1–2 px ;
  - nombre de nœuds ;
  - part des primitives régularisées.
- Les données sont téléchargées à la demande et jamais commitées. Les jeux de recherche (YorkUrban, Prasad, Fornaciari, BIPED) sont utilisés ponctuellement, en local.
- **Comparaison avec un outil propriétaire**, en local uniquement : une vingtaine d'images libres, avec leurs résultats un outil propriétaire conservés hors du dépôt. Mesures : ΔE, nombre de nœuds, comparaison visuelle A/B. Objectif de fin de chantier (P8) : ΔE et nombre de nœuds au moins aussi bons sur 60 % des images, et aucune image nettement moins bonne à l'œil. Protocole détaillé : [`COMPARAISON.md`](COMPARAISON.md) (P8 ; exécution manuelle, pas encore faite).

### 13.5 Performance, mémoire, robustesse

- **Chronomètres par étape** dans `eval` (natif, release) et dans le worker WASM (`performance.now()`), plus une sonde mémoire (`memory.buffer.byteLength`), dès la phase P1.
- **Réduction au-delà du plafond** (§12.5) : sur cinq images de 16 MP, ΔE, nombre de nœuds, temps et mémoire selon le plafond, pour fixer les valeurs par défaut du web et du bureau.
- **Tests d'endurance** : une photo de 2 MP, une frontière de 4000 px, une image de 16 MP (chemin de plafonnement). En intégration continue, les assertions portent sur les **unités de travail** comptées, qui sont déterministes ; les temps sont mesurés et publiés, mais ne font échouer que les mesures locales en mode release.
- **Cas limites** : 1×1, 1×N, image entièrement transparente ou constante ; propagation de NaN.
- **Sorties de débogage** : un SVG des points de bord, chaînes, repères (avec ellipses de covariance) et ruptures de la programmation dynamique, pour le développement.

### 13.6 Déterminisme

Test doré : hachage du SVG sur un petit corpus, **identique au bit près** en natif et en WASM (`wasm-pack test --node`), pour les préréglages Logo et Illustration. Le préréglage Photo passe encore par la dépendance VTracer, hors de portée des règles de `core`. **P8** : VTracer retiré, le test doré couvre les trois préréglages (15 SVG).

**Réalisé en P7** : `scripts/golden-wasm.sh`, dans `scripts/check.sh`, compare les hachages du SVG de cinq petites scènes (Logo et Illustration) entre le natif et le moteur WASM compilé pour node (sans `wasm-pack`) ; identiques, en `simd128` comme sans (§12.6).

---

## 14. Implémentation Rust

### 14.1 Modules et dépendances

L'ordre des couches est num → raster → edges → topo → detect → guides → repair → trace → regular → svg, sans dépendance inverse. La topologie (postérisation) vient avant les détecteurs, car ceux-ci utilisent les jonctions topologiques ; la réparation F′ vient après les repères. Le rastériseur de couverture est dans `raster/`, et la boucle de vérification J (qui peut relancer un tracé) dans `trace/`, pour éviter qu'`svg/` ne dépende de `trace/`.

| Module (crate `core`) | Contenu |
|---|---|
| `num/` | Fonctions transcendantes propres (§14.4), erf, fonction de répartition normale inverse ; sélection déterministe (quickselect à pivot fixe) pour les médianes ; matrices de taille fixe ; valeurs propres 2×2 fermées, 3×3 symétriques (Jacobi), 3×3 non symétriques (cubique + itération inverse) ; Cholesky et LDLᵀ (bande ou non) ; Householder QR ; `lm` générique ; racines stables ; ln Γ (Lanczos) ; queue binomiale en log (récurrence sur le rapport des termes, sans jamais calculer 1 − queue) ; FFT ; union-find ; PCG32 ; tri total. Chaque solveur entre dans la phase qui l'utilise en premier, avec ses tests. |
| `raster/` | `Plane<T>`, Oklab et jacobien, filtres gaussiens et dérivées, bandes, pyramide, modèle de bruit, classification d'entrée ; **rastériseur de couverture** (droites, arcs et Béziers aplatis, couverture analytique par pixel, composition forme par forme) pour la vérification J, la mesure des coutures et les tests |
| `edges/` | tenseur généralisé, NMS, Devernay, chaînage, hystérésis, analyse par point, surface partielle, erf, Steger |
| `detect/` | segments, Förstner, jonctions, congés, arcs, cercles, ellipses, regroupement, taches, NFA |
| `guides/` | arène de repères, fusion, statuts, migration des éditions ; le type exporté reste dans `guide.rs` |
| `topo/` | postérisation, zones, frontières partagées (extrait de `planar.rs`) |
| `repair/` | réparation F′ par surcouches réversibles |
| `trace/` | association, programmation dynamique, Béziers, ajustement conjoint |
| `regular/` | relations, résolution par composantes, répétitions (reprend `shape.rs`, `repeat.rs`, `align.rs`) |
| `svg/` | émission, anti-couture, `<use>` (extrait de `planar.rs`) |
| `calib/` | tables de calibration (Devernay, c(φ), Steger, κ_c, σ_sys, coin flou) **générées** par un outil du dépôt à graine fixe, et commitées comme code Rust ; l'outil est relancé quand un localisateur change. Comme les localisateurs utilisent eux-mêmes ces tables, l'outil les fait tourner en mode « tables identité » (aucune correction) pour éviter la circularité |

### 14.2 Budget de temps

Image de 1920×1080 (2 MP), WASM sur un seul thread. Les débits scalaires de référence sont de 0,5 à 1,5 milliard d'opérations simples par seconde ; le SIMD multiplie par 2 à 4 les filtres [R5 §3.1].

| Étape | Opérations par pixel (ordre) | Total | Scalaire | SIMD |
|---|---|---|---|---|
| Oklab + jacobien + bruit | ~75 | 0,15 G | 100–300 ms | 60–150 ms |
| Gaussienne σ₀ (9 coeff. × 2 passes × 3 canaux), différences, tenseur, NMS | ~100 | 0,2 G | 130–400 ms | 50–150 ms |
| Pyramide (⅓ du précédent) + Steger et taches sur L, dont Steger au niveau 0 pour les traits fins (hessienne par différences à 3 points sur L lissé) | ~85 | 0,17 G | 110–340 ms | 50–140 ms |
| Analyse par point (5 à 30 % des pixels × ~300 op.) | — | 0,03–0,2 G | 20–400 ms | 20–300 ms |
| Chaînage, détecteurs D | par point | ~0,05 G | 30–100 ms | 30–100 ms |
| Postérisation (existante) | mesurée | — | 80–200 ms | 80–200 ms |
| Association, G–J (détail ci-dessous) | par point de frontière | ~0,3 G | 200–600 ms | 200–600 ms |
| **Total** (hors Nettoyage) | | | **≈ 0,7–2,3 s** | **≈ 0,6–1,6 s** |

Détail de G–J pour une image de 2 MP à N ≈ 10⁵ points de frontière (cas photo ; un logo en a 10 à 20 fois moins), soit N_c ≈ 10⁴ nœuds :

| Poste | Calcul | Total |
|---|---|---|
| Programmation dynamique, tri rapide | 10⁴ nœuds × 8 portées × (droite, cercle, repère, Bézier linéaire ≈ 1000 op.) | ~0,08 G |
| Programmation dynamique, coût exact à zone morte | 10⁴ nœuds × 8 portées × 2 modèles × ~64 points × ~10 op. | ~0,1 G |
| Ellipses | seulement sur les portées qui tournent ≥ 120° ou portent un repère | < 0,01 G |
| Schneider + SDM sur les portées retenues | 10⁵ points × 4 itérations × ~50 op. | ~0,02 G |
| Ajustement conjoint | 10⁵ points × largeur de bande² (≈ 36) × 10 itérations | ~0,04 G |
| Association et vérification J | bandes de pixels autour des frontières | ~0,05 G |

**Objectifs** (mode Équilibré, 2 MP, hors Nettoyage) : ≤ 1,2 s en SIMD et ≤ 2,5 s en scalaire. Pour relancer G–J après un déplacement de curseur (§14.6) : ≤ 300 ms sur le corpus Logo et Illustration, dont les frontières sont 10 à 20 fois plus courtes que celles d'une photo. Le débruitage bilatéral actuel (jusqu'à 7×7 avec exponentielles, de l'ordre de 500 opérations par pixel) coûte à lui seul environ 1 G opérations quand il est actif. Il faudra l'optimiser (approximation séparable, table d'exponentielles), ou ne l'activer par défaut que si le bruit mesuré le justifie. Ces chiffres sont des estimations, remplacées par des mesures dès la phase P1.

**Mesuré en P2** (natif, un thread, scène de 1920×1080 à 60 formes, meilleur de trois passes) :

| Étape | Image nette | Floue 0,7 px + bruit 3 % | JPEG q60 |
|---|---|---|---|
| A–B : classification, Oklab, bruit, lissage, pyramide | 291 ms (dont bruit 209) | 236 ms | 277 ms |
| C : tenseur et NMS | 23 ms | 54 ms | 24 ms |
| C : chaînage et hystérésis | 2 ms | 6 ms | 7 ms |
| C : analyse par point (14 600 points) | 39 ms | 79 ms | 65 ms |
| C : traits fins | 24 ms | 84 ms | 46 ms |
| **C au total** | **88 ms** | **223 ms** | **142 ms** |

L'analyse par point coûte 3 à 5 µs par point (environ 400 lectures de pixels, plus l'ajustement erf quand il est choisi) : c'est dix fois l'estimation de 300 opérations, et le premier poste à optimiser en P7 pour les photos (10⁵ points et plus). L'estimation du bruit (P1) est le poste le plus lourd de l'ensemble.

**Mesuré en P4** (même scène de 2 MP, meilleur de trois passes ; la machine de mesure est bruitée, ±20 %) : étape D 75 ms sur l'image nette (orientations 5, coniques entières 17, segments 1, coins 2, arcs et regroupement 17, taches 33), 48 ms en JPEG q60 ; La vectorisation complète de cette scène prend 665 ms, dont 75 ms pour l'étape D et les jonctions (+12 %). Sur le benchmark de 515 cas, l'étape D (avec les jonctions) prend 1,6 s sur les 11,7 s des rendus nets (14 %). Sur les dessins à hachures (10⁵ à 2·10⁵ points de bord à 0,75 MP), 100 à 300 ms : le regroupement d'arcs y domine. Mémoire : 22 octets par point de bord (poids, orientation, marques, grille) et, pour les taches, deux plans f32 par échelle du niveau 0 (laplacien et plan lissé), soit environ 40 Mo transitoires à 2 MP, libérés avant la postérisation ; pic du processus 148 Mo sur la mesure ci-dessus.

**Mesuré en P7** : 577 ms en natif et **717 ms en WASM SIMD** pour la scène nette, 1,1 à 1,2 s en WASM SIMD pour les scènes bruitées ou JPEG ; détail et optimisations au §12.6.

### 14.3 Bornes explicites

Chaque étape par paires ou par programmation dynamique a un plafond. Au-delà, elle se dégrade proprement et le compte.

| Étape | Borne |
|---|---|
| Programmation dynamique de segmentation | nœuds = ruptures candidates (≥ 1 tous les 16 points) ; ≤ 8 intervalles par portée ; fenêtre W = 200–400 points ; ≤ 2 départs |
| Chaînage | tri par paquets, linéaire |
| Fusion de segments, regroupement d'arcs, fusion multi-échelle | grille spatiale + cases d'angle ; ≤ 16 partenaires par élément ; ≤ 10⁶ tests au total |
| Association | programmation dynamique en bande |
| Relations | ≤ 16 partenaires par primitive ; résolution par composante ≤ 200 inconnues |
| Symétries et répétitions entre zones | seaux de tailles et de signatures ; ≤ 10⁵ paires vérifiées |
| Travail par frontière | budget en évaluations de coût ; repli sur Béziers seuls (§10.1) |
| Ajustement conjoint partagé | composante ≤ 50 frontières et 200 paramètres partagés, sinon alternance (§10.5) |

### 14.4 Déterminisme

- **Fonctions transcendantes** (exp, ln, ln1p, atan2, sin, cos, cbrt, pow, hypot, ln Γ) : `num/` fournit ses propres versions en pur Rust. Elles sont portées des sources de la caisse `libm` (MIT, dérivée de musl et FreeBSD) et citées dans `THIRD_PARTY.md`. Les versions de `std` et `mul_add` sont interdites dans `core` par la règle clippy `disallowed-methods`, active dès la phase P0. Sinon, une différence d'un bit entre la bibliothèque mathématique native et celle du WASM ferait basculer des décisions discrètes : seuils, NFA, minimum de la programmation dynamique, ordre glouton.
- **SIMD** : les filtres sont écrits en boucles élément par élément (« axpy décalés », §18.1, R3). Rust ne réassocie pas les flottants et ne les contracte jamais en FMA, donc le compilateur peut vectoriser ces boucles sans changer un seul bit : il n'y a qu'un chemin de code, et l'activation de `simd128` ne change pas le résultat. Les intrinsèques explicites ne sont utilisées qu'en dernier recours, avec un test d'égalité au bit près contre la boucle simple. Pas de relaxed-SIMD.
- **Ordre** : chaque étape gloutonne ou triée utilise `total_cmp` + un indice pour départager. Les NaN sont exclus avant tout tri (assertion de débogage). Pas de `HashMap` de `std` dans `core` : tableaux triés, `BTreeMap` ou hachage fixe.
- **Bandes et tuiles** : sans effet sur le résultat. Le chaînage et l'hystérésis se font sur la liste globale.
- **Aléa** (k-means, RANSAC éventuel) : PCG32 à graine dérivée de l'image et des réglages.

### 14.5 Mémoire

Plan f32 de 2 MP = 8 Mo. La mémoire WASM ne rétrécit jamais : le pic est permanent pour l'onglet.

| Poste | Taille à 2 MP |
|---|---|
| Image source + Oklab (3 plans) + Oklab lissé à σ₀ (3 plans, §5.1) | ~58 Mo |
| Bande de calcul σ₀ (128 lignes, ~10 plans) | ~10 Mo |
| Pyramide (3 canaux, ⅓) | ~8 Mo |
| Points de bord (~50 o × 0,1–0,6 M) | 5–30 Mo |
| Postérisation (étiquettes, composantes, copie débruitée) | ~40 Mo |
| G–J (points de frontière, sommes préfixes, matrices à bande, copie de topologie) | 30–40 Mo |
| **Objectif de pic** | **≤ 200 Mo à 2 MP, ≤ 300 Mo à 4 MP, ≤ 500 Mo à 8 MP (Précis)** |

Ces chiffres sont mesurés dès la phase P2 (§13.5). Les plafonds de résolution par mode (§12.5) bornent le cas des très grandes images.

**Mesuré en P2** à 2 MP : source 8 Mo ; Oklab et Oklab lissé 50 Mo ; pyramide 8 Mo ; transitoire de l'étape C 27 à 30 Mo, dont 25 Mo pour les trois plans stabilisés de la détection (M1), libérés avant l'analyse par point ; résultat 1,1 Mo pour 14 600 points (74 octets par point). Soit environ 95 Mo au pic pour les étapes A à C, dans le budget.

### 14.6 Cache des étapes

Le module WASM expose un objet `Analysis` qui conserve les étapes A à F″. Sa **clé** est explicite : empreinte de l'image, Nettoyage, Détail, palette (nombre de couleurs et éditions), empilement et mode de qualité. Tout ce qui dépend d'autres réglages est hors du cache :
- les fusions de petites zones (§3.5), qui dépendent d'Échelle, se font dans G–J sur une copie de la topologie ;
- la réparation F′ est acceptée par un critère indépendant des curseurs (§8.2) et stockée en surcouches par repère. Désactiver ou forcer un repère n'applique ou ne retire que sa surcouche.

Un changement de Géométrie, Échelle ou Lissage, ou une édition de coin ou de repère, ne relance que G–J. Sans ce cache, l'interaction serait plus lente qu'aujourd'hui. Le cache est conçu dès la phase P5a, pour que P6 ne le casse pas. Le worker libère explicitement l'objet `Analysis` précédent (`free()`) quand l'image change, puisque la mémoire WASM ne se rend pas.

**Réalisé en P5a.** `core::Session` garde les étapes A à F″ (image, analyse, bords, arène de repères avec les jonctions, image nettoyée, palette et carte d'étiquettes) ; `Session::trace` exécute G à J ; `vectorize` est la composition des deux (test : même SVG au bit près qu'un nouveau calcul après un changement de Géométrie, Échelle ou Lissage). Clé : Nettoyage, Détail, aire minimale, nombre de couleurs et édition de palette (ceux que lit la palette) ; l'empilement et le comblement des coutures ne touchent que l'émission, hors clé. Le module WASM expose la classe `Analysis` (`new`, `reusable`, `vectorize`) ; le worker garde la dernière, la réutilise pour la même image (identifiant par `ImageData`) et une clé égale, et appelle `free()` sur l'ancienne avant d'en créer une autre. Le préréglage Photo reste sans cache (P8 : il a le cache comme les autres, §12.7). L'association (index des points de bord) est refaite à chaque tracé : quelques millisecondes.

**Réalisé en P5b.** Le mémo des coûts de portée (R7, §10.7) est rangé dans `Session` (deux générations, empreinte de chaque portée) ; un second tracé après un changement de Géométrie donne le même SVG au bit près qu'un calcul neuf (`eval --retrace`).

**Réalisé en P6a.** `Session` garde aussi la topologie (`planar::Topology` : composantes, cycles, frontières avec leurs points, variances, points de bord appariés et statuts) : la construction des cycles et l'association ne sont plus refaites par G–J. Quand le journal des arêtes est demandé (tests, `detect`), la topologie est reconstruite pour ce tracé seulement. Coût : la mémoire des frontières reste allouée tant que la session vit.

### 14.7 Robustesse numérique

- Normalisation de Hartley avant toute conique ; dénormalisation après.
- Valeurs propres 2×2 : forme fermée avec le vecteur propre stable (choisir le couple de plus grande norme), sans division quand Sxx ≈ Syy et Sxy ≈ 0.
- Racines de polynômes sous forme stable, q = −½(b + signe(b)√Δ).
- Garde sur chaque division par un dénominateur pouvant s'annuler (Devernay, Schneider, Halíř–Flusser), avec un repli documenté.
- Tests des solveurs : reconstruction A = VΛVᵀ, ‖VᵀV − I‖ < 10⁻¹², matrices aléatoires à graine fixe.

---

## 15. Licences et sources

Règle : on lit et on peut traduire le code **permissif**, en citant la source dans `THIRD_PARTY.md` et en tête du fichier. Pour le **copyleft** et le code sans licence, on implémente uniquement depuis l'article, sans avoir le code ouvert, et on cite l'article en commentaire [R5 §2].

| Module | Sources lisibles (permissives) | Article seulement |
|---|---|---|
| Fonctions mathématiques | `libm` (MIT, dérivé de musl) | — |
| Filtres, pyramide | imageproc (MIT), OpenCV (Apache-2.0), VLFeat (BSD-2) | Young–van Vliet |
| Bords sous-pixel | Canny d'OpenCV et d'imageproc ; surface partielle : `subpixel-edges` (MIT) | Devernay 1995, IPOL 2017 (code AGPL) |
| Traits fins | hessienne de scikit-image (BSD-3) | Steger 1998 (code ImageJ GPL-2) |
| Segments | `lsd.cpp` d'OpenCV (réécriture permissive), ED_Lib/EDLines (MIT), ELSED (Apache-2.0) | LSD IPOL (code AGPL) |
| Coins | Förstner de scikit-image (BSD-3), cornerSubPix d'OpenCV | Förstner & Gülch 1987 |
| Ellipses | EDCircles (MIT), fitEllipseDirect d'OpenCV, EllipseModel de scikit-image | ELSDc (AGPL), AAMED (GPL-2), Fornaciari (sans licence), Kanatani (conditions non précisées) |
| Taches | blob_log/doh de scikit-image, `mser.c` de VLFeat | — |
| Tracé, postérisation | VTracer et visioncortex (MIT), ImageTracer.js (Unlicense) | Potrace 2003 (GPL) |
| Béziers, arcs | curve-fit-nd (BSD-3), kurbo (MIT/Apache), lyon_geom (MIT/Apache), FitCurves.c (Graphics Gems) | — |
| Régularisation | — | GlobFit 2011 (sans licence), Hoshyari 2018, régularisation CGAL (GPL-3) |

**Pièges relevés** [R5 §1–2] :
- `pytlsd` : dépôt sous MIT, mais il inclut `lsd.cpp` sous AGPL ;
- `h3ct0r/fast_ellipse_detector` : étiquette MIT sur du code sans licence ;
- `ridge-detector` : sous MIT, mais dérivé de code GPL-2.

On lit donc toujours les en-têtes de fichier. Aucun brevet actif n'est connu sur les méthodes retenues. Celui de Microsoft sur Kopf-Lischinski (pixel art) est à vérifier avant un mode pixel art.

---

## 16. Plan de construction

Les pistes du §18 sont rattachées à leur phase. Chaque phase se termine par :
- ses tests synthétiques (§13.1) et la batterie de défauts (§13.2), même partielle ;
- le benchmark de non-régression ;
- les chronomètres et la sonde mémoire ;
- `scripts/check.sh` vert.

Les phases P3 et suivantes améliorent le pipeline existant pièce par pièce, au lieu de construire un second pipeline complet à côté.

| Phase | Contenu | Critère de sortie |
|---|---|---|
| P0 | `Plane`, conversions, fonctions transcendantes + règle clippy, PCG32, tri total, générateur de scènes, réglages de compilation et règles de largeur (R10), filtre bilatéral par tables (R8) ; nouvelle référence `baseline.json` enregistrée après le passage aux fonctions transcendantes propres (les derniers bits changent) | tests unitaires ; règle clippy active |
| P1 | Oklab et jacobien, modèle de bruit, classification d'entrée, gaussiennes par bandes, pyramide, chronomètres | σ_n à 10 % ; filtres conformes à la référence analytique ; temps mesurés |
| P2 | Bords sous-pixel, chaînage, analyse par point, variance, Steger ; calibration de σ_sys ; sorties de débogage | cibles C ; mémoire mesurée |
| P3 | Association et statut bord réel / bord de postérisation, **branchés dans le pipeline actuel** à la place de `edges.rs` (SOFT_EDGE) ; rastériseur de couverture et mesure des coutures | cas « dégradés » de la batterie : aucune géométrie de l'ancien ajusteur sur les bandes ; aucune régression ΔE |
| P4 | Segments, coins, congés, arcs, cercles, ellipses, taches ; arène de repères ; tous affichés comme Candidats | cibles D, dont les fausses détections |
| P5a | Critère §3 (zone morte comprise), programmation dynamique (droites, arcs, « sur repère », Béziers linéaires puis Schneider), statuts Suivi/Candidat dans l'interface, migration des éditions, conception du cache `Analysis` | cas « lignes interrompues », « ellipse non suivie » et « petit détail » (encoche à 0,5 τ_perc sur forme nette) ; ΔE ≤ référence ; migration ≥ 95 % |
| P5b | Ellipses dans la programmation dynamique, SDM, ajustement conjoint G1 (Schur, composantes partagées), pontage | cibles G ; relance G–J ≤ 300 ms |
| P6a | Régularisation globale, répétitions `<use>` | cibles I ; cas « symétrie » et « simplification progressive » ; taille du SVG en baisse |
| P6b | Réparation de topologie F′ (surcouches), fusion des petites zones | cibles F′ ; cas « petit élément voisin » |
| P7 | Seuils locaux, réglage Qualité/temps, SIMD, optimisation du débruitage | 2 MP ≤ 1,2 s en SIMD (Équilibré) |
| P8 | Retrait de l'ancien code et des constantes remplacées ; évaluation sur photos (préréglage Photo) ; comparaison avec un outil propriétaire | aucune constante non étiquetée ; décision sur le préréglage Photo |

---

## 17. Risques et questions ouvertes

1. **Modèle de fond des NFA sur des images plates** : sur des aplats, de la postérisation ou des blocs JPEG, les orientations ne sont pas indépendantes et uniformes. Des alignements de blocs peuvent paraître significatifs. Parades : calibration de ε sur ces images, distribution empirique, plancher perceptif. Cible : ≤ 1 fausse détection par MP (§13.1).
2. **Espace de localisation** (§5.5, point 4) : confirmé en P2 pour les bords mélangés en sRGB gamma (0,006 px contre 0,042 px en Oklab). Reste ouvert pour le flou optique en lumière linéaire (0,09 px dans les deux espaces).
3. **Formule de variance** (§5.6) : mesurée en P2. Elle sous-estime la variance de Devernay d'un facteur 1,63 ; le facteur est tabulé, et la prédiction corrigée suit alors la mesure à 1 % près à 30 et 20 dB. En JPEG, elle ne décrit pas l'erreur : un σ_sys propre au JPEG la remplace.
4. **Analyse par profil 1D** (§5.1) : mesurée en P2 sur des disques de 4 à 35 px de rayon. La lecture le long de l'axe ajoute un terme κ s² tan²φ, modélisé et soustrait ; le résidu tabulé est de 0,16 κ px² pour Devernay (0,016 px sur un disque de 10 px de rayon).
5. **Loi de complexité locale** (§12.2) : sans référence, à calibrer.
6. **Coût sur les photos** : bornes de §14.3 et repli Béziers ; le préréglage Photo n'est basculé qu'après mesure (P8). **P8** : basculé ; temps et taille meilleurs que VTracer, mais la mémoire dépasse l'objectif (1,26 Go à 3,7 MP, §12.7).
7. **Réparation de topologie** (§8.2) : la plus nouvelle des étapes, sans référence directe dans la littérature. Le critère d'acceptation par ΔE est simple ; ses effets de bord sur les frontières voisines sont à surveiller.
8. **Coutures** : la stratégie actuelle (traits de comblement) reste nécessaire. Sa mesure (§13.2) dira si le mode empilé doit devenir le défaut.
9. **Dégradés** : le statut « bord de postérisation » empêche les fausses géométries ; le rendu des dégradés en SVG reste une étape distincte.
10. **Réduction au-delà du plafond** (§12.5) : décision prise, tout le pipeline tourne sur l'image réduite. Reste à fixer les plafonds par plateforme (web et bureau) à l'aide du test du §13.5.
11. **Coin vif flou** (§6.3) : le modèle du lieu observé d'un coin flou est tabulé par simulation ; sa validité sur des flous non gaussiens (JPEG, mise à l'échelle) reste à mesurer.
12. **Zone morte** (§3.5) : elle rend gratuits les écarts sous τ_perc. Le budget de couleur par forme et la protection des repères significatifs limitent les abus ; leur réglage par défaut se calibre sur le corpus.

---

## 18. Pistes de la relecture finale

La relecture finale (agent Fable) a proposé 22 pistes, détaillées dans [`docs/recherche/06-pistes-amelioration.md`](recherche/06-pistes-amelioration.md). Elles se répartissent en deux groupes.

### 18.1 Optimisations adoptées

Elles ne changent pas la méthode. Certaines changent les derniers bits d'un calcul (ordre des opérations, table au lieu d'une fonction) : elles sont alors adoptées **comme définition** du calcul, et le résultat reste identique entre natif et WASM.

| Piste | Contenu | Remplace ou précise | Phase |
|---|---|---|---|
| R1 | NMS sans angle ni seconde racine : axe dominant ⇔ g11 ≥ g22 ; comparaison sur λ+ ; rejet précoce si g11 + g22 < L ; normale calculée aux seuls maxima | §5.3 | P2 |
| R2 | Carte d'activité par tuiles 8×8 (min et max par canal sur les octets source) : une tuile dont la borne λ+ ≤ 2 Σ_c (étendue_c · ‖k′‖₁ · ‖k‖₁)² est sous L est sautée ; le saut est exact. **P2** : réalisé pour les tuiles d'étendue nulle (§5.3) | §5.1 | P2 |
| R3 | Filtres séparables en boucles élément par élément (« axpy décalés »), tampon circulaire de 2r + 1 lignes ; forme symétrique k_j·(x₋ⱼ + x₊ⱼ) | §5.1, §14.4, §14.5 (la bande de 10 Mo devient quelques lignes) | P1 |
| R4 | Pyramide : flou et moyenne 2×2 en une seule passe au pas de 2 | §2, §5.1 | P1 |
| R6 | Moments par bloc entre deux nœuds, centrés sur leur barycentre, accumulés par translation : plus aucune différence de grandes sommes | §10.1 (remplace les sommes préfixes par blocs) | P5a (fait, §10.6) |
| R7 | Mémo des coûts de portée par frontière, conservé entre deux relances de G–J ; les résidus ne dépendent ni de Géométrie ni de Lissage ; invalidation par frontière « sale » | §14.6 | P5b (fait, §10.7 : par empreinte de portée plutôt que par frontière « sale ») |
| R8 | Filtre bilatéral existant : poids par table, intérieur sans test de bornes, tuiles plates sautées, encodage sRGB par table de seuils sans `powf` | §14.2 | P0 |
| R9 | Tableaux plats (CSR) au lieu de `Vec<Vec<_>>`, points de bord permutés dans l'ordre des chaînes, tampons `Scratch` réutilisés, comptage avant allocation, solveurs à taille fixe, index de lignes pour le chaînage | §14.1 | au fil des phases |
| R10 | Compilation WASM `+simd128`, `+bulk-memory`, `+nontrapping-fptoint`, `+sign-ext` ; `u32`/`u64` explicites partout où la largeur de `usize` compte ; jamais de tri sur une clé non unique ; cibles natives x86-64 et AArch64 seulement | §14.4 | P0 |
| R11 | Cercle de Pratt/Taubin par Newton sur le polynôme caractéristique (Chernov) ; seuils χ² et quantiles normaux mis en table une fois | §10.1, §5.4 | P5a (fait, §10.6), P2 |

### 18.2 Alternatives de méthode, à trancher par la mesure

Chacune est comparée à la méthode du document, dans la phase indiquée, sur la vérité terrain du §13.1 et la batterie du §13.2. Elle est adoptée si elle atteint au moins les mêmes cibles pour un coût moindre, ou de meilleures cibles pour un coût comparable ; sinon la méthode du document reste en place. Le résultat de chaque comparaison est noté ici.

| Piste | Alternative | Méthode actuelle | Test de décision | Phase |
|---|---|---|---|---|
| M1 | Détection dans un espace à variance stabilisée : S_c(v) = Σ_{u<v} 1/σ_c(u), table de 256 valeurs par canal ; bruit estimé en entiers. Le tenseur blanchi se réduit au premier ordre à ∇Iᵀ D⁻¹ ∇I, sans Oklab ni jacobien | Oklab + jacobien + blanchiment par pixel (§4.3, §5.2) | cibles C et fausses détections ; temps et mémoire. **P1** : la moitié « bruit estimé sur les valeurs codées, courbe libre par classe » est adoptée (§4.3) ; l'espace de détection reste à trancher en P2 | P1–P2 |
| M2 | Facteur d'échelle des seuils mesuré sur la statistique seuillée trace(G), par niveau de pyramide, à partir de deux quantiles bas, avec contrôle de concordance | seuils déduits du bruit blanc (§5.4) | fausses détections par MP sur JPEG, agrandissements, bruit corrélé | P1–P2 |
| M3 | Loi fermée de la plus grande valeur propre, P(λ+/σ_g² > x) = x e^{−x/2} + e^{−x} pour C = 3 (formule dérivée par l'agent) | table simulée (§5.4) | test de Monte-Carlo de la formule ; à refaire pour C = 2 et 4 | P2 |
| M4 | Devernay sur ln λ+, exact pour une marche gaussienne, qui donne aussi le flou par point à une seule échelle | parabole sur λ+ et table de biais ; flou à deux échelles (§5.3, §5.5) | erreur de position et de σ_b ; repli à faible SNR | P2 |
| R5 | Profils lus le long de l'axe dominant, sans interpolation | profils interpolés le long de la normale (§5.1) | erreur sur les petits cercles ; coût par point | P2 |
| M5 | κ_c(n) exact sur une portée finie, 1 + 2 Σ (1 − k/n) ρ_k | valeur asymptotique (§3.2) | cas « formes fines » et « petit détail » | P5a |
| M6 | Bornes de Jensen W·max(0, √(J/W) − τ)² ≤ J_zone morte ≤ J_mco, pour une programmation dynamique exacte | tri à variance gonflée + deux meilleurs modèles (§10.1) ; bornes dérivées par l'agent | nombre d'évaluations exactes et résultat, à Échelle faible et forte | P5a |
| M7 | Terme d'Occam unique (évidence de Laplace) pour modèles libres et « sur repère » | λ·c(m) et min(λc, ln det …) (§3.3, §10.2) | batterie complète ; recalibration de Géométrie | P5b |
| M9 | Distance de Sampson partout, Eberly en vérification et pour les ellipses très aplaties | Eberly dans le raffinement (§6.4) | précision sur ellipses ; coût | P5b |
| M8 | A priori de type tirés de la fréquence des primitives dans le corpus d'aller-retour | valeurs de goût (§3.3) | représentativité du corpus pour les logos | P6a–P8 |
| M10 | Coûts N_c et n_type calculés localement, avant toute loi de complexité locale | λ_local = λ(1 + log(1 + κ_loc)) (§12.2) | cas « adaptation locale » | P7 |
| M11 | Force du débruitage indexée sur le bruit mesuré, automatique en JPEG | constantes du filtre bilatéral actuel | cas « artefacts JPEG » ; table de conversion du réglage | P7 |

**Résultats de la phase P2** (`openvectorizer edges --compare` : 12 scènes de 256 px par condition, tables recalibrées pour chaque variante quand elles en dépendent ; temps de l'étape C seule sur une scène de 1 MP, image nette puis bruitée à 20 dB). Erreurs RMS de position en px.

| Piste | Décision | Mesures |
|---|---|---|
| M1 | **Adoptée** : détection sur les canaux codés à variance stabilisée | Contre Oklab blanchi par pixel : net 0,0057 / 0,0049 ; 30 dB 0,023 / 0,027 ; 20 dB 0,062 / 0,063 ; JPEG q50 + flou 1 : 0,119 / 0,138 ; 4:2:0 simulé : 0,131 / 0,167 ; faux points à 20 dB : 51 / 1 300 par MP ; temps : 26 / 26 ms (net), 85 / 112 ms (20 dB). Mêmes cibles ou mieux, moins cher sous le bruit, et plus de jacobien par pixel. Coût : 25 Mo de plans transitoires à 2 MP |
| M2 | **Adoptée sous une autre forme** : médiane de la plus petite valeur propre λ−, de loi exponentielle exacte pour C = 3 (§5.4) | Faux points sur les images sans bord : 12 700 par MP avec, 82 800 sans ; précision inchangée sur les scènes. La forme proposée (deux quantiles bas de trace(G)) est écartée : sur un logo propre, les pixels non nuls sont les pieds des bords |
| M3 | **Adoptée** : loi fermée pour C = 3 (et C = 1), borne par la trace pour C = 4 | Formule confirmée par simulation (4·10⁵ tirages, écarts sous 4 écarts-types à x = 2 ; 6 ; 12 ; 18). Les seuils valent alors les probabilités annoncées : 30 % de faux points de plus que la borne (12 700 contre 9 800 par MP), précision identique |
| M4, position | **Écartée** : parabole sur E conservée | Parabole sur ln : net 0,0067 contre 0,0057 ; identique ailleurs. La parabole sur E est exacte sur une marche nette alignée (§5.3), celle sur ln ne l'est que pour un profil gaussien |
| M4, flou | **Écartée** : flou à deux échelles conservé | Courbure de ln à une échelle : bord net 0,06 ± 0,10 px contre 0,04 ± 0,09 ; égal à 0,5, 1 et 2 px ; meilleur en JPEG 4:2:0 (1,15 ± 0,23 contre 1,23 ± 0,29). Aucun gain de temps mesurable (25,8 contre 25,7 ms) : pas de raison de changer |
| R5 | **Adoptée** : fenêtres le long de l'axe dominant | Contre la normale interpolée : net 0,0057 / 0,0084 ; σ_b d'un bord net 0,04 ± 0,09 / 0,10 ± 0,14 ; 20 dB 0,062 / 0,057 (l'interpolation lisse le bruit) ; temps 26 / 39 ms. Sur les petits cercles, le terme κ s² tan²φ est corrigé (§5.5) |
| Espace de localisation (§5.5) | sRGB gamma confirmé | Oklab : net 0,042 ; flou 1 : 0,142 ; temps 76 ms |
| JPEG sur L seul (§5.5) | **Écartée** : trois canaux | L seul : 0,150 contre 0,119 (JPEG q50 + flou 1) ; 0,159 contre 0,131 (4:2:0 simulé) |
| R2 | Adoptée (forme exacte simple) | 26 ms contre 30 ms sans saut de tuiles, résultat identique au bit près |
| Choix du localisateur (§5.5) | Par variance prédite | Devernay seul : 20 dB 0,072 ; flou 1 à 30 dB 0,056 ; JPEG 0,216. Surface partielle seule : net 0,004 ; 30 dB 0,066. Erf seul : net 0,019. Le choix par variance prend le meilleur partout (0,0057 ; 0,023 ; 0,062 ; 0,034 ; 0,119) |

**Résultats de la phase P5a** (benchmark de 515 cas, tracé segmenté ; détail au §10.6).

| Piste | Décision | Mesures |
|---|---|---|
| M5 | **Adoptée** | ΔE 0,8684 avec κ_c fini, 0,8694 avec la valeur asymptotique ; cas « petit détail » inchangé |
| M6 | **Adoptée** : programmation dynamique exacte | Même ΔE (0,8684) que le tri à variance gonflée du §10.1, pour 4,34 M évaluations exactes du coût à zone morte au lieu de 14,28 M |
| R6, R11 | Adoptées | Tests de précision (moments à 3 000 px de l'origine, Pratt contre résidu géométrique) |
| R7 | Reportée en P5b | Le cache `Session` (§14.6) est en place ; le mémo des portées demande un identifiant stable des frontières |

**Résultats de la phase P5b** (benchmark de 515 cas ; détail au §10.7).

| Piste | Décision | Mesures |
|---|---|---|
| M9 | **Adoptée** pour les ellipses libres de la segmentation (Eberly gardé pour les ellipses aplaties, b < 0,2 a, et pour le dessin) | ΔE 0,8584 dans les deux cas, nœuds à 0,003 % près ; étape de tracé 21 s au lieu de 25 s |
| M7 | Non traitée | Le terme d'Occam des repères reste celui de P5a ; à reprendre avec la régularisation (P6a) |
| R7 | Faite | Mémo dans `Session` ; relance de G–J après un changement de Géométrie : médiane 21 → 18 ms, p95 106 → 103 ms ; identité au bit près vérifiée sur 513 cas |

**Résultats de la phase P6a** (détail au §11.5).

| Piste | Décision | Mesures |
|---|---|---|
| M7 | Non traitée | Le terme d'Occam des repères reste celui de P5a ; les relations utilisent λ·q du §11.2 |
| M8 | Non traitée | Le corpus d'aller-retour (§13.4) n'est pas en place : rien à mesurer ; les a priori restent ceux du §3.3 |


**Résultats de la phase P7** (détail au §12.6).

| Piste | Décision | Mesures |
|---|---|---|
| M10 | **Mécanisme fait, non activé** (`--experiment busy`) | La loi λ_local ne retire pas la géométrie d'un feuillage (λ × 10 : 581 → 457 repères suivis). Un coût de 20·λ·κ_loc par primitive géométrique et pas de forme entière dans les zones chargées réussissent le cas « adaptation locale » (26 contre 57), mais coûtent ΔE +0,035 sur le benchmark (logos rayés et petits lettrages pris pour de la texture) |
| M11 | **Non adoptée** | Force et rayon du filtre : ±0,01 de ΔE par variante, compromis ΔE / nœuds sans gain ; bruit du benchmark absorbé par la palette ; cas « artefacts JPEG » : aucune zone parasite, ΔE identique à toutes les forces (0,42 contre 0,04 pour le PNG, décalage de couleur des aplats) |
| R10 (mesure) | Confirmée | Mêmes SVG en natif, WASM `simd128` et WASM scalaire ; le SIMD gagne 15 % |

**Résultats de la phase P8** (détail au §12.7). Aucune piste nouvelle : P8 retire ce que les pistes adoptées ont remplacé.

| Piste | Décision | Mesures |
|---|---|---|
| M5, M6, M9 | Variantes de repli retirées (`finite_kappa`, `jensen`, `sampson`) | SVG identiques au bit près sur les 515 cas |
| M7, M8 | Non traitées | Pas de corpus d'aller-retour (§13.4) ; les a priori restent « goût » |
| M10 | Mécanisme gardé, éteint (`busy`) | Non repris en P8 : il faut un discriminant de texture meilleur que la densité de bords |
---

## 19. Bilan du chantier (fin de P8)

Le moteur est maintenant entièrement celui de ce document, pour les trois préréglages ; l'ancien tracé et VTracer sont retirés. Chiffres finaux, contre les cibles fixées au départ (§13, §14, §16).

| Objectif | Cible | Résultat final | |
|---|---|---|---|
| Fidélité du benchmark (515 cas) | ΔE ≤ 0,927 (ancien moteur, §13.3) | **0,804** (p95 2,594) ; ancien tracé remesuré en P7 avec F′ : 0,909 | tenu |
| Aucune image nettement dégradée | 0 image > +10 % de ΔE contre l'ancien tracé | 12 images (445 meilleures) | **manqué** |
| Nombre de nœuds | moins que l'ancien tracé (P5b) | 1 128 121 contre 1 018 148 (**+10,8 %**) ; taille des SVG +3,3 % | **manqué** |
| Bords sous-pixel (C) | < 0,05 px net ; < 0,15 px JPEG q50 + flou 1 | 0,006 px ; 0,119 px (cible nette tenue à partir de 22 dB) | tenu |
| Repères (D) | > 95 % / > 85 % ; ≤ 1 fausse détection par MP | tenu sauf à 20 dB (coins 93 %), extrémités de segments en JPEG (2,6 px pour 1) et texture (1,9 par MP) | en partie |
| Primitives au bon type (G) | > 90 % net ; > 75 % JPEG q50 + flou 1 | 100 % ; 97,9 % | tenu |
| Relations (I) | > 90 % ; > 75 % | 100 % ; 91,8 % (74,4 % en JPEG q30) | tenu |
| Traits et points (F′) | 100 % net ; > 95 % JPEG | 79,5 % ; 55,3 % (traits de 0,75–1 px, points de 2 px, traits JPEG multi-teintes) | **manqué** |
| Migration des éditions | ≥ 95 % | 99,4 % (P5a) | tenu |
| Temps à 2 MP, WASM SIMD, Équilibré | ≤ 1,2 s | 0,72 à 1,20 s | tenu, à la limite |
| Relance de G–J (cache) | ≤ 300 ms | médiane 13 ms, p95 69 ms ; gravures 0,94 et 0,75 s | **manqué** sur les gravures |
| Mémoire | ≤ 200 Mo à 2 MP ; ≤ 300 Mo à 4 MP | 211 Mo pour le processus (rendu des scènes compris) ; photo de 3,7 MP : 1,26 Go | **manqué** sur les photos |
| Déterminisme | natif = WASM au bit près | 15 SVG du test doré, trois préréglages | tenu |
| Constantes | aucune sans nature | 282 étiquetées, vérifiées par script (85 « goût ») | tenu |
| Préréglage Photo | décision mesurée | nouveau pipeline : meilleur p95, SVG plus petits, 2–3 × plus rapide que VTracer | fait |
| Comparaison avec un outil propriétaire | ≥ 60 % des images au moins aussi bonnes | protocole et outil de mesure prêts (`COMPARAISON.md`), **non exécutée** | à faire |
| Cas de la batterie (§13.2) | tous réussis | réussis sauf « artefacts JPEG » (ΔE 0,42 contre 0,04 pour le PNG : décalage de couleur des aplats) et « adaptation locale » réussi seulement avec `busy`, éteint | en partie |

**Questions ouvertes**, par ordre d'effet attendu :
1. **Mémoire sur les photos** : la boucle d'ajustement garde les points et le mémo de toutes les frontières ; libérer par frontière ou plafonner le mémo.
2. **Nœuds** : l'excès est dans les emblèmes, les gravures et les photos (hypothèse non vérifiée : de longues frontières dentelées) ; à chercher dans les a priori de type (M8) et la fusion des petites zones.
3. **Vitesse de G–J sur les gravures** (planification et vérification).
4. **Cibles F′** : traits très fins, points de 2 px, traits JPEG multi-teintes, traits par l'opacité.
5. **Pleine résolution** : écart inexpliqué à 16 MP sans plafond.
6. **Constantes « goût »** : les seuils de l'ancien ajusteur (coins, congés) et de la palette, à recalibrer ou remplacer.
7. **Comparaison avec un outil propriétaire** et corpus photo plus large (deux photos seulement).
8. M7, M8, M10 et les ajustements d'ellipse propres à Précis.

---

## Annexe A — Glossaire

- **a contrario, NFA (nombre de fausses alarmes)** : on déclare une structure réelle si, dans une image de pur bruit de même taille, on s'attendrait à en voir moins d'une par hasard. NFA = nombre de structures testées × probabilité d'en voir une aussi nette par hasard.
- **χ² (khi-deux)** : somme de carrés d'écarts normalisés ; sert à mesurer si des résidus sont compatibles avec le bruit attendu.
- **MDL (longueur de description minimale)** : on préfère le modèle qui décrit les données avec le moins d'information au total, données résiduelles comprises. Un paramètre de plus doit « se payer » par une réduction suffisante des résidus.
- **G-AIC, G-MDL (Kanatani)** : versions « géométriques » de ces critères, adaptées à l'ajustement de courbes avec peu de bruit et beaucoup de points ; elles fixent le prix λ d'un paramètre.
- **Di Zenzo (tenseur de)** : façon de calculer le gradient d'une image en couleur en combinant les canaux, avec une direction et une force uniques.
- **NMS (suppression des non-maxima)** : on ne garde, en travers d'un bord, que le pixel où le gradient est maximal.
- **Devernay** : position sous-pixel du maximum par une parabole sur trois valeurs.
- **Sélection d'échelle (Lindeberg)** : on cherche l'échelle de lissage à laquelle une structure répond le plus fort ; elle révèle sa taille ou son flou.
- **Pyramide** : copies de l'image de plus en plus petites (÷2 à chaque niveau), pour détecter vite les grandes structures.
- **Steger** : détecteur de traits fins (crêtes) qui donne la ligne centrale et la largeur.
- **Förstner** : position précise d'un coin, comme le point le plus proche de toutes les droites tangentes aux bords voisins.
- **Programmation dynamique** : méthode qui trouve le meilleur découpage d'une courbe en morceaux en réutilisant les meilleurs découpages de ses débuts.
- **PELT** : règle d'élagage qui accélère cette programmation dynamique.
- **G1** : deux morceaux se raccordent avec la même tangente (pas d'angle visible).
- **Levenberg-Marquardt (LM)** : méthode itérative d'ajustement de paramètres par moindres carrés.
- **KKT, complément de Schur** : manière de résoudre un ajustement par moindres carrés sous contraintes (par exemple « cette droite reste tangente à ce cercle »).
- **Union-find** : structure qui regroupe des éléments en classes (« toutes ces droites sont parallèles »).
- **Šidák** : correction d'un seuil quand on teste beaucoup de points à la fois, pour ne pas rejeter à tort une bonne droite parce qu'un de ses 500 points s'écarte un peu par hasard.
- **Mahalanobis (distance de)** : distance entre deux estimations, mesurée en unités de leur incertitude.
- **Oklab** : espace de couleur où la distance entre deux couleurs correspond bien à la différence perçue.
- **Arêtes inter-pixels (crack edges)** : les côtés des pixels ; les contours des zones passent par eux avant d'être lissés.
- **κ_c (facteur de corrélation)** : nombre de points voisins qui partagent en pratique le même bruit ; on divise par lui pour ne pas compter plusieurs fois la même information.
- **σ_sys (erreur systématique)** : précision réelle du localisateur, mesurée sur des images de synthèse ; elle empêche de croire les points plus précis qu'ils ne sont.
- **τ_perc (échelle de perception)** : taille sous laquelle un écart est jugé invisible pour une forme donnée ; fixée par le réglage Échelle.
- **Zone morte** : perte nulle tant que l'écart reste sous τ_perc, puis croissante au-delà.

## Annexe B — Exemple complet

*Un logo : un cercle orange coupé en trois par un mot blanc, sur un fond en dégradé bleu, enregistré en JPEG qualité 70, 1200×800 px.*

1. **A** : JPEG détecté. La fonction de niveau de bruit donne un bruit plus fort dans le bleu sombre. Le plancher de bruit est relevé pour le JPEG, et la localisation se fera sur L seul.
2. **C** : des chaînes de bords sont trouvées sur le contour du cercle (forte force, flou σ_b ≈ 0,6 px), sur les lettres, et presque rien dans le dégradé du fond : le gradient y est faible et partout sous le seuil H.
3. **D** :
   - les trois arcs du cercle (environ 100° chacun) sont regroupés, car leurs centres sont compatibles, et donnent un repère Cercle de NFA très faible ;
   - les fûts des lettres donnent des segments ; leurs angles, des coins vifs ;
   - les jambages arrondis donnent des arcs.
4. **F** : la postérisation produit le fond en 4 bandes de bleu, le cercle en 3 morceaux, et les lettres.
5. **F″** :
   - les frontières entre bandes bleues ne trouvent aucun point de bord apparié : ce sont des **bords de postérisation**, tracés en Béziers lisses, sans aucun repère ;
   - le contour du cercle est un **bord réel**, apparié tout du long ; le test de contraste se fait sur les couleurs locales, ce qui fonctionne malgré le dégradé derrière.
6. **G** :
   - sur chacun des trois morceaux du contour du cercle, le modèle « sur repère » (0 paramètre, coût = écarts au cercle global) bat l'arc libre et la Bézier ;
   - les lettres se découpent en droites et arcs, avec des coins vifs aux empattements ;
   - une petite bavure JPEG de 1 px sur le cercle est absorbée : elle reste sous τ_perc (Échelle = 0,5 donne ρ_éch = 0,005 ; boîte du cercle de 400 px, diagonale ≈ 566 px, donc τ_perc ≈ 2,8 px) ;
   - le point du « i », posé à 2 px du cercle, est un repère Tache significatif : il n'est ni ponté ni fusionné.
7. **H** : les trois morceaux partagent les mêmes (C, r) ; les lettres sont réajustées avec des raccords G1 entre droites et arcs.
8. **I** :
   - les fûts verticaux des lettres sont mis exactement à la verticale ;
   - les lettres de même hauteur partagent leurs droites de pied et de tête (colinéarité, même interrompue entre les lettres) ;
   - les deux « o » identiques deviennent un tracé et un `<use>`.
9. **J** :
   - vérification : écart de couleur sous ΔE_min, sauf la bavure tolérée, qui relève du budget de couleur du cercle ;
   - émission : un vrai cercle en arcs SVG (`A`), des lettres en `L` et `A`, un fond en Béziers ;
   - les traits de comblement suppriment les coutures.

Dans l'interface, on voit le repère Cercle **suivi**, les droites des lettres **suivies**, et aucun repère sur le dégradé. Si l'utilisateur désactive le cercle, les trois morceaux redeviennent des arcs libres ou des Béziers.

## Annexe C — Références principales

**Bords** : Canny 1986 ; Di Zenzo 1986 ; Devernay 1995 ; Grompone von Gioi & Randall, IPOL 2017 ; Trujillo-Pino et al. 2013 ; Lindeberg, IJCV 30(2) 1998 (deux articles) ; Immerkær 1996 ; Steger, PAMI 20(2) 1998 ; Kakarala & Hero, PAMI 14(7) 1992 ; Verbeek & van Vliet 1994.

**Segments et a contrario** : Desolneux, Moisan & Morel 2000, 2001, 2008 ; Grompone von Gioi et al. (LSD), PAMI 2010 et IPOL 2012 ; Akinlar & Topal (EDLines 2011, EDPF 2012, EDCircles 2013) ; Fernandes & Oliveira (KHT) 2008.

**Coins** : Harris & Stephens 1988 ; Förstner & Gülch 1987 ; Xia, Delon & Gousseau (ACJ) 2014 ; Mokhtarian & Suomela 1998 ; He & Yung 2008 ; Lachaud, Vialard & de Vieilleville 2007 ; Kerautret & Lachaud 2012.

**Coniques** : Kåsa 1976 ; Pratt 1987 ; Taubin 1991 ; Al-Sharadqah & Chernov 2009 ; Chernov & Lesort 2005 ; Fitzgibbon, Pilu & Fisher 1999 ; Halíř & Flusser 1998 ; Kanatani et al. 2011, 2012 ; Eberly (distance point–ellipse) ; Fornaciari, Prati & Cucchiara 2014 ; Pătrăucean et al. (ELSDc) 2017.

**Sélection de modèles et changements de régime** : Kanatani, IJCV 26(3) 1998 et PAMI 26(10) 2004 ; Rosin & West, PAMI 17(12) 1995 ; Killick, Fearnhead & Eckley (PELT) 2012.

**Courbes** : Schneider, Graphics Gems 1990 ; Wang, Pottmann & Liu, ACM TOG 2006 ; Taubin 1995 ; Selinger (Potrace) 2003 ; Hoshyari et al., SIGGRAPH 2018 ; Dominici et al. (PolyFit) 2020 ; Li et al. (GlobFit) 2011 ; Li et al. (Diffvg) 2020.

**Symétrie et répétition** : Hu 1962 ; Kuhl & Giardina 1982 ; Zabrodsky, Peleg & Avnir 1995 ; Loy & Eklundh 2006.

**Statistiques numériques** : Pébay 2008 (moments par combinaison de blocs).
