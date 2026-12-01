//! Show what smart removal takes out of a schematic, and optionally save the result.
//!
//!     cargo run --release -p litestudio-prune --example prune -- in.litematic \
//!         [--skin 2] [--ground auto|none|<y>] [--light 1] [--pocket 0] [--out out.litematic]

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use litestudio_prune::{Config, Ground, analyse};
use litestudio_schematic::{Litematic, Structure};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or("usage: prune <in.litematic> [--skin N] [--ground auto|none|Y] [--light N] [--pocket N] [--out F]")?;
    let mut config = Config::default();
    let mut out = None;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or("missing value")?;
        match flag.as_str() {
            "--skin" => config.skin = value.parse()?,
            "--light" => config.min_light = value.parse()?,
            "--pocket" => config.min_pocket = value.parse()?,
            "--ground" => {
                config.ground = match value.as_str() {
                    "auto" => Ground::Auto,
                    "none" => Ground::None,
                    y => Ground::At(y.parse()?),
                }
            }
            "--out" => out = Some(value),
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    let skin = config.skin;
    let lit = Litematic::read(&path)?;
    let structure = Structure::from_litematic(&lit)?;
    let b = structure.bounds().ok_or("empty schematic")?;
    println!("{} blocks, bounds {} × {} × {}", structure.block_count(), b.size().x, b.size().y, b.size().z);

    let t = Instant::now();
    let a = analyse(&structure, &config, &AtomicBool::new(false))?;
    println!(
        "skin {skin}, ground {:?} (level {:?}), light ≥ {}: {} removed ({:.1} %), {} open-air cells, {} dark, in {:.0?}",
        config.ground,
        a.ground_y,
        config.min_light,
        a.removed,
        a.removed as f64 / structure.block_count().max(1) as f64 * 100.0,
        a.open_cells,
        a.dark_cells,
        t.elapsed()
    );
    let mut per: Vec<(u64, &str)> = a
        .removed_per_state(&structure)
        .into_iter()
        .zip(&structure.palette)
        .filter(|(n, _)| *n > 0)
        .map(|(n, b)| (n, b.id()))
        .collect();
    per.sort_by(|a, b| b.cmp(a));
    for (n, id) in per.iter().take(15) {
        println!("  {n:>8}  {id}");
    }
    if let Some(out) = out {
        let kept = a.kept(&structure);
        let names: Vec<String> = lit.regions.iter().map(|r| r.name.clone()).collect();
        let regions = kept.source_output_regions(&names);
        kept.to_litematic(&regions, kept.metadata.clone())?.write(&out)?;
        println!("written {out}");
    }
    Ok(())
}
