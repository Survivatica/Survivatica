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
    /// where the block keeps the same id or a block of the same block-entity
    /// type (a sign keeps its text in another wood, a shulker box its contents
    /// in another colour), and dropped otherwise (a chest turned into a barrel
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
            changed_id[i] = !same_block_entity(old, &new);
            // Cave air and void air are air too: the block is removed.
            if new.is_air() {
                continue;
            }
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

    /// Keep only the blocks `i` for which `keep(i)` is true (indices into
    /// `positions` / `states`); the others become air and lose their tile
    /// entity and scheduled ticks. The palette is left as is. Returns the
    /// number of blocks removed.
    pub fn retain_blocks(&mut self, mut keep: impl FnMut(usize) -> bool) -> usize {
        let decisions: Vec<bool> = (0..self.positions.len()).map(&mut keep).collect();
        let removed: HashSet<_> =
            self.positions.iter().zip(&decisions).filter(|(_, k)| !**k).map(|(p, _)| *p).collect();
        if removed.is_empty() {
            return 0;
        }
        let mut i = 0;
        self.positions.retain(|_| (decisions[i], i += 1).0);
        i = 0;
        self.states.retain(|_| (decisions[i], i += 1).0);
        self.tile_entities.retain(|t| !removed.contains(&t.pos));
        self.block_ticks.retain(|t| !removed.contains(&t.pos));
        self.fluid_ticks.retain(|t| !removed.contains(&t.pos));
        removed.len()
    }
}

/// Suffix → block-entity type shared by every block ending with it.
const SHARED_BLOCK_ENTITIES: &[(&str, &str)] = &[
    ("_wall_hanging_sign", "hanging_sign"),
    ("_hanging_sign", "hanging_sign"),
    ("_wall_sign", "sign"),
    ("_sign", "sign"),
    ("_wall_banner", "banner"),
    ("_banner", "banner"),
    ("_bed", "bed"),
    ("shulker_box", "shulker_box"),
    ("_wall_skull", "skull"),
    ("_skull", "skull"),
    ("_wall_head", "skull"),
    ("_head", "skull"),
    ("_shelf", "shelf"),
    ("campfire", "campfire"),
];

/// The block entity of `old` stays valid on `new`.
fn same_block_entity(old: &BlockState, new: &BlockState) -> bool {
    if old.id() == new.id() {
        return true;
    }
    let group = |s: &BlockState| {
        let name = s.name();
        SHARED_BLOCK_ENTITIES.iter().find(|(suffix, _)| name.ends_with(suffix)).map(|(_, g)| *g)
    };
    old.namespace() == new.namespace() && group(old).is_some() && group(old) == group(new)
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
    fn replacing_with_cave_or_void_air_removes_blocks() {
        let mut s = sample();
        let r = s.map_states(|b| match b.name() {
            "dirt" => Some(BlockState::simple("cave_air")),
            "chest" => Some(BlockState::simple("void_air")),
            _ => None,
        });
        assert_eq!(r, super::EditReport { changed: 2, removed: 2 });
        assert_eq!(s.palette, vec![BlockState::air(), BlockState::simple("stone")]);
        assert_eq!(s.states, vec![1, 1]);
        assert!(s.tile_entities.is_empty());
    }

    #[test]
    fn retaining_blocks_drops_the_others_and_their_tile_entities() {
        let mut s = sample();
        assert_eq!(s.retain_blocks(|i| i != 1 && i != 3), 2);
        assert_eq!(s.positions, vec![IVec3::new(0, 0, 0), IVec3::new(2, 0, 0)]);
        assert_eq!(s.states, vec![1, 3]);
        assert!(s.tile_entities.is_empty(), "the chest was removed");
        assert_eq!(s.retain_blocks(|_| true), 0);
    }

    #[test]
    fn changing_a_block_id_drops_its_tile_entity_but_not_property_changes() {
        let mut s = sample();
        s.map_states(|b| (b.name() == "chest").then(|| BlockState::new("chest", [("facing", "east")])));
        assert_eq!(s.tile_entities.len(), 1, "same id: contents kept");
        s.map_states(|b| (b.name() == "chest").then(|| BlockState::simple("barrel")));
        assert!(s.tile_entities.is_empty());
    }

    #[test]
    fn shared_block_entities_survive_a_change_of_material() {
        let mut s = sample();
        s.palette[2] = BlockState::new("oak_wall_sign", [("facing", "east")]);
        s.map_states(|b| {
            (b.name() == "oak_wall_sign").then(|| BlockState::new("spruce_wall_sign", [("facing", "east")]))
        });
        assert_eq!(s.tile_entities.len(), 1, "sign text kept");
        s.map_states(|b| (b.name() == "spruce_wall_sign").then(|| BlockState::simple("stone")));
        assert!(s.tile_entities.is_empty());
        assert!(super::same_block_entity(&BlockState::simple("red_shulker_box"), &BlockState::simple("shulker_box")));
        assert!(!super::same_block_entity(&BlockState::simple("piston_head"), &BlockState::simple("stone")));
    }
}
