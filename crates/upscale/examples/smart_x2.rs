//! Double a schematic with Smart ×2 and print the report.
//!
//!     cargo run --release -p litestudio-upscale --example smart_x2 -- in.litematic out.litematic [--hollow]

use std::time::Instant;

use litestudio_schematic::Litematic;
use litestudio_upscale::{Options, smart_x2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(output)) = (args.first(), args.get(1)) else {
        return Err("usage: smart_x2 <in.litematic> <out.litematic> [--hollow]".into());
    };
    let opts = Options { hollow: args.iter().any(|a| a == "--hollow") };
    let lit = Litematic::read(input)?;
    let t = Instant::now();
    let out = smart_x2(&lit, &opts)?;
    let r = &out.report;
    println!("{r:#?}");
    println!(
        "{} → {} blocks ({:.0} % of a plain ×2), in {:.1?}",
        r.source_blocks,
        r.output_blocks,
        r.output_blocks as f64 / r.plain_x2_blocks.max(1) as f64 * 100.0,
        t.elapsed()
    );
    out.litematic.write(output)?;
    Ok(())
}
