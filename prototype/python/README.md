# litesplit — découper une schematic Litematica pour la construire en Survie

`litesplit` prend un `.litematic` et produit **un seul `.litematic` contenant
`Region_001 … Region_N`**. Chaque région :

- est une **boîte** (une sous-région Litematica normale), sans chevauchement avec les autres ;
- demande **au plus 1 728 slots** de matériaux (64 shulkers × 27), avec les vraies stack sizes 1.21+ ;
- est **construisible d'une traite** : une zone compacte, jamais posée au-dessus d'une région pas encore construite.

La réunion des régions redonne **exactement** la schematic d'origine. C'est vérifié
automatiquement à chaque découpage, et aussi par un lecteur indépendant (Litemapy) dans les tests.

## Installation

```bash
cd litematic-survival
python3 -m venv .venv
.venv/bin/pip install -e ".[dev]"
```

## Utilisation

```bash
.venv/bin/litesplit split "shématics/Temple Piramyde Final.litematic" -o temple_survival.litematic --details
```

Options utiles :

| option | effet |
|---|---|
| `--capacity 1728` | slots disponibles par étape |
| `--details` | liste des matériaux de chaque région |
| `--report r.json` | même rapport en JSON |
| `--split-files DIR` | *fallback* : en plus, un `.litematic` par région |
| `--max-span 64` | limite l'étendue X/Z d'une région (pour éviter les trajets longs) |
| `--fluids bucket` | compte l'eau/la lave sources comme des seaux (par défaut : ignorées, car renouvelables) |
| `--fast` | une seule passe au lieu de 4 (multi-start) |

```bash
.venv/bin/litesplit materials fichier.litematic      # matériaux / slots de chaque région existante
.venv/bin/litesplit verify original.litematic decoupe.litematic --capacity 1728
.venv/bin/pytest -q                                  # 47 tests
```

**Dans Litematica** : charge le fichier, crée le placement, puis dans *Placement settings → Sub-region placements*,
désactive toutes les régions sauf `Region_001`. Construis-la, puis active la suivante, et ainsi de suite.
Le nom des régions donne l'ordre de construction.

Exemple de sortie (`--details`) :

```
Region_002  25x1x20 at (-24, -1, -4)
  Blocks: 497
  Slots: 11 / 15
    minecraft:dirt                           qty       134  stack 64  slots     3
    minecraft:stone                          qty       118  stack 64  slots     2
```

---

## Conception

### 1. Pourquoi des boîtes disjointes qui pavent la schematic

Une sous-région Litematica est forcément une boîte. Si les régions sont des boîtes disjointes qui
pavent la boîte englobante :

- l'exactitude est garantie **par construction** (chaque position appartient à exactement une région,
  air compris, donc le vérificateur de Litematica garde aussi ses contrôles « ce bloc doit être de l'air ») ;
- chaque région est un volume compact : on ne peut pas avoir « Y 0–10 plus quelques blocs à Y 30 »
  dans des colonnes qui n'appartiennent pas à la région.

Des régions qui se chevauchent (une boîte englobante par groupe de blocs arbitraire) seraient ambiguës
dans Litematica, car l'air d'une région recouvrirait les blocs d'une autre. Je les ai écartées.

### 2. Approches comparées

| approche | verdict |
|---|---|
| **Couches Y (sweep)** | simple, mais une très grande construction se retrouve en couches de 1 bloc couvrant toute la surface, avec des allers-retours énormes. C'est un cas particulier de l'approche retenue. |
| **Bin packing par matériau** | optimal en slots, mais sans aucune cohérence spatiale. Rejeté, comme demandé. |
| **Flood fill / composantes connexes** | utile pour séparer des bâtiments éloignés, mais une composante peut faire 10× la capacité et il faut quand même la découper. Envisageable plus tard comme pré-découpage. |
| **Clustering (k-means…)** | donne des formes non convexes, donc des boîtes qui se chevauchent. Ne garantit pas la capacité. |
| **Octree** | découpe au milieu, sans tenir compte des matériaux : beaucoup de régions sous-remplies. |
| **Découpage guillotine adaptatif (retenu)** | boîtes disjointes, plan de coupe choisi parmi *toutes* les positions X/Y/Z selon un coût qui voit les vrais slots. Couches Y, colonnes et quartiers en sont des cas particuliers, choisis selon la forme de la construction. |

