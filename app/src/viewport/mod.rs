//! The interactive 3D view: camera navigation, hover picking, streaming of
//! chunk meshes to the GPU, overlays and the axis gizmo.

mod callback;
mod streamer;

use std::collections::VecDeque;
use std::sync::Arc;

use eframe::egui::{self, Color32, PointerButton, Rect, Sense, Stroke};
use eframe::egui_wgpu::{self, RenderState};
use glam::{IVec3, Vec2, Vec3};
use litestudio_mesh::VisibilityFilter;
use litestudio_render::{
    CameraController, CameraInput, FrameParams, FrameStats, Lines, NavMode, RenderSettings, Renderer, SceneStats,
};
use litestudio_schematic::BlockBox;

use crate::document::DocView;
use callback::ViewportCallback;
use streamer::MeshStreamer;

/// Vertex bytes uploaded per frame at most while streaming.
const UPLOAD_BUDGET: usize = 24 << 20;

/// Install the renderer in egui's callback resources (once, at startup).
pub fn install_renderer(gpu: &RenderState) {
    let renderer = Renderer::new(&gpu.device, gpu.target_format);
    gpu.renderer.write().callback_resources.insert(renderer);
}

/// A box drawn on top of the scene (e.g. a split region).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayBox {
    pub bounds: BlockBox,
    /// Linear RGBA.
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hover {
    pub pos: IVec3,
    pub state: u32,
}

/// Standard viewpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPreset {
    Iso,
    Top,
    Front,
    Side,
}

/// What the line buffer was built from: overlays, hovered block, highlight (pointer, colour bits).
type LinesKey = (Vec<OverlayBox>, Option<IVec3>, Option<(usize, [u32; 4])>);

pub struct Viewport3d {
    pub controller: CameraController,
    pub settings: RenderSettings,
    filter: VisibilityFilter,
    streamer: MeshStreamer,
    pub hover: Option<Hover>,
    /// Block under the cursor when the middle button was clicked this frame.
    pub middle_clicked: Option<Hover>,
    /// A tool waits for a block to be picked (left click); Escape cancels.
    pub picking: bool,
    /// The view was clicked last: movement keys go to it even when the
    /// pointer leaves it (until a text field is focused).
    engaged: bool,
    picked: Option<Hover>,
    overlays: Vec<OverlayBox>,
    /// Highlighted blocks (outlined slightly larger than the blocks) and their colour.
    highlight: Option<(Arc<[BlockBox]>, [f32; 4])>,
    shown_lines: Option<LinesKey>,
    frame_times: VecDeque<f32>,
    pub scene_stats: SceneStats,
    pub frame_stats: FrameStats,
    /// Bounds of the visible content, for framing.
    content: Option<BlockBox>,
}

impl Default for Viewport3d {
    fn default() -> Self {
        Self {
            controller: CameraController::default(),
            settings: RenderSettings::default(),
            filter: VisibilityFilter::default(),
            streamer: MeshStreamer::default(),
            hover: None,
            middle_clicked: None,
            picking: false,
            engaged: false,
            picked: None,
            overlays: Vec::new(),
            highlight: None,
            shown_lines: None,
            frame_times: VecDeque::with_capacity(120),
            scene_stats: SceneStats::default(),
            frame_stats: FrameStats::default(),
            content: None,
        }
    }
}

impl Viewport3d {
    /// Show `view`: upload its textures and stream every chunk. With
    /// `reset_camera`, frame the whole build (new document); otherwise keep
    /// the camera (edit, undo, new textures).
    pub fn attach(&mut self, ctx: &egui::Context, gpu: &RenderState, view: &DocView, reset_camera: bool) {
        self.streamer.reset();
        if let Some(r) = gpu.renderer.write().callback_resources.get_mut::<Renderer>() {
            r.clear_scene();
            r.set_palette(&gpu.device, &gpu.queue, &view.palette.baked);
        }
        self.shown_lines = None;
        self.hover = None;
        self.content = view.world.bounds();
        if reset_camera {
            self.filter = VisibilityFilter::default();
            self.overlays.clear();
            if let Some(b) = self.content {
                self.frame_box(b);
            }
        }
        self.streamer.request(ctx, &view.world, &view.palette, self.filter.clone(), view.world.chunk_coords());
    }

