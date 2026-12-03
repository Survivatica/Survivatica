<div align="center">

<img src="branding/survivatica.svg" alt="Survivatica" width="128">

# Survivatica

**Prépare tes schematics Litematica pour les construire en survie.**

Inspecter · nettoyer · simplifier · suivre l'avancement · découper en étapes qui tiennent dans tes shulkers

[![Build](https://github.com/Survivatica/Survivatica/actions/workflows/build.yml/badge.svg)](https://github.com/Survivatica/Survivatica/actions/workflows/build.yml)
![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust)
![Windows · Linux](https://img.shields.io/badge/Windows%20%C2%B7%20Linux-supported-4ade80)
![Minecraft 1.21](https://img.shields.io/badge/Minecraft-1.21-60a5fa)

<img src="docs/screenshots/inspecteur.png" alt="L'inspecteur de Survivatica : la construction en 3D avec les vraies textures" width="900">

</div>

---

Une belle schematic trouvée en ligne, c'est souvent des centaines de milliers de blocs : du terrain enfoui que personne ne verra, quarante variantes de pierre, des blocs rares impossibles à farmer, et aucune idée de par où commencer. **Survivatica** est une application de bureau qui prend ton `.litematic`, le montre en 3D avec les vraies textures de Minecraft, et t'aide à en faire un chantier réaliste en survie.

Tout est **annulable** (Ctrl+Z) et rien ne touche ton fichier d'origine : tu exportes une nouvelle schematic quand le résultat te plaît.

## Le parcours

Le rail de gauche suit l'ordre de travail.

| | Étape | En bref |
|:-:|---|---|
| 🧊 | **Inspecter** | La construction en 3D, ses dimensions, ses blocs **par type**. Clic sur un type pour n'afficher que lui, 🗑 pour le supprimer d'un clic. |
| 🧹 | **Nettoyer** | Retirer ce que personne ne verra (terrain enfoui, grottes sombres, cœur des murs), tout ce qui est sous ou au-dessus d'une hauteur, ou des types entiers (toute l'eau…). |
| 🔁 | **Remplacer** | Moins de types de blocs à farmer : variantes, familles de matériaux, blocs rares, en gardant formes, orientations et données. |
| 🏁 | **Avancement** | Comparer avec une capture de ta survie et ne garder que ce qu'il reste à construire. |
| ✂️ | **Découper** | Des régions qui tiennent dans 64, 27 ou 1 shulker(s), **accessibles à pied**, dans l'ordre de construction, avec la liste de matériaux de chacune. |

## Les outils

### 🧹 Nettoyer

<img src="docs/screenshots/nettoyer.png" alt="Nettoyer : les blocs enfouis qui vont partir" width="900">

Trois onglets, avec le même aperçu (*schematic* / *après* / *ce qui part*) et le même bouton **Retirer**.

- **Intelligent** : retire les blocs que personne ne verra jamais, quel que soit leur type. Tout ce qui touche l'air **visible** (ciel, chemins, tunnels, pièces, lit des lacs) est gardé sur l'épaisseur choisie. Les grottes restées dans le noir et le terrain sous une île découpée de son monde partent.
- **Par hauteur** : tout ce qui est sous et/ou au-dessus d'un Y, tapé ou pris d'un clic sur un bloc de la vue 3D (pipette).
- **Par type** : toute l'eau, toute la végétation, tout le terrain…, avec des groupes rapides.

Sur *Atlantide* (527 000 blocs), le nettoyage intelligent retire **83 000 blocs enfouis en 0,6 s**, sans toucher au quai, aux bateaux ni au pont.

<details>
<summary><b>Comment le nettoyage intelligent décide</b></summary>

1. **Sol autour** : le dessous et les côtés de la schematic comptent comme du terrain : la pierre coupée par la sélection n'est pas exposée. Pour une construction découpée de son terrain (île, vide tout autour jusqu'en bas), l'air autour d'elle sous le **niveau du sol** compte aussi comme du terrain. Ce remplissage part des colonnes vides et ne passe que par l'air couvert (sous un bloc opaque) : la surface n'est jamais enterrée, même sous les arbres. Niveau automatique (hauteur médiane où la construction rencontre le vide), choisi à la main, ou aucun pour une construction flottante.
2. **Air visible** : chaque colonne est ouverte depuis le haut jusqu'à son premier bloc plein opaque, puis l'air se propage à travers tout ce qui n'est pas un bloc plein opaque (air, eau, verre, feuilles, portes, dalles, plantes…). Avec « Ignorer les grottes sombres » (par défaut), seul l'air **éclairé comme dans le jeu** compte : lumière du ciel (−1 par bloc en s'éloignant d'une ouverture, −1 de plus sous l'eau et les feuilles) ou d'une source posée (torche, lanterne, glowstone, lampe allumée…). Lave, magma, lichen lumineux et autres lumières naturelles ne comptent pas.
3. **Peau** : on garde les blocs à moins de N blocs de l'air visible (distance en cube, les diagonales comptent). Tout le reste part.
4. **Sécurités** : blocs à contenu gardés (coffres, panneaux, spawners…), cavités fermées d'au moins N blocs d'air comptées comme des pièces, hauteur au-dessus de laquelle rien n'est retiré, et la colonne sous un bloc qui tombe (sable, gravier…) gardée pour qu'il tienne.

</details>

### 🔁 Remplacer et simplifier

<img src="docs/screenshots/remplacer.png" alt="Remplacer : ce que devient chaque type de bloc et pourquoi" width="900">

Une page dédiée pour farmer moins de types de blocs. Trois préréglages (*Léger*, *Équilibré*, *Agressif*) ou des règles à la carte, puis la liste de ce que devient chaque bloc et **pourquoi**, filtrable en *Déjà réglés*, *À vérifier* et *Blocs spéciaux*. Pour chaque bloc sans remplaçant automatique : utiliser le bloc proposé, le garder ou le supprimer. Le repère 📍 montre où se trouve un bloc dans la construction, avant et après.

<details>
<summary><b>Les règles, dans l'ordre</b></summary>

1. **Choix manuels** : « remplacer par » ou « ne jamais remplacer ». Ils passent avant tout.
2. **Variantes décoratives** : `cracked_stone_bricks` → `stone_bricks`, `stripped_oak_log` → `oak_log`, `mossy_cobblestone_wall` → `cobblestone_wall`… seulement si le bloc de base existe sous la même forme.
3. **Familles** : bois, feuillage, pierres et maçonnerie, couleurs (laine, béton, terracotta…), verre. On choisit les matériaux à garder ; chaque autre matériau part vers le matériau gardé le plus ressemblant, forme par forme (un escalier en bouleau devient un escalier en sapin).
4. **Blocs rares** : un type utilisé moins de N fois devient le bloc le plus ressemblant de la liste : couleur comparée en OKLab à partir des vraies textures, même forme, même matière si possible, même lumière, jamais un bloc qui tombe à la place d'un bloc qui tient.

Les blocs fonctionnels (coffres, redstone, fours, shulkers…), les plantes et les formes spéciales ne sont jamais remplacés automatiquement. Tout ce qui peut être conservé l'est : orientation et propriétés, connexions traduites (une barrière devient un muret), données du bloc dans une même famille (texte des panneaux, motifs des bannières, contenu des shulkers).

</details>

### 🏁 Avancement

<img src="docs/screenshots/avancement.png" alt="Avancement : la capture recalée et le pourcentage construit" width="900">

Charge une capture Litematica de ce qui est déjà construit en survie : Survivatica la **recale tout seul** (décalage, rotation, miroir) et affiche la position trouvée avec sa fiabilité. Les autres positions n'apparaissent que si elles sont presque aussi bonnes (construction symétrique). Ensuite : pourcentage construit, blocs restants, blocs faux encadrés en rouge, et « Garder seulement le reste » pour découper ce qu'il reste à faire.

### ✂️ Découpage survie

<img src="docs/screenshots/decoupage.png" alt="Découpage : trois régions affichées, recadrées en vue isométrique" width="900">

Découpe la construction en régions qui tiennent chacune dans **64, 27 ou 1 shulker(s)** (ou une capacité libre), dans l'ordre de construction : on ne construit jamais au-dessus d'une région pas encore faite.

- **Secteurs, à pied** (par défaut) : chaque région est un morceau de la carte du sol jusqu'en haut, pour construire sans voler. Les coupes passent dans les rues plutôt qu'à travers les bâtiments. Sur *Atlantide*, 3,5 groupes séparés par région au lieu de 42,7 en découpant par étages.
- Les **îlots flottants** restants (blocs qui ne touchent ni le sol ni une région déjà construite) sont signalés ⚠ et encadrés en orange.
- Clic sur une région : elle seule ; case à cocher : l'ajouter à l'affichage ; la vue se recadre en isométrique.
- Matériaux cumulés (copiables), reconstruction exacte vérifiée, export complet, des régions affichées ou un fichier par région.

### Partout

- **Annuler / rétablir** (Ctrl+Z / Ctrl+Maj+Z) et **export** de la schematic modifiée (Ctrl+S).
- **Clic molette** (ou **I**) sur un bloc de la vue 3D : n'afficher que ce type de bloc, ou l'en retirer. Les filtres se cumulent et s'affichent en pastilles dans la barre d'état.
- Vue par couche (Page préc. / Page suiv.), points de vue prédéfinis, orbite ou vol libre.
- Aide des raccourcis : **F1**.

## Installer

### Windows

Télécharge `Survivatica.exe` depuis la dernière [Release](https://github.com/Survivatica/Survivatica/releases), ou depuis l'onglet [Actions](https://github.com/Survivatica/Survivatica/actions) (dernier run → artefact *Survivatica-windows*). Aucune installation : lance l'exécutable.

### Linux

Télécharge `Survivatica-linux-x86_64.tar.gz` (Release ou artefact *Survivatica-linux*), puis :

```bash
tar xzf Survivatica-linux-x86_64.tar.gz && cd survivatica && ./packaging/linux/install.sh
```

Le script installe le binaire dans `~/.local/bin`, l'icône et l'entrée du menu des applications. Il faut les pilotes Vulkan, sous Wayland ou X11.

### Depuis les sources

```bash
git clone https://github.com/Survivatica/Survivatica.git
```

```bash
cd Survivatica && cargo run --release -p litestudio
```

Il faut [Rust](https://rustup.rs) stable (1.95 ou plus) et un GPU compatible Vulkan, Metal ou DX12. On peut aussi ouvrir un fichier directement :

```bash
cargo run --release -p litestudio -- "shématics/Temple Piramyde Final.litematic"
```

### Textures Minecraft

Survivatica n'embarque **aucune ressource de Mojang**. Au démarrage, il cherche ton installation de Minecraft (launcher officiel, Prism, MultiMC, Modrinth, Flatpak, Windows, macOS). Dans *Paramètres* (Ctrl+,), tu peux aussi choisir un client `.jar`, télécharger un client officiel depuis les serveurs de Mojang (vérifié par SHA-1), ajouter des resource packs, ou revenir aux couleurs unies.

## Contrôles

| | |
|---|---|
| **Orbite** (par défaut) | clic gauche pour tourner, clic droit ou molette enfoncée pour se déplacer, molette pour zoomer |
| **Vol libre** | ZQSD ou WASD, Espace / E pour monter, Maj / C pour descendre, glisser pour regarder, Ctrl pour accélérer |
| `V` · `F` · `1`–`4` | orbite ↔ vol libre · recadrer · vue isométrique / dessus / face / côté |
| Clic molette · `I` | n'afficher que le type du bloc survolé (ou le retirer) |
| `Page préc.` / `Page suiv.` | vue par couche |
| `Ctrl+Z` · `Ctrl+S` · `F1` | annuler · exporter · aide |

## Pour les développeurs

<details>
<summary><b>Architecture</b></summary>

```
app/                      application (eframe + egui), binaire `survivatica`
  app.rs                  shell : rail, barre d'outils, barre d'état, jobs, annuler/refaire, export
  document.rs             document ouvert : Structure courante, vue 3D dérivée, historique, aperçu
  resources.rs            textures Minecraft (détection, chargement, téléchargement), icônes, logo
  pages/                  Accueil + Inspecteur, Nettoyer, Remplacer, Avancement, Découpage + Paramètres
  viewport/               vue 3D : caméra, sélection par rayon, streaming des meshes, pipette
crates/
  nbt/                    lecteur/écrivain NBT (gzip/zlib, Modified UTF-8)
  schematic/              format .litematic, Structure creuse, édition par palette et par position
  materials/              tailles de stack et catalogue des blocs générés depuis minecraft-data
  prune/                  nettoyage intelligent : sol virtuel, air visible et lumière, peau, sécurités
  substitute/             remplacement intelligent : familles, variantes, formes, blocs rares
  compare/                alignement capture/base (vote de Hough sur 8 orientations), reste à construire
  split/                  découpage en secteurs, ordre de construction, îlots, export, vérification
  assets/                 ressources Minecraft : blockstates, modèles, textures, teintes, icônes, logo
  mesh/                   chunks 32³, modèles cuits, meshing (faces cachées, fusion, AO)
  render/                 renderer wgpu : quads lus dans le shader, texture array, pools paginés
branding/                 logo (SVG, PNG, ICO), généré par l'exemple `logo`
packaging/linux/          entrée de menu et script d'installation
tools/                    régénération des données Minecraft (minecraft-data)
```

Les crates ne dépendent pas d'egui et se testent sans fenêtre. Seul `assets` lit les ressources Mojang, et seulement à l'exécution. Les crates gardent le préfixe historique `litestudio-`.

</details>

<details>
<summary><b>Performance du rendu</b></summary>

- Faces de cubes en quads de 8 octets étendus dans le shader ; faces identiques fusionnées, texture répétée par bloc sans coutures de mipmap.
- Seules les textures utilisées sont chargées, dans un texture array avec mipmaps.
- Frustum culling par chunk, groupes de faces dos à la caméra ignorés, profondeur inversée, MSAA 4x.
- Meshing en parallèle et streaming avec un budget d'upload par image ; re-mesh partiel quand on change de couche ou de filtre.

| Schematic | Chargement + cuisson + meshing | Image |
|---|---|---|
| Temple Pyramide (79 k blocs, textures 1.21.11) | ~60 ms | ~4,5 ms |
| Ville synthétique 8,3 M blocs (6,2 M faces visibles) | < 1 s | ~26 ms |

Mesures sur un iGPU Intel Raptor Lake-U, en 1600×900, MSAA 4x.

</details>

<details>
<summary><b>Tests et outils</b></summary>

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test -p litestudio --release -- --ignored ui_snapshot
```

Le dernier rend chaque écran de l'application hors écran dans `target/ui-snapshots/` (les captures de ce README en viennent).

| Outil | Commande |
|---|---|
| Rendu d'une schematic en PNG | `cargo run --release -p litestudio-render --example snapshot -- in.litematic out.png` |
| Nettoyage en ligne de commande | `cargo run --release -p litestudio-prune --example prune -- in.litematic --skin 2 --ground auto --light 1 --out out.litematic` |
| Découpage | `cargo run --release -p litestudio-split --example split -- in.litematic out.litematic --capacity 1728` |
| Îlots et groupes par région | `cargo run --release -p litestudio-split --example islands -- in.litematic --capacity 1728 [--floors]` |
| Avancement | `cargo run --release -p litestudio-compare --example progress -- base.litematic capture.litematic reste.litematic` |
| Remplacement (préréglages) | `cargo run --release -p litestudio-substitute --example simplify -- in.litematic` |
| Planche d'icônes d'items | `cargo run --release -p litestudio-assets --example icon_sheet -- client.jar icons.png` |
| Logo (SVG, PNG, ICO) | `cargo run --release -p litestudio-assets --example logo -- branding` |

Avec `LITESTUDIO_ASSETS=chemin/vers/client.jar`, les outils de rendu utilisent les vraies textures.

</details>

<details>
<summary><b>Branches et versions</b></summary>

`main` porte les versions stables et `dev` l'intégration. Chaque grosse fonctionnalité a sa branche `feature/<nom>`, fusionnée dans `dev`, puis `dev` dans `main`. La CI ne vérifie chaque commit qu'une fois : format, clippy et tests sur les pull requests vers `dev` ; exécutables Windows et Linux (et release) sur `main`, puisque `dev` est déjà testé. Un lancement manuel (*Actions → Build → Run workflow*) fait tout.

**Publier une version** : change `version` dans `[workspace.package]` du `Cargo.toml` (par exemple `0.2.0`) sur `dev`, puis fusionne `dev` dans `main`. Sur `main`, la CI crée alors le tag `v0.2.0` et une Release GitHub avec `Survivatica.exe`, l'archive Linux et des notes générées à partir des pull requests. Tant que la version ne change pas, aucune nouvelle Release n'est publiée.

</details>

## Limites connues

- **Blocs à rendu spécial** (coffres, panneaux, lits, bannières, têtes…) : géométrie approchée, le jeu les dessine avec des renderers d'entités.
- **Textures** : pas de teintes de biome ni d'animations (première image).
- **Nettoyage** : une pièce souterraine sans ouverture ni lumière est vue comme du remplissage (cocher « Garder les cavités fermées » ou y poser une lumière). Un mécanisme de redstone noyé dans un mur plein peut être retiré. Sous le niveau du sol choisi, ce qui touche le vide (quais, coques, piliers) est considéré comme enterré.
- **Découpage** : quelques îlots flottants restent (petits éléments accrochés à une partie construite plus tard) ; ils sont signalés.

<div align="center">
<sub>Survivatica · licence MIT · Minecraft est une marque de Mojang, ce projet n'y est pas affilié.</sub>
</div>
