use std::collections::BTreeSet;

use litestudio_mesh::appearance::block_color;

use crate::*;

fn rgb(id: &str) -> [u8; 3] {
    block_color(id.split_once(':').map_or(id, |(_, n)| n))
}

fn inv(items: &[(&str, u64)]) -> Vec<(String, u64)> {
    items.iter().map(|(id, n)| (format!("minecraft:{id}"), *n)).collect()
}

fn row<'a>(plan: &'a Plan, id: &str) -> &'a Row {
    plan.rows.iter().find(|r| r.source == format!("minecraft:{id}")).unwrap()
}

fn target(plan: &Plan, id: &str) -> Option<String> {
    row(plan, id).target.as_ref().map(|t| t.trim_start_matches("minecraft:").to_owned())
}

fn keep(keys: &[&str]) -> FamilyRule {
    FamilyRule { enabled: true, keep: keys.iter().map(|s| s.to_string()).collect(), targets: Default::default() }
}

#[test]
fn nothing_enabled_changes_nothing() {
    let i = inv(&[("stone", 10), ("oak_planks", 5), ("air", 100)]);
    let p = compute(&i, &Config::default(), &rgb);
    assert_eq!((p.types_before, p.types_after, p.blocks_changed, p.blocks_total), (2, 2, 0, 15));
    assert!(p.mapping().is_empty());
}

#[test]
fn one_wood_keeps_every_shape() {
    let i = inv(&[
        ("spruce_planks", 1000),
        ("birch_planks", 50),
        ("birch_stairs", 20),
        ("birch_log", 10),
        ("birch_wall_sign", 2),
        ("jungle_door", 4),
        ("bamboo_mosaic", 3),
    ]);
    let mut c = Config::default();
    c.families.insert(FamilyId::Wood, keep(&["spruce"]));
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "birch_planks").as_deref(), Some("spruce_planks"));
    assert_eq!(target(&p, "birch_stairs").as_deref(), Some("spruce_stairs"));
    assert_eq!(target(&p, "birch_log").as_deref(), Some("spruce_log"));
    assert_eq!(target(&p, "birch_wall_sign").as_deref(), Some("spruce_wall_sign"));
    assert_eq!(target(&p, "jungle_door").as_deref(), Some("spruce_door"));
    assert_eq!(target(&p, "bamboo_mosaic"), None, "not part of the family shapes");
    assert_eq!(row(&p, "birch_stairs").rule, Some(Rule::Family(FamilyId::Wood)));
    let wood = p.family(FamilyId::Wood).unwrap();
    let birch = wood.materials.iter().find(|m| m.key == "birch").unwrap();
    assert_eq!((birch.blocks, birch.types, birch.target), (82, 4, Some("spruce")));
}

#[test]
fn bark_variants_are_matched_on_their_own_texture() {
    // Oak planks look like birch planks, but oak bark looks like spruce bark.
    let colours = |id: &str| -> [u8; 3] {
        match id.trim_start_matches("minecraft:") {
            "oak_planks" | "oak_stairs" => [190, 150, 95],
            "birch_planks" | "birch_stairs" => [195, 155, 100],
            "spruce_planks" | "spruce_stairs" => [110, 80, 50],
            "oak_wood" | "oak_log" => [100, 80, 50],
            "birch_wood" | "birch_log" => [220, 220, 210],
            "spruce_wood" | "spruce_log" => [95, 75, 45],
            other => rgb(other),
        }
    };
    let i = inv(&[
        ("oak_planks", 50),
        ("oak_stairs", 20),
        ("oak_wood", 30),
        ("birch_planks", 500),
        ("spruce_planks", 500),
        ("birch_wood", 100),
        ("spruce_wood", 100),
    ]);
    let mut c = Config::default();
    c.families.insert(FamilyId::Wood, keep(&["birch", "spruce"]));
    let p = compute(&i, &c, &colours);
    assert_eq!(target(&p, "oak_planks").as_deref(), Some("birch_planks"));
    assert_eq!(target(&p, "oak_stairs").as_deref(), Some("birch_stairs"), "same texture as the planks");
    assert_eq!(target(&p, "oak_wood").as_deref(), Some("spruce_wood"), "bark matched on bark");
}

