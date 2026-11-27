//! [`BakedPalette`] plus the per-state flags the mesher derives from block ids.

use litestudio_schematic::BlockState;

use crate::appearance::flat_palette;
use crate::model::{BakedPalette, RenderLayer};

/// What the mesher works from: baked geometry and textures per palette entry.
#[derive(Debug, Clone)]
pub struct RenderPalette {
    pub baked: BakedPalette,
    /// Non-solid blocks whose faces against the same state are hidden (glass,
    /// ice, water... but not leaves, which vanilla draws between each other).
    self_cull: Vec<bool>,
}

impl RenderPalette {
    pub fn new(states: &[BlockState], baked: BakedPalette) -> Self {
        assert_eq!(states.len(), baked.blocks.len(), "one baked block per palette entry");
        let self_cull = states
            .iter()
            .zip(&baked.blocks)
            .map(|(s, b)| b.layer != RenderLayer::Solid && !s.name().ends_with("leaves"))
            .collect();
        Self { baked, self_cull }
    }

    /// Flat colours from block names (no Minecraft resources needed).
    pub fn flat(states: &[BlockState]) -> Self {
        Self::new(states, flat_palette(states))
    }

    #[inline]
    pub fn self_culls(&self, state: u32) -> bool {
        self.self_cull[state as usize]
    }

    /// Whether a palette entry draws anything (for picking).
    #[inline]
    pub fn is_visible(&self, state: u32) -> bool {
        self.baked.get(state).layer != RenderLayer::Invisible
    }

    pub fn len(&self) -> usize {
        self.baked.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.baked.blocks.is_empty()
    }
}