### 3. Algorithme (`partition.py`)

1. On part de la boîte englobante. Si elle tient (≤ capacité), c'est une région.
2. Sinon, pour chaque axe, un `bincount` donne l'histogramme des matériaux **par tranche**. Une somme
   cumulée donne alors, pour **chaque plan de coupe possible**, les quantités exactes de chaque côté, et
   les slots sont recalculés avec `ceil(q / stack)` sur les quantités fusionnées. Les 32 + 32 stone de
   ton exemple comptent donc bien pour 1 slot. Coût : O(blocs + longueur × matériaux) par axe.
3. Chaque coupe reçoit un score :

```
score = 1000 × (n_gauche + n_droite)          # régions estimées : objectif principal
      + w_balance × |charge_g − charge_d|      # charge en slots égale par région
      + w_shape   × (forme_g + forme_d)        # pénalise les bandes fines et allongées en X/Z
      + w_gap     × (trous_g + trous_d)        # couches Y vides au milieu d'une région (= morceaux flottants)
      − y_bonus   × [coupe horizontale]        # légère préférence pour des « étages »
avec n = ceil(slots / (capacité × fill)), ou 1 si le côté tient déjà
```

   On garde la meilleure coupe et on recommence sur les deux moitiés.

4. **Fusion** : deux régions voisines qui partagent une face entière et tiennent ensemble sont fusionnées.
5. **Multi-start** : on relance avec `fill` ∈ {0,98 ; 0,95 ; 0,92 ; 0,88} et on garde le moins de régions,
   puis la meilleure qualité de forme.
6. **Ordre de construction** : tri topologique sur la relation « A est sous B et leurs emprises se recouvrent »,
   donc on ne construit jamais au-dessus d'une région pas encore faite. Parmi les régions disponibles, on prend
   la plus proche de la précédente.

Le compromis « nombre de régions contre cohérence » est réglé par le poids `1000` : le nombre de régions
prime toujours, et la forme ne départage que les découpages à nombre égal. Remplir à 100 % n'est pas
recherché : à nombre égal, on préfère des régions équilibrées et bien formées.

**Borne inférieure** : `ceil(slots_totaux / capacité)`, car fusionner ne fait jamais perdre de slots. La CLI
l'affiche. Résultats mesurés :

| schematic | capacité | régions | borne inf. |
|---|---|---|---|
| Temple Pyramide (79k blocs) | 300 | 5 | 5 |
| Temple Pyramide | 120 | 13 | 11 |
| Ville synthétique 400×100×400 (1,7 M blocs) | 1 728 | 17 | 16 |
| Ville synthétique 800×128×800 (8,3 M blocs) | 1 728 | 77 | ≥ 76 |

### 4. Performances

