//! Show the interiors found in a schematic, and optionally save the result.
//!
//!     cargo run --release -p litestudio-interiors --example interiors -- in.litematic \
//!         [--opening 3] [--shell 1] [--thickness 2] [--large 3000] [--all] \
//!         [--out kept.litematic] [--removed removed.litematic] [--crop x0,z0,x1,z1]

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use litestudio_interiors::{Config, analyse};
use litestudio_schematic::{Litematic, Structure};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: interiors <in.litematic> [options]")?;
    let mut cfg = Config::default();
    let (mut out, mut removed_out, mut all) = (None, None, false);
    let mut crop: Option<[i32; 4]> = None;
    while let Some(flag) = args.next() {
        if flag == "--all" {
            all = true;
            continue;
        }
        let value = args.next().ok_or("missing value")?;
        match flag.as_str() {
            "--opening" => cfg.opening = value.parse()?,
            "--shell" => cfg.shell = value.parse()?,
            "--thickness" => cfg.inner_thickness = value.parse()?,
            "--large" => cfg.large_room = value.parse()?,
            "--out" => out = Some(value),
            "--crop" => {
                let v: Vec<i32> = value.split(',').map(|v| v.parse()).collect::<Result<_, _>>()?;
                crop = Some([v[0], v[1], v[2], v[3]]);
            }
            "--removed" => removed_out = Some(value),
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    let lit = Litematic::read(&path)?;
    let s = Structure::from_litematic(&lit)?;
    let b = s.bounds().ok_or("empty schematic")?;
    println!(
        "{} blocks, {} entities, bounds {} × {} × {}",
        s.block_count(),
        s.entities.len(),
        b.size().x,
        b.size().y,
        b.size().z
    );

    let t = Instant::now();
    let a = analyse(&s, &cfg, &AtomicBool::new(false))?;
    let elapsed = t.elapsed();
    let sure = a.zones.iter().filter(|z| z.is_sure()).count();
    println!(
        "{} zones ({sure} sure, {} unsure), {} halls kept, {} covered cells, in {elapsed:.0?}",
        a.zones.len(),
        a.zones.len() - sure,
        a.halls.len(),
        a.covered_cells
    );
    let mut zones: Vec<_> = a.zones.iter().collect();
    zones.sort_by_key(|z| std::cmp::Reverse(z.blocks));
    for z in zones.iter().take(25) {
        let sz = z.bounds.size();
        println!(
            "  {:>6} blocks  air {:>6}  open {:>4}  {:>3}×{:>3}×{:>3} at {:?}  {}",
            z.blocks,
            z.volume,
            z.openings,
            sz.x,
            sz.y,
            sz.z,
            z.bounds.min.to_array(),
            z.doubt.map_or("sure".to_owned(), |d| format!("UNSURE {d:?}"))
        );
    }
    for h in a.halls.iter().take(10) {
        let sz = h.bounds.size();
        println!("  hall {:>6} cells  {}×{}×{} at {:?}", h.volume, sz.x, sz.y, sz.z, h.bounds.min.to_array());
    }
    let r = if all { a.removal(&s, |_| true) } else { a.default_removal(&s) };
    println!(
        "removed {} blocks ({:.1} %), {} entities",
        r.removed,
        r.removed as f64 / s.block_count().max(1) as f64 * 100.0,
        r.entities_removed
    );
    let mut per = vec![0u64; s.palette.len()];
    for (&st, _) in s.states.iter().zip(&r.remove).filter(|(_, r)| **r) {
        per[st as usize] += 1;
    }
    let mut per: Vec<(u64, &str)> =
        per.into_iter().zip(&s.palette).filter(|(n, _)| *n > 0).map(|(n, b)| (n, b.id())).collect();
    per.sort_by(|a, b| b.cmp(a));
    for (n, id) in per.iter().take(15) {
        println!("  {n:>8}  {id}");
    }
    let names: Vec<String> = lit.regions.iter().map(|r| r.name.clone()).collect();
    let inside = |p: glam::IVec3| crop.is_none_or(|[x0, z0, x1, z1]| p.x >= x0 && p.x < x1 && p.z >= z0 && p.z < z1);
    for (file, mut st) in [(out, r.kept(&s)), (removed_out, r.removed_only(&s))] {
        if let Some(file) = file {
            let positions = st.positions.clone();
            st.retain_blocks(|i| inside(positions[i]));
            let regions = st.source_output_regions(&names);
            st.to_litematic(&regions, st.metadata.clone())?.write(&file)?;
            println!("written {file}");
        }
    }
    Ok(())
}
