//! Contact sheet of inventory icons, to eyeball the icon renderer:
//! `cargo run --release -p litestudio-assets --example icon_sheet -- <client.jar> <out.png> [size]`
use std::path::PathBuf;
use std::time::Instant;

use litestudio_assets::{ResourcePacks, item_icon};

const ITEMS: &[&str] = &[
    "stone",
    "grass_block",
    "dirt",
    "cobblestone",
    "oak_planks",
    "oak_log",
    "birch_log",
    "oak_leaves",
    "glass",
    "white_stained_glass",
    "red_wool",
    "bricks",
    "furnace",
    "crafting_table",
    "bookshelf",
    "tnt",
    "oak_stairs",
    "stone_brick_stairs",
    "oak_slab",
    "oak_fence",
    "cobblestone_wall",
    "glass_pane",
    "iron_bars",
    "oak_door",
    "oak_trapdoor",
    "ladder",
    "torch",
    "lantern",
    "redstone_torch",
    "lever",
    "stone_button",
    "rail",
    "chest",
    "ender_chest",
    "red_bed",
    "oak_sign",
    "white_banner",
    "shulker_box",
    "skeleton_skull",
    "flower_pot",
    "diamond_sword",
    "iron_pickaxe",
    "bow",
    "apple",
    "redstone",
    "water_bucket",
    "lava_bucket",
    "leather_helmet",
    "potion",
    "ender_pearl",
    "poppy",
    "dandelion",
    "sugar_cane",
    "wheat_seeds",
    "oak_sapling",
    "lily_pad",
    "hopper",
    "anvil",
    "cauldron",
    "beacon",
    "observer",
    "piston",
    "campfire",
    "scaffolding",
];

fn items_len_hint(args: &[String]) -> u32 {
    if args.len() > 4 { (args.len() - 4) as u32 } else { 8 }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let packs = ResourcePacks::open(&[PathBuf::from(&args[1])]).expect("open resources");
    let size: u32 = args.get(3).map_or(48, |s| s.parse().unwrap());
    // Optional explicit item list after the size.
    let custom: Vec<&str> = args.iter().skip(4).map(String::as_str).collect();
    let items: &[&str] = if custom.is_empty() { ITEMS } else { &custom };
    let cols = 8u32.min(items_len_hint(&args));
    let rows = (items.len() as u32).div_ceil(cols);
    let pad = 4;
    let cell = size + pad * 2;
    let (w, h) = (cols * cell, rows * cell);
    let mut sheet = vec![0u8; (w * h * 4) as usize];
    for (i, px) in sheet.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) / cell, (i as u32 / w) / cell);
        let v = if (x + y) % 2 == 0 { 139 } else { 120 }; // inventory-like grey
        px.copy_from_slice(&[v, v, v, 255]);
    }
    let t = Instant::now();
    for (i, item) in items.iter().enumerate() {
        let Some(icon) = item_icon(&packs, item, size) else {
            eprintln!("no icon: {item}");
            continue;
        };
        let (ox, oy) = ((i as u32 % cols) * cell + pad, (i as u32 / cols) * cell + pad);
        for y in 0..size {
            for x in 0..size {
                let s = ((y * size + x) * 4) as usize;
                let a = u32::from(icon.pixels[s + 3]);
                let d = (((oy + y) * w + ox + x) * 4) as usize;
                for c in 0..3 {
                    sheet[d + c] =
                        ((u32::from(icon.pixels[s + c]) * a + u32::from(sheet[d + c]) * (255 - a)) / 255) as u8;
                }
            }
        }
    }
    println!("{} icons in {:.1?}", items.len(), t.elapsed());
    let file = std::fs::File::create(&args[2]).expect("create");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&sheet).unwrap();
    println!("wrote {}", args[2]);
}
