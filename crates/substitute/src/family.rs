//! Block families: the same shapes declined in several materials (every wood
//! has planks, stairs, doors...; every dye colours wool, concrete...).
//! Consolidating a family keeps a few materials and moves the others to the
//! closest kept one, shape by shape.

use std::collections::HashMap;
use std::sync::OnceLock;

use litestudio_materials::BlockCatalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum FamilyId {
    Wood,
    Leaves,
    Stone,
    Colors,
    Glass,
}

impl FamilyId {
    pub const ALL: [FamilyId; 5] =
        [FamilyId::Wood, FamilyId::Leaves, FamilyId::Stone, FamilyId::Colors, FamilyId::Glass];
}

#[derive(Debug, Clone)]
pub struct Material {
    /// Stable key: `oak`, `white`, `stone_bricks`...
    pub key: &'static str,
    pub label: String,
    /// (shape, namespaced block id); the first one represents the material.
    pub shapes: Vec<(&'static str, String)>,
}

impl Material {
    pub fn block(&self, shape: &str) -> Option<&str> {
        self.shapes.iter().find(|(s, _)| *s == shape).map(|(_, id)| id.as_str())
    }

    /// Block standing for the whole material (planks, concrete, base stone...).
    pub fn representative(&self) -> &str {
        &self.shapes[0].1
    }
}

#[derive(Debug, Clone)]
pub struct Family {
    pub id: FamilyId,
    pub name: &'static str,
    pub description: &'static str,
    /// One target material for all the shapes of a source material (all of
    /// birch → spruce), rather than the closest colour shape by shape.
    pub consistent: bool,
    pub materials: Vec<Material>,
}

impl Family {
    pub fn material(&self, key: &str) -> Option<&Material> {
        self.materials.iter().find(|m| m.key == key)
    }
}

/// Where a block sits in the families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Membership {
    pub family: FamilyId,
    /// Index into `Family::materials`.
    pub material: usize,
    pub shape: &'static str,
}

pub struct Families {
    pub list: Vec<Family>,
    index: HashMap<String, Membership>,
}

impl Families {
    pub fn get(&self, id: FamilyId) -> &Family {
        self.list.iter().find(|f| f.id == id).expect("every family id is defined")
    }

    /// Family, material and shape of a namespaced block id.
    pub fn membership(&self, id: &str) -> Option<Membership> {
        self.index.get(id).copied()
    }
}

const WOODS: &[(&str, &str)] = &[
    ("oak", "Chêne"),
    ("spruce", "Sapin"),
    ("birch", "Bouleau"),
    ("jungle", "Acajou"),
    ("acacia", "Acacia"),
    ("dark_oak", "Chêne noir"),
    ("mangrove", "Palétuvier"),
    ("cherry", "Cerisier"),
    ("pale_oak", "Chêne pâle"),
    ("bamboo", "Bambou"),
    ("crimson", "Carmin"),
    ("warped", "Biscornu"),
];

const WOOD_SHAPES: &[(&str, &[&str])] = &[
    ("planks", &["{}_planks"]),
    ("log", &["{}_log", "{}_stem", "{}_block"]),
    ("wood", &["{}_wood", "{}_hyphae"]),
    ("stripped_log", &["stripped_{}_log", "stripped_{}_stem", "stripped_{}_block"]),
    ("stripped_wood", &["stripped_{}_wood", "stripped_{}_hyphae"]),
    ("stairs", &["{}_stairs"]),
    ("slab", &["{}_slab"]),
    ("fence", &["{}_fence"]),
    ("fence_gate", &["{}_fence_gate"]),
    ("door", &["{}_door"]),
    ("trapdoor", &["{}_trapdoor"]),
    ("button", &["{}_button"]),
    ("pressure_plate", &["{}_pressure_plate"]),
    ("sign", &["{}_sign"]),
    ("wall_sign", &["{}_wall_sign"]),
    ("hanging_sign", &["{}_hanging_sign"]),
    ("wall_hanging_sign", &["{}_wall_hanging_sign"]),
    ("shelf", &["{}_shelf"]),
];