    pub fn frame_box(&mut self, b: BlockBox) {
        self.controller.frame(b.min.as_vec3(), b.max.as_vec3());
    }

    /// Look at `b` from outside the build: the camera stands on the side of
    /// the box facing away from the build's centre, slightly above, close
    /// enough for the box to fill most of the view.
    pub fn look_at(&mut self, b: BlockBox) {
        let (min, max) = (b.min.as_vec3(), b.max.as_vec3());
        let center = (min + max) * 0.5;
        let build = self.content.map_or(center, |c| (c.min.as_vec3() + c.max.as_vec3()) * 0.5);
        let mut out = Vec3::new(center.x - build.x, 0.0, center.z - build.z);
        if out.length() < 2.0 {
            out = Vec3::new(1.0, 0.0, 1.0);
        }
        let forward = -out.normalize();
        let yaw = forward.x.atan2(-forward.z);
        let radius = (max - min).length().max(6.0) * 0.5;
        let distance = radius / (self.controller.camera.fov_y * 0.5).tan() * 1.25;
        self.controller.orbit_to(center, yaw, -0.45, distance);
    }

    /// Outline these blocks (`None` clears).
    pub fn set_highlight(&mut self, highlight: Option<(Arc<[BlockBox]>, [f32; 4])>) {
        self.highlight = highlight;
    }

    pub fn frame_all(&mut self) {
        if let Some(b) = self.content {
            self.frame_box(b);
        }
    }

    /// Orbit around this block, keeping the viewing angle.
    pub fn focus_on(&mut self, block: IVec3) {
        let c = &self.controller;
        let (yaw, pitch) = (c.camera.yaw, c.camera.pitch);
        let distance = c.distance.clamp(6.0, 24.0);
        self.controller.orbit_to(block.as_vec3() + Vec3::splat(0.5), yaw, pitch, distance);
    }

    /// Frame `b` from the isometric viewpoint.
    pub fn frame_iso(&mut self, b: BlockBox) {
        self.frame_box(b);
        self.controller.camera.yaw = 0.75;
        self.controller.camera.pitch = -0.5;
        self.controller.update(&CameraInput::default());
    }

    pub fn preset(&mut self, preset: ViewPreset) {
        let Some(b) = self.content else { return };
        self.frame_box(b);
        let (yaw, pitch) = match preset {
            ViewPreset::Iso => (0.75, -0.5),
            ViewPreset::Top => (0.0, -1.55),
            ViewPreset::Front => (0.0, -0.05),
            ViewPreset::Side => (std::f32::consts::FRAC_PI_2, -0.05),
        };
        self.controller.camera.yaw = yaw;
        self.controller.camera.pitch = pitch;
        self.controller.update(&CameraInput::default());
    }

    /// Change what is visible; only affected chunks are re-meshed.
    pub fn set_filter(&mut self, ctx: &egui::Context, view: &DocView, filter: VisibilityFilter) {
        if filter == self.filter {
            return;
        }
        let affected = self.filter.affected_chunks(&filter, &view.world);
        self.filter = filter;
        self.streamer.request(ctx, &view.world, &view.palette, self.filter.clone(), affected);
    }

    /// The block picked since the last call, if any.
    pub fn take_picked(&mut self) -> Option<Hover> {
        self.picked.take()
    }

    pub fn set_overlays(&mut self, overlays: Vec<OverlayBox>) {
        self.overlays = overlays;
    }

    pub fn streaming_progress(&self) -> Option<f32> {
        self.streamer.is_busy().then(|| self.streamer.progress())
    }

