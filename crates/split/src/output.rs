//! Turning a split result into Litematica output regions.

use litestudio_schematic::{BlockBox, DVec3, IVec3, Litematic, OutputRegion, Structure};

use crate::{SplitError, SplitResult};

fn sq_dist(b: &BlockBox, p: IVec3) -> i64 {
    (0..3)
        .map(|k| {
            let d = i64::from((b.min[k] - p[k]).max(0).max(p[k] - (b.max[k] - 1)));
            d * d
        })
        .sum()
}

/// Region containing `p`, or the nearest one.
fn locate(regions: &[OutputRegion], p: IVec3) -> usize {
    regions.iter().position(|r| r.bounds.contains(p)).unwrap_or_else(|| {
        (0..regions.len()).min_by_key(|&i| sq_dist(&regions[i].bounds, p)).expect("at least one region")
    })
}

/// Output regions in build order. Tile entities and scheduled ticks follow
/// their block (the region containing their position); entities go to the
/// region containing `floor(pos)`, or the nearest one if they hang outside.
pub fn to_output_regions(structure: &Structure, result: &SplitResult) -> Vec<OutputRegion> {
    let mut regions: Vec<OutputRegion> = result
        .regions
        .iter()
        .map(|r| OutputRegion {
            name: r.name.clone(),
            bounds: r.bounds,
            blocks: r.blocks.clone(),
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
        })
        .collect();
    if regions.is_empty() {
        return regions;
    }
    for (i, te) in structure.tile_entities.iter().enumerate() {
        let r = locate(&regions, te.pos);
        regions[r].tile_entities.push(i);
    }
    for (i, t) in structure.block_ticks.iter().enumerate() {
        let r = locate(&regions, t.pos);
        regions[r].block_ticks.push(i);
    }
    for (i, t) in structure.fluid_ticks.iter().enumerate() {
        let r = locate(&regions, t.pos);
        regions[r].fluid_ticks.push(i);
    }
    for (i, e) in structure.entities.iter().enumerate() {
        let r = locate(&regions, floor(e.pos));
        regions[r].entities.push(i);
    }
    regions
}

fn floor(p: DVec3) -> IVec3 {
    p.floor().as_ivec3()
}

/// The split as one `.litematic` (same versions / data version as the source;
/// a note about the split is appended to the description).
pub fn to_litematic(structure: &Structure, result: &SplitResult) -> Result<Litematic, SplitError> {
    let mut meta = structure.metadata.clone();
    let note = format!(
        "Split for survival: {} regions of <= {} slots (build in name order).",
        result.regions.len(),
        result.capacity
    );
    meta.description = if meta.description.is_empty() { note } else { format!("{}\n{note}", meta.description) };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    if meta.time_created == 0 {
        meta.time_created = now;
    }
    meta.time_modified = now;
    Ok(structure.to_litematic(&to_output_regions(structure, result), meta)?)
}
