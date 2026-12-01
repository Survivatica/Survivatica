//! How walkable a split is: per region, the separate clusters of blocks and
//! the floating islands (blocks touching neither the ground nor a region
//! built before).
//!
//! `cargo run --release -p litestudio-split --example islands -- <in.litematic> [--capacity N] [--floors] [--contact W]`

use std::sync::atomic::AtomicBool;

use litestudio_materials::BlockItemResolver;
use litestudio_schematic::{IVec3, Litematic, Structure};
use litestudio_split::{PartitionParams, RegionShape, split};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].clone());
    let mut params = PartitionParams::default();
    if let Some(c) = value("--capacity") {
        params.capacity = c.parse()?;
    }
    if let Some(w) = value("--contact") {
        params.w_contact = w.parse()?;
    }
    if args.iter().any(|a| a == "--floors") {
        params.shape = RegionShape::Floors;
    }
    let s = Structure::from_litematic(&Litematic::read(&args[0])?)?;
    let t = std::time::Instant::now();
    let r = split(&s, &params, &BlockItemResolver::default(), &|_| {}, &AtomicBool::new(false))?;
    let elapsed = t.elapsed();
    let b = s.bounds().unwrap();
    let d = b.size();
    let idx = |p: IVec3| {
        let l = p - b.min;
        (l.y as usize * d.z as usize + l.z as usize) * d.x as usize + l.x as usize
    };
    let mut owner = vec![0u32; b.volume() as usize];
    for (k, reg) in r.regions.iter().enumerate() {
        for &i in &reg.blocks {
            owner[idx(s.positions[i as usize])] = k as u32 + 1;
        }
    }
    // Clusters: groups of >= 20 blocks of a region touching nothing else of it.
    let mut seen = vec![false; owner.len()];
    let mut clusters = Vec::new();
    for (k, reg) in r.regions.iter().enumerate() {
        let me = k as u32 + 1;
        let mut n = 0;
        for &bi in &reg.blocks {
            let start = s.positions[bi as usize];
            if seen[idx(start)] {
                continue;
            }
            seen[idx(start)] = true;
            let mut stack = vec![start];
            let mut size = 0;
            while let Some(p) = stack.pop() {
                size += 1;
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let q = p + IVec3::new(dx, dy, dz);
                            if b.contains(q) && owner[idx(q)] == me && !seen[idx(q)] {
                                seen[idx(q)] = true;
                                stack.push(q);
                            }
                        }
                    }
                }
            }
            if size >= 20 {
                n += 1;
            }
        }
        clusters.push(n);
    }
    let islands: usize = r.regions.iter().map(|x| x.islands.len()).sum();
    let mean = clusters.iter().sum::<usize>() as f64 / clusters.len() as f64;
    println!(
        "{} regions (min {}), clusters/region mean {mean:.1} max {}, floating islands {islands}, {elapsed:.0?}",
        r.regions.len(),
        r.lower_bound,
        clusters.iter().max().unwrap()
    );
    Ok(())
}
