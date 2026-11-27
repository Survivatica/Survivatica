//! Editing a [`Structure`] through its palette.

use std::collections::{HashMap, HashSet};

use crate::{BlockState, Structure};

/// What an edit changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditReport {
    /// Blocks whose state changed (including removed ones).
    pub changed: usize,
    /// Blocks removed (replaced by air).
    pub removed: usize,
}

impl Structure {
    /// Replace block states: `f` returns the new state of a palette entry, or
    /// `None` to keep it. Returning air removes those blocks. The palette is
    /// rebuilt without duplicates; tile entities and scheduled ticks are kept
    /// only where the block keeps the same id (a chest turned into a barrel
    /// loses the chest's contents).
    pub fn map_states(&mut self, mut f: impl FnMut(&BlockState) -> Option<BlockState>) -> EditReport {
        let mut palette = vec![BlockState::air()];
        let mut index_of: HashMap<BlockState, u32> = HashMap::from([(BlockState::air(), 0)]);
        let mut remap = vec![0u32; self.palette.len()];
        let mut changed_state = vec![false; self.palette.len()];
        let mut changed_id = vec![false; self.palette.len()];
        for (i, old) in self.palette.iter().enumerate().skip(1) {
            let new = f(old).unwrap_or_else(|| old.clone());
            changed_state[i] = new != *old;
            changed_id[i] = new.id() != old.id();
            remap[i] = *index_of.entry(new.clone()).or_insert_with(|| {
                palette.push(new);
                (palette.len() - 1) as u32
            });
        }

        let mut report = EditReport::default();
        let lost: HashSet<_> = {
            // Positions whose tile entity / ticks must go.
            let watched: HashSet<_> =
                self.tile_entities.iter().chain(&self.block_ticks).chain(&self.fluid_ticks).map(|t| t.pos).collect();
            self.positions
                .iter()
                .zip(&self.states)
                .filter(|(p, s)| changed_id[**s as usize] && watched.contains(*p))
                .map(|(p, _)| *p)
                .collect()
        };
        let mut positions = Vec::with_capacity(self.positions.len());
        let mut states = Vec::with_capacity(self.states.len());
        for (&p, &s) in self.positions.iter().zip(&self.states) {
            report.changed += usize::from(changed_state[s as usize]);
            let n = remap[s as usize];
            if n == 0 {
                report.removed += 1;
                continue;
            }
            positions.push(p);
            states.push(n);
        }
        self.positions = positions;
        self.states = states;
        self.palette = palette;
        self.tile_entities.retain(|t| !lost.contains(&t.pos));
        self.block_ticks.retain(|t| !lost.contains(&t.pos));
        self.fluid_ticks.retain(|t| !lost.contains(&t.pos));
        report
    }
}

#[cfg(test)]
mod tests {
    use glam::IVec3;
    use litestudio_nbt::Compound;

    use crate::{BlockBox, BlockState, Placed, Structure};

    fn sample() -> Structure {
        let palette = vec![
            BlockState::air(),
            BlockState::simple("stone"),
            BlockState::simple("chest"),
            BlockState::simple("dirt"),
        ];
        let positions = vec![IVec3::new(0, 0, 0), IVec3::new(1, 0, 0), IVec3::new(2, 0, 0), IVec3::new(3, 0, 0)];
        Structure {
            source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::new(4, 1, 1))],
            palette,
            positions,
            states: vec![1, 2, 3, 1],
            tile_entities: vec![Placed { pos: IVec3::new(1, 0, 0), data: Compound::new() }],
            entities: vec![],
            block_ticks: vec![],
            fluid_ticks: vec![],
            version: 7,
            sub_version: Some(1),
            data_version: 0,
            metadata: Default::default(),
        }
    }

    #[test]
    fn replace_merges_palette_entries() {
        let mut s = sample();
        let r = s.map_states(|b| (b.name() == "dirt").then(|| BlockState::simple("stone")));
        assert_eq!(r.changed, 1);
        assert_eq!(s.palette.len(), 3, "air, stone, chest");
        assert!(s.states.iter().all(|&i| s.palette[i as usize].name() != "dirt"));
        assert_eq!(s.tile_entities.len(), 1, "chest untouched");
    }

    #[test]
    fn replacing_with_air_removes_blocks_and_their_tile_entities() {
        let mut s = sample();
        let r = s.map_states(|b| (b.name() == "chest").then(BlockState::air));
        assert_eq!(r, super::EditReport { changed: 1, removed: 1 });
        assert_eq!(s.block_count(), 3);
        assert!(s.tile_entities.is_empty());
    }

    #[test]
    fn changing_a_block_id_drops_its_tile_entity_but_not_property_changes() {
        let mut s = sample();
        s.map_states(|b| (b.name() == "chest").then(|| BlockState::new("chest", [("facing", "east")])));
        assert_eq!(s.tile_entities.len(), 1, "same id: contents kept");
        s.map_states(|b| (b.name() == "chest").then(|| BlockState::simple("barrel")));
        assert!(s.tile_entities.is_empty());
    }
}
