//! Preview images of builds (projects, saved works): loaded once, again when
//! the file changes, cropped to the build (the rest of the image is
//! transparent) and drawn centred with a margin.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::{self, Color32, Vec2};

#[derive(Clone)]
pub struct Thumbnail {
    tex: egui::TextureHandle,
    /// Part of the texture holding the build.
    uv: egui::Rect,
    /// Width / height of that part.
    aspect: f32,
}

impl Thumbnail {
    fn load(ctx: &egui::Context, path: &Path) -> Option<Self> {
        let (rgba, [w, h]) = crate::projects::read_png(path)?;
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
            if px[3] > 0 {
                let (x, y) = (i % w, i / w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let tex = ctx.load_texture(format!("thumbnail-{}", path.display()), image, egui::TextureOptions::LINEAR);
        let uv = egui::Rect::from_min_max(
            egui::pos2(x0 as f32 / w as f32, y0 as f32 / h as f32),
            egui::pos2(x1 as f32 / w as f32, y1 as f32 / h as f32),
        );
        Some(Self { tex, uv, aspect: (x1 - x0) as f32 / (y1 - y0) as f32 })
    }

    /// Draw the build in `rect`, a `margin` (fraction of its smaller side) from its edges.
    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect, margin: f32) {
        let inner = rect.shrink(rect.width().min(rect.height()) * margin);
        let size = if self.aspect >= inner.width() / inner.height() {
            Vec2::new(inner.width(), inner.width() / self.aspect)
        } else {
            Vec2::new(inner.height() * self.aspect, inner.height())
        };
        painter.image(self.tex.id(), egui::Rect::from_center_size(inner.center(), size), self.uv, Color32::WHITE);
    }
}

#[derive(Default)]
pub struct Thumbnails {
    /// Image file → (its modification time when loaded, the thumbnail).
    loaded: HashMap<PathBuf, (Option<SystemTime>, Option<Thumbnail>)>,
}

impl Thumbnails {
    /// The thumbnail in the image at `path` (`None` when there is none).
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<Thumbnail> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some((when, thumb)) = self.loaded.get(path)
            && *when == modified
        {
            return thumb.clone();
        }
        let thumb = modified.and_then(|_| Thumbnail::load(ctx, path));
        self.loaded.insert(path.to_owned(), (modified, thumb.clone()));
        thumb
    }
}