#[test]
fn wood_goes_to_the_closest_kept_wood_and_respects_forced_targets() {
    let i = inv(&[("dark_oak_planks", 10), ("spruce_planks", 100), ("pale_oak_planks", 100), ("birch_planks", 5)]);
    let mut c = Config::default();
    c.families.insert(FamilyId::Wood, keep(&["pale_oak", "dark_oak"]));
    let p = compute(&i, &c, &rgb);
    // spruce (dark brown) is closer to dark oak than to the almost white pale oak.
    assert_eq!(target(&p, "spruce_planks").as_deref(), Some("dark_oak_planks"));
    assert_eq!(target(&p, "birch_planks").as_deref(), Some("pale_oak_planks"));
    c.families.get_mut(&FamilyId::Wood).unwrap().targets.insert("spruce".into(), "pale_oak".into());
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "spruce_planks").as_deref(), Some("pale_oak_planks"));
    assert_eq!(p.types_after, 2);
}

#[test]
fn missing_shape_is_reported() {
    let i = inv(&[("andesite_wall", 10), ("smooth_stone", 100)]);
    let mut c = Config::default();
    c.families.insert(FamilyId::Stone, keep(&["smooth_stone"]));
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "andesite_wall"), None);
    assert_eq!(row(&p, "andesite_wall").note, Some(Note::NoEquivalent(FamilyId::Stone)));
    let u = p.family(FamilyId::Stone).unwrap();
    assert_eq!(u.materials.iter().find(|m| m.key == "andesite").unwrap().unmatched, 10);
}

#[test]
fn colours_match_shape_by_shape() {
    let i = inv(&[("orange_wool", 10), ("red_wool", 100), ("yellow_concrete", 5), ("white_wool", 50)]);
    let mut c = Config::default();
    c.families.insert(FamilyId::Colors, keep(&["red", "white"]));
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "orange_wool").as_deref(), Some("red_wool"));
    assert!(target(&p, "yellow_concrete").unwrap().ends_with("_concrete"));
}

#[test]
fn variants_fold_then_families_apply() {
    let i = inv(&[("stripped_birch_log", 10), ("cracked_stone_bricks", 7), ("polished_andesite", 3), ("oak_log", 50)]);
    let mut c = Config::default();
    c.variants.enabled = true;
    c.families.insert(FamilyId::Wood, keep(&["oak"]));
    let p = compute(&i, &c, &rgb);
    let r = row(&p, "stripped_birch_log");
    assert_eq!(r.target.as_deref(), Some("minecraft:oak_log"));
    assert_eq!(r.steps.len(), 2);
    assert_eq!(r.steps[0], (Rule::Variant, "minecraft:birch_log".into()));
    assert_eq!(target(&p, "cracked_stone_bricks").as_deref(), Some("stone_bricks"));
    assert_eq!(target(&p, "polished_andesite"), None, "polished is off by default");
}

#[test]
fn rare_blocks_take_a_similar_common_block_of_the_same_form() {
    let i = inv(&[
        ("stone", 5000),
        ("andesite", 20),
        ("red_concrete", 3000),
        ("lime_wool", 4),
        ("stone_stairs", 800),
        ("cobblestone_stairs", 6),
        ("glowstone", 2),
        ("chest", 1),
        ("gravel", 400),
    ]);
    let c = Config {
        rare: RareRule { enabled: true, threshold: 100, min_similarity: 0.8, merge_rare: false },
        ..Config::default()
    };
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "andesite").as_deref(), Some("stone"));
    assert_eq!(target(&p, "cobblestone_stairs").as_deref(), Some("stone_stairs"), "stairs stay stairs");
    assert_eq!(target(&p, "lime_wool"), None, "nothing green enough");
    assert!(matches!(row(&p, "lime_wool").note, Some(Note::NoSimilar { nearest: Some(_) })));
    assert_eq!(target(&p, "glowstone"), None, "light sources only become light sources");
    assert_eq!(row(&p, "chest").note, Some(Note::Protected));
    assert!(!p.rows.iter().any(|r| r.target.as_deref() == Some("minecraft:gravel")), "never a falling block");
}

