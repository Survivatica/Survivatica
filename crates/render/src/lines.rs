//! Coloured line overlays (region boxes, hovered block, bounds).

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct LineVertex {
    pub pos: [f32; 3],
    /// Linear RGBA.
    pub color: [f32; 4],
}

/// A set of line segments, replaced as a whole when it changes.
#[derive(Debug, Clone, Default)]
pub struct Lines {
    pub vertices: Vec<LineVertex>,
}

impl Lines {
    pub fn clear(&mut self) {
        self.vertices.clear();
    }

    pub fn segment(&mut self, a: Vec3, b: Vec3, color: [f32; 4]) {
        self.vertices.push(LineVertex { pos: a.to_array(), color });
        self.vertices.push(LineVertex { pos: b.to_array(), color });
    }

    /// The 12 edges of an axis-aligned box.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: [f32; 4]) {
        let c = |i: u8| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            self.segment(c(a), c(b), color);
        }
    }
}
