//! Home. The first time: three steps to get going. Afterwards: pick up the
//! last thing worked on, the projects being built, and everything opened or
//! saved recently in one list.

use std::path::PathBuf;

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2};
use litestudio_store::{Status, WorkInfo};

use super::{Action, Page, PageContext, SettingsSection};
use crate::icons;
use crate::theme::{self, color, format_count};
use crate::thumbnails::Thumbnail;
use crate::timefmt;

/// Something to reopen.
#[derive(Clone)]
enum Item {
    Work(WorkInfo),
    /// A file, and when it was last opened (if known).
    File(PathBuf, Option<i64>),
}

impl Item {
    fn time(&self) -> i64 {
        match self {
            Item::Work(w) => w.saved_at,
            Item::File(_, t) => t.unwrap_or(0),
        }
    }
}

/// Saved works and recent files, most recent first. A file a saved work was
/// opened from is the work.
fn items(cx: &PageContext) -> Vec<Item> {
    let works = &cx.library.works;
    let mut items: Vec<Item> = works.iter().cloned().map(Item::Work).collect();
    for p in &cx.settings.recent_files {
        if !works.iter().any(|w| &w.source_path == p) {
            items.push(Item::File(p.clone(), cx.settings.recent_opened.get(p).copied()));
        }
    }
    // Stable: files without a date keep the recent files' order.
    items.sort_by_key(|i| std::cmp::Reverse(i.time()));
    items
}

pub fn show(ui: &mut egui::Ui, cx: &mut PageContext) {
    let first_time =
        cx.library.works.is_empty() && cx.settings.recent_files.is_empty() && cx.library.projects.is_empty();
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        let width = ui.available_width().min(1100.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                if first_time {
                    welcome(ui, cx);
                } else {
                    dashboard(ui, cx);
                }
            });
        });
        ui.add_space(32.0);
    });
}

// ------------------------------------------------------------------ first time

fn welcome(ui: &mut egui::Ui, cx: &mut PageContext) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Image::new(&cx.resources.logo).fit_to_exact_size(Vec2::splat(96.0)));
        ui.add_space(8.0);
        ui.label(RichText::new(crate::branding::NAME).size(34.0).strong());
        ui.label(
            RichText::new("Get your Litematica schematics ready to build in survival")
                .size(16.0)
                .color(color::TEXT_DIM),
        );
        ui.label(RichText::new(format!("version {}", crate::update::CURRENT)).size(12.0).color(color::TEXT_FAINT));
    });
    ui.add_space(32.0);
    theme::section_title(ui, icons::LIGHTNING, "Get started in three steps");
    ui.columns(3, |cols| {
        step(&mut cols[0], "1", "Minecraft textures", |ui| {
            let (glyph, c, text) = texture_status(cx);
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::icon(glyph, 16.0).color(c));
                ui.label(RichText::new(text).color(c));
            });
            ui.label(
                RichText::new("Blocks are drawn with your game's textures. Nothing to do if Minecraft is installed.")
                    .color(color::TEXT_DIM)
                    .size(12.5),
            );
            ui.add_space(4.0);
            if ui.button(format!("{}  Configure", icons::GEAR)).clicked() {
                cx.actions.push(Action::OpenSettings(Some(SettingsSection::Textures)));
            }
        });
        step(&mut cols[1], "2", "Open a schematic", |ui| {
            ui.label(
                RichText::new("Any .litematic file: from Litematica's schematics folder, a download…")
                    .color(color::TEXT_DIM)
                    .size(12.5),
            );
            ui.add_space(4.0);
            if theme::primary_button(ui, format!("{}  Open a .litematic file", icons::FOLDER_OPEN)).clicked() {
                cx.actions.push(Action::OpenDialog);
            }
            ui.label(RichText::new("or drop a file into the window").color(color::TEXT_FAINT).size(12.0));
        });
        step(&mut cols[2], "3", "Prepare it, then build", |ui| {
            for (page, text) in [
                (Page::Prune, "Clean up what nobody will see"),
                (Page::Replace, "Replace rare blocks with easy ones"),
                (Page::Split, "Split into shulker-sized regions"),
                (Page::Projects, "Follow your build in survival"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(page.icon(), 15.0).color(color::ACCENT));
                    ui.label(RichText::new(text).size(13.0));
                });
            }
        });
    });
    ui.add_space(28.0);
    how_it_works(ui, true);
}

