//! Make a fake survival capture of a schematic, for testing `progress`:
//! rotated 90°, mirrored, moved by (13, -2, 7), 60 % of blocks, a dirt floor.
//!
//! cargo run --release -p litestudio-compare --example synth_progress -- <base.litematic> <capture.litematic>

use glam::IVec3;
use litestudio_compare::{Mirror, Rotation, Transform};
use litestudio_schematic::{BlockBox, BlockState, Litematic, OutputRegion, Structure};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let base = Structure::from_litematic(&Litematic::read(&args[1]).expect("read")).expect("structure");
    let inv = Transform::new(Rotation::R90, Mirror::X, IVec3::new(13, -2, 7)).inverse();
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut s = base.clone();
    let mut keep_pos = Vec::new();
    let mut keep_state = Vec::new();
    for (&p, &st) in base.positions.iter().zip(&base.states) {
        if next() % 10 < 6 {
            keep_pos.push(inv.apply_pos(p));
            keep_state.push(st);
        }
    }
    s.palette = base.palette.iter().map(|b| inv.apply_state(b)).collect();
    s.palette.push(BlockState::simple("dirt"));
    let dirt = (s.palette.len() - 1) as u32;
    let bb = base.bounds().expect("non-empty");
    for x in bb.min.x - 3..bb.max.x + 3 {
        for z in bb.min.z - 3..bb.max.z + 3 {
            keep_pos.push(inv.apply_pos(IVec3::new(x, bb.min.y - 1, z)));
            keep_state.push(dirt);
        }
    }
    s.positions = keep_pos;
    s.states = keep_state;
    s.tile_entities.clear();
    s.entities.clear();
    s.block_ticks.clear();
    s.fluid_ticks.clear();
    let bounds = BlockBox::enclosing(s.positions.iter().copied()).expect("non-empty");
    s.source_boxes = vec![bounds];
    let region = OutputRegion {
        name: "capture".into(),
        bounds,
        blocks: (0..s.block_count() as u32).collect(),
        tile_entities: vec![],
        entities: vec![],
        block_ticks: vec![],
        fluid_ticks: vec![],
    };
    s.to_litematic(&[region], s.metadata.clone()).expect("litematic").write(&args[2]).expect("write");
    println!("wrote {} ({} blocks)", args[2], s.block_count());
}
