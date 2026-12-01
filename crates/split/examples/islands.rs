//! Floating islands of a split: groups of blocks of a region that touch
//! neither the ground (bottom of the schematic) nor a region built before.
//!
//! `cargo run --release -p litestudio-split --example islands -- <in.litematic> [--capacity N]`

use std::sync::atomic::AtomicBool;

use litestudio_materials::BlockItemResolver;
use litestudio_schematic::{IVec3, Litematic, Structure};
use litestudio_split::{PartitionParams, split};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut params = PartitionParams::default();
    if let Some(i) = args.iter().position(|a| a == "--capacity") {
        params.capacity = args[i + 1].parse()?;
    }
    if let Some(i) = args.iter().position(|a| a == "--y-bonus") {
        params.y_bonus = args[i + 1].parse()?;
    }
    let s = Structure::from_litematic(&Litematic::read(&args[0])?)?;
    let r = split(&s, &params, &BlockItemResolver::default(), &|_| {}, &AtomicBool::new(false))?;
    let b = s.bounds().unwrap();
    let d = b.size();
    let idx = |p: IVec3| {
        let l = p - b.min;
        (l.y as usize * d.z as usize + l.z as usize) * d.x as usize + l.x as usize
    };
    // Region (build order) + 1 of every cell, 0 for air.
    let mut owner = vec![0u32; b.volume() as usize];
    for (k, reg) in r.regions.iter().enumerate() {
        for &i in &reg.blocks {
            owner[idx(s.positions[i as usize])] = k as u32 + 1;
        }
    }
    let (mut total_islands, mut total_blocks, mut regions_with) = (0, 0, 0);
    let mut seen = vec![false; owner.len()];
    for (k, reg) in r.regions.iter().enumerate() {
        let me = k as u32 + 1;
        let (mut islands, mut blocks) = (0, 0);
        for &bi in &reg.blocks {
            let start = s.positions[bi as usize];
            if seen[idx(start)] {
                continue;
            }
            let mut stack = vec![start];
            seen[idx(start)] = true;
            let (mut size, mut grounded) = (0, false);
            while let Some(p) = stack.pop() {
                size += 1;
                grounded |= p.y == b.min.y;
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let q = p + IVec3::new(dx, dy, dz);
                            if !b.contains(q) || q == p {
                                continue;
                            }
                            let o = owner[idx(q)];
                            if o != 0 && o < me {
                                grounded = true;
                            } else if o == me && !seen[idx(q)] {
                                seen[idx(q)] = true;
                                stack.push(q);
                            }
                        }
                    }
                }
            }
            if !grounded {
                islands += 1;
                blocks += size;
            }
        }
        if islands > 0 {
            regions_with += 1;
        }
        total_islands += islands;
        total_blocks += blocks;
        if args.iter().any(|a| a == "--details") && islands > 0 {
            println!("{}: {islands} islands, {blocks} of {} blocks", reg.name, reg.blocks.len());
        }
    }
    // Clusters: groups of >= 20 blocks of a region that touch nothing else of
    // the same region (26 neighbours), whatever was built before.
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
        let sz = reg.bounds.size();
        clusters.push(format!("{n}({}x{}x{})", sz.x, sz.y, sz.z));
    }
    println!("clusters >= 20 blocks per region (box size): {}", clusters.join(" "));
    println!(
        "{} regions, {regions_with} with floating islands: {total_islands} islands, {total_blocks} blocks ({:.1} %)",
        r.regions.len(),
        total_blocks as f64 / s.block_count() as f64 * 100.0
    );
    Ok(())
}