    pub fn fps(&self) -> f32 {
        let n = self.frame_times.len();
        if n == 0 {
            return 0.0;
        }
        n as f32 / self.frame_times.iter().sum::<f32>().max(1e-6)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, gpu: &RenderState, view: &DocView) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        // The view never takes egui's keyboard focus (egui would then think a
        // widget is typing and block every key): a click releases a text field
        // instead, and makes the view the keyboard target.
        if response.clicked() || response.drag_started() || response.clicked_by(PointerButton::Middle) {
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            self.engaged = true;
        }
        if ui.ctx().egui_wants_keyboard_input() {
            self.engaged = false; // typing in a field
        }
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        if self.frame_times.len() == 120 {
            self.frame_times.pop_front();
        }
        self.frame_times.push_back(dt);

        let moving = self.handle_input(ui, &response, rect, dt);
        self.update_hover(&response, rect, view);
        self.middle_clicked = if response.clicked_by(PointerButton::Middle) { self.hover } else { None };
        // Double-click a block: orbit around it, a little closer.
        if response.double_clicked()
            && !self.picking
            && self.controller.mode == NavMode::Orbit
            && let Some(h) = self.hover
        {
            self.focus_on(h.pos);
        }
        if self.picking {
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.picking = false;
            } else if response.clicked_by(PointerButton::Primary)
                && let Some(h) = self.hover
            {
                self.picked = Some(h);
                self.picking = false;
            }
        }
        self.upload(gpu);
        self.update_lines(gpu);

        let ppp = ui.ctx().pixels_per_point();
        let size = (rect.size() * ppp).round();
        let frame = FrameParams {
            camera: self.controller.camera,
            size: glam::UVec2::new(size.x.max(1.0) as u32, size.y.max(1.0) as u32),
            settings: self.settings,
        };
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, ViewportCallback { frame }));
        self.axis_gizmo(ui, rect);

        if moving || self.streamer.is_busy() {
            ui.ctx().request_repaint();
        }
        response
    }

    /// Returns true while the camera is moving (keeps repainting).
    fn handle_input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect, dt: f32) -> bool {
        let delta = ui.input(|i| i.pointer.delta());
        let delta = Vec2::new(delta.x, delta.y);
        let mut input = CameraInput { dt, viewport_height: rect.height(), ..Default::default() };
        let dragged = |b| response.dragged_by(b);
        match self.controller.mode {
            NavMode::Orbit => {
                if dragged(PointerButton::Primary) {
                    input.rotate = delta;
                }
                if dragged(PointerButton::Secondary) || dragged(PointerButton::Middle) {
                    input.pan = delta;
                }
            }
            NavMode::Fly => {
                if dragged(PointerButton::Primary) || dragged(PointerButton::Secondary) {
                    input.rotate = delta;
                }
            }
        }
        if response.hovered() {
            input.scroll = ui.input(|i| i.smooth_scroll_delta.y) / 40.0;
        }
        let active = self.engaged || response.hovered();
        if active && !ui.ctx().egui_wants_keyboard_input() {
            ui.input(|i| {
                use egui::Key::*;
                // Works on QWERTY (WASD) and AZERTY (ZQSD) keyboards.
                let any = |keys: &[egui::Key]| f32::from(keys.iter().any(|&k| i.key_down(k)));
                input.movement = Vec3::new(
                    any(&[D]) - any(&[A, Q]),
                    any(&[Space, E]) - f32::from(i.modifiers.shift || i.key_down(C)),
                    any(&[W, Z]) - any(&[S]),
                );
                input.boost = i.modifiers.ctrl; // sprint, like Minecraft
                if i.key_pressed(V) {
                    let next = if self.controller.mode == NavMode::Orbit { NavMode::Fly } else { NavMode::Orbit };
                    self.controller.set_mode(next);
                }
            });
        }
        let moving = input.rotate != Vec2::ZERO
            || input.pan != Vec2::ZERO
            || input.scroll != 0.0
            || (self.controller.mode == NavMode::Fly && input.movement != Vec3::ZERO);
        self.controller.update(&input);
        moving
    }

    fn update_hover(&mut self, response: &egui::Response, rect: Rect, view: &DocView) {
        self.hover = None;
        let Some(p) = response.hover_pos() else { return };
        if response.dragged() {
            return;
        }
        let ndc = glam::Vec2::new(
            (p.x - rect.left()) / rect.width() * 2.0 - 1.0,
            1.0 - (p.y - rect.top()) / rect.height() * 2.0,
        );
        let (origin, dir) = self.controller.camera.ray(ndc, rect.width() / rect.height().max(1.0));
        let palette = &view.palette;
        let hit = view.world.raycast(origin, dir, 2000.0, &self.filter, |v| palette.is_visible(u32::from(v)));
        self.hover = hit.map(|h| Hover { pos: h.pos, state: u32::from(h.state) });
    }

    fn upload(&mut self, gpu: &RenderState) {
        let meshes = self.streamer.drain(UPLOAD_BUDGET);
        let mut egui_renderer = gpu.renderer.write();
        let Some(renderer) = egui_renderer.callback_resources.get_mut::<Renderer>() else { return };
        for m in &meshes {
            renderer.scene.insert(&gpu.device, &gpu.queue, m);
        }
        self.scene_stats = renderer.scene.stats();
        self.frame_stats = renderer.stats();
    }

    fn update_lines(&mut self, gpu: &RenderState) {
        let hover = self.hover.map(|h| h.pos);
        let highlight_key =
            self.highlight.as_ref().map(|(b, c)| (Arc::as_ptr(b) as *const BlockBox as usize, c.map(f32::to_bits)));
        let key = (self.overlays.clone(), hover, highlight_key);
        if self.shown_lines.as_ref() == Some(&key) {
            return;
        }
        let mut lines = Lines::default();
        for o in &self.overlays {
            lines.aabb(o.bounds.min.as_vec3(), o.bounds.max.as_vec3(), o.color);
        }
        if let Some((boxes, color)) = &self.highlight {
            let pad = Vec3::splat(0.03);
            for b in boxes.iter() {
                lines.aabb(b.min.as_vec3() - pad, b.max.as_vec3() + pad, *color);
            }
        }
        if let Some(p) = hover {
            let pad = Vec3::splat(0.004);
            lines.aabb(p.as_vec3() - pad, p.as_vec3() + Vec3::ONE + pad, [1.0, 1.0, 1.0, 0.9]);
        }
        if let Some(r) = gpu.renderer.write().callback_resources.get_mut::<Renderer>() {
            r.set_lines(lines);
        }
        self.shown_lines = Some(key);
    }

    /// Small X/Y/Z axes in the bottom-right corner, oriented like the camera.
    fn axis_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        let center = rect.right_bottom() + egui::vec2(-46.0, -46.0);
        let view = self.controller.camera.view();
        let p = ui.painter();
        p.circle_filled(center, 34.0, Color32::from_black_alpha(90));
        let mut axes = [
            (Vec3::X, "X", Color32::from_rgb(235, 87, 87)),
            (Vec3::Y, "Y", Color32::from_rgb(110, 207, 100)),
            (Vec3::Z, "Z", Color32::from_rgb(90, 150, 245)),
        ]
        .map(|(a, label, color)| (view.transform_vector3(a), label, color));
        // Draw the axes pointing away from the viewer first.
        axes.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
        for (v, label, color) in axes {
            let tip = center + egui::vec2(v.x, -v.y) * 26.0;
            p.line_segment([center, tip], Stroke::new(2.0, color));
            p.circle_filled(tip, 7.0, color);
            p.text(tip, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.0), Color32::BLACK);
        }
    }
}