const LEAVES: &[(&str, &str)] = &[
    ("oak", "Chêne"),
    ("spruce", "Sapin"),
    ("birch", "Bouleau"),
    ("jungle", "Acajou"),
    ("acacia", "Acacia"),
    ("dark_oak", "Chêne noir"),
    ("mangrove", "Palétuvier"),
    ("cherry", "Cerisier"),
    ("pale_oak", "Chêne pâle"),
    ("azalea", "Azalée"),
    ("flowering_azalea", "Azalée en fleurs"),
];

const DYES: &[(&str, &str)] = &[
    ("white", "Blanc"),
    ("light_gray", "Gris clair"),
    ("gray", "Gris"),
    ("black", "Noir"),
    ("brown", "Marron"),
    ("red", "Rouge"),
    ("orange", "Orange"),
    ("yellow", "Jaune"),
    ("lime", "Vert clair"),
    ("green", "Vert"),
    ("cyan", "Cyan"),
    ("light_blue", "Bleu clair"),
    ("blue", "Bleu"),
    ("purple", "Violet"),
    ("magenta", "Magenta"),
    ("pink", "Rose"),
];

const COLOR_SHAPES: &[(&str, &[&str])] = &[
    ("concrete", &["{}_concrete"]),
    ("wool", &["{}_wool"]),
    ("terracotta", &["{}_terracotta"]),
    ("glazed_terracotta", &["{}_glazed_terracotta"]),
    ("concrete_powder", &["{}_concrete_powder"]),
    ("carpet", &["{}_carpet"]),
    ("bed", &["{}_bed"]),
    ("candle", &["{}_candle"]),
];

const GLASS_SHAPES: &[(&str, &[&str])] = &[("block", &["{}_stained_glass"]), ("pane", &["{}_stained_glass_pane"])];

/// Masonry and natural stone, by base block. Stairs, slabs, walls... are
/// derived from the base name (`stone_bricks` → `stone_brick_stairs`).
const STONES: &[&str] = &[
    "stone",
    "cobblestone",
    "mossy_cobblestone",
    "smooth_stone",
    "stone_bricks",
    "mossy_stone_bricks",
    "cracked_stone_bricks",
    "chiseled_stone_bricks",
    "granite",
    "polished_granite",
    "diorite",
    "polished_diorite",
    "andesite",
    "polished_andesite",
    "calcite",
    "tuff",
    "polished_tuff",
    "tuff_bricks",
    "chiseled_tuff",
    "chiseled_tuff_bricks",
    "dripstone_block",
    "deepslate",
    "cobbled_deepslate",
    "polished_deepslate",
    "deepslate_bricks",
    "cracked_deepslate_bricks",
    "deepslate_tiles",
    "cracked_deepslate_tiles",
    "chiseled_deepslate",
    "sandstone",
    "smooth_sandstone",
    "cut_sandstone",
    "chiseled_sandstone",
    "red_sandstone",
    "smooth_red_sandstone",
    "cut_red_sandstone",
    "chiseled_red_sandstone",
    "bricks",
    "mud_bricks",
    "packed_mud",
    "prismarine",
    "prismarine_bricks",
    "dark_prismarine",
    "netherrack",
    "nether_bricks",
    "cracked_nether_bricks",
    "chiseled_nether_bricks",
    "red_nether_bricks",
    "basalt",
    "polished_basalt",
    "smooth_basalt",
    "blackstone",
    "polished_blackstone",
    "polished_blackstone_bricks",
    "cracked_polished_blackstone_bricks",
    "chiseled_polished_blackstone",
    "end_stone",
    "end_stone_bricks",
    "purpur_block",
    "purpur_pillar",
    "quartz_block",
    "smooth_quartz",
    "quartz_bricks",
    "quartz_pillar",
    "chiseled_quartz_block",
    "resin_bricks",
    "chiseled_resin_bricks",
];

