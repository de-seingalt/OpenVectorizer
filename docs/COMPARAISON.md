# Comparaison avec les vectoriseurs open source — protocole

Ce protocole met en œuvre la comparaison prévue au §13.4 de [`ALGORITHME.md`](ALGORITHME.md) (objectif de fin de chantier, phase P8). Le but d'OpenVectorizer est de faire **mieux et plus simple** que les outils open source de vectorisation existants : c'est à eux qu'il se mesure. Tout se fait en local ; les SVG produits par les autres outils restent dans un dossier hors du dépôt.

## 1. Ce qu'on compare

Les SVG de la **même image d'entrée** produits par OpenVectorizer et par chaque outil de comparaison (§4). Chacun est rendu par resvg à la taille de l'image de référence, puis mesuré exactement comme dans le benchmark (`openvectorizer eval`).

| Critère | Mesure | Commentaire |
|---|---|---|
| Fidélité moyenne | ΔE moyen (distance Oklab × 100, par pixel) | < 1 invisible, > 5 évident |
| Défauts locaux | p95 du ΔE par pixel | halos, trous, détails perdus |
| Fidélité brute | PSNR sur sRGB | indicatif seulement |
| Éditabilité | **segments** : droites, courbes et fermetures après lecture par usvg | compte de la même façon les formes (`<rect>`, `<circle>`), les arcs, les commandes relatives ou répétées implicitement et les copies `<use>` |
| Éditabilité (repère interne) | nœuds : lettres de commande des attributs `d` | la mesure du benchmark ; **ne pas** l'utiliser entre deux outils, elle sous-compte les commandes implicites |
| Poids | octets du SVG | selon les options d'export de chaque outil |
| Qualité perçue | comparaison A/B à l'œil, à l'aveugle (§4) | les mesures ne voient ni la propreté des coins ni la régularité des courbes |

Le **temps de calcul** se compare aussi : tous les outils tournent sur la même machine (meilleur de 3).

**Critère de succès** (§13.4) : ΔE moyen **et** segments au moins aussi bons sur **60 %** des images, et **aucune image nettement moins bonne à l'œil**.

## 2. Images

Vingt images du corpus du dépôt, toutes dans le domaine public (vérification fichier par fichier dans [`testdata/corpus/COMMONS.md`](../testdata/corpus/COMMONS.md)) ou générées par le projet. Les marques déposées commerciales du corpus (logos de sociétés) sont laissées de côté, même quand leur dessin n'est pas protégé par le droit d'auteur.

| Famille | Images (`testdata/…`) |
|---|---|
| Logos d'administrations américaines | `corpus/logos/nasa-logo.svg`, `noaa-logo.svg`, `usda-logo.svg`, `us-nationalparkservice-logo.svg` |
| Emblèmes | `corpus/emblems/great-seal-of-the-united-states-obverse.svg`, `coat-of-arms-of-mexico.svg`, `bundesadler-bundesorgane.svg` |
| Drapeaux | `corpus/flags/us.svg`, `kr.svg`, `np.svg`, `za.svg` |
| Pictogrammes | `corpus/pictograms/biohazard-symbol.svg`, `radiation-warning-symbol.svg`, `recycling-symbol.svg` |
| Signature | `corpus/signatures/george-washington-signature.svg` |
| Gravures | `corpus/drawings/alice-par-john-tenniel-21.png`, `d-rer-s-rhinoceros-1515.png` |
| Photos | `corpus/photos/tsunami-by-hokusai-19th-century.jpg`, `the-earth-seen-from-apollo-17.jpg` |
| Scène synthétique du projet | `synthetic/05-adjacent-colors.svg` |

Chaque image est testée **nette** (variante `clean`) ; les dix premières (des SVG de référence) le sont aussi en **JPEG q35** (variante `jpeg35`), pour la tenue aux artefacts de compression ; le benchmark ne dégrade pas les images raster (gravures, photos). La référence des mesures est toujours l'image nette.

## 3. Marche à suivre

