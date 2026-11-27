use glam::{Mat4, Vec3, Vec4};

/// Six clip planes extracted from a view-projection matrix (reverse-Z infinite:
/// the far plane is dropped).
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [Vec4; 5],
}

impl Frustum {
    pub fn from_view_proj(m: Mat4) -> Self {
        let r = |i: usize| m.row(i);
        let planes =
            [r(3) + r(0), r(3) - r(0), r(3) + r(1), r(3) - r(1), r(3) - r(2)].map(|p| p / p.truncate().length());
        Self { planes }
    }

    /// Conservative AABB test.
    pub fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let n = p.truncate();
            let positive = Vec3::select(n.cmpge(Vec3::ZERO), max, min);
            n.dot(positive) + p.w >= 0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Camera;

    #[test]
    fn boxes_in_front_pass_boxes_behind_fail() {
        let cam = Camera { eye: Vec3::ZERO, yaw: 0.0, pitch: 0.0, ..Default::default() };
        let f = Frustum::from_view_proj(cam.view_proj(1.5));
        assert!(f.intersects_aabb(Vec3::new(-1.0, -1.0, -11.0), Vec3::new(1.0, 1.0, -9.0)));
        assert!(!f.intersects_aabb(Vec3::new(-1.0, -1.0, 9.0), Vec3::new(1.0, 1.0, 11.0)));
        assert!(!f.intersects_aabb(Vec3::new(100.0, -1.0, -11.0), Vec3::new(101.0, 1.0, -9.0)));
    }
}
