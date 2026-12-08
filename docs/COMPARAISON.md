# Comparaison avec un outil propriétaire — protocole

Ce protocole met en œuvre la comparaison prévue au §13.4 de [`ALGORITHME.md`](ALGORITHME.md) (objectif de fin de chantier, phase P8). Il est **exécuté à la main par l'opérateur**. Rien dans le dépôt ne contacte un outil propriétaire ni aucun autre service, et aucun résultat de un outil propriétaire (SVG, capture, code) n'est versionné : les fichiers téléchargés restent dans un dossier hors du dépôt.

## 1. Ce qu'on compare

Deux SVG de la **même image d'entrée** : celui d'OpenVectorizer et celui de un outil propriétaire. Chacun est rendu par resvg à la taille de l'image de référence, puis mesuré exactement comme dans le benchmark (`openvectorizer eval`).

| Critère | Mesure | Commentaire |
|---|---|---|
| Fidélité moyenne | ΔE moyen (distance Oklab × 100, par pixel) | < 1 invisible, > 5 évident |
| Défauts locaux | p95 du ΔE par pixel | halos, trous, détails perdus |
| Fidélité brute | PSNR sur sRGB | indicatif seulement |
| Éditabilité | **segments** : droites, courbes et fermetures après lecture par usvg | compte de la même façon les formes (`<rect>`, `<circle>`), les arcs, les commandes relatives ou répétées implicitement et les copies `<use>` |
| Éditabilité (repère interne) | nœuds : lettres de commande des attributs `d` | la mesure du benchmark ; **ne pas** l'utiliser entre deux outils, elle sous-compte les commandes implicites |
| Poids | octets du SVG | selon les options d'export de chaque outil |
| Qualité perçue | comparaison A/B à l'œil, à l'aveugle (§4) | les mesures ne voient ni la propreté des coins ni la régularité des courbes |

Le temps de calcul n'est **pas** comparé : un outil propriétaire tourne sur un serveur, OpenVectorizer dans le navigateur de l'utilisateur.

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

Prérequis : le dépôt compilé (`cargo build --release -p openvectorizer-cli`) et un dossier de travail **hors du dépôt**, noté `$CMP` ci-dessous (par exemple dans le dossier personnel).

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
2. **Produire les SVG de un outil propriétaire**, à la main, dans un navigateur : envoyer chaque `….in.png` sur le site, garder les réglages par défaut (les noter s'ils changent), télécharger le SVG et l'enregistrer sous `$CMP/vai/<nom>@<variante>.svg`. Noter la date : le service évolue.
3. **Mesurer** les deux SVG contre la référence nette :
   ```sh
   target/release/openvectorizer score "$CMP/ov/corpus/logos/nasa-logo@clean.in.png" \
     "$CMP/ov/corpus/logos/nasa-logo@clean.out.svg" "$CMP/vai/nasa-logo@clean.svg"
   target/release/openvectorizer score "$CMP/ov/corpus/logos/nasa-logo@clean.in.png" \
     "$CMP/ov/corpus/logos/nasa-logo@jpeg35.out.svg" "$CMP/vai/nasa-logo@jpeg35.svg"
   ```
   La commande affiche, par SVG : ΔE moyen, p95, PSNR, chemins, nœuds, segments et octets. Elle accepte n'importe quel SVG lisible par resvg.
4. **Comparer à l'œil**, à l'aveugle : pour chaque cas, ouvrir les deux SVG côte à côte dans un navigateur, à 100 % puis à 400 %, dans un ordre tiré au hasard et sans savoir lequel est lequel (renommer les fichiers `A` et `B` au préalable). Noter : « A nettement meilleur », « A meilleur », « égal », « B meilleur », « B nettement meilleur », et une remarque (coins, courbes, couleurs, détails perdus, coutures). Lever l'anonymat à la fin.
5. **Reporter** les chiffres et les verdicts dans un tableau (une ligne par cas) et calculer le critère du §1. Seuls les **chiffres et les verdicts** peuvent entrer dans la documentation du dépôt, jamais les SVG ni des captures de un outil propriétaire.

## 4. Ce qu'on sait de un outil propriétaire par l'information publique

**Non vérifié** : d'après la présentation publique du service, à revérifier sur son site au moment de la comparaison.

- Service en ligne commercial (application web et API payantes, aperçu gratuit), présenté comme l'œuvre des auteurs de un outil propriétaire et de un outil propriétaire.
- Il annonce un moteur qui combine apprentissage profond et algorithmes classiques, avec une précision sous-pixel, l'ajustement de formes entières (cercles, ellipses, rectangles arrondis), le respect des symétries, et un contrôle du nombre de couleurs et du lissage.
- Exports : SVG, PDF, EPS, DXF et PNG ; plusieurs modes de couches (découpé, empilé).
- Code et modèles fermés : aucune comparaison de méthode n'est possible, seulement de résultats.

Ce qui peut se comparer sans le service : la liste des fonctions annoncées (formes entières, symétries, couches, palette réglable : toutes présentes dans OpenVectorizer, §6, §11, §12.4) et le modèle d'usage (OpenVectorizer est local, gratuit et sans envoi d'image ; un outil propriétaire demande d'envoyer l'image à un serveur). La qualité des résultats ne se juge qu'avec le protocole ci-dessus.

## 5. Résultats

Pas encore de mesure : la comparaison demande l'opérateur (§3, étape 2). Les résultats seront ajoutés ici, avec la date et la version d'OpenVectorizer (commit).
