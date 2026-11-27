//! Bills of materials of existing schematics.

use litestudio_materials::{BlockItemResolver, MaterialLine, MaterialTable};
use litestudio_schematic::{BlockBox, Litematic, Structure};

/// Materials of one region of a schematic.
#[derive(Debug, Clone)]
pub struct RegionBill {
    pub name: String,
    pub bounds: BlockBox,
    /// Non-air blocks.
    pub blocks: u64,
    pub slots: u64,
    pub materials: Vec<MaterialLine>,
}

/// Bill of materials of every region of `lit` (from the dense palettes, so
/// overlapping regions are each counted fully).
pub fn region_bills(lit: &Litematic, resolver: &BlockItemResolver) -> Vec<RegionBill> {
    lit.regions
        .iter()
        .map(|region| {
            let table = MaterialTable::build(&region.palette, resolver);
            let mut per_state = vec![0u64; region.palette.len()];
            for &b in &region.blocks {
                per_state[b as usize] += 1;
            }
            let mut hist = table.empty_histogram();
            let mut blocks = 0;
            for (s, &n) in per_state.iter().enumerate() {
                if n == 0 || region.palette[s].is_air() {
                    continue;
                }
                blocks += n;
                for (item, c) in table.items_of(s as u32) {
                    hist[item as usize] += n * u64::from(c);
                }
            }
            RegionBill {
                name: region.name.clone(),
                bounds: region.bounds(),
                blocks,
                slots: table.slots(&hist),
                materials: table.bill(&hist),
            }
        })
        .collect()
}

/// Bill of materials and slots of the whole structure built in one go.
pub fn whole_bill(structure: &Structure, resolver: &BlockItemResolver) -> (Vec<MaterialLine>, u64) {
    let table = MaterialTable::build(&structure.palette, resolver);
    let hist = table.histogram(structure.states.iter().copied());
    (table.bill(&hist), table.slots(&hist))
}
