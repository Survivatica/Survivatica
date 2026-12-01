# Litestudio

Application de bureau pour préparer en Survie les schematics **Litematica** (`.litematic`). Tout s'organise autour d'une vue 3D fluide, avec les vraies textures Minecraft.

Le rail de gauche suit l'ordre de travail : inspecter, nettoyer, remplacer, comparer avec la survie, découper.

| Outil | Ce qu'il fait |
|---|---|
| **Inspecteur** | Informations sur la schematic, bloc survolé, blocs utilisés **par type** sur toute la hauteur du panneau : clic pour n'afficher que ce type (plusieurs possibles), 🗑 pour supprimer tous les blocs d'un type en un clic (annulable), barre d'actions pour les types affichés |
| **Nettoyer** | Trois onglets avec le même aperçu (schematic / après / ce qui part) et le même bouton « Retirer » épinglé en bas. **Intelligent** : les blocs que personne ne verra jamais (voir plus bas). **Par hauteur** : tout ce qui est sous et/ou au-dessus d'un Y, tapé ou pris sur un bloc de la vue 3D. **Par type** : toute l'eau, toute la végétation…, avec des groupes rapides |
| **Remplacer et simplifier** | Page dédiée pour réduire le nombre de types de blocs à farmer. Remplacements manuels et règles intelligentes : variantes décoratives, familles, blocs rares. Liste détaillée de ce qui devient quoi et pourquoi, aperçu 3D, application annulable |
| **Avancement** | Charge une capture Litematica de ce qui est déjà construit en survie et la recale automatiquement (décalage, rotation, miroir) : une carte « Position trouvée » avec sa fiabilité ; les autres positions n'apparaissent que si elles sont presque aussi bonnes (construction symétrique) ; réglage fin par boutons ±1. Puis % construit, blocs restants et blocs faux (encadrés en rouge), « Garder seulement le reste » ou export |
| **Découpage survie** | Régions qui tiennent chacune dans 64, 27 ou 1 shulker(s), ou une capacité libre, dans l'ordre de construction. **Secteurs, à pied** (par défaut) : chaque région est un morceau de la carte du sol jusqu'en haut, accessible sans voler ; ou **étages**. Îlots flottants signalés (⚠) et encadrés en orange. Clic sur une région : elle seule ; case : l'ajouter à l'affichage ; la vue se recadre en isométrique à chaque fois. Matériaux cumulés, vérification exacte, export complet, des régions affichées ou un fichier par région |

**Toujours disponibles**
- Annuler / rétablir (Ctrl+Z / Ctrl+Maj+Z).
- Export de la schematic modifiée (Ctrl+S), avec un avertissement avant de perdre des modifications.
- Vue par couche et points de vue prédéfinis.
- Filtres de vue cumulables, avec plusieurs blocs ou plusieurs régions à la fois, affichés en pastilles amovibles dans la barre d'état.
- **Clic molette** (ou touche **I**) sur un bloc de la vue 3D : ajoute son type aux blocs visibles, ou l'en retire.
- Aide des raccourcis (F1).

### Remplacement intelligent

Les règles s'appliquent dans cet ordre, chacune sur le résultat de la précédente :

1. **Choix manuels** : « remplacer par » ou « ne jamais remplacer ». Ils passent avant tout.
2. **Variantes décoratives** : `cracked_stone_bricks` → `stone_bricks`, `stripped_oak_log` → `oak_log`, `mossy_cobblestone_wall` → `cobblestone_wall`… Seulement si le bloc de base existe sous la même forme.
3. **Familles** : bois, feuillage, pierres et maçonnerie, couleurs (laine, béton, terracotta…), verre. On choisit les matériaux à garder. Chaque autre matériau part vers le matériau gardé le plus ressemblant, forme par forme : un escalier en bouleau devient un escalier en sapin, une porte reste une porte. On peut forcer la destination.
4. **Blocs rares** : un type utilisé moins de N fois devient le bloc le plus ressemblant de la liste.
   - Couleur comparée en OKLab, à partir des vraies textures.
   - Même forme (escalier, dalle, muret, bloc plein, bûche ou pilier…).
   - Même matière si possible (bois, pierre, terre, laine).
   - Même lumière : une lanterne de mer reste une source de lumière.
   - Jamais un bloc qui tombe à la place d'un bloc qui tient.

