//! Compute what is left to build.
//!
//! cargo run --release -p litestudio-compare --example progress -- <base.litematic> <progress.litematic> <out.litematic>

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use litestudio_compare::{CompareOptions, compare, find_alignment, remaining_structure};
use litestudio_schematic::{Litematic, OutputRegion, Structure};

fn load(path: &str) -> Structure {
    Structure::from_litematic(&Litematic::read(path).expect("read")).expect("structure")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, base, progress, out] = &args[..] else {
        eprintln!("usage: progress <base.litematic> <progress.litematic> <out.litematic>");
        std::process::exit(2);
    };
    let t = Instant::now();
    let (base, progress) = (load(base), load(progress));
    println!(
        "read: {:.2?}  base {} blocks, capture {} blocks",
        t.elapsed(),
        base.block_count(),
        progress.block_count()
    );

    let opts = CompareOptions::default();
    let t = Instant::now();
    let candidates = find_alignment(&base, &progress, &opts, &AtomicBool::new(false));
    println!("alignment: {:.2?}", t.elapsed());
    for (i, c) in candidates.iter().enumerate() {
        println!(
            "  #{i}: {}  matches {} / {} ({:.1} %)",
            c.transform.describe(),
            c.matches,
            c.progress_blocks,
            c.score * 100.0
        );
    }
    let Some(best) = candidates.first() else {
        eprintln!("no alignment found");
        std::process::exit(1);
    };

    let t = Instant::now();
    let cmp = compare(&base, &progress, &best.transform, &opts);
    let s = cmp.stats;
    println!("compare: {:.2?}", t.elapsed());
    println!(
        "  built {}  remaining {} (outside capture {})  wrong {}  extra {}  → {:.1} % done",
        s.built, s.remaining, s.outside_capture, s.wrong, s.extra, s.completion
    );

    let rest = remaining_structure(&base, &cmp, true);
    let Some(bounds) = rest.bounds() else { return };
    let region = OutputRegion {
        name: "Reste".into(),
        bounds,
        blocks: (0..rest.block_count() as u32).collect(),
        tile_entities: (0..rest.tile_entities.len()).collect(),
        entities: (0..rest.entities.len())
            .filter(|&i| bounds.contains(rest.entities[i].pos.floor().as_ivec3()))
            .collect(),
        block_ticks: (0..rest.block_ticks.len()).collect(),
        fluid_ticks: (0..rest.fluid_ticks.len()).collect(),
    };
    rest.to_litematic(&[region], rest.metadata.clone()).expect("litematic").write(out).expect("write");
    println!("wrote {out} ({} blocks)", rest.block_count());
}