Prérequis : le dépôt compilé (`cargo build --release -p openvectorizer-cli`) et un dossier de travail **hors du dépôt**, noté `$CMP` ci-dessous.

1. **Produire les entrées et les SVG d'OpenVectorizer**, avec les réglages du benchmark :
   ```sh
   for f in nasa-logo noaa-logo usda-logo us-nationalparkservice-logo great-seal-of-the-united-states-obverse \
            coat-of-arms-of-mexico bundesadler-bundesorgane flags/us flags/kr flags/np flags/za biohazard-symbol \
            radiation-warning-symbol recycling-symbol george-washington-signature alice-par-john-tenniel-21 \
            d-rer-s-rhinoceros-1515 tsunami-by-hokusai the-earth-seen-from-apollo-17 05-adjacent-colors; do
     target/release/openvectorizer eval testdata --filter "$f" --variants clean,jpeg35 --out "$CMP/ov"
   done
   ```
   Pour chaque cas, `$CMP/ov/corpus/<famille>/<nom>@<variante>.in.png` (`$CMP/ov/synthetic/…` pour la scène synthétique) est l'image d'entrée et `….out.svg` le SVG d'OpenVectorizer. (Le filtre est une sous-chaîne du chemin : vérifier qu'il ne prend pas d'autres fichiers.)
2. **Produire les SVG des autres outils** (§4), avec leurs réglages par défaut (les noter s'ils changent) et leur version, sous `$CMP/<outil>/<nom>@<variante>.svg`. Par exemple :
   ```sh
   vtracer --input "$IN" --output "$CMP/vtracer/<nom>@<variante>.svg"
   ```
   Potrace ne traite que le noir et blanc : seulement pour la signature et les gravures, après passage en PBM (`mkbitmap` ou un seuil).
3. **Mesurer** les deux SVG contre la référence nette :
   ```sh
   target/release/openvectorizer score "$CMP/ov/corpus/logos/nasa-logo@clean.in.png" \
     "$CMP/ov/corpus/logos/nasa-logo@clean.out.svg" "$CMP/vtracer/nasa-logo@clean.svg"
   target/release/openvectorizer score "$CMP/ov/corpus/logos/nasa-logo@clean.in.png" \
     "$CMP/ov/corpus/logos/nasa-logo@jpeg35.out.svg" "$CMP/vtracer/nasa-logo@jpeg35.svg"
   ```
   La commande affiche, par SVG : ΔE moyen, p95, PSNR, chemins, nœuds, segments et octets. Elle accepte n'importe quel SVG lisible par resvg.
4. **Comparer à l'œil**, à l'aveugle : pour chaque cas, ouvrir les deux SVG côte à côte dans un navigateur, à 100 % puis à 400 %, dans un ordre tiré au hasard et sans savoir lequel est lequel (renommer les fichiers `A` et `B` au préalable). Noter : « A nettement meilleur », « A meilleur », « égal », « B meilleur », « B nettement meilleur », et une remarque (coins, courbes, couleurs, détails perdus, coutures). Lever l'anonymat à la fin.
5. **Reporter** les chiffres et les verdicts dans un tableau (une ligne par cas) et calculer le critère du §1. Seuls les **chiffres et les verdicts** entrent dans la documentation du dépôt, avec la version de chaque outil.

## 4. Outils comparés

| Outil | Licence | Domaine | Remarque |
|---|---|---|---|
| VTracer (visioncortex) | MIT | couleur | base de départ d'OpenVectorizer, remplacée en P8 |
| Potrace | GPL | noir et blanc | référence du tracé monochrome ; utilisé comme programme externe, aucun code repris |
| AutoTrace | GPL | couleur, lignes centrales | idem |

Seuls les programmes sont exécutés : aucun code GPL n'entre dans le dépôt (§15 d'`ALGORITHME.md`).

## 5. Résultats

Pas encore de mesure. Les résultats seront ajoutés ici, avec la date et la version d'OpenVectorizer (commit).
