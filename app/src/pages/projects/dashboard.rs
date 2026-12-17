//! One project: its key figures, progress over time, play sessions (which
//! the user can correct, add or delete) and what Survivatica changed in the
//! schematic before the build.

use eframe::egui::{self, Align, Align2, FontId, Layout, RichText, Stroke, Vec2};
use litestudio_store::{Link, Project, Reading, Session, SessionSource, Status, StepInfo};

use super::{project_color, status_color, status_icon, status_label};
use crate::icons;
use crate::pages::{Action, PageContext};
use crate::theme::{self, color, format_count};
use crate::timefmt;

/// What the dashboard shows, read again when the data changes.
struct Data {
    id: String,
    rev: u64,
    sessions: Vec<Session>,
    hidden: Vec<Session>,
    readings: Vec<Reading>,
    steps: Vec<StepInfo>,
    link: Option<Link>,
}

/// A session being edited (or added: `id` 0), with its fields as text.
struct SessionForm {
    session: Session,
    start: String,
    minutes: String,
    error: Option<String>,
}

#[derive(Default)]
pub struct Dashboard {
    data: Option<Data>,
    name: Option<(String, String)>,
    notes: Option<(String, String)>,
    form: Option<SessionForm>,
    confirm_delete: bool,
    show_hidden: bool,
}

const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";

fn parse_date(s: &str) -> Option<i64> {
    use chrono::TimeZone;
    let naive = chrono::NaiveDateTime::parse_from_str(s.trim(), DATE_FORMAT).ok()?;
    chrono::Local.from_local_datetime(&naive).earliest().map(|d| d.timestamp_millis())
}

fn format_date(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(String::new, |d| d.format(DATE_FORMAT).to_string())
}

impl Dashboard {
    fn load(&mut self, cx: &PageContext, p: &Project) {
        if self.data.as_ref().is_some_and(|d| d.id == p.id && d.rev == cx.library.rev) {
            return;
        }
        if self.data.as_ref().is_some_and(|d| d.id != p.id) {
            *self = Self::default();
        }
        let Some(store) = &cx.library.store else { return };
        let all = store.sessions(&p.id, true).unwrap_or_default();
        let (hidden, sessions) = all.into_iter().partition(|s| s.hidden);
        let steps = match (&p.work_id, p.work_seq) {
            (Some(w), seq) => {
                let mut s = store.work_steps(w).unwrap_or_default();
                if let Some(seq) = seq {
                    s.retain(|x| x.seq <= seq);
                }
                s
            }
            _ => Vec::new(),
        };
        self.data = Some(Data {
            id: p.id.clone(),
            rev: cx.library.rev,
            sessions,
            hidden,
            readings: store.readings(&p.id).unwrap_or_default(),
            steps,
            link: store.link(&p.id).ok().flatten(),
        });
    }

    #[cfg(test)]
    pub fn edit_first_session_for_test(&mut self) {
        if let Some(s) = self.data.as_ref().and_then(|d| d.sessions.last()) {
            self.form = Some(SessionForm::new(s.clone()));
        }
    }

