//! Tests against the official 1.21.11 client jar
//! (`~/.cache/litestudio/versions/1.21.11.jar`). Ignored by default so that
//! they never pass without running; with the jar in place, run them with
//! `cargo test -p litestudio-assets -- --ignored`.

use std::path::PathBuf;
use std::time::Instant;

use litestudio_assets::{ResourcePacks, bake_palette, item_icon};
use litestudio_mesh::model::{BakedBlock, BakedPalette, Dir, RenderLayer};
use litestudio_schematic::BlockState;

fn jar() -> Option<PathBuf> {
    let p = litestudio_assets::install::cache_dir().join("versions/1.21.11.jar");
    p.is_file().then_some(p)
}

fn packs() -> ResourcePacks {
    let j = jar().expect("1.21.11 client jar not found in the cache (see the module docs)");
    ResourcePacks::open(&[j]).unwrap()
}

fn all_block_names() -> Vec<String> {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../materials/data/minecraft_1.21.11.json")).unwrap();
    data["blocks"].as_array().unwrap().iter().map(|b| b.as_str().unwrap().to_owned()).collect()
}

fn st(id: &str, props: &[(&str, &str)]) -> BlockState {
    BlockState::new(id, props.iter().copied())
}

fn bake(p: &ResourcePacks, s: BlockState) -> (BakedBlock, BakedPalette) {
    let pal = bake_palette(p, &[BlockState::air(), s]);
    (pal.blocks[1].clone(), pal)
}

fn tex(pal: &BakedPalette, layer: u16) -> &str {
    &pal.textures.names[layer as usize]
}

#[test]
#[ignore = "needs a Minecraft client jar"]
fn every_block_bakes() {
    let p = packs();
    let mut palette = vec![BlockState::air()];
    palette.extend(all_block_names().iter().map(|n| BlockState::simple(n)));
    let t = Instant::now();
    let pal = bake_palette(&p, &palette);
    let elapsed = t.elapsed();
    let (mut cube, mut quads, mut invisible, mut flat) = (0, 0, 0, 0);
    let white = pal.textures.names.iter().position(|n| n == "litestudio:white").map(|i| i as u16);
    let mut flat_names = Vec::new();
    for (b, s) in pal.blocks.iter().zip(&palette).skip(1) {
        match (&b.cube, b.layer) {
            (_, RenderLayer::Invisible) => invisible += 1,
            (Some(_), _) => cube += 1,
            (None, _) => quads += 1,
        }
        let uses_white = b.cube.iter().flatten().any(|f| Some(f.texture) == white)
            || b.quads.iter().any(|q| Some(q.texture) == white);
        if uses_white {
            flat += 1;
            flat_names.push(s.name().to_owned());
        }
    }
    println!(
        "{} states baked in {elapsed:.1?}: {cube} cubes, {quads} quad models, {invisible} invisible, {flat} flat-colour fallbacks; {} texture layers of {}px, {} tints",
        palette.len() - 1,
        pal.textures.layers.len(),
        pal.textures.size,
        pal.tints.len()
    );
    println!("flat fallbacks: {flat_names:?}");
    assert!(cube > 300 && quads > 300);
}

#[test]
#[ignore = "needs a Minecraft client jar"]
fn typical_palette_bakes_fast() {
    let p = packs();
    let names = all_block_names();
    let palette: Vec<BlockState> =
        std::iter::once(BlockState::air()).chain(names.iter().take(300).map(|n| BlockState::simple(n))).collect();
    let t = Instant::now();
    bake_palette(&p, &palette);
    let e = t.elapsed();
    println!("300 states: {e:.1?}");
    assert!(e.as_millis() < 1000, "{e:?}");
}

