use std::collections::HashMap;

use litestudio_schematic::BlockState;

use crate::{BlockItemResolver, StackSizes, slots_for};

/// One line of a bill of materials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialLine {
    pub item_id: String,
    pub quantity: u64,
    pub stack_size: u32,
}

impl MaterialLine {
    pub fn slots(&self) -> u64 {
        slots_for(self.quantity, self.stack_size)
    }
}

const NONE: u32 = u32::MAX;

/// Item contributions of every palette state of a structure, with compact
/// item ids so histograms are plain `Vec<u64>` indexed by item.
#[derive(Debug, Clone)]
pub struct MaterialTable {
    /// Namespaced item ids, indexed by compact item id.
    pub item_ids: Vec<String>,
    /// Max stack size per compact item id.
    pub stack: Vec<u32>,
    /// Per palette state: up to two `(item, count)`; `item == u32::MAX` means none.
    pub contributions: Vec<[(u32, u32); 2]>,
}

impl MaterialTable {
    pub fn build(palette: &[BlockState], resolver: &BlockItemResolver) -> Self {
        let stacks = StackSizes::embedded();
        let mut index: HashMap<String, u32> = HashMap::new();
        let mut item_ids = Vec::new();
        let contributions = palette
            .iter()
            .map(|state| {
                let mut c = [(NONE, 0); 2];
                if state.is_air() {
                    return c;
                }
                for (k, (item, count)) in resolver.items_for_state(state).into_iter().take(2).enumerate() {
                    let id = *index.entry(item.clone()).or_insert_with(|| {
                        item_ids.push(item);
                        (item_ids.len() - 1) as u32
                    });
                    c[k] = (id, count);
                }
                c
            })
            .collect();
        let stack = item_ids.iter().map(|i| stacks.get_max_stack_size(i)).collect();
        Self { item_ids, stack, contributions }
    }

    pub fn n_items(&self) -> usize {
        self.item_ids.len()
    }

    /// Contributions of a palette state, skipping empty slots.
    #[inline]
    pub fn items_of(&self, state: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.contributions[state as usize].iter().copied().filter(|(i, _)| *i != NONE)
    }

    pub fn empty_histogram(&self) -> Vec<u64> {
        vec![0; self.n_items()]
    }

    /// Add the items of the given palette states to `hist`.
    pub fn accumulate(&self, hist: &mut [u64], states: impl IntoIterator<Item = u32>) {
        for s in states {
            for (item, count) in self.items_of(s) {
                hist[item as usize] += u64::from(count);
            }
        }
    }

    pub fn histogram(&self, states: impl IntoIterator<Item = u32>) -> Vec<u64> {
        let mut h = self.empty_histogram();
        self.accumulate(&mut h, states);
        h
    }

    /// Slots needed for a histogram — computed on merged quantities, so
    /// `slots(a + b) <= slots(a) + slots(b)`.
    pub fn slots(&self, hist: &[u64]) -> u64 {
        hist.iter().zip(&self.stack).map(|(&q, &s)| slots_for(q, s)).sum()
    }

    /// Bill of materials sorted by slots, then quantity, then id.
    pub fn bill(&self, hist: &[u64]) -> Vec<MaterialLine> {
        let mut lines: Vec<MaterialLine> = hist
            .iter()
            .enumerate()
            .filter(|(_, q)| **q > 0)
            .map(|(i, &q)| MaterialLine { item_id: self.item_ids[i].clone(), quantity: q, stack_size: self.stack[i] })
            .collect();
        lines.sort_by(|a, b| {
            b.slots().cmp(&a.slots()).then(b.quantity.cmp(&a.quantity)).then_with(|| a.item_id.cmp(&b.item_id))
        });
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_sizes_from_data() {
        let s = StackSizes::embedded();
        assert_eq!(s.minecraft_version(), "1.21.11");
        assert_eq!(s.get_max_stack_size("minecraft:stone"), 64);
        assert_eq!(s.get_max_stack_size("minecraft:oak_sign"), 16);
        assert_eq!(s.get_max_stack_size("minecraft:white_bed"), 1);
        assert_eq!(s.get_max_stack_size("minecraft:ender_pearl"), 16);
        assert_eq!(s.get_max_stack_size("mymod:unknown"), 64);
    }

    #[test]
    fn slots_are_not_additive() {
        assert_eq!(slots_for(32, 64) + slots_for(32, 64), 2);
        assert_eq!(slots_for(64, 64), 1);
        assert_eq!(slots_for(130, 64), 3);
        assert_eq!(slots_for(17, 16), 2);
        assert_eq!(slots_for(0, 64), 0);
        let palette = vec![BlockState::air(), BlockState::simple("stone")];
        let t = MaterialTable::build(&palette, &BlockItemResolver::default());
        let half = t.histogram(std::iter::repeat_n(1, 32));
        let both: Vec<u64> = half.iter().map(|q| q * 2).collect();
        assert_eq!(t.slots(&half) * 2, 2);
        assert_eq!(t.slots(&both), 1);
    }

    #[test]
    fn bill_is_sorted_by_slots() {
        let palette = vec![
            BlockState::air(),
            BlockState::simple("stone"),
            BlockState::simple("oak_sign"),
            BlockState::new("oak_slab", [("type", "double")]),
        ];
        let t = MaterialTable::build(&palette, &BlockItemResolver::default());
        let mut states = vec![1u32; 100];
        states.extend(std::iter::repeat_n(2, 40));
        states.extend(std::iter::repeat_n(3, 10));
        let bill = t.bill(&t.histogram(states));
        let got: Vec<_> = bill.iter().map(|l| (l.item_id.as_str(), l.quantity, l.slots())).collect();
        assert_eq!(
            got,
            vec![("minecraft:oak_sign", 40, 3), ("minecraft:stone", 100, 2), ("minecraft:oak_slab", 20, 1)]
        );
    }
}
