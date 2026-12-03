//! Projects: every build followed in survival, as cards (preview, progress,
//! status), a dashboard per project, and statistics across all of them.

mod dashboard;
mod stats;

use std::collections::HashMap;

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Layout, RichText, Sense, Stroke, Vec2};
use litestudio_store::{Project, Status};

use super::{Action, PageContext};
use crate::icons;
use crate::theme::{self, color, format_count};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Projects,
    Statistics,
}

#[derive(Default)]
pub struct ProjectsPage {
    tab: Tab,
    /// `None`: every status.
    filter: Option<Status>,
    selected: Option<String>,
    /// Preview textures by project id (`None`: no image).
    previews: HashMap<String, Option<Preview>>,
    dashboard: dashboard::Dashboard,
}

pub fn status_label(s: Status) -> &'static str {
    match s {
        Status::Planned => "To do",
        Status::Building => "In progress",
        Status::Done => "Finished",
    }
}

pub fn status_color(s: Status) -> Color32 {
    match s {
        Status::Planned => color::INFO,
        Status::Building => color::ACCENT,
        Status::Done => color::WARNING,
    }
}

pub fn status_icon(s: Status) -> &'static str {
    match s {
        Status::Planned => icons::CIRCLE_DASHED,
        Status::Building => icons::HAMMER,
        Status::Done => icons::TROPHY,
    }
}

