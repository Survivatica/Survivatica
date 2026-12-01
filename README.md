# Litestudio

Application de bureau pour préparer en Survie les schematics **Litematica** (`.litematic`). Tout s'organise autour d'une vue 3D fluide, avec les vraies textures Minecraft.

| Outil | Ce qu'il fait |
|---|---|
| **Inspecteur** | Informations sur la schematic, bloc survolé, blocs utilisés (clic = n'afficher que ce bloc), réglages du rendu, performances |
| **Remplacer et simplifier** | Page dédiée pour réduire le nombre de types de blocs à farmer. Remplacements manuels (un ou plusieurs blocs → un autre, ou suppression) et règles intelligentes : variantes décoratives (fissuré, moussu, écorcé…), familles (garder 1 à N bois, pierres, couleurs, verres ; le reste va au plus ressemblant), blocs rares (moins de N blocs → bloc de même forme et de couleur proche déjà présent). Liste détaillée de ce qui devient quoi et pourquoi, aperçu 3D, application annulable |
| **Découpage survie** | Découpe en régions qui tiennent chacune dans 64, 27 ou 1 shulker(s), ou une capacité libre, dans l'ordre de construction. Sélection multiple, « afficher uniquement la sélection », matériaux cumulés avec icônes, vérification exacte, export complet, de la sélection ou un fichier par région |
| **Avancement** | Charge une capture Litematica de ce qui est déjà construit en survie, la recale automatiquement (décalage, rotation 0/90/180/270°, miroir), puis montre le % construit, les blocs restants et les blocs faux (encadrés en rouge). « Garder seulement le reste », à découper ensuite, ou exporter le reste |

**Toujours disponibles**
- Annuler / rétablir (Ctrl+Z / Ctrl+Maj+Z).
- Export de la schematic modifiée (Ctrl+S), avec un avertissement avant de perdre des modifications.
- Vue par couche et points de vue prédéfinis.
- Filtres de vue cumulables, avec plusieurs blocs ou plusieurs régions à la fois, affichés en pastilles amovibles dans la barre d'état.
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

## Architecture

```
app/                      binaire `litestudio` (eframe + egui)
  app.rs                  shell : rail de navigation, barre d'outils, barre d'état, jobs, annuler/refaire, export
  document.rs             document ouvert : Structure courante, vue 3D dérivée, historique, aperçu
  resources.rs            textures Minecraft (détection, chargement, téléchargement) + cache d'icônes
  pages/                  Accueil + outils (Inspecteur, Remplacer, Découpage, Avancement) + Paramètres
                          (les outils lisent un PageContext et émettent des Actions ; les filtres de vue sont combinés)
  viewport/               vue 3D : caméra, sélection par rayon, streaming des meshes, repère d'axes
crates/
  nbt/                    lecteur/écrivain NBT (gzip/zlib, Modified UTF-8)
  schematic/              format .litematic, Structure creuse, édition par palette
  materials/              stack sizes et catalogue des blocs (propriétés, défauts) générés depuis minecraft-data
  split/                  partitionnement survie, ordre de construction, export, vérification
  compare/                alignement capture/base (vote de Hough sur 8 orientations), comparaison, reste à construire
  substitute/             remplacement intelligent : familles, variantes, compatibilité des formes, blocs rares, préréglages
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

110 tests : formats, parité avec Litemapy, matériaux, découpage, comparaison, assets avec le vrai jar s'il est en cache, mesher, renderer.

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
cargo run --release -p litestudio-assets --example icon_sheet -- client.jar icons.png
```

```bash
LITESTUDIO_ASSETS=~/.cache/litestudio/versions/1.21.11.jar cargo run --release -p litestudio-substitute --example simplify -- in.litematic
```

## Limites connues

- **Blocs à rendu spécial** (coffres, panneaux, lits, bannières, têtes…) : géométrie approchée, car le vanilla les dessine avec des renderers d'entités et non des modèles.
- **Textures** : pas de biomes (teintes des plaines) ni d'animations (première image).
- **Très grosses constructions** : la prochaine étape serait des niveaux de détail pour les chunks lointains et de l'occlusion culling (Hi-Z).