Les blocs fonctionnels (coffres, redstone, fours, shulkers…), les plantes et les formes spéciales ne sont jamais remplacés automatiquement. Sous le seuil des blocs rares, ils sont regroupés dans une section à part (« Blocs spéciaux ») avec « Tout supprimer » et « Garder tel quel ». Les blocs sans bon remplaçant sont listés dans « À vérifier », avec aussi « Prendre le plus proche ».

**Localiser un bloc** (icône repère sur chaque ligne) :
- la vue 3D s'ouvre sur tout le build ;
- les blocs sont regroupés en zones (autant que nécessaire), avec des flèches pour passer de l'une à l'autre ;
- la caméra se place à l'extérieur, face à chaque zone ;
- les blocs clignotent 1 s en arrivant, ou restent encadrés si la case « Surbrillance » est cochée ;
- on peut basculer entre les blocs actuels et ceux d'après le remplacement.

Tout ce qui peut être conservé l'est :
- l'orientation et les autres propriétés (moitié, type de dalle, axe, alimentation redstone, eau…) ;
- les connexions traduites quand le type de bloc change (une barrière devient un muret) ;
- les données du bloc dans une même famille : texte des panneaux, motifs des bannières, contenu des shulkers.

## Installer sur un nouveau PC

```bash
git clone https://github.com/BELZ-MATTEO-2326017b/Survivatica.git
cd Survivatica
cargo run --release -p litestudio
```

- Rust : installer avec [rustup](https://rustup.rs) (toolchain stable).
- Windows : rien d'autre à installer (MSVC via l'installeur rustup).
- Linux : pilotes Vulkan, Wayland ou X11.
- Textures : l'app détecte ton installation Minecraft, ou propose de télécharger le client officiel dans *Paramètres*.
- Prototype Python (facultatif) : `python3 -m venv .venv && .venv/bin/pip install -e "prototype/python[dev]"`.

**Exécutable Windows** : à chaque push sur `main`, GitHub Actions compile `Survivatica.exe`. On le récupère dans l'onglet *Actions* → dernier run → artefact *Survivatica-windows*. Pour publier une version téléchargeable : `git tag v0.1.0 && git push origin v0.1.0`, et l'exe est alors attaché à une *Release*.

## Branches

`main` porte les versions stables et `dev` l'intégration. Chaque grosse fonctionnalité a sa branche `feature/<nom>`, fusionnée dans `dev`, puis `dev` dans `main`. Les petites corrections vont directement sur la branche en cours. La CI tourne sur `main`, `dev` et les pull requests.

## Lancer

```bash
cargo run --release -p litestudio
```

```bash
cargo run --release -p litestudio -- "shématics/Temple Piramyde Final.litematic"
```

Il faut Rust stable (1.95 ou plus) et un GPU compatible Vulkan, Metal ou DX12.

### Textures Minecraft

Litestudio n'embarque **aucune ressource de Mojang**. Au démarrage, il cherche une installation : launcher officiel, Prism, MultiMC, Modrinth, Flatpak, Windows ou macOS. Dans *Paramètres → Textures Minecraft* (Ctrl+,), on peut aussi :
- choisir un client `.jar` à la main ;
- télécharger un client officiel depuis les serveurs de Mojang, avec vérification SHA-1, stocké dans `~/.cache/litestudio` ;
- ajouter des resource packs `.zip` par-dessus ;
- revenir aux couleurs unies.

### Contrôles

| | |
|---|---|
| Orbite (par défaut) | clic gauche pour tourner, clic droit ou molette enfoncée pour se déplacer, molette pour zoomer |
| Vol libre | **ZQSD** ou **WASD**, Espace / E pour monter, Maj / C pour descendre, glisser pour regarder, Ctrl pour accélérer, molette pour la vitesse |
| `V` · `F` · `1`–`4` | orbite ↔ vol libre · recadrer · vue isométrique / dessus / face / côté |
| `Page préc.` / `Page suiv.` | vue par couche |

