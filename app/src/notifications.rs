//! Transient toasts, centred under the top bar.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, RichText};

use crate::icons;
use crate::theme::{self, color};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Success,
    Info,
    Error,
}

struct Toast {
    level: Level,
    text: String,
    until: Instant,
}

#[derive(Default)]
pub struct Notifications {
    toasts: Vec<Toast>,
}

impl Notifications {
    pub fn push(&mut self, level: Level, text: impl Into<String> + AsRef<str>) {
        let secs = if level == Level::Error { 8 } else { 3 };
        // Errors fade from the screen: keep them in the log too.
        if level == Level::Error {
            log::error!("{}", text.as_ref());
        }
        // The same message twice: just extend the first one.
        if let Some(t) = self.toasts.iter_mut().find(|t| t.text == text.as_ref()) {
            t.until = Instant::now() + Duration::from_secs(secs);
            return;
        }
        // Keep the stack short: the newest three.
        if self.toasts.len() >= 3 {
            self.toasts.remove(0);
        }
        self.toasts.push(Toast { level, text: text.into(), until: Instant::now() + Duration::from_secs(secs) });
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            // Centred under the top bar: over the 3D view, never over a tool
            // panel's controls for long (they fade after a few seconds).
            .anchor(Align2::CENTER_TOP, egui::vec2(32.0, 54.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let mut dismissed = None;
                for (i, t) in self.toasts.iter().enumerate() {
                    let (glyph, c) = match t.level {
                        Level::Success => (icons::CHECK_CIRCLE, color::ACCENT),
                        Level::Info => (icons::INFO, color::INFO),
                        Level::Error => (icons::WARNING, color::ERROR),
                    };
                    let resp = egui::Frame::new()
                        .fill(color::CARD)
                        .stroke(egui::Stroke::new(1.0, c.gamma_multiply(0.6)))
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.horizontal(|ui| {
                                ui.label(theme::icon(glyph, 16.0).color(c));
                                ui.label(RichText::new(&t.text).color(color::TEXT).size(13.0));
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        dismissed = Some(i);
                    }
                    ui.add_space(4.0);
                }
                if let Some(i) = dismissed {
                    self.toasts.remove(i);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}
