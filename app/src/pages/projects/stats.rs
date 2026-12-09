//! Statistics across every work and project.

use eframe::egui::{self, RichText, Vec2};
use litestudio_schematic::BlockState;

use crate::icons;
use crate::pages::{PageContext, short_id};
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};
use crate::timefmt;

/// (title, value, detail).
type Tile = (&'static str, String, String);

pub fn show(ui: &mut egui::Ui, cx: &mut PageContext) {
    let s = cx.library.stats.clone();
    let sections: [(&str, &str, Vec<Tile>); 3] = [
        (
            icons::MAGIC_WAND,
            "Preparation in Survivatica",
            vec![
                ("Items not farmed", format_count(s.items_not_farmed), "no longer needed after your edits".into()),
                (
                    "Item types not farmed",
                    format_count(s.dropped_item_types.len() as u64),
                    "not needed at all any more".into(),
                ),
                ("Blocks removed", format_count(s.blocks_removed_by_app), "not to gather nor place".into()),
                ("Blocks replaced", format_count(s.blocks_changed_by_app), "by easier ones".into()),
                ("Edits kept", format_count(s.edits), format!("in {} saved works", format_count(s.works))),
                (
                    "Schematics",
                    format_count(s.schematics_opened),
                    format!("opened · {} exported", format_count(s.exports)),
                ),
            ],
        ),
        (
            icons::HAMMER,
            "Building in survival",
            vec![
                ("Blocks placed", format_count(s.blocks_placed), "of the builds, during the sessions".into()),
                ("Blocks in place", format_count(s.blocks_built), "in every build now".into()),
                (
                    "Play time",
                    if s.play_ms > 0 { timefmt::duration(s.play_ms) } else { "—".into() },
                    format!("{} sessions", format_count(s.sessions)),
                ),
                (
                    "Pace",
                    if s.play_ms >= 60_000 {
                        format_count((s.blocks_placed as f64 / (s.play_ms as f64 / 3_600_000.0)) as u64)
                    } else {
                        "—".into()
                    },
                    "blocks per hour of play".into(),
                ),
            ],
        ),
        (
            icons::KANBAN,
            "Projects",
            vec![
                ("Projects", format_count(s.projects), "followed".into()),
                ("In progress", format_count(s.projects_building), String::new()),
                ("Finished", format_count(s.projects_done), String::new()),
            ],
        ),
    ];
    for (glyph, title, tiles) in sections {
        theme::section_title(ui, glyph, title);
        let gap = 12.0;
        let cols = ((ui.available_width() + gap) / (220.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
        for row in tiles.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (name, value, sub) in row {
                    ui.allocate_ui(Vec2::new(w, 90.0), |ui| {
                        ui.set_width(w);
                        theme::card(ui, |ui| {
                            ui.label(RichText::new(*name).size(12.0).color(color::TEXT_DIM));
                            ui.label(RichText::new(value).size(24.0).strong());
                            ui.label(RichText::new(sub).size(11.5).color(color::TEXT_FAINT));
                        });
                    });
                }
            });
            ui.add_space(gap);
        }
        ui.add_space(8.0);
    }

    if !s.dropped_item_types.is_empty() {
        theme::section_title(ui, icons::CHECKS, "Item types you didn't have to farm at all");
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(14.0, 8.0);
                for (id, works) in &s.dropped_item_types {
                    ui.horizontal(|ui| {
                        let icon = cx.resources.icons.get(&IconKey::Item(id.clone()));
                        theme::block_icon(ui, icon.as_ref(), [120, 120, 120], 22.0);
                        ui.label(short_id(id));
                    })
                    .response
                    .on_hover_text(if *works == 1 {
                        "in 1 work".to_owned()
                    } else {
                        format!("in {works} works")
                    });
                }
            });
        });
        ui.add_space(12.0);
    }
    if !s.removed_by_block.is_empty() {
        theme::section_title(ui, icons::BROOM, "Blocks you didn't have to gather");
        theme::card(ui, |ui| {
            let max = s.removed_by_block.first().map_or(1, |b| b.1).max(1);
            egui::Grid::new("removed-blocks").num_columns(3).spacing(Vec2::new(12.0, 6.0)).show(ui, |ui| {
                for (id, n) in s.removed_by_block.iter().take(15) {
                    ui.horizontal(|ui| {
                        let icon = cx.resources.icons.get(&IconKey::Block(BlockState::simple(id)));
                        theme::block_icon(ui, icon.as_ref(), [120, 120, 120], 20.0);
                        ui.label(short_id(id));
                    });
                    ui.allocate_ui(Vec2::new(260.0, 18.0), |ui| {
                        theme::meter(ui, *n as f32 / max as f32, color::ACCENT);
                    });
                    ui.label(RichText::new(format_count(*n)).strong());
                    ui.end_row();
                }
            });
        });
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new("Everything is counted on this computer only, in the data folder (see Settings).")
            .size(11.5)
            .color(color::TEXT_FAINT),
    );
}