### Nettoyage intelligent

Un bloc est retiré quand il est trop loin de tout **air visible**, quel que soit son type.

1. **Sol autour** : le dessous et les côtés de la schematic comptent comme du terrain, la pierre coupée par la sélection n'est donc pas exposée. Quand la construction a été découpée de son terrain (île, vide tout autour jusqu'en bas), l'air autour d'elle sous le **niveau du sol** compte aussi comme du terrain : ses flancs et son dessous ne sont plus « visibles ». Ce remplissage part des colonnes vides et ne passe que par l'air couvert (sous un bloc opaque) : la surface n'est jamais enterrée, même sous les arbres. Niveau automatique (hauteur médiane où la construction rencontre le vide), choisi à la main, ou aucun pour une construction flottante.
2. **Air visible** : chaque colonne est ouverte depuis le haut jusqu'à son premier bloc plein opaque, puis l'air se propage à travers tout ce qui n'est pas un bloc plein opaque (air, eau, verre, feuilles, portes, dalles, plantes…). Avec « Ignorer les grottes sombres » (activé par défaut), seul l'air **éclairé comme dans le jeu** compte : lumière du ciel (−1 par bloc en s'éloignant d'une ouverture, −1 de plus sous l'eau et les feuilles) ou d'une source posée (torche, lanterne, glowstone, lampe allumée…). Lave, magma, lichen lumineux et autres lumières naturelles ne comptent pas. Une grotte naturelle reliée à la surface part au-delà de son entrée ; un tunnel ou une pièce éclairés restent, même fermés.
3. **Peau** : on garde les blocs à moins de N blocs de l'air visible (distance en cube, les diagonales comptent). Tout le reste part.
4. **Sécurités** : garder les blocs à contenu (coffres, panneaux, spawners…, activé par défaut), compter les cavités fermées d'au moins N blocs d'air comme des pièces, hauteur au-dessus de laquelle rien n'est retiré. Sous un bloc qui tombe et qui est gardé (sable, gravier, poudre de béton…), la colonne qui le porte est gardée.

L'analyse est recalculée en direct quand on change un réglage (≈ 30 ms pour 80 000 blocs, ≈ 0,6 s pour 500 000). La vue par couche montre le résultat en coupe.

## Architecture

```
app/                      binaire `litestudio` (eframe + egui)
  app.rs                  shell : rail de navigation, barre d'outils, barre d'état, jobs, annuler/refaire, export
  document.rs             document ouvert : Structure courante, vue 3D dérivée, historique, aperçu
  resources.rs            textures Minecraft (détection, chargement, téléchargement) + cache d'icônes
  pages/                  Accueil + outils (Inspecteur, Nettoyer, Remplacer, Avancement, Découpage) + Paramètres
                          (les outils lisent un PageContext et émettent des Actions ; les filtres de vue sont combinés)
  viewport/               vue 3D : caméra, sélection par rayon, streaming des meshes, repère d'axes
crates/
  nbt/                    lecteur/écrivain NBT (gzip/zlib, Modified UTF-8)
  schematic/              format .litematic, Structure creuse, édition par palette
  materials/              stack sizes et catalogue des blocs (propriétés, défauts) générés depuis minecraft-data
  split/                  partitionnement survie, ordre de construction, export, vérification
  compare/                alignement capture/base (vote de Hough sur 8 orientations), comparaison, reste à construire
  substitute/             remplacement intelligent : familles, variantes, compatibilité des formes, blocs rares, préréglages
  prune/                  nettoyage intelligent : sol virtuel, air visible et lumière, peau gardée, sécurités
  assets/                 ressources Minecraft : blockstates, modèles, textures, teintes, icônes, installations
  mesh/                   chunks 32³, modèles cuits, meshing (faces cachées, fusion, AO), filtres de visibilité
  render/                 renderer wgpu : quads lus dans le shader (vertex pulling), texture array, pools paginés
prototype/python/         prototype d'origine (Litemapy), conservé comme oracle de validation
tools/                    régénération des données Minecraft
```

Les crates ne dépendent pas d'egui et se testent sans fenêtre. Seul `assets` lit les ressources Mojang, et seulement à l'exécution.

### Performance du rendu

- **Faces de cubes** : quads de 8 octets étendus en 4 sommets dans le shader, soit 2 octets par sommet. Les faces identiques (même texture, teinte et AO) sont fusionnées ; la texture se répète une fois par bloc, avec des gradients continus pour éviter les coutures de mipmap.
- **Autres géométries** (escaliers, plantes, torches, éléments tournés) : sommets texturés de 16 octets.
- **Textures** : seules les textures utilisées par la schematic sont chargées, dans un texture array avec mipmaps.
- **Frustum culling** par chunk, et les groupes de faces tournés dos à la caméra ne sont pas envoyés (environ la moitié).
- **Profondeur inversée** et MSAA 4x.
- **Streaming** des chunks meshés en parallèle (rayon), avec un budget d'upload par image.
- **Re-mesh partiel** : quand on change de couche, seuls les chunks concernés sont recalculés.

Mesures sur un Intel Raptor Lake-U (iGPU), en 1600×900 avec MSAA 4x :

| Schematic | Chargement + cuisson + meshing | Image |
|---|---|---|
| Temple Pyramide (79k blocs, textures 1.21.11) | ~60 ms | ~4,5 ms |
| Ville synthétique 8,3 M blocs (tout visible, 6,2 M faces) | < 1 s | ~26 ms (GPU-bound) |

> Le multi-draw indirect a été testé puis retiré : il n'apportait rien (rendu limité par le GPU) et donnait des images non déterministes sur Mesa/Intel.

## Tests

```bash
cargo test --workspace
```

150 tests : formats, parité avec Litemapy, matériaux, découpage, comparaison, nettoyage, assets avec le vrai jar s'il est en cache, mesher, renderer.

```bash
cargo clippy --workspace --all-targets
```

```bash
cargo test -p litestudio --release -- --ignored ui_snapshots
```

Ce dernier rend chaque écran de l'application hors écran dans `target/ui-snapshots/`.

Outils de développement :

```bash
LITESTUDIO_ASSETS=~/.cache/litestudio/versions/1.21.11.jar cargo run --release -p litestudio-render --example snapshot -- in.litematic out.png
```

```bash
cargo run --release -p litestudio-compare --example progress -- base.litematic capture.litematic reste.litematic
```

```bash
cargo run --release -p litestudio-split --example split -- in.litematic out.litematic --capacity 1728
```

```bash
cargo run --release -p litestudio-split --example islands -- in.litematic --capacity 1728 [--floors]
```

```bash
cargo run --release -p litestudio-prune --example prune -- in.litematic --skin 2 --ground auto --light 1 --out nettoye.litematic
```

```bash
cargo run --release -p litestudio-assets --example icon_sheet -- client.jar icons.png
```

```bash
LITESTUDIO_ASSETS=~/.cache/litestudio/versions/1.21.11.jar cargo run --release -p litestudio-substitute --example simplify -- in.litematic
```

## Limites connues

- **Blocs à rendu spécial** (coffres, panneaux, lits, bannières, têtes…) : géométrie approchée, car le vanilla les dessine avec des renderers d'entités et non des modèles.
- **Textures** : pas de biomes (teintes des plaines) ni d'animations (première image).
- **Nettoyage** : une pièce souterraine sans ouverture ni lumière est vue comme du remplissage (cocher « Garder les cavités fermées », ou y poser une lumière). Un mécanisme de redstone noyé dans un mur plein peut être retiré. Sous le niveau du sol choisi, ce qui touche le vide autour (quais, coques de bateaux, piliers) est considéré comme enterré : baisser le niveau ou choisir « Aucun » si ces parties doivent rester.
- **Très grosses constructions** : la prochaine étape serait des niveaux de détail pour les chunks lointains et de l'occlusion culling (Hi-Z).