pub fn project_color(p: &Project) -> Color32 {
    let c = p.color.unwrap_or([0x2a, 0x3a, 0x4a]);
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A project's preview image, cropped to the build (the image around it is
/// transparent), drawn centred on the project's colour.
#[derive(Clone)]
pub struct Preview {
    tex: egui::TextureHandle,
    /// Part of the texture holding the build.
    uv: egui::Rect,
    /// Width / height of that part.
    aspect: f32,
}

impl Preview {
    fn load(ctx: &egui::Context, path: &std::path::Path, id: &str) -> Option<Self> {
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
        let tex = ctx.load_texture(format!("project-preview-{id}"), image, egui::TextureOptions::LINEAR);
        let uv = egui::Rect::from_min_max(
            egui::pos2(x0 as f32 / w as f32, y0 as f32 / h as f32),
            egui::pos2(x1 as f32 / w as f32, y1 as f32 / h as f32),
        );
        Some(Self { tex, uv, aspect: (x1 - x0) as f32 / (y1 - y0) as f32 })
    }

    /// Draw the build in `square`, a `margin` (fraction of its side) from its edges.
    pub fn paint(&self, painter: &egui::Painter, square: egui::Rect, margin: f32) {
        let inner = square.shrink(square.width().min(square.height()) * margin);
        let size = if self.aspect >= inner.width() / inner.height() {
            Vec2::new(inner.width(), inner.width() / self.aspect)
        } else {
            Vec2::new(inner.height() * self.aspect, inner.height())
        };
        painter.image(self.tex.id(), egui::Rect::from_center_size(inner.center(), size), self.uv, Color32::WHITE);
    }
}

impl ProjectsPage {
    /// Show this project's dashboard (`None`: the list).
    #[cfg(test)]
    pub fn open_for_test(&mut self, id: Option<&str>, stats: bool) {
        self.tab = if stats { Tab::Statistics } else { Tab::Projects };
        self.selected = id.map(str::to_owned);
    }

    /// The preview of a project, loaded once.
    fn preview(&mut self, ctx: &egui::Context, cx: &PageContext, id: &str) -> Option<Preview> {
        self.previews
            .entry(id.to_owned())
            .or_insert_with(|| Preview::load(ctx, &cx.library.store.as_ref()?.project_preview(id), id))
            .clone()
    }

    /// A project was created or deleted: its preview may have changed.
    pub fn forget_preview(&mut self, id: &str) {
        self.previews.remove(id);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        if let Some(id) = self.selected.clone() {
            match cx.library.projects.iter().find(|p| p.id == id).cloned() {
                Some(p) => {
                    let preview = self.preview(ui.ctx(), cx, &p.id);
                    if !self.dashboard.show(ui, cx, &p, preview.as_ref()) {
                        self.selected = None;
                    }
                    return;
                }
                None => self.selected = None,
            }
        }
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(24.0);
            let width = ui.available_width().min(1280.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(width);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    self.header(ui, cx);
                    ui.add_space(14.0);
                    match self.tab {
                        Tab::Projects => {
                            detected(ui, cx);
                            self.grid(ui, cx);
                        }
                        Tab::Statistics => stats::show(ui, cx),
                    }
                });
            });
            ui.add_space(32.0);
        });
    }

    fn header(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        ui.horizontal(|ui| {
            ui.label(theme::icon(icons::KANBAN, 26.0).color(color::ACCENT));
            ui.label(RichText::new("Projects").size(24.0).strong());
            ui.add_space(16.0);
            theme::segmented(ui, &mut self.tab, &[(Tab::Projects, "Builds"), (Tab::Statistics, "Statistics")]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can = cx.doc.is_some() && cx.library.store.is_some();
                let b = ui
                    .add_enabled(
                        can,
                        egui::Button::new(format!("{}  New project from the open schematic", icons::PLUS)),
                    )
                    .on_hover_text("Follow the open schematic in survival (its work is saved too)")
                    .on_disabled_hover_text("Open a schematic first");
                if b.clicked() {
                    cx.push(Action::NewProjectFromDoc);
                }
            });
        });
        if let Some(e) = &cx.library.error {
            ui.label(RichText::new(e).color(color::ERROR));
        }
        if self.tab == Tab::Projects && !cx.library.projects.is_empty() {
            ui.add_space(8.0);
            let count =
                |s: Option<Status>| cx.library.projects.iter().filter(|p| s.is_none_or(|s| p.status == s)).count();
            let label = |s: Option<Status>, name: &str| format!("{name} ({})", count(s));
            let all = label(None, "All");
            let building = label(Some(Status::Building), status_label(Status::Building));
            let planned = label(Some(Status::Planned), status_label(Status::Planned));
            let done = label(Some(Status::Done), status_label(Status::Done));
            theme::segmented(
                ui,
                &mut self.filter,
                &[
                    (None, all.as_str()),
                    (Some(Status::Building), building.as_str()),
                    (Some(Status::Planned), planned.as_str()),
                    (Some(Status::Done), done.as_str()),
                ],
            );
        }
    }

    fn grid(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let mut projects: Vec<Project> =
            cx.library.projects.iter().filter(|p| self.filter.is_none_or(|s| p.status == s)).cloned().collect();
        // In progress first, then to do, then finished; most recent activity first.
        projects.sort_by_key(|p| {
            let rank = Status::ALL.iter().position(|&s| s == p.status).unwrap_or(9);
            (rank, std::cmp::Reverse(p.last_reading_at.unwrap_or(p.created_at)))
        });
        if projects.is_empty() {
            theme::card(ui, |ui| {
                ui.label(RichText::new("No project yet.").strong());
                ui.label(
                    RichText::new(
                        "Start one when exporting a schematic (Export, then “Export and start a project”), from the open \
                         schematic with the button above, or place any schematic with Litematica in a singleplayer \
                         world: Survivatica notices it and offers to follow it.",
                    )
                    .color(color::TEXT_DIM),
                );
            });
            return;
        }
        // Two cards per row (one when the window is narrow).
        let gap = 16.0;
        let avail = ui.available_width();
        let cols = if avail >= 820.0 { 2 } else { 1 };
        let width = (avail - gap * (cols - 1) as f32) / cols as f32;
        let height = (width * 0.36).clamp(180.0, 250.0);
        for row in projects.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for p in row {
                    let preview = self.preview(ui.ctx(), cx, &p.id);
                    if card(ui, cx, p, preview.as_ref(), Vec2::new(width, height)).clicked() {
                        self.selected = Some(p.id.clone());
                    }
                }
            });
            ui.add_space(gap);
        }
    }
}

