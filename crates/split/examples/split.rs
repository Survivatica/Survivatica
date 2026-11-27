//! `cargo run --release -p litestudio-split --example split -- <in> <out> [--capacity N] [--max-span N] [--details]`

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use litestudio_materials::BlockItemResolver;
use litestudio_schematic::{Litematic, Structure};
use litestudio_split::{PartitionParams, split, to_litematic, verify};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|v| v.parse::<u32>());
    let positional: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            !a.starts_with("--")
                && (*i == 0 || !args[i - 1].starts_with("--capacity") && !args[i - 1].starts_with("--max-span"))
        })
        .map(|(_, a)| a)
        .collect();
    let [input, output] = positional[..] else {
        eprintln!("usage: split <in.litematic> <out.litematic> [--capacity N] [--max-span N] [--details]");
        std::process::exit(2);
    };
    let mut params = PartitionParams::default();
    if let Some(c) = flag("--capacity") {
        params.capacity = c?;
    }
    if let Some(m) = flag("--max-span") {
        params.max_span = Some(m?);
    }
    let resolver = BlockItemResolver::default();

    let t = Instant::now();
    let structure = Structure::from_litematic(&Litematic::read(input)?)?;
    let t_read = t.elapsed();
    let t = Instant::now();
    let result = split(&structure, &params, &resolver, &|_| {}, &AtomicBool::new(false))?;
    let t_split = t.elapsed();
    let t = Instant::now();
    to_litematic(&structure, &result)?.write(output)?;
    let t_write = t.elapsed();

    let total = result.total_slots();
    println!("{input}: {} blocks", structure.block_count());
    println!(
        "-> {output}: {} regions, {total} slots (fill {:.0}%), lower bound {} ({} slots in one go)",
        result.regions.len(),
        100.0 * total as f64 / (result.regions.len() as f64 * f64::from(params.capacity)),
        result.lower_bound,
        result.total_slots_merged
    );
    println!(
        "   tried: {}",
        result.tried.iter().map(|(f, n, _)| format!("{f:.2}->{n}")).collect::<Vec<_>>().join(", ")
    );
    println!("   time: read {t_read:.2?}, split {t_split:.2?}, write {t_write:.2?}");
    for r in &result.regions {
        let s = r.bounds.size();
        println!(
            "{}  {}x{}x{} at {}  blocks {}  slots {}/{}",
            r.name,
            s.x,
            s.y,
            s.z,
            r.bounds.min,
            r.blocks.len(),
            r.slots,
            params.capacity
        );
        if args.iter().any(|a| a == "--details") {
            for m in &r.materials {
                println!(
                    "    {:<40} qty {:>9}  stack {:>2}  slots {:>5}",
                    m.item_id,
                    m.quantity,
                    m.stack_size,
                    m.slots()
                );
            }
        }
    }
    let t = Instant::now();
    let back = Structure::from_litematic(&Litematic::read(output)?)?;
    let report = verify(&structure, &back, Some(params.capacity), &resolver);
    println!(
        "verification: {} ({} blocks, {} regions) in {:.2?}",
        if report.ok { "OK" } else { "FAILED" },
        report.blocks,
        report.regions,
        t.elapsed()
    );
    for e in &report.errors {
        println!("  - {e}");
    }
    if !report.ok {
        std::process::exit(1);
    }
    Ok(())
}