fn step(ui: &mut egui::Ui, number: &str, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    theme::card(ui, |ui| {
        ui.set_min_height(170.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 13.0, color::ACCENT_DIM);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                number,
                egui::FontId::proportional(14.0),
                color::ACCENT,
            );
            ui.label(RichText::new(title).strong().size(16.0));
        });
        ui.add_space(6.0);
        add(ui);
    });
}

fn texture_status(cx: &PageContext) -> (&'static str, Color32, String) {
    use crate::resources::Status as Res;
    match &cx.resources.status {
        _ if cx.settings.flat_colours => (icons::PALETTE, color::TEXT_DIM, "Flat colors (chosen in Settings)".into()),
        Res::Ready => (icons::CHECK_CIRCLE, color::ACCENT, format!("Ready: {}", cx.resources.describe())),
        Res::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Loading…".into()),
        Res::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
        Res::Flat => (icons::WARNING, color::WARNING, "No Minecraft installation found: flat colors".into()),
    }
}

// ------------------------------------------------------------------ afterwards

fn dashboard(ui: &mut egui::Ui, cx: &mut PageContext) {
    ui.add_space(28.0);
    ui.horizontal(|ui| {
        ui.add(egui::Image::new(&cx.resources.logo).fit_to_exact_size(Vec2::splat(44.0)));
        ui.vertical(|ui| {
            ui.label(RichText::new(crate::branding::NAME).size(24.0).strong());
            ui.label(RichText::new("Get your schematics ready to build in survival").color(color::TEXT_DIM));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::primary_button(ui, format!("{}  Open a .litematic file", icons::FOLDER_OPEN))
                .on_hover_text("Or drop a file into the window (Ctrl+O)")
                .clicked()
            {
                cx.actions.push(Action::OpenDialog);
            }
        });
    });
    ui.add_space(20.0);
    // Textures: only when something needs attention.
    if !cx.settings.flat_colours && !matches!(cx.resources.status, crate::resources::Status::Ready) {
        let (glyph, c, text) = texture_status(cx);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::icon(glyph, 18.0).color(c));
                ui.label(RichText::new(text).color(c));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(format!("{}  Configure", icons::GEAR)).clicked() {
                        cx.actions.push(Action::OpenSettings(Some(SettingsSection::Textures)));
                    }
                });
            });
        });
        ui.add_space(16.0);
    }

    let items = items(cx);
    if let Some(first) = items.first() {
        theme::section_title(ui, icons::PLAY, "Continue");
        continue_card(ui, cx, first);
        ui.add_space(24.0);
    }
    projects(ui, cx);
    if items.len() > 1 {
        theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Recent");
        recent_grid(ui, cx, &items[1..]);
        ui.add_space(24.0);
    }
    how_it_works(ui, false);
}

fn thumbnail_of(cx: &mut PageContext, ctx: &egui::Context, item: &Item) -> Option<Thumbnail> {
    match item {
        Item::Work(w) => {
            let path = cx.library.store.as_ref()?.work_thumbnail(&w.id);
            cx.thumbnails.get(ctx, &path)
        }
        Item::File(..) => None,
    }
}

/// The square on the left of a card: the build's preview, or an icon.
fn paint_square(ui: &egui::Ui, rect: egui::Rect, thumb: Option<&Thumbnail>, glyph: &str, faded: bool) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(12), color::WIDGET);
    match thumb {
        Some(t) => t.paint(p, rect, 0.1),
        None => {
            let c = if faded { color::TEXT_FAINT } else { color::TEXT_DIM };
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                glyph,
                egui::FontId::new(rect.height() * 0.32, egui::FontFamily::Name(theme::ICON_FAMILY.into())),
                c,
            );
        }
    }
}