/// Schematics placed with Litematica that no project follows yet.
fn detected(ui: &mut egui::Ui, cx: &mut PageContext) {
    for d in &cx.tracker.detected {
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::MAP_PIN, 22.0).color(color::INFO));
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("New schematic placed: {}", d.identity.name)).strong());
                    let o = d.placement.origin;
                    let world = d.world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(
                        RichText::new(format!("{world} ({}) at {} {} {}", d.dimension.label(), o.x, o.y, o.z))
                            .color(color::TEXT_DIM)
                            .size(12.5),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Ignore").on_hover_text("Never ask again for this placement").clicked() {
                        cx.actions.push(Action::IgnoreDetected(d.key.clone()));
                    }
                    if theme::primary_button(ui, format!("{}  Follow this build", icons::PLUS)).clicked() {
                        cx.actions.push(Action::TrackDetected(d.key.clone()));
                    }
                });
            });
        });
        ui.add_space(10.0);
    }
}

/// One project as a card: preview on its colour, name, progress and status.
fn card(ui: &mut egui::Ui, cx: &PageContext, p: &Project, preview: Option<&Preview>, size: Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(16),
        if hovered { color::CARD_HOVER } else { color::CARD },
        Stroke::new(1.0, if hovered { color::WIDGET_BORDER } else { color::BORDER }),
        egui::StrokeKind::Inside,
    );
    let pad = 12.0;
    let square = egui::Rect::from_min_size(rect.min + Vec2::splat(pad), Vec2::splat(size.y - 2.0 * pad));
    painter.rect_filled(square, CornerRadius::same(14), project_color(p));
    if let Some(preview) = preview {
        preview.paint(&painter, square, 0.1);
    }

    let info =
        egui::Rect::from_min_max(egui::pos2(square.max.x + 20.0, rect.min.y + 16.0), rect.max - Vec2::new(18.0, 16.0));
    // Status, top right.
    let status = format!("{}  {}", status_icon(p.status), status_label(p.status));
    let font = FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(status.clone(), font.clone(), status_color(p.status));
    let pill = egui::Rect::from_min_size(
        egui::pos2(info.max.x - galley.size().x - 16.0, info.min.y),
        galley.size() + Vec2::new(16.0, 6.0),
    );
    painter.rect_filled(pill, CornerRadius::same(10), status_color(p.status).gamma_multiply(0.14));
    painter.text(pill.center(), Align2::CENTER_CENTER, status, font, status_color(p.status));

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(info).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(info);
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.set_max_width(info.width());
    ui.add(egui::Label::new(RichText::new(&p.name).size(20.0).strong()).truncate());
    let link = cx.library.links.iter().find(|(id, _)| id == &p.id).map(|(_, l)| l);
    let place = match link {
        Some(l) => format!("{}  {}", icons::MAP_PIN, l.world_name),
        None => format!("{}  not placed yet", icons::LINK_BREAK),
    };
    ui.label(RichText::new(place).size(13.0).color(color::TEXT_FAINT));
    ui.add_space(10.0);
    let done = p.completion();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{:.0} %", done * 100.0)).size(26.0).strong().color(status_color(p.status)));
        ui.label(
            RichText::new(format!("{} / {} blocks", format_count(p.built), format_count(p.total_blocks)))
                .color(color::TEXT_DIM)
                .size(14.0),
        );
    });
    theme::meter(ui, done as f32, status_color(p.status));
    ui.add_space(10.0);
    let [x, y, z] = p.size;
    let mut facts = vec![format!("{}  {x} × {y} × {z}", icons::RULER)];
    if let Some(t) = p.last_reading_at.filter(|_| p.status != Status::Planned) {
        facts.push(format!("{}  last activity {}", icons::CLOCK, crate::timefmt::ago(t)));
    }
    match (p.started_at, p.finished_at) {
        (Some(a), Some(b)) => facts.push(format!("{}  built in {}", icons::TIMER, crate::timefmt::duration(b - a))),
        (Some(a), None) => facts.push(format!("{}  started {}", icons::CALENDAR_BLANK, crate::timefmt::date(a))),
        _ => {}
    }
    for f in facts {
        ui.add(egui::Label::new(RichText::new(f).size(13.0).color(color::TEXT_DIM)).truncate());
    }
    resp
}
