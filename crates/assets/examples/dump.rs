//! Print baked blocks: `cargo run -p litestudio-assets --example dump -- <jar> 'oak_door[half=lower,facing=north]' ...`
use std::path::PathBuf;

use litestudio_assets::{ResourcePacks, bake_palette};
use litestudio_schematic::BlockState;

fn parse(s: &str) -> BlockState {
    let (id, props) = s.split_once('[').map_or((s, ""), |(i, p)| (i, p.trim_end_matches(']')));
    let props: Vec<(&str, &str)> = props.split(',').filter_map(|kv| kv.split_once('=')).collect();
    BlockState::new(id, props)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let packs = ResourcePacks::open(&[PathBuf::from(&args[0])]).expect("open");
    let palette: Vec<BlockState> =
        std::iter::once(BlockState::air()).chain(args[1..].iter().map(|s| parse(s))).collect();
    let pal = bake_palette(&packs, &palette);
    for (s, b) in palette.iter().zip(&pal.blocks).skip(1) {
        println!("{s}: layer {:?}, occludes {}, colour {:?}", b.layer, b.occludes, b.color);
        if let Some(faces) = &b.cube {
            for (d, f) in litestudio_mesh::model::Dir::ALL.iter().zip(faces) {
                println!(
                    "  cube {d:?}: {} rot {} tint {:?}",
                    pal.textures.names[f.texture as usize], f.uv_rotation, pal.tints[f.tint as usize]
                );
            }
        }
        for q in &b.quads {
            println!(
                "  quad {} n={:?} cull={:?} tint={:?} p0={:?} p2={:?} uv0={:?} uv2={:?}",
                pal.textures.names[q.texture as usize],
                q.normal,
                q.cullface,
                pal.tints[q.tint as usize],
                q.positions[0],
                q.positions[2],
                q.uvs[0],
                q.uvs[2]
            );
        }
    }
}