- Les blocs sont stockés de façon creuse (positions + id d'état, 16 octets par bloc). Chaque niveau de l'arbre
  touche chaque bloc une fois, en NumPy : **O(N log R)**. La fusion et l'ordre de construction coûtent O(R²),
  avec R de l'ordre de la centaine.
- Mesures (une machine, Python 3.13, NumPy 2.5) :
  - 1,7 M blocs : 4,5 s pour une passe, 9 s avec le multi-start ;
  - 8,3 M blocs (volume de 82 M) : 61 s au total (lecture, 4 passes, écriture), vérification 20 s, pic de RAM 1,9 Go.
- Pistes d'optimisation : réutiliser les niveaux hauts entre les passes du multi-start, coordonnées en `int16`,
  décodage par morceaux pour réduire la RAM, multi-start en parallèle.

### 5. Litemapy : ce que j'utilise et ses limites

J'utilise l'API publique de Litemapy pour `BlockState` (lecture/écriture NBT, identifiants),
`TileEntity` / `Entity` (`from_nbt`, `.position`) et comme **oracle indépendant dans les tests**
(`litemapy_backend.py` relit chaque fichier produit et doit voir exactement les blocs d'origine).

Limites constatées dans Litemapy 0.11.0b0 (dernière version) :

1. **Performances** : `Region.from_nbt` / `to_nbt` décodent et encodent le tableau de blocs avec une boucle
   Python par voxel (`LitematicaBitArray`), et `region[x,y,z] = …` fait une recherche linéaire dans la palette.
   Sur la pyramide : 1,16 s contre 0,05 s ici. Cela devient des minutes sur des dizaines de millions de voxels.
   → Seul le tableau de blocs est (dé)codé en NumPy (`bitarray.py`), et un test vérifie qu'il est identique
   bit à bit à l'implémentation de Litemapy.
2. **Pas d'accès public en masse** au tableau d'indices d'une région : il faudrait passer par l'attribut privé
   `_Region__blocks`. J'ai préféré décoder moi-même.
3. **Valeurs par défaut anciennes** : `Schematic()` écrit `MinecraftDataVersion = 2975` (1.18.2) et `Version = 6`.
   Un fichier 1.21 réécrit avec ces valeurs ferait passer à Litematica un DataFixer 1.18 → 1.21 sur des blocs
   déjà 1.21. → La sortie **reprend la Version, la SubVersion et la DataVersion du fichier d'entrée**.
4. Rien de bloquant pour la 1.21 côté format : les états de blocs sont des chaînes, et la lecture d'un fichier
   Version 7 fonctionne.

Alternatives regardées : Amulet-Core (lourd, orienté mondes), mcschematic (format `.schem` uniquement).
Pour le `.litematic` en Python, Litemapy reste la meilleure base.

### 6. Matériaux et stack sizes

- `get_max_stack_size(item_id)` lit un JSON **généré** depuis
  [PrismarineJS/minecraft-data](https://github.com/PrismarineJS/minecraft-data) (1.21.11 : 1 505 items,
  stacks de 64, 16 et 1). Pour mettre à jour : `python tools/update_minecraft_data.py <version>`.
- Correspondance bloc → item (`BlockItemResolver`) : les dalles doubles comptent 2, la moitié haute des portes
  et des plantes hautes et la tête des lits comptent 0, `candles`/`pickles`/`eggs`/`layers`/`flower_amount`
  donnent la quantité, `*_wall_*` donne l'item posé au sol, un pot avec plante donne un pot plus la plante,
  et les blocs techniques (portail, feu, `piston_head`…) ne coûtent rien.
  Un test vérifie que **les 1 166 blocs de la 1.21.11** donnent tous un item connu.
- Anciens IDs (tes fichiers sont en 1.18–1.19) : `grass` → `short_grass`, `grass_path` → `dirt_path`,
  `chain` → `iron_chain`.

### 7. Limites de cette v1 / suite possible

- Pas de physique (gravité, supports, redstone, eau) : seule la règle « pas de région au-dessus d'une région
  non construite » est appliquée.
- Les blocs `waterlogged` ne comptent pas de seau, les faces multiples (lichen, vignes) comptent 1, et les
  entités (cadres, armor stands) ne sont pas comptées. Le comptage peut donc différer légèrement de la
  Material List de Litematica.
- Si les régions d'origine se chevauchent avec des blocs différents au même endroit, le programme s'arrête
  avec une erreur claire.
- Non vérifié en jeu : que la Material List de Litematica ne compte que les sous-régions activées.
  Le rapport de `litesplit` ne dépend pas de ce point.