const STONE_SHAPES: &[&str] = &["stairs", "slab", "wall", "fence", "button", "pressure_plate"];

fn ns(name: &str) -> String {
    format!("minecraft:{name}")
}

/// `{}_planks` with material `oak` → `oak_planks`; an empty material drops
/// the placeholder and its separator (`{}_terracotta` → `terracotta`).
fn fill(template: &str, material: &str) -> String {
    if material.is_empty() { template.replace("{}_", "").replace("_{}", "") } else { template.replace("{}", material) }
}

fn templated(
    catalog: &BlockCatalog,
    key: &'static str,
    label: &str,
    shapes: &[(&'static str, &[&str])],
) -> Option<Material> {
    let shapes: Vec<_> = shapes
        .iter()
        .filter_map(|(shape, templates)| {
            templates.iter().map(|t| fill(t, key)).find(|n| catalog.get(n).is_some()).map(|n| (*shape, ns(&n)))
        })
        .collect();
    (!shapes.is_empty()).then(|| Material { key, label: label.to_owned(), shapes })
}

fn explicit(catalog: &BlockCatalog, key: &'static str, label: &str, shapes: &[(&'static str, &str)]) -> Material {
    let shapes = shapes.iter().filter(|(_, n)| catalog.get(n).is_some()).map(|(s, n)| (*s, ns(n))).collect();
    Material { key, label: label.to_owned(), shapes }
}

/// `stone_bricks` → `stone_brick`, `quartz_block` → `quartz`.
fn stone_stem(base: &str) -> &str {
    if let Some(s) = base.strip_suffix("_block") {
        return s;
    }
    if base.ends_with("bricks") || base.ends_with("tiles") {
        return &base[..base.len() - 1];
    }
    base
}

fn stone(catalog: &BlockCatalog, base: &'static str) -> Option<Material> {
    catalog.get(base)?;
    let stem = stone_stem(base);
    let mut shapes = vec![("block", ns(base))];
    for shape in STONE_SHAPES {
        let n = format!("{stem}_{shape}");
        if catalog.get(&n).is_some() {
            shapes.push((*shape, ns(&n)));
        }
    }
    Some(Material { key: base, label: base.replace('_', " "), shapes })
}

fn build() -> Families {
    let c = BlockCatalog::embedded();
    let wood = WOODS.iter().filter_map(|(k, l)| templated(c, k, l, WOOD_SHAPES)).collect();
    let leaves = LEAVES.iter().filter_map(|(k, l)| templated(c, k, l, &[("leaves", &["{}_leaves"])])).collect();
    let mut colors: Vec<Material> = DYES.iter().filter_map(|(k, l)| templated(c, k, l, COLOR_SHAPES)).collect();
    colors.push(explicit(c, "plain", "Sans teinte", &[("terracotta", "terracotta"), ("candle", "candle")]));
    let mut glass = vec![
        explicit(c, "clear", "Verre", &[("block", "glass"), ("pane", "glass_pane")]),
        explicit(c, "tinted", "Verre teinté (fumé)", &[("block", "tinted_glass")]),
    ];
    glass.extend(DYES.iter().filter_map(|(k, l)| templated(c, k, l, GLASS_SHAPES)));
    let stones = STONES.iter().filter_map(|b| stone(c, b)).collect();

    let list = vec![
        Family {
            id: FamilyId::Wood,
            name: "Bois",
            description: "Planches, bûches, escaliers, dalles, barrières, portes, trappes, boutons, panneaux, étagères…",
            consistent: true,
            materials: wood,
        },
        Family {
            id: FamilyId::Leaves,
            name: "Feuillage",
            description: "Les feuilles des arbres : une ou deux essences au lieu de toutes.",
            consistent: true,
            materials: leaves,
        },
        Family {
            id: FamilyId::Stone,
            name: "Pierres et maçonnerie",
            description: "Pierre, briques, andésite, deepslate, grès, prismarine, quartz… avec leurs escaliers, dalles et murets.",
            consistent: true,
            materials: stones,
        },
        Family {
            id: FamilyId::Colors,
            name: "Couleurs",
            description: "Laine, béton, terracotta, poudre de béton, tapis, lits et bougies : 16 teintes.",
            consistent: false,
            materials: colors,
        },
        Family {
            id: FamilyId::Glass,
            name: "Verre",
            description: "Verre, verre teinté et vitres de couleur.",
            consistent: false,
            materials: glass,
        },
    ];
    let mut index = HashMap::new();
    for f in &list {
        for (mi, m) in f.materials.iter().enumerate() {
            for (shape, id) in &m.shapes {
                let previous = index.insert(id.clone(), Membership { family: f.id, material: mi, shape });
                debug_assert!(previous.is_none(), "{id} belongs to two families");
            }
        }
    }
    Families { list, index }
}