    /// Returns false to go back to the list.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PageContext,
        p: &Project,
        preview: Option<&super::Preview>,
    ) -> bool {
        self.load(cx, p);
        let mut stay = true;
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(18.0);
            let width = ui.available_width().min(1180.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(width);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    stay = self.top(ui, cx, p);
                    ui.add_space(12.0);
                    self.hero(ui, cx, p, preview);
                    ui.add_space(16.0);
                    self.kpis(ui, p);
                    ui.add_space(16.0);
                    self.chart(ui, p);
                    ui.add_space(16.0);
                    self.sessions(ui, cx, p);
                    ui.add_space(16.0);
                    self.history(ui, p);
                    ui.add_space(16.0);
                    self.notes(ui, cx, p);
                });
            });
            ui.add_space(32.0);
        });
        self.delete_window(ui.ctx(), cx, p, &mut stay);
        stay
    }

    fn top(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, p: &Project) -> bool {
        let mut stay = true;
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Projects", icons::CARET_LEFT)).clicked() {
                stay = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(RichText::new(format!("{}  Delete", icons::TRASH)).color(color::ERROR))
                    .on_hover_text("Delete this project, its readings and sessions")
                    .clicked()
                {
                    self.confirm_delete = true;
                }
                let mut status = p.status;
                egui::ComboBox::from_id_salt("project-status")
                    .selected_text(format!("{}  {}", status_icon(status), status_label(status)))
                    .show_ui(ui, |ui| {
                        for s in [Status::Planned, Status::Building, Status::Done] {
                            ui.selectable_value(&mut status, s, format!("{}  {}", status_icon(s), status_label(s)));
                        }
                    });
                if status != p.status {
                    let now = litestudio_store::now_ms();
                    let mut q = p.clone();
                    q.status = status;
                    if status == Status::Done && q.finished_at.is_none() {
                        q.finished_at = Some(now);
                    }
                    if status != Status::Done {
                        q.finished_at = None;
                    }
                    if status != Status::Planned && q.started_at.is_none() {
                        q.started_at = Some(now);
                    }
                    cx.push(Action::SaveProject(Box::new(q)));
                }
                ui.label(RichText::new("Status").color(color::TEXT_DIM));
            });
        });
        stay
    }

    fn hero(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, p: &Project, preview: Option<&super::Preview>) {
        ui.horizontal_top(|ui| {
            // Preview on its colour: a click opens the build in the viewer.
            let side = 240.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
            let hovered = resp.hovered();
            ui.painter().rect_filled(rect, 18, project_color(p));
            if let Some(preview) = preview {
                preview.paint(ui.painter(), rect, 0.08);
            }
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                ui.painter().rect_stroke(rect, 18, Stroke::new(2.0, color::ACCENT), egui::StrokeKind::Inside);
                let chip = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.max.y - 24.0),
                    Vec2::new(150.0, 26.0),
                );
                ui.painter().rect_filled(chip, 13, color::BG.gamma_multiply(0.85));
                ui.painter().text(
                    chip.center(),
                    Align2::CENTER_CENTER,
                    format!("{}  Open in the viewer", icons::CUBE),
                    FontId::proportional(12.5),
                    color::TEXT,
                );
            }
            if resp.on_hover_text("Open this build in the 3D viewer").clicked() {
                cx.push(Action::OpenProject(p.id.clone()));
            }
            ui.add_space(18.0);
            ui.vertical(|ui| {
                // Name, editable.
                if self.name.as_ref().is_none_or(|(id, _)| id != &p.id) {
                    self.name = Some((p.id.clone(), p.name.clone()));
                }
                let Some((_, buf)) = &mut self.name else { return };
                let r = ui.add(
                    egui::TextEdit::singleline(buf)
                        .font(FontId::proportional(26.0))
                        .frame(egui::Frame::NONE)
                        .desired_width(ui.available_width().min(560.0))
                        .hint_text("Project name"),
                );
                if r.lost_focus() && !buf.trim().is_empty() && buf.trim() != p.name {
                    let mut q = p.clone();
                    q.name = buf.trim().to_owned();
                    cx.push(Action::SaveProject(Box::new(q)));
                }
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::PENCIL_SIMPLE, 12.0).color(color::TEXT_FAINT));
                    ui.label(RichText::new("click the name to rename").size(11.5).color(color::TEXT_FAINT));
                });
                ui.add_space(10.0);
                let done = p.completion();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:.1} %", done * 100.0))
                            .size(34.0)
                            .strong()
                            .color(status_color(p.status)),
                    );
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!(
                            "{} of {} blocks placed",
                            format_count(p.built),
                            format_count(p.total_blocks)
                        )));
                        ui.label(
                            RichText::new(format!("{} left", format_count(p.total_blocks.saturating_sub(p.built))))
                                .color(color::TEXT_DIM),
                        );
                    });
                });
                ui.set_max_width(560.0);
                theme::meter(ui, done as f32, status_color(p.status));
                ui.add_space(12.0);
                self.world(ui, cx, p);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Card colour").color(color::TEXT_DIM));
                    let mut c = p.color.unwrap_or([0x2a, 0x3a, 0x4a]);
                    if egui::color_picker::color_edit_button_srgb(ui, &mut c).changed() {
                        let mut q = p.clone();
                        q.color = Some(c);
                        q.color_auto = false;
                        cx.push(Action::SaveProject(Box::new(q)));
                    }
                    if !p.color_auto
                        && ui
                            .small_button("Automatic")
                            .on_hover_text("Back to the colour picked from the preview")
                            .clicked()
                    {
                        cx.push(Action::AutoColor(p.id.clone()));
                    }
                });
            });
        });
    }

    fn world(&self, ui: &mut egui::Ui, cx: &mut PageContext, p: &Project) {
        let Some(d) = &self.data else { return };
        match &d.link {
            Some(l) => {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::MAP_PIN, 16.0).color(color::ACCENT));
                    let [x, y, z] = l.origin;
                    let dim = litestudio_world::Dimension::from_id(&l.dimension).unwrap_or_default();
                    ui.label(RichText::new(&l.world_name).strong()).on_hover_text(l.world_path.display().to_string());
                    ui.label(
                        RichText::new(format!("{} · {x} {y} {z} · {}°", dim.label(), u32::from(l.quarter_turns) * 90))
                            .color(color::TEXT_DIM),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, format!("{}  Show what's left in 3D", icons::EYE))
                        .on_hover_text("Opens the build on the Progress page, read from this world")
                        .clicked()
                    {
                        cx.push(Action::ShowRemaining(p.id.clone()));
                    }
                    if ui
                        .button(format!("{}  Read now", icons::ARROWS_CLOCKWISE))
                        .on_hover_text("Check the world for progress now")
                        .clicked()
                    {
                        cx.push(Action::ReadNow(p.id.clone()));
                    }
                    if ui
                        .button(format!("{}  Unlink", icons::LINK_BREAK))
                        .on_hover_text("Stop following this placement (it is found again if still placed)")
                        .clicked()
                    {
                        cx.push(Action::Unlink(p.id.clone()));
                    }
                });
                ui.horizontal(|ui| {
                    let reading = cx.tracker.reading() == Some(p.id.as_str());
                    if reading {
                        ui.spinner();
                        ui.label(RichText::new("Reading the world…").color(color::TEXT_DIM));
                    } else if let Some(e) = cx.tracker.error(&p.id) {
                        ui.label(RichText::new(format!("{}  {e}", icons::WARNING)).color(color::WARNING).size(12.5));
                    } else if let Some(t) = cx.tracker.last_read(&p.id) {
                        ui.label(
                            RichText::new(format!(
                                "Checked {} s ago, followed while the app runs",
                                t.elapsed().as_secs()
                            ))
                            .color(color::TEXT_FAINT)
                            .size(12.0),
                        );
                    }
                });
            }
            None => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::icon(icons::LINK_BREAK, 16.0).color(color::TEXT_FAINT));
                    ui.label(
                        RichText::new(
                            "Not placed yet: place this schematic with Litematica in a singleplayer world and it is \
                             followed automatically (checked every 30 s while the app runs).",
                        )
                        .color(color::TEXT_DIM),
                    );
                });
            }
        }
    }

    fn kpis(&self, ui: &mut egui::Ui, p: &Project) {
        let Some(d) = &self.data else { return };
        let play: i64 = d.sessions.iter().filter_map(|s| s.play_ms).sum();
        let placed: u64 = d.sessions.iter().map(|s| s.placed).sum();
        let removed: u64 = d.sessions.iter().map(|s| s.removed).sum();
        let net: i64 = d.sessions.iter().map(Session::net).sum();
        let rate = (play >= 60_000).then(|| net as f64 / (play as f64 / 3_600_000.0));
        let remaining = p.total_blocks.saturating_sub(p.built);
        let mut tiles: Vec<(&str, &str, String, String)> = vec![
            (
                icons::CALENDAR_BLANK,
                "Started",
                p.started_at.map_or("—".into(), timefmt::date),
                match (p.started_at, p.finished_at) {
                    (Some(a), Some(b)) => format!("finished {} · {}", timefmt::date(b), timefmt::duration(b - a)),
                    (Some(a), None) => format!("{} ago", timefmt::duration(litestudio_store::now_ms() - a)),
                    _ => "not started".into(),
                },
            ),
            (
                icons::CLOCK,
                "Play time",
                if play > 0 { timefmt::duration(play) } else { "—".into() },
                format!("{} session{}", d.sessions.len(), if d.sessions.len() == 1 { "" } else { "s" }),
            ),
            (
                icons::GAUGE,
                "Blocks / hour",
                rate.map_or("—".into(), |r| format_count(r.max(0.0) as u64)),
                "of play, net".into(),
            ),
            (
                icons::HOURGLASS,
                "Time left",
                match rate.filter(|&r| r > 1.0) {
                    Some(r) if remaining > 0 => timefmt::duration((remaining as f64 / r * 3_600_000.0) as i64),
                    _ if remaining == 0 => "done".into(),
                    _ => "—".into(),
                },
                "at this pace".into(),
            ),
            (icons::HAMMER, "Placed", format_count(placed), format!("{} broken again", format_count(removed))),
            (
                icons::RULER,
                "Size",
                format!("{} × {} × {}", p.size[0], p.size[1], p.size[2]),
                format!("{} blocks", format_count(p.total_blocks)),
            ),
        ];
        if let Some(last) = d.readings.last() {
            tiles.push((icons::WARNING, "Wrong blocks", format_count(last.wrong), "a different block in place".into()));
        }
        let gap = 12.0;
        let cols = ((ui.available_width() + gap) / (200.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() - gap * (cols - 1) as f32) / cols as f32;
        for row in tiles.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (glyph, title, value, sub) in row {
                    ui.allocate_ui(Vec2::new(w, 86.0), |ui| {
                        ui.set_width(w);
                        theme::card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(theme::icon(glyph, 14.0).color(color::ACCENT));
                                ui.label(RichText::new(*title).size(12.0).color(color::TEXT_DIM));
                            });
                            ui.label(RichText::new(value).size(20.0).strong());
                            ui.label(RichText::new(sub).size(11.5).color(color::TEXT_FAINT));
                        });
                    });
                }
            });
            ui.add_space(gap);
        }
    }

    /// Blocks placed over time, from the readings.
    fn chart(&self, ui: &mut egui::Ui, p: &Project) {
        let Some(d) = &self.data else { return };
        theme::section_title(ui, icons::TREND_UP, "Progress over time");
        theme::card(ui, |ui| {
            if d.readings.len() < 2 || p.total_blocks == 0 {
                ui.label(RichText::new("The curve appears after a few readings of the world.").color(color::TEXT_DIM));
                return;
            }
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 180.0), egui::Sense::hover());
            let plot = egui::Rect::from_min_max(rect.min + Vec2::new(40.0, 6.0), rect.max - Vec2::new(8.0, 20.0));
            let painter = ui.painter_at(rect);
            let font = FontId::proportional(11.0);
            for f in [0.0, 0.5, 1.0] {
                let y = plot.bottom() - plot.height() * f;
                painter.line_segment(
                    [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
                    Stroke::new(1.0, color::BORDER),
                );
                painter.text(
                    egui::pos2(plot.left() - 6.0, y),
                    Align2::RIGHT_CENTER,
                    format!("{:.0} %", f * 100.0),
                    font.clone(),
                    color::TEXT_FAINT,
                );
            }
            let (t0, t1) = (d.readings[0].t, d.readings.last().map_or(0, |r| r.t));
            let span = (t1 - t0).max(1) as f32;
            let at = |r: &Reading| {
                egui::pos2(
                    plot.left() + plot.width() * (r.t - t0) as f32 / span,
                    plot.bottom() - plot.height() * (r.built as f32 / p.total_blocks as f32).min(1.0),
                )
            };
            let points: Vec<egui::Pos2> = d.readings.iter().map(at).collect();
            let c = status_color(p.status);
            let mut fill = points.clone();
            fill.push(egui::pos2(plot.right(), plot.bottom()));
            fill.push(egui::pos2(plot.left(), plot.bottom()));
            painter.add(egui::Shape::line(points.clone(), Stroke::new(2.0, c)));
            for (i, pt) in points.iter().enumerate().step_by((points.len() / 60).max(1)) {
                let _ = i;
                painter.circle_filled(*pt, 2.0, c);
            }
            painter.text(
                egui::pos2(plot.left(), plot.bottom() + 4.0),
                Align2::LEFT_TOP,
                timefmt::date(t0),
                font.clone(),
                color::TEXT_FAINT,
            );
            painter.text(
                egui::pos2(plot.right(), plot.bottom() + 4.0),
                Align2::RIGHT_TOP,
                timefmt::date(t1),
                font,
                color::TEXT_FAINT,
            );
            // Hover: the nearest reading.
            if let Some(h) = resp.hover_pos()
                && let Some((i, pt)) =
                    points.iter().enumerate().min_by(|a, b| (a.1.x - h.x).abs().total_cmp(&(b.1.x - h.x).abs()))
            {
                painter.circle_stroke(*pt, 5.0, Stroke::new(1.5, color::TEXT));
                let r = &d.readings[i];
                resp.on_hover_text(format!(
                    "{}\n{} / {} blocks ({:.1} %)",
                    timefmt::date_time(r.t),
                    format_count(r.built),
                    format_count(p.total_blocks),
                    r.built as f64 / p.total_blocks as f64 * 100.0
                ));
            }
        });
    }

    fn sessions(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, p: &Project) {
        let Some(d) = &self.data else { return };
        ui.horizontal(|ui| {
            theme::section_title(ui, icons::PLAY, "Survival sessions");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let adding = self.form.as_ref().is_some_and(|f| f.session.id == 0);
                if ui
                    .add_enabled(!adding, egui::Button::new(format!("{}  Add a session", icons::PLUS)).small())
                    .clicked()
                {
                    let now = litestudio_store::now_ms();
                    let session = Session {
                        id: 0,
                        start: now - 3_600_000,
                        end: now,
                        built_before: p.built,
                        built_after: p.built,
                        placed: 0,
                        removed: 0,
                        play_ms: Some(3_600_000),
                        source: SessionSource::Manual,
                        edited: true,
                        hidden: false,
                        note: String::new(),
                    };
                    self.form = Some(SessionForm::new(session));
                }
                if !d.hidden.is_empty() {
                    ui.checkbox(&mut self.show_hidden, format!("Deleted ({})", d.hidden.len()));
                }
            });
        });
        let (Some(d), form, show_hidden) = (&self.data, &mut self.form, self.show_hidden) else { return };
        let mut finished = None;
        theme::card(ui, |ui| {
            if d.sessions.is_empty() && form.is_none() && !(show_hidden && !d.hidden.is_empty()) {
                ui.label(
                    RichText::new(
                        "No session yet: they are recorded while you build, with the blocks of this build you place.",
                    )
                    .color(color::TEXT_DIM),
                );
                return;
            }
            let mut edit = None;
            egui::Grid::new("sessions").num_columns(8).striped(true).spacing(Vec2::new(16.0, 6.0)).show(ui, |ui| {
                for h in ["Date", "Play time", "Placed", "Broken", "Progress", "Blocks/h", "Note", ""] {
                    ui.label(RichText::new(h).size(12.0).color(color::TEXT_DIM));
                }
                ui.end_row();
                if let Some(f) = form.as_mut().filter(|f| f.session.id == 0) {
                    finished = edit_row(ui, f, p.total_blocks);
                    ui.end_row();
                }
                let rows = d.sessions.iter().rev().chain(d.hidden.iter().filter(|_| show_hidden));
                for s in rows {
                    if let Some(f) = form.as_mut().filter(|f| f.session.id == s.id) {
                        finished = edit_row(ui, f, p.total_blocks);
                        ui.end_row();
                        continue;
                    }
                    let faint = |t: String| {
                        if s.hidden {
                            RichText::new(t).color(color::TEXT_FAINT).strikethrough()
                        } else {
                            RichText::new(t)
                        }
                    };
                    let source = match s.source {
                        SessionSource::Live => "",
                        SessionSource::CatchUp => "  (while the app was closed)",
                        SessionSource::Manual => "  (entered)",
                    };
                    ui.label(faint(format!("{}{source}", timefmt::date_time(s.start)))).on_hover_text(format!(
                        "{} to {}",
                        timefmt::date_time(s.start),
                        timefmt::date_time(s.end)
                    ));
                    ui.label(faint(s.play_ms.map_or("—".into(), timefmt::duration)));
                    ui.label(faint(format!("+{}", format_count(s.placed))).color(color::ACCENT));
                    ui.label(faint(if s.removed > 0 {
                        format!("−{}", format_count(s.removed))
                    } else {
                        "—".into()
                    }));
                    ui.label(faint(format!("{} to {}", format_count(s.built_before), format_count(s.built_after))));
                    ui.label(faint(s.rate_per_hour().map_or("—".into(), |r| format_count(r.max(0.0) as u64))));
                    ui.add(egui::Label::new(faint(s.note.clone()).size(12.0)).truncate());
                    ui.horizontal(|ui| {
                        if s.hidden {
                            if ui.small_button("Restore").clicked() {
                                cx.actions.push(Action::HideSession(s.id, false));
                            }
                        } else {
                            if ui.small_button(icons::PENCIL_SIMPLE).on_hover_text("Edit this row").clicked() {
                                edit = Some(s.clone());
                            }
                            if ui.small_button(icons::TRASH).on_hover_text("Delete (out of every total)").clicked() {
                                cx.actions.push(Action::HideSession(s.id, true));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(e) = form.as_ref().and_then(|f| f.error.as_ref()) {
                ui.label(RichText::new(e).color(color::ERROR));
            }
            if let Some(s) = edit {
                *form = Some(SessionForm::new(s));
            }
        });
        match finished {
            Some(true) => {
                if let Some(s) = self.form.take().map(|f| f.session) {
                    cx.actions.push(if s.id == 0 {
                        Action::AddSession(p.id.clone(), s)
                    } else {
                        Action::SaveSession(s)
                    });
                }
            }
            Some(false) => self.form = None,
            None => {}
        }
    }

    fn delete_window(&mut self, ctx: &egui::Context, cx: &mut PageContext, p: &Project, stay: &mut bool) {
        if !self.confirm_delete {
            return;
        }
        egui::Modal::new(egui::Id::unique("delete-project")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(format!("Delete “{}”?", p.name));
            ui.label(
                "Its readings, sessions and preview are deleted for good. The schematic files stay where they are.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(format!("{}  Delete", icons::TRASH)).color(color::ERROR)).clicked() {
                    cx.actions.push(Action::DeleteProject(p.id.clone()));
                    self.confirm_delete = false;
                    *stay = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_delete = false;
                }
            });
        });
    }

    /// What Survivatica changed in the schematic before the build.
    fn history(&self, ui: &mut egui::Ui, p: &Project) {
        let Some(d) = &self.data else { return };
        theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Prepared with Survivatica");
        theme::card(ui, |ui| {
            if d.steps.is_empty() {
                let text = if p.work_id.is_some() {
                    "The schematic was used as it was, without changes."
                } else {
                    "This project doesn't come from a work saved in Survivatica."
                };
                ui.label(RichText::new(text).color(color::TEXT_DIM));
                return;
            }
            let first = d.steps.first().map_or(0, |s| s.blocks_before);
            let removed: u64 = d.steps.iter().map(StepInfo::removed).sum();
            let changed: u64 = d.steps.iter().map(StepInfo::changed).sum();
            ui.label(RichText::new(format!(
                "{} edit{}: {} to {} blocks · {} removed · {} replaced",
                d.steps.len(),
                if d.steps.len() == 1 { "" } else { "s" },
                format_count(first),
                format_count(p.total_blocks),
                format_count(removed),
                format_count(changed)
            )));
            ui.add_space(6.0);
            egui::Grid::new("steps").num_columns(4).striped(true).spacing(Vec2::new(18.0, 5.0)).show(ui, |ui| {
                for s in &d.steps {
                    ui.label(RichText::new(timefmt::date_time(s.created_at)).size(12.0).color(color::TEXT_DIM));
                    theme::badge(ui, tool_name(&s.kind), color::INFO);
                    ui.label(&s.label);
                    let mut parts = Vec::new();
                    if s.removed() > 0 {
                        parts.push(format!("−{}", format_count(s.removed())));
                    }
                    if s.changed() > 0 {
                        parts.push(format!("~{}", format_count(s.changed())));
                    }
                    if s.added() > 0 {
                        parts.push(format!("+{}", format_count(s.added())));
                    }
                    ui.label(RichText::new(parts.join("  ")).color(color::TEXT_DIM));
                    ui.end_row();
                }
            });
        });
    }

    fn notes(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, p: &Project) {
        theme::section_title(ui, icons::NOTE_PENCIL, "Notes");
        if self.notes.as_ref().is_none_or(|(id, _)| id != &p.id) {
            self.notes = Some((p.id.clone(), p.notes.clone()));
        }
        let Some((_, buf)) = &mut self.notes else { return };
        let r = ui.add(
            egui::TextEdit::multiline(buf)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Anything to remember about this build…"),
        );
        if r.lost_focus() && *buf != p.notes {
            let mut q = p.clone();
            q.notes = buf.clone();
            cx.push(Action::SaveProject(Box::new(q)));
        }
    }
}

impl SessionForm {
    fn new(session: Session) -> Self {
        Self {
            start: format_date(session.start),
            minutes: session.play_ms.map_or(String::new(), |ms| format!("{}", ms / 60_000)),
            session,
            error: None,
        }
    }
}

/// A session being edited, in its row of the table. Returns `Some(true)` to
/// save it (once its fields check out), `Some(false)` to cancel.
fn edit_row(ui: &mut egui::Ui, f: &mut SessionForm, total: u64) -> Option<bool> {
    let enter = |r: egui::Response| r.lost_focus() && r.ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let mut save =
        enter(ui.add(egui::TextEdit::singleline(&mut f.start).hint_text("2026-12-03 18:30").desired_width(140.0)));
    ui.horizontal(|ui| {
        save |= enter(ui.add(egui::TextEdit::singleline(&mut f.minutes).desired_width(42.0)));
        ui.label(RichText::new("min").color(color::TEXT_DIM));
    });
    let s = &mut f.session;
    ui.add(egui::DragValue::new(&mut s.placed).prefix("+"));
    ui.add(egui::DragValue::new(&mut s.removed).prefix("−"));
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut s.built_before).range(0..=total));
        ui.label("to");
        ui.add(egui::DragValue::new(&mut s.built_after).range(0..=total));
    });
    if ui.small_button("= progress").on_hover_text("Placed and broken from the progress").clicked() {
        s.placed = s.built_after.saturating_sub(s.built_before);
        s.removed = s.built_before.saturating_sub(s.built_after);
    }
    save |= enter(ui.add(egui::TextEdit::singleline(&mut s.note).hint_text("Note").desired_width(140.0)));
    let mut result = None;
    ui.horizontal(|ui| {
        if ui.small_button(RichText::new(icons::CHECK).color(color::ACCENT)).on_hover_text("Save (Enter)").clicked() {
            save = true;
        }
        if ui.small_button(icons::X).on_hover_text("Cancel").clicked() {
            result = Some(false);
        }
    });
    if save {
        let start = parse_date(&f.start);
        let minutes = f.minutes.trim().parse::<f64>().ok().filter(|m| *m >= 0.0);
        match (start, minutes) {
            (Some(start), Some(m)) => {
                let play = (m * 60_000.0) as i64;
                f.session.start = start;
                f.session.end = start + play.max(1);
                f.session.play_ms = Some(play);
                f.error = None;
                result = Some(true);
            }
            (None, _) => f.error = Some(format!("Date: like {}", format_date(litestudio_store::now_ms()))),
            (_, None) => f.error = Some("Play time: a number of minutes".into()),
        }
    }
    result
}

pub fn tool_name(kind: &str) -> &str {
    match kind {
        "prune" => "Clean up",
        "upscale" => "Upscale ×2",
        "interiors" => "Interiors",
        "replace" => "Replace",
        "inspect" => "Inspector",
        "progress" => "Progress",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        let t = parse_date("2026-12-03 18:30").unwrap();
        assert_eq!(format_date(t), "2026-12-03 18:30");
        assert!(parse_date("yesterday").is_none());
    }
}