#[test]
#[ignore = "needs a Minecraft client jar"]
fn hand_picked_states() {
    let p = packs();

    let (b, pal) = bake(&p, st("stone", &[]));
    assert!(b.occludes && b.layer == RenderLayer::Solid);
    assert_eq!(tex(&pal, b.cube.unwrap()[0].texture), "minecraft:block/stone");

    let (b, pal) = bake(&p, st("oak_log", &[("axis", "x")]));
    let f = b.cube.expect("log is a cube");
    assert_eq!(tex(&pal, f[Dir::East as usize].texture), "minecraft:block/oak_log_top");
    assert_eq!(tex(&pal, f[Dir::Up as usize].texture), "minecraft:block/oak_log");

    let (b, pal) = bake(&p, st("grass_block", &[("snowy", "false")]));
    let f = b.cube.expect("grass block composited into a cube");
    assert!(b.occludes);
    assert!(tex(&pal, f[Dir::North as usize].texture).starts_with("litestudio:composite/"));
    assert_eq!(pal.tints[f[Dir::Up as usize].tint as usize], [0x91, 0xBD, 0x59]);

    let (b, _) = bake(
        &p,
        st("oak_stairs", &[("facing", "east"), ("half", "bottom"), ("shape", "straight"), ("waterlogged", "false")]),
    );
    assert!(b.cube.is_none() && !b.quads.is_empty() && b.layer == RenderLayer::Solid);

    let (b, _) = bake(&p, st("oak_slab", &[("type", "double")]));
    assert!(b.cube.is_some() && b.occludes);
    let (b, _) = bake(&p, st("oak_slab", &[("type", "top")]));
    assert!(b.quads.iter().all(|q| q.positions.iter().all(|v| v[1] >= 0.5)));

    let (b, _) = bake(&p, st("glass", &[]));
    assert!(b.layer == RenderLayer::Cutout && b.cube.is_some() && !b.occludes);
    let (b, _) = bake(&p, st("red_stained_glass", &[]));
    assert_eq!(b.layer, RenderLayer::Translucent);
    let (pane_none, _) = bake(&p, st("glass_pane", &[]));
    let (pane_ns, _) = bake(&p, st("glass_pane", &[("north", "true"), ("south", "true")]));
    assert!(pane_ns.quads.len() > pane_none.quads.len());

    let (fence_post, _) = bake(&p, st("oak_fence", &[]));
    let (fence_east, _) = bake(&p, st("oak_fence", &[("east", "true"), ("north", "false")]));
    assert!(fence_east.quads.len() > fence_post.quads.len());

    let (b, pal) = bake(&p, st("oak_leaves", &[("persistent", "true")]));
    assert_eq!(b.layer, RenderLayer::Cutout);
    assert_eq!(pal.tints[b.cube.unwrap()[0].tint as usize], [0x77, 0xAB, 0x2F]);

    let (b, pal) = bake(&p, st("redstone_wire", &[("power", "15"), ("north", "side"), ("south", "side")]));
    assert!(b.quads.iter().any(|q| pal.tints[q.tint as usize] == [255, 50, 0]));

    let (b, pal) = bake(&p, st("water", &[("level", "0")]));
    assert_eq!(b.layer, RenderLayer::Translucent);
    assert_eq!(tex(&pal, b.cube.unwrap()[0].texture), "minecraft:block/water_still");

    let (b, pal) = bake(&p, st("chest", &[("facing", "north"), ("type", "single")]));
    assert!(!b.quads.is_empty());
    assert_eq!(tex(&pal, b.quads[0].texture), "minecraft:block/oak_planks");
    let (b, pal) = bake(&p, st("oak_sign", &[("rotation", "4")]));
    assert!(!b.quads.is_empty() && tex(&pal, b.quads[0].texture) == "minecraft:block/oak_planks");
    let (b, pal) = bake(&p, st("red_bed", &[("part", "foot"), ("facing", "north")]));
    assert_eq!(tex(&pal, b.quads[0].texture), "minecraft:block/red_wool");

    let (lower, _) =
        bake(&p, st("oak_door", &[("facing", "north"), ("half", "lower"), ("hinge", "left"), ("open", "false")]));
    // Vanilla oak door textures are fully opaque, so Solid is right here.
    assert!(lower.layer != RenderLayer::Translucent && lower.cube.is_none() && lower.quads.len() == 5);

    let (b, _) = bake(&p, st("torch", &[]));
    assert!(!b.quads.is_empty() && b.layer == RenderLayer::Cutout);
    let (b, _) = bake(&p, st("wall_torch", &[("facing", "east")]));
    assert!(b.quads.iter().any(|q| q.cullface.is_none()));

    let (b, _) = bake(&p, st("air", &[]));
    assert_eq!(b.layer, RenderLayer::Invisible);
    let (b, _) = bake(&p, st("barrier", &[]));
    assert_eq!(b.layer, RenderLayer::Invisible);
}

#[test]
#[ignore = "needs a Minecraft client jar"]
fn icons_resolve() {
    let p = packs();
    for item in [
        "stone",
        "grass_block",
        "oak_stairs",
        "oak_fence",
        "glass",
        "torch",
        "diamond_sword",
        "redstone",
        "water_bucket",
        "chest",
        "red_bed",
        "oak_sign",
        "leather_helmet",
        "potion",
    ] {
        let icon = item_icon(&p, item, 32).unwrap_or_else(|| panic!("no icon for {item}"));
        assert!(icon.pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0), "{item} icon is empty");
    }
}