pub fn families() -> &'static Families {
    static CELL: OnceLock<Families> = OnceLock::new();
    CELL.get_or_init(build)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wood_family() {
        let f = families();
        let wood = f.get(FamilyId::Wood);
        assert_eq!(wood.materials.len(), 12);
        let oak = wood.material("oak").unwrap();
        assert_eq!(oak.representative(), "minecraft:oak_planks");
        assert_eq!(oak.block("stairs"), Some("minecraft:oak_stairs"));
        assert_eq!(wood.material("crimson").unwrap().block("log"), Some("minecraft:crimson_stem"));
        assert_eq!(wood.material("bamboo").unwrap().block("log"), Some("minecraft:bamboo_block"));
        assert_eq!(wood.material("bamboo").unwrap().block("wood"), None);
        let m = f.membership("minecraft:dark_oak_fence_gate").unwrap();
        assert_eq!((m.family, wood.materials[m.material].key, m.shape), (FamilyId::Wood, "dark_oak", "fence_gate"));
        assert_eq!(f.membership("minecraft:stripped_warped_hyphae").unwrap().shape, "stripped_wood");
    }

    #[test]
    fn stone_and_colors() {
        let f = families();
        let stone = f.get(FamilyId::Stone);
        let bricks = stone.material("stone_bricks").unwrap();
        assert_eq!(bricks.block("wall"), Some("minecraft:stone_brick_wall"));
        assert_eq!(stone.material("quartz_block").unwrap().block("stairs"), Some("minecraft:quartz_stairs"));
        assert_eq!(stone.material("nether_bricks").unwrap().block("fence"), Some("minecraft:nether_brick_fence"));
        assert_eq!(stone.material("stone").unwrap().block("button"), Some("minecraft:stone_button"));
        assert_eq!(stone.material("smooth_stone").unwrap().block("stairs"), None);
        let m = f.membership("minecraft:terracotta").unwrap();
        assert_eq!((m.family, m.shape), (FamilyId::Colors, "terracotta"));
        assert_eq!(f.membership("minecraft:glass_pane").unwrap().family, FamilyId::Glass);
        assert_eq!(f.membership("minecraft:red_stained_glass").unwrap().family, FamilyId::Glass);
        assert_eq!(f.get(FamilyId::Colors).material("red").unwrap().representative(), "minecraft:red_concrete");
        assert!(f.membership("minecraft:chest").is_none());
        let leaves = f.get(FamilyId::Leaves);
        assert_eq!(leaves.materials.len(), 11);
        assert_eq!(f.membership("minecraft:flowering_azalea_leaves").unwrap().family, FamilyId::Leaves);
    }

    #[test]
    fn every_member_is_a_real_block_in_one_family() {
        // `build` asserts uniqueness in debug builds; here check existence.
        let c = BlockCatalog::embedded();
        for fam in &families().list {
            for m in &fam.materials {
                assert!(!m.shapes.is_empty(), "{}", m.key);
                for (_, id) in &m.shapes {
                    assert!(c.get(id).is_some(), "{id}");
                }
            }
        }
    }
}
