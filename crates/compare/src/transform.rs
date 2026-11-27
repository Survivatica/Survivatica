//! Rigid transforms between a progress capture and the base schematic.
//!
//! A [`Transform`] maps **progress** coordinates into **base** coordinates:
//! first the mirror, then the rotation around the Y axis, then the offset —
//! the same order Minecraft uses when placing a structure.

use glam::IVec3;
use litestudio_schematic::{BlockBox, BlockState};

use crate::props;

/// Rotation around the vertical axis, clockwise when seen from above
/// (north → east → south → west), like Minecraft's `Rotation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];

    /// Number of clockwise quarter turns.
    pub fn quarter_turns(self) -> u8 {
        match self {
            Rotation::R0 => 0,
            Rotation::R90 => 1,
            Rotation::R180 => 2,
            Rotation::R270 => 3,
        }
    }

    pub fn from_quarter_turns(n: u8) -> Self {
        Self::ALL[(n % 4) as usize]
    }

    pub fn degrees(self) -> u32 {
        u32::from(self.quarter_turns()) * 90
    }
}

/// Mirror applied before the rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mirror {
    #[default]
    None,
    /// Flip along X (east ↔ west), Minecraft's `FRONT_BACK`.
    X,
    /// Flip along Z (north ↔ south), Minecraft's `LEFT_RIGHT`.
    Z,
}

/// Progress → base mapping: `base = rotate(mirror(progress)) + offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Transform {
    pub rotation: Rotation,
    pub mirror: Mirror,
    pub offset: IVec3,
}

/// 2×2 integer matrix acting on (x, z).
type Mat2 = [[i32; 2]; 2];

fn mat_mul(a: Mat2, b: Mat2) -> Mat2 {
    [
        [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
        [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
    ]
}

fn rotation_matrix(r: Rotation) -> Mat2 {
    // One clockwise quarter turn: (x, z) -> (-z, x)  (north (0,-1) -> east (1,0)).
    match r {
        Rotation::R0 => [[1, 0], [0, 1]],
        Rotation::R90 => [[0, -1], [1, 0]],
        Rotation::R180 => [[-1, 0], [0, -1]],
        Rotation::R270 => [[0, 1], [-1, 0]],
    }
}

fn mirror_matrix(m: Mirror) -> Mat2 {
    match m {
        Mirror::None => [[1, 0], [0, 1]],
        Mirror::X => [[-1, 0], [0, 1]],
        Mirror::Z => [[1, 0], [0, -1]],
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform { rotation: Rotation::R0, mirror: Mirror::None, offset: IVec3::ZERO };

    /// The 8 distinct orientations (Mirror::Z equals Mirror::X followed by R180).
    pub fn orientations() -> impl Iterator<Item = (Rotation, Mirror)> {
        [Mirror::None, Mirror::X].into_iter().flat_map(|m| Rotation::ALL.into_iter().map(move |r| (r, m)))
    }

    pub fn new(rotation: Rotation, mirror: Mirror, offset: IVec3) -> Self {
        Self { rotation, mirror, offset }
    }

    fn matrix(&self) -> Mat2 {
        mat_mul(rotation_matrix(self.rotation), mirror_matrix(self.mirror))
    }

    /// Orientation only (no offset) applied to a position.
    #[inline]
    pub fn orient_pos(&self, p: IVec3) -> IVec3 {
        let m = self.matrix();
        IVec3::new(m[0][0] * p.x + m[0][1] * p.z, p.y, m[1][0] * p.x + m[1][1] * p.z)
    }

    /// Progress position → base position.
    #[inline]
    pub fn apply_pos(&self, p: IVec3) -> IVec3 {
        self.orient_pos(p) + self.offset
    }

    /// Progress block state → base orientation (facing, axis, rotation,
    /// connections, stair/rail shapes, hinges, chest halves...).
    pub fn apply_state(&self, state: &BlockState) -> BlockState {
        props::transform_state(state, self.rotation, self.mirror)
    }

    /// Transform a box of block cells (min inclusive, max exclusive).
    pub fn apply_box(&self, b: &BlockBox) -> BlockBox {
        let a = self.apply_pos(b.min);
        let c = self.apply_pos(b.max - IVec3::ONE);
        BlockBox::new(a.min(c), a.max(c) + IVec3::ONE)
    }

    /// Base → progress.
    pub fn inverse(&self) -> Transform {
        let m = self.matrix();
        // Orthogonal matrix: inverse = transpose.
        let inv = [[m[0][0], m[1][0]], [m[0][1], m[1][1]]];
        let (rotation, mirror) = [Mirror::None, Mirror::X, Mirror::Z]
            .into_iter()
            .flat_map(|mi| Rotation::ALL.into_iter().map(move |r| (r, mi)))
            .find(|&(r, mi)| mat_mul(rotation_matrix(r), mirror_matrix(mi)) == inv)
            .expect("every orthogonal 2x2 integer matrix is a rotation/mirror");
        let partial = Transform { rotation, mirror, offset: IVec3::ZERO };
        Transform { rotation, mirror, offset: -partial.orient_pos(self.offset) }
    }

    /// Same orientation (positions and block states) as `other`, ignoring offsets.
    pub fn same_orientation(&self, other: &Transform) -> bool {
        self.matrix() == other.matrix()
    }

    /// Human readable description, e.g. "rotation 90°, miroir X, décalage (13, -2, 7)".
    pub fn describe(&self) -> String {
        let mirror = match self.mirror {
            Mirror::None => String::new(),
            Mirror::X => ", miroir X".into(),
            Mirror::Z => ", miroir Z".into(),
        };
        format!(
            "rotation {}°{mirror}, décalage ({}, {}, {})",
            self.rotation.degrees(),
            self.offset.x,
            self.offset.y,
            self.offset.z
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_maps_north_to_east() {
        let t = Transform::new(Rotation::R90, Mirror::None, IVec3::ZERO);
        assert_eq!(t.apply_pos(IVec3::new(0, 0, -1)), IVec3::new(1, 0, 0));
        assert_eq!(t.apply_pos(IVec3::new(1, 5, 0)), IVec3::new(0, 5, 1));
    }

    #[test]
    fn inverse_round_trips_all_orientations() {
        let p = IVec3::new(3, -4, 11);
        for mirror in [Mirror::None, Mirror::X, Mirror::Z] {
            for rotation in Rotation::ALL {
                let t = Transform::new(rotation, mirror, IVec3::new(13, -2, 7));
                assert_eq!(t.inverse().apply_pos(t.apply_pos(p)), p, "{t:?}");
                assert_eq!(t.apply_pos(t.inverse().apply_pos(p)), p, "{t:?}");
            }
        }
    }

    #[test]
    fn mirror_z_is_mirror_x_then_half_turn() {
        let a = Transform::new(Rotation::R0, Mirror::Z, IVec3::ZERO);
        let b = Transform::new(Rotation::R180, Mirror::X, IVec3::ZERO);
        assert!(a.same_orientation(&b));
    }

    #[test]
    fn boxes_stay_boxes() {
        let t = Transform::new(Rotation::R90, Mirror::X, IVec3::new(5, 0, 0));
        let b = BlockBox::new(IVec3::new(0, 0, 0), IVec3::new(4, 2, 3));
        let tb = t.apply_box(&b);
        assert_eq!(tb.volume(), b.volume());
        for x in 0..4 {
            for z in 0..3 {
                assert!(tb.contains(t.apply_pos(IVec3::new(x, 1, z))));
            }
        }
    }
}