#[test]
fn rare_blocks_can_merge_together() {
    let i = inv(&[("stone", 10), ("andesite", 30), ("cobblestone", 20)]);
    let c = Config {
        rare: RareRule { enabled: true, threshold: 100, min_similarity: 0.7, merge_rare: true },
        ..Config::default()
    };
    let p = compute(&i, &c, &rgb);
    assert_eq!(p.types_after, 1);
    assert_eq!(p.result()[0], ("minecraft:andesite".to_owned(), 60, p.result()[0].2.clone()));
}

#[test]
fn rare_merges_never_chain_past_the_similarity_limit() {
    // Greys 30 apart: white → light grey and light grey → grey are each
    // within the limit (OKLab ≈ 0.10), white → grey (≈ 0.20) is not.
    let grey = |id: &str| match id {
        "minecraft:white_wool" => [100; 3],
        "minecraft:light_gray_wool" => [130; 3],
        "minecraft:gray_wool" => [160; 3],
        _ => [0, 255, 0],
    };
    let i = inv(&[("white_wool", 1), ("light_gray_wool", 2), ("gray_wool", 1000)]);
    let c = Config {
        rare: RareRule { enabled: true, threshold: 100, min_similarity: 0.7, merge_rare: true },
        ..Config::default()
    };
    let p = compute(&i, &c, &grey);
    for r in p.rows.iter().filter(|r| r.changed()) {
        assert!(r.similarity.unwrap() >= 0.7, "{} → {:?} at {:?}", r.source, r.target, r.similarity);
    }
    assert_eq!(target(&p, "white_wool").as_deref(), Some("light_gray_wool"));
    assert_eq!(target(&p, "light_gray_wool"), None, "moving would take white wool too far");
    assert!(matches!(row(&p, "light_gray_wool").note, Some(Note::NoSimilar { .. })));

    // Without the absorbed type, light grey moves to grey as before.
    let p = compute(&inv(&[("light_gray_wool", 2), ("gray_wool", 1000)]), &c, &grey);
    assert_eq!(target(&p, "light_gray_wool").as_deref(), Some("gray_wool"));
}

#[test]
fn modded_blocks_are_never_replaced_nor_used() {
    let i = vec![
        ("mymod:stone".to_owned(), 3),
        ("mymod:cracked_stone_bricks".to_owned(), 2),
        ("minecraft:andesite".to_owned(), 5),
        ("minecraft:stone".to_owned(), 5000),
        ("mymod:granite".to_owned(), 9000),
    ];
    let mut c = Config {
        rare: RareRule { enabled: true, threshold: 100, min_similarity: 0.0, merge_rare: true },
        ..Config::default()
    };
    c.variants.enabled = true;
    c.variants.variants = Variant::ALL.into_iter().collect();
    let p = compute(&i, &c, &rgb);
    let by_id = |id: &str| p.rows.iter().find(|r| r.source == id).unwrap();
    assert_eq!(by_id("mymod:stone").target, None);
    assert_eq!(by_id("mymod:stone").note, Some(Note::Protected));
    assert_eq!(by_id("mymod:cracked_stone_bricks").target, None, "no vanilla base");
    assert_eq!(by_id("minecraft:andesite").target.as_deref(), Some("minecraft:stone"), "not into mymod:granite");
    let s = suggestions("minecraft:andesite", ["mymod:granite", "minecraft:stone"], &rgb);
    assert_eq!(s.len(), 1);
}

#[test]
fn manual_choices_win() {
    let i = inv(&[("stone", 10), ("andesite", 5), ("dirt", 3), ("oak_planks", 9)]);
    let mut c = Config {
        rare: RareRule { enabled: true, threshold: 100, min_similarity: 0.0, merge_rare: true },
        ..Config::default()
    };
    c.overrides.insert("minecraft:andesite".into(), Override::Keep);
    c.overrides.insert("minecraft:dirt".into(), Override::Replace(AIR.into()));
    c.overrides.insert("minecraft:oak_planks".into(), Override::Replace("minecraft:spruce_planks".into()));
    let p = compute(&i, &c, &rgb);
    assert_eq!(target(&p, "andesite"), None);
    assert_eq!(row(&p, "andesite").note, Some(Note::Kept));
    assert_eq!(target(&p, "dirt").as_deref(), Some("air"));
    assert_eq!(target(&p, "oak_planks").as_deref(), Some("spruce_planks"));
    assert_eq!(row(&p, "oak_planks").rule, Some(Rule::Manual));
    // stone is rare and may merge into andesite, which stays anyway (kept).
    assert_eq!(target(&p, "stone").as_deref(), Some("andesite"));
    assert!(!p.result().iter().any(|(id, ..)| id == AIR));
}

