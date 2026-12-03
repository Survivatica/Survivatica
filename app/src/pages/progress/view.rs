//! What the 3D view shows of a comparison: what is built, everything (built
//! blocks normal, the rest tinted), or what is left to build.

use litestudio_compare::{Comparison, remaining_structure};
use litestudio_schematic::{BlockState, Structure};

/// Colour multiplied into blocks not built yet in [`ViewMode::Everything`] (sRGB).
pub const PLANNED_TINT: [u8; 3] = [120, 165, 255];

/// Label prefix of the previews of this page.
pub const LABEL_PREFIX: &str = "Progress: ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Only the blocks already built.
    Built,
    /// The whole schematic, the blocks not built yet tinted.
    #[default]
    Everything,
    /// Only what is left to build.
    Remaining,
}

impl ViewMode {
    pub fn label(self) -> String {
        format!(
            "{LABEL_PREFIX}{}",
            match self {
                ViewMode::Built => "built",
                ViewMode::Everything => "built and planned",
                ViewMode::Remaining => "left to build",
            }
        )
    }
}

/// The structure to show, and from which palette entry it is drawn tinted.
pub struct ViewStructure {
    pub structure: Structure,
    pub tint_from: Option<u32>,
}

/// A structure with the base blocks `groups` (indices into the base), each
/// group drawn plain (`false`) or tinted (`true`, palette entries appended
/// after every plain one).
fn subset(base: &Structure, groups: &[(&[u32], bool)], name: &str) -> ViewStructure {
    let n = base.palette.len();
    // Plain entries keep their base index; tinted ones go after them.
    let mut palette: Vec<BlockState> = base.palette.clone();
    let mut tinted: Vec<u32> = vec![u32::MAX; n];
    let total = groups.iter().map(|(g, _)| g.len()).sum();
    let (mut positions, mut states) = (Vec::with_capacity(total), Vec::with_capacity(total));
    for &(indices, tint) in groups {
        for &i in indices {
            let s = base.states[i as usize] as usize;
            let state = if tint {
                if tinted[s] == u32::MAX {
                    tinted[s] = palette.len() as u32;
                    palette.push(base.palette[s].clone());
                }
                tinted[s]
            } else {
                s as u32
            };
            positions.push(base.positions[i as usize]);
            states.push(state);
        }
    }
    let any_tinted = palette.len() > n;
    let mut metadata = base.metadata.clone();
    metadata.name = name.to_owned();
    ViewStructure {
        structure: Structure {
            palette,
            positions,
            states,
            source_boxes: base.source_boxes.clone(),
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: base.version,
            sub_version: base.sub_version,
            data_version: base.data_version,
            metadata,
        },
        tint_from: any_tinted.then_some(n as u32),
    }
}

/// What to show for `mode`. `include_wrong`: wrong blocks count as left to
/// build (they must be broken and placed again).
pub fn view_structure(base: &Structure, cmp: &Comparison, mode: ViewMode, include_wrong: bool) -> ViewStructure {
    match mode {
        ViewMode::Built => subset(base, &[(&cmp.built, false)], "Built"),
        ViewMode::Everything => {
            subset(base, &[(&cmp.built, false), (&cmp.remaining, true), (&cmp.wrong, true)], "Built and planned")
        }
        ViewMode::Remaining => {
            ViewStructure { structure: remaining_structure(base, cmp, include_wrong), tint_from: None }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;
    use litestudio_compare::{CompareOptions, Transform, compare};
    use litestudio_schematic::{BlockBox, Metadata};

    fn structure(blocks: &[(IVec3, &str)]) -> Structure {
        let mut palette = vec![BlockState::air()];
        let mut states = Vec::new();
        for (_, id) in blocks {
            let s = BlockState::simple(id);
            let i = palette.iter().position(|p| *p == s).unwrap_or_else(|| {
                palette.push(s);
                palette.len() - 1
            });
            states.push(i as u32);
        }
        Structure {
            palette,
            positions: blocks.iter().map(|(p, _)| *p).collect(),
            states,
            source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::splat(4))],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: 7,
            sub_version: None,
            data_version: 0,
            metadata: Metadata::default(),
        }
    }

    #[test]
    fn modes_split_the_base() {
        let base =
            structure(&[(IVec3::ZERO, "stone"), (IVec3::X, "stone"), (IVec3::Y, "dirt"), (IVec3::Z, "oak_planks")]);
        // Built: stone at 0; wrong: dirt where oak planks go.
        let capture = structure(&[(IVec3::ZERO, "stone"), (IVec3::Z, "dirt")]);
        let cmp = compare(&base, &capture, &Transform::default(), &CompareOptions::default());
        assert_eq!((cmp.built.len(), cmp.remaining.len(), cmp.wrong.len()), (1, 2, 1));

        let built = view_structure(&base, &cmp, ViewMode::Built, true);
        assert_eq!((built.structure.block_count(), built.tint_from), (1, None));

        let all = view_structure(&base, &cmp, ViewMode::Everything, true);
        let s = &all.structure;
        assert_eq!(s.block_count(), 4);
        let from = all.tint_from.unwrap() as usize;
        assert_eq!(from, base.palette.len());
        // The built stone is plain, the other stone tinted, both the same state.
        let at = |p: IVec3| s.states[s.positions.iter().position(|&q| q == p).unwrap()] as usize;
        assert!(at(IVec3::ZERO) < from && at(IVec3::X) >= from);
        assert_eq!(s.palette[at(IVec3::ZERO)], s.palette[at(IVec3::X)]);

        let rest = view_structure(&base, &cmp, ViewMode::Remaining, false);
        assert_eq!(rest.structure.block_count(), 2);
    }
}