fn describe(item: &Item) -> (String, String, Option<String>) {
    match item {
        Item::Work(w) => {
            let edits = match w.head {
                0 => "no edits".to_owned(),
                1 => "1 edit".to_owned(),
                n => format!("{n} edits"),
            };
            let delta = w.blocks as i64 - w.base_blocks as i64;
            let change = if delta == 0 {
                String::new()
            } else {
                format!(" ({}{})", if delta < 0 { "−" } else { "+" }, format_count(delta.unsigned_abs()))
            };
            (
                w.name.clone(),
                format!("{edits} · {} blocks{change}", format_count(w.blocks)),
                Some(format!("saved {}", timefmt::ago(w.saved_at))),
            )
        }
        Item::File(p, t) => {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
            (name, dir, t.map(|t| format!("opened {}", timefmt::ago(t))))
        }
    }
}

fn open_action(item: &Item) -> Action {
    match item {
        Item::Work(w) => Action::OpenWork(w.id.clone()),
        Item::File(p, _) => Action::Open(p.clone()),
    }
}

fn is_open(cx: &PageContext, item: &Item) -> bool {
    match item {
        Item::Work(w) => cx.doc.and_then(|d| d.work.as_ref()).is_some_and(|l| l.id == w.id),
        Item::File(p, _) => cx.doc.is_some_and(|d| d.work.is_none() && &d.path == p),
    }
}

fn continue_card(ui: &mut egui::Ui, cx: &mut PageContext, item: &Item) {
    let ctx = ui.ctx().clone();
    let thumb = thumbnail_of(cx, &ctx, item);
    let missing = matches!(item, Item::File(p, _) if !p.exists());
    let open = is_open(cx, item);
    let (name, sub, when) = describe(item);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(180.0), Sense::click());
            paint_square(ui, rect, thumb.as_ref(), icons::CUBE, missing);
            if resp.hovered() && !missing {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.add_space(8.0);
                let kind = if matches!(item, Item::Work(_)) { "Saved work" } else { "File" };
                theme::badge(ui, kind, if kind == "File" { color::TEXT_DIM } else { color::INFO });
                ui.add_space(4.0);
                ui.label(RichText::new(&name).size(24.0).strong());
                ui.label(RichText::new(&sub).color(color::TEXT_DIM));
                if let Some(w) = &when {
                    ui.label(RichText::new(w).color(color::TEXT_FAINT).size(12.5));
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let label = if open { "Back to it" } else { "Continue" };
                    let go = ui.add_enabled_ui(!missing, |ui| {
                        theme::primary_button(ui, format!("{}  {label}", icons::PLAY))
                            .on_disabled_hover_text("The file was moved or deleted")
                    });
                    if go.inner.clicked() || (resp.clicked() && !missing) {
                        if open {
                            cx.actions.push(Action::Navigate(Page::Inspect));
                        } else {
                            cx.actions.push(open_action(item));
                        }
                    }
                    if missing {
                        ui.label(RichText::new("not found").color(color::WARNING));
                    }
                });
            });
        });
    });
}