#[test]
fn presets_keep_the_most_used_materials() {
    let i = inv(&[("oak_planks", 500), ("spruce_planks", 300), ("birch_planks", 100), ("stone", 10_000)]);
    let c = preset(Preset::Strong, &i, &Config::default(), &rgb);
    assert_eq!(c.family(FamilyId::Wood).keep, BTreeSet::from(["oak".to_owned()]));
    assert!(c.variants.enabled && c.rare.enabled);
    let c = preset(Preset::Balanced, &i, &Config::default(), &rgb);
    assert_eq!(c.family(FamilyId::Wood).keep.len(), 2);
    assert!(!c.families.contains_key(&FamilyId::Stone));
}

#[test]
fn suggestions_rank_compatible_blocks() {
    let pool = [
        "minecraft:stone",
        "minecraft:andesite",
        "minecraft:oak_stairs",
        "minecraft:glowstone",
        "minecraft:white_wool",
    ];
    let s = suggestions("minecraft:cobblestone", pool, &rgb);
    let ids: Vec<&str> = s.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] == "minecraft:stone" || ids[0] == "minecraft:andesite");
    assert!(s.windows(2).all(|w| w[0].1 >= w[1].1));
}

/// Apply the aggressive preset to a real schematic: no block lost, every
/// property the new block also has keeps its value.
#[test]
fn applying_a_plan_keeps_blocks_and_metadata() {
    use litestudio_materials::BlockCatalog;
    use litestudio_schematic::{BlockState, Litematic, Structure};

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../shématics/Temple Piramyde Final.litematic");
    let Ok(lit) = Litematic::read(path) else { return };
    let mut s = Structure::from_litematic(&lit).unwrap();
    let mut counts = std::collections::BTreeMap::<String, u64>::new();
    for &st in &s.states {
        *counts.entry(s.palette[st as usize].id().to_owned()).or_default() += 1;
    }
    let inventory: Vec<(String, u64)> = counts.into_iter().collect();
    let config = preset(Preset::Strong, &inventory, &Config::default(), &rgb);
    let plan = compute(&inventory, &config, &rgb);
    assert!(plan.types_after < plan.types_before);
    let mapping = plan.mapping();
    let catalog = BlockCatalog::embedded();
    let before_count = s.block_count();
    let before: Vec<BlockState> =
        s.positions.iter().zip(&s.states).map(|(_, &st)| s.palette[st as usize].clone()).collect();
    let report = s.map_states(|st| mapping.get(st.id()).map(|t| catalog.convert(st, t)));
    assert_eq!(s.block_count(), before_count);
    assert_eq!(report.changed as u64, plan.blocks_changed);
    for (old, &st) in before.iter().zip(&s.states) {
        let new = &s.palette[st as usize];
        // Legacy or modded ids are left as they are.
        let Some(def) = catalog.get(new.id()) else { continue };
        for p in &def.properties {
            if let Some(v) = old.prop(&p.name)
                && p.values.iter().any(|x| x == v)
            {
                assert_eq!(new.prop(&p.name), Some(v), "{old} -> {new}");
            }
        }
    }
    let types: std::collections::HashSet<&str> = s.states.iter().map(|&st| s.palette[st as usize].id()).collect();
    assert_eq!(types.len(), plan.types_after);
}

#[test]
fn rules_survive_saving_and_old_saves_load() {
    let mut c = Config::default();
    c.families.insert(FamilyId::Wood, keep(&["spruce"]));
    c.overrides.insert("minecraft:dirt".into(), Override::Keep);
    c.rare.threshold = 123;
    let json = serde_json::to_string(&c).unwrap();
    let back: Config = serde_json::from_str(&json).unwrap();
    assert_eq!(back, c);
    // A save from an older version, with fields missing, still loads.
    let old: Config = serde_json::from_str(r#"{"rare":{"threshold":7}}"#).unwrap();
    assert_eq!(old.rare.threshold, 7);
    assert_eq!(old.rare.min_similarity, Config::default().rare.min_similarity);
}
