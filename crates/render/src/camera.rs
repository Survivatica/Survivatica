//! Camera and the two navigation modes.
//!
//! * **Orbit**: rotate around a target (left drag), pan (right/middle drag),
//!   zoom (wheel).
//! * **Fly**: free movement like Minecraft spectator mode: WASD, Space/Shift for
//!   up/down, mouse look while the right button is held, Ctrl to go faster, wheel
//!   to change speed.

use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    /// Radians, 0 = looking towards -Z, increasing clockwise seen from above.
    pub yaw: f32,
    /// Radians, positive = looking up.
    pub pitch: f32,
    pub fov_y: f32,
    pub near: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { eye: Vec3::new(0.0, 10.0, 20.0), yaw: 0.0, pitch: -0.3, fov_y: 60f32.to_radians(), near: 0.05 }
    }
}

impl Camera {
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, -cy * cp)
    }

    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(cy, 0.0, sy)
    }

    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(self.eye, self.forward(), Vec3::Y)
    }

    /// Reverse-Z infinite projection (wgpu NDC: Z in [0, 1], Y up): best depth
    /// precision for huge builds.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective_infinite_reverse(self.fov_y, aspect.max(1e-3), self.near)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// World-space ray through a point in normalized device coordinates.
    pub fn ray(&self, ndc: glam::Vec2, aspect: f32) -> (Vec3, Vec3) {
        let inv = self.view_proj(aspect).inverse();
        let far = inv.project_point3(ndc.extend(1e-4));
        (self.eye, (far - self.eye).normalize())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavMode {
    #[default]
    Orbit,
    Fly,
}

/// Input for one frame, independent of the UI toolkit.
#[derive(Debug, Clone, Copy, Default)]
pub struct CameraInput {
    pub dt: f32,
    /// Pixels moved while rotating (orbit: left drag, fly: right drag / captured).
    pub rotate: glam::Vec2,
    /// Pixels moved while panning (orbit only).
    pub pan: glam::Vec2,
    /// Wheel steps (positive = towards the scene / faster).
    pub scroll: f32,
    /// Fly movement axes in [-1, 1]: x = right, y = up, z = forward.
    pub movement: Vec3,
    pub boost: bool,
    /// Viewport height in pixels, to scale panning.
    pub viewport_height: f32,
}

#[derive(Debug, Clone)]
pub struct CameraController {
    pub camera: Camera,
    pub mode: NavMode,
    /// Orbit target (also used when switching back from fly).
    pub target: Vec3,
    pub distance: f32,
    /// Fly speed in blocks per second.
    pub fly_speed: f32,
    pub sensitivity: f32,
}

impl Default for CameraController {
    fn default() -> Self {
        let mut c = Self {
            camera: Camera::default(),
            mode: NavMode::Orbit,
            target: Vec3::ZERO,
            distance: 30.0,
            fly_speed: 12.0,
            sensitivity: 0.005,
        };
        c.sync_orbit();
        c
    }
}

const PITCH_LIMIT: f32 = 1.55;

impl CameraController {
    /// Frame a box: orbit around its centre from a 3/4 view.
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        let center = (min + max) * 0.5;
        let radius = (max - min).length().max(4.0) * 0.5;
        self.target = center;
        self.camera.yaw = 0.75;
        self.camera.pitch = -0.5;
        self.distance = radius / (self.camera.fov_y * 0.5).tan() * 0.95;
        self.fly_speed = (radius * 0.4).clamp(6.0, 120.0);
        self.mode = NavMode::Orbit;
        self.sync_orbit();
    }

    /// Orbit around `target` from the given angles and distance.
    pub fn orbit_to(&mut self, target: Vec3, yaw: f32, pitch: f32, distance: f32) {
        self.target = target;
        self.camera.yaw = yaw;
        self.camera.pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        self.distance = distance.max(2.0);
        self.fly_speed = (distance * 0.3).clamp(6.0, 120.0);
        self.mode = NavMode::Orbit;
        self.sync_orbit();
    }

    pub fn set_mode(&mut self, mode: NavMode) {
        if mode == self.mode {
            return;
        }
        if mode == NavMode::Orbit {
            // Orbit around the point we were looking at.
            self.target = self.camera.eye + self.camera.forward() * self.distance;
        }
        self.mode = mode;
    }

    fn sync_orbit(&mut self) {
        self.camera.eye = self.target - self.camera.forward() * self.distance;
    }

    pub fn update(&mut self, input: &CameraInput) {
        let cam = &mut self.camera;
        cam.yaw = (cam.yaw + input.rotate.x * self.sensitivity).rem_euclid(std::f32::consts::TAU);
        cam.pitch = (cam.pitch - input.rotate.y * self.sensitivity).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        match self.mode {
            NavMode::Orbit => {
                if input.scroll != 0.0 {
                    self.distance = (self.distance * 0.88f32.powf(input.scroll)).clamp(0.5, 50_000.0);
                }
                if input.pan != glam::Vec2::ZERO {
                    let up = cam.right().cross(cam.forward());
                    let per_pixel = 2.0 * self.distance * (cam.fov_y * 0.5).tan() / input.viewport_height.max(1.0);
                    self.target += (-cam.right() * input.pan.x + up * input.pan.y) * per_pixel;
                }
                self.sync_orbit();
            }
            NavMode::Fly => {
                if input.scroll != 0.0 {
                    self.fly_speed = (self.fly_speed * 1.2f32.powf(input.scroll)).clamp(1.0, 2000.0);
                }
                let flat_forward = Vec3::new(cam.forward().x, 0.0, cam.forward().z).normalize_or_zero();
                let dir = cam.right() * input.movement.x + Vec3::Y * input.movement.y + flat_forward * input.movement.z;
                let speed = self.fly_speed * if input.boost { 4.0 } else { 1.0 };
                cam.eye += dir.normalize_or_zero() * speed * input.dt;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_and_right_are_orthonormal() {
        let c = Camera { yaw: 0.7, pitch: 0.3, ..Default::default() };
        assert!((c.forward().length() - 1.0).abs() < 1e-5);
        assert!(c.forward().dot(c.right()).abs() < 1e-5);
        assert!((Camera::default().right() - Vec3::X).length() < 1e-5, "yaw 0 looks at -Z, right is +X");
    }

    #[test]
    fn framing_puts_the_target_in_front() {
        let mut c = CameraController::default();
        c.frame(Vec3::ZERO, Vec3::splat(10.0));
        let to_target = (c.target - c.camera.eye).normalize();
        assert!(to_target.dot(c.camera.forward()) > 0.999);
    }

    #[test]
    fn switching_modes_keeps_the_view() {
        let mut c = CameraController::default();
        let before = c.camera;
        c.set_mode(NavMode::Fly);
        c.set_mode(NavMode::Orbit);
        assert!((c.camera.eye - before.eye).length() < 1e-3);
    }
}