/// Projects being built (or to build), most recent activity first.
fn projects(ui: &mut egui::Ui, cx: &mut PageContext) {
    let mut list: Vec<_> = cx.library.projects.iter().filter(|p| p.status != Status::Done).cloned().collect();
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|p| (p.status != Status::Building, std::cmp::Reverse(p.last_reading_at.unwrap_or(p.created_at))));
    ui.horizontal(|ui| {
        theme::section_title(ui, Page::Projects.icon(), "Projects");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.link("All projects").clicked() {
                cx.actions.push(Action::Navigate(Page::Projects));
            }
        });
    });
    let ctx = ui.ctx().clone();
    let gap = 12.0;
    let width = (ui.available_width() - 2.0 * gap) / 3.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for p in list.iter().take(3) {
            let thumb = cx
                .library
                .store
                .as_ref()
                .map(|s| s.project_preview(&p.id))
                .and_then(|path| cx.thumbnails.get(&ctx, &path));
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 92.0), Sense::click());
            let hovered = resp.hovered();
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let painter = ui.painter_at(rect);
            painter.rect(
                rect,
                CornerRadius::same(12),
                if hovered { color::CARD_HOVER } else { color::CARD },
                Stroke::new(1.0, color::BORDER),
                egui::StrokeKind::Inside,
            );
            let square = egui::Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(rect.height() - 16.0));
            painter.rect_filled(square, CornerRadius::same(10), super::projects::project_color(p));
            if let Some(t) = &thumb {
                t.paint(&painter, square, 0.08);
            }
            let x = square.max.x + 12.0;
            let c = super::projects::status_color(p.status);
            painter.text(
                egui::pos2(x, rect.min.y + 18.0),
                egui::Align2::LEFT_CENTER,
                &p.name,
                egui::FontId::proportional(15.0),
                color::TEXT,
            );
            painter.text(
                egui::pos2(x, rect.min.y + 44.0),
                egui::Align2::LEFT_CENTER,
                format!("{:.0} %  ·  {}", p.completion() * 100.0, super::projects::status_label(p.status)),
                egui::FontId::proportional(13.0),
                c,
            );
            let bar = egui::Rect::from_min_max(
                egui::pos2(x, rect.min.y + 64.0),
                egui::pos2(rect.max.x - 14.0, rect.min.y + 70.0),
            );
            painter.rect_filled(bar, CornerRadius::same(3), color::BORDER);
            let mut fill = bar;
            fill.set_width(bar.width() * p.completion() as f32);
            painter.rect_filled(fill, CornerRadius::same(3), c);
            if resp.clicked() {
                cx.actions.push(Action::ShowProject(p.id.clone()));
            }
        }
    });
    ui.add_space(24.0);
}

fn recent_grid(ui: &mut egui::Ui, cx: &mut PageContext, items: &[Item]) {
    let ctx = ui.ctx().clone();
    let gap = 12.0;
    let cols = if ui.available_width() > 760.0 { 3 } else { 2 };
    let width = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
    for row in items.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for item in row {
                let thumb = thumbnail_of(cx, &ctx, item);
                recent_card(ui, cx, item, thumb.as_ref(), Vec2::new(width, 96.0));
            }
        });
        ui.add_space(gap);
    }
}

