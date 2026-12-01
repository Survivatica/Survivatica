//! Show what the presets do to a schematic.
//!
//!     LITESTUDIO_ASSETS=client.jar cargo run --release -p litestudio-substitute --example simplify -- in.litematic
//!
//! Without `LITESTUDIO_ASSETS`, colours come from block names.

use std::collections::BTreeMap;
use std::time::Instant;

use litestudio_materials::BlockCatalog;
use litestudio_mesh::appearance::block_color;
use litestudio_schematic::{Litematic, Structure};
use litestudio_substitute::{Config, Preset, compute, preset};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: simplify <in.litematic>")?;
    let structure = Structure::from_litematic(&Litematic::read(&path)?)?;
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut per_state = vec![0u64; structure.palette.len()];
    for &s in &structure.states {
        per_state[s as usize] += 1;
    }
    for (state, n) in structure.palette.iter().zip(per_state) {
        *counts.entry(state.id().to_owned()).or_default() += n;
    }
    let inventory: Vec<(String, u64)> = counts.into_iter().collect();

    let colors: BTreeMap<String, [u8; 3]> = match std::env::var_os("LITESTUDIO_ASSETS") {
        Some(jar) => {
            let t = Instant::now();
            let packs = litestudio_assets::ResourcePacks::open(&[jar.into()])?;
            let states: Vec<_> = BlockCatalog::embedded().blocks().iter().map(|b| b.default_state()).collect();
            let baked = litestudio_assets::bake_palette(&packs, &states);
            eprintln!("baked {} blocks in {:.0?}", states.len(), t.elapsed());
            states.iter().zip(&baked.blocks).map(|(s, b)| (s.id().to_owned(), b.color)).collect()
        }
        None => BTreeMap::new(),
    };
    let rgb = |id: &str| colors.get(id).copied().unwrap_or_else(|| block_color(id.trim_start_matches("minecraft:")));

    for level in Preset::ALL {
        let t = Instant::now();
        let config = preset(level, &inventory, &Config::default(), &rgb);
        let plan = compute(&inventory, &config, &rgb);
        println!(
            "\n== {} ({:.1?}): {} → {} types, {} / {} blocks changed",
            level.label(),
            t.elapsed(),
            plan.types_before,
            plan.types_after,
            plan.blocks_changed,
            plan.blocks_total
        );
        for r in plan.rows.iter().filter(|r| r.changed()) {
            let steps: Vec<String> =
                r.steps.iter().map(|(rule, t)| format!("{rule:?}:{}", t.trim_start_matches("minecraft:"))).collect();
            println!(
                "  {:>7} {:<36} → {:<30} {:>4.0}%  {}",
                r.count,
                r.source.trim_start_matches("minecraft:"),
                r.result().trim_start_matches("minecraft:"),
                r.similarity.unwrap_or(0.0) * 100.0,
                steps.join(" > ")
            );
        }
        for r in plan.rows.iter().filter(|r| r.note.is_some() && !r.changed()).take(12) {
            println!("  {:>7} {:<36}   = {:?}", r.count, r.source.trim_start_matches("minecraft:"), r.note);
        }
    }
    Ok(())
}