fn recent_card(ui: &mut egui::Ui, cx: &mut PageContext, item: &Item, thumb: Option<&Thumbnail>, size: Vec2) {
    let missing = matches!(item, Item::File(p, _) if !p.exists());
    let open = is_open(cx, item);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered() && !missing;
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        if hovered { color::CARD_HOVER } else { color::CARD },
        Stroke::new(1.0, if open { color::ACCENT.gamma_multiply(0.6) } else { color::BORDER }),
        egui::StrokeKind::Inside,
    );
    let square = egui::Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(size.y - 16.0));
    paint_square(ui, square, thumb, icons::CUBE, missing);
    let (name, sub, when) = describe(item);
    let info =
        egui::Rect::from_min_max(egui::pos2(square.max.x + 12.0, rect.min.y + 10.0), rect.max - Vec2::new(10.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(info).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(info);
    let ui = &mut child;
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.horizontal(|ui| {
        ui.set_max_width(info.width());
        let width = info.width() - 34.0;
        ui.allocate_ui(Vec2::new(width, 20.0), |ui| {
            ui.add(
                egui::Label::new(RichText::new(&name).strong().color(if missing {
                    color::TEXT_FAINT
                } else {
                    color::TEXT
                }))
                .truncate(),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.menu_button(theme::icon(icons::DOTS_THREE, 14.0), |ui| item_menu(ui, cx, item, open));
        });
    });
    ui.add(egui::Label::new(RichText::new(&sub).size(12.0).color(color::TEXT_DIM)).truncate());
    ui.horizontal(|ui| {
        match item {
            Item::Work(_) => theme::badge(ui, "Saved work", color::INFO),
            Item::File(..) => theme::badge(ui, "File", color::TEXT_DIM),
        };
        if open {
            theme::badge(ui, "open", color::ACCENT);
        } else if missing {
            ui.label(RichText::new("not found").color(color::WARNING).size(12.0));
        } else if let Some(w) = when {
            ui.label(RichText::new(w).size(12.0).color(color::TEXT_FAINT));
        }
    });
    if resp.clicked() && !missing {
        cx.actions.push(if open { Action::Navigate(Page::Inspect) } else { open_action(item) });
    }
}

fn item_menu(ui: &mut egui::Ui, cx: &mut PageContext, item: &Item, open: bool) {
    match item {
        Item::Work(w) => {
            if w.source_path.exists() && ui.button(format!("{}  Open the original file", icons::FOLDER_OPEN)).clicked()
            {
                cx.actions.push(Action::Open(w.source_path.clone()));
                ui.close();
            }
            ui.separator();
            ui.label(RichText::new("Delete this work and its history?").color(color::TEXT_DIM));
            let delete =
                egui::Button::new(RichText::new(format!("{}  Delete permanently", icons::TRASH)).color(color::ERROR));
            if ui.add_enabled(!open, delete).on_disabled_hover_text("Close it first").clicked() {
                cx.actions.push(Action::DeleteWork(w.id.clone()));
                ui.close();
            }
        }
        Item::File(p, _) => {
            if ui.button(format!("{}  Remove from the list", icons::X)).clicked() {
                cx.actions.push(Action::ForgetRecent(p.clone()));
                ui.close();
            }
        }
    }
}

// ------------------------------------------------------------------ help

fn how_it_works(ui: &mut egui::Ui, open: bool) {
    // Its own id on each layout: open the first time, closed afterwards.
    egui::CollapsingHeader::new(
        RichText::new(format!("{}  How Survivatica works", icons::INFO)).color(color::TEXT_DIM),
    )
    .id_salt(("how-it-works", open))
    .default_open(open)
    .show(ui, |ui| {
        ui.add_space(6.0);
        features(ui);
    });
}

fn features(ui: &mut egui::Ui) {
    let steps: [(&str, &str, &str); 6] = [
        (
            Page::Inspect.icon(),
            "1. Inspect",
            "The build in 3D with the real textures, and the blocks used by type. Middle click a block to show only that type.",
        ),
        (
            Page::Prune.icon(),
            "2. Clean up",
            "Remove what nobody will see (buried terrain, dark caves), everything below or above a height, or whole types (all the water…).",
        ),
        (
            Page::Replace.icon(),
            "3. Replace",
            "Fewer block types to farm: variants, families, rare blocks, keeping shapes and orientations.",
        ),
        (Page::Progress.icon(), "4. Progress", "Compare with your survival world and keep only what's left to build."),
        (
            Page::Split.icon(),
            "5. Split",
            "Regions that fit in your shulkers, walkable, in build order, with their materials.",
        ),
        (
            Page::Projects.icon(),
            "6. Save, export, build",
            "Save your work with its history (Ctrl+S), export it (Ctrl+E), and follow the build in survival from Projects.",
        ),
    ];
    for row in steps.chunks(2) {
        ui.columns(2, |cols| {
            for (col, &(glyph, title, text)) in cols.iter_mut().zip(row) {
                theme::card(col, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::icon(glyph, 20.0).color(color::ACCENT));
                        ui.label(RichText::new(title).strong().size(15.5));
                    });
                    ui.label(RichText::new(text).color(color::TEXT_DIM));
                });
            }
        });
        ui.add_space(8.0);
    }
}
