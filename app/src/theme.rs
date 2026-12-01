//! Visual identity: colours, fonts, spacing, and a few reusable widgets.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText, Stroke, TextStyle,
    Ui, Vec2,
};

pub mod color {
    use eframe::egui::Color32;

    pub const BG: Color32 = Color32::from_rgb(0x0e, 0x10, 0x14);
    pub const PANEL: Color32 = Color32::from_rgb(0x14, 0x17, 0x1d);
    pub const CARD: Color32 = Color32::from_rgb(0x1a, 0x1e, 0x26);
    pub const CARD_HOVER: Color32 = Color32::from_rgb(0x22, 0x27, 0x31);
    pub const BORDER: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x3a);
    pub const WIDGET: Color32 = Color32::from_rgb(0x24, 0x29, 0x34);
    pub const WIDGET_HOVER: Color32 = Color32::from_rgb(0x2d, 0x33, 0x40);
    pub const WIDGET_BORDER: Color32 = Color32::from_rgb(0x36, 0x3c, 0x4a);
    pub const TEXT_STRONG: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
    pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe9, 0xef);
    pub const TEXT_DIM: Color32 = Color32::from_rgb(0x95, 0x9e, 0xae);
    pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x63, 0x6b, 0x7a);
    pub const ACCENT: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
    pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x1f, 0x4d, 0x33);
    pub const WARNING: Color32 = Color32::from_rgb(0xf5, 0xb8, 0x4b);
    pub const ERROR: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
    pub const INFO: Color32 = Color32::from_rgb(0x60, 0xa5, 0xfa);
}

pub const ICON_FAMILY: &str = "phosphor";
const RADIUS: u8 = 8;

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert(ICON_FAMILY.into(), FontData::from_static(include_bytes!("../assets/fonts/Phosphor.ttf")).into());
    // Icons can be mixed with text in any label...
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push(ICON_FAMILY.into());
    }
    // ...or used alone at a larger size.
    fonts.families.insert(FontFamily::Name(ICON_FAMILY.into()), vec![ICON_FAMILY.into()]);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(22.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 8.0);
        s.button_padding = Vec2::new(12.0, 6.0);
        s.interact_size.y = 30.0;
        s.slider_width = 180.0;
        s.window_margin = Margin::same(16);
        s.menu_margin = Margin::same(8);
        style.animation_time = 0.12;

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = color::PANEL;
        v.window_fill = color::CARD;
        v.extreme_bg_color = color::BG;
        v.faint_bg_color = color::CARD;
        v.window_stroke = Stroke::new(1.0, color::BORDER);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.selection.bg_fill = color::ACCENT_DIM;
        v.selection.stroke = Stroke::new(1.0, color::ACCENT);
        v.hyperlink_color = color::ACCENT;
        v.warn_fg_color = color::WARNING;
        v.error_fg_color = color::ERROR;
        v.override_text_color = Some(color::TEXT);
        v.slider_trailing_fill = true;

        let w = &mut v.widgets;
        for (state, fill, stroke) in [
            (&mut w.noninteractive, color::PANEL, color::BORDER),
            (&mut w.inactive, color::WIDGET, color::WIDGET_BORDER),
            (&mut w.hovered, color::WIDGET_HOVER, color::TEXT_FAINT),
            (&mut w.active, color::WIDGET_HOVER, color::ACCENT),
            (&mut w.open, color::WIDGET_HOVER, color::WIDGET_BORDER),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, stroke);
            state.corner_radius = CornerRadius::same(RADIUS);
        }
        w.noninteractive.fg_stroke = Stroke::new(1.0, color::TEXT_DIM);
        w.inactive.fg_stroke = Stroke::new(1.0, color::TEXT);
        w.hovered.fg_stroke = Stroke::new(1.0, color::TEXT);
        // `strong()` text uses the active colour: keep it neutral, accent is for selection.
        w.active.fg_stroke = Stroke::new(1.0, color::TEXT_STRONG);
    });
}

/// Icon alone, sized independently of the text style.
pub fn icon(glyph: &str, size: f32) -> RichText {
    RichText::new(glyph).family(FontFamily::Name(ICON_FAMILY.into())).size(size)
}

/// A rounded card with padding.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), add).inner
        })
        .inner
}

/// Small caps section title with an icon.
pub fn section_title(ui: &mut Ui, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(icon(glyph, 15.0).color(color::ACCENT));
        ui.label(RichText::new(title.to_uppercase()).size(11.5).color(color::TEXT_DIM).strong());
    });
    ui.add_space(2.0);
}

/// "label ........ value" row.
pub fn kv(ui: &mut Ui, key: &str, value: impl Into<RichText>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(color::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(value.into());
        });
    });
}

/// Primary call-to-action button (accent background).
pub fn primary_button(ui: &mut Ui, text: impl Into<String>) -> egui::Response {
    let text = RichText::new(text.into()).color(color::BG).strong();
    ui.add(
        egui::Button::new(text)
            .fill(color::ACCENT)
            .corner_radius(CornerRadius::same(RADIUS))
            .min_size(Vec2::new(0.0, 34.0)),
    )
}

/// Thin horizontal progress/usage bar.
pub fn meter(ui: &mut Ui, fraction: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), color::BORDER);
    let mut fill = rect;
    fill.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    p.rect_filled(fill, CornerRadius::same(3), color);
    resp
}

/// Colour for a slot usage ratio: green, then amber close to the limit, red above.
pub fn usage_color(ratio: f32) -> Color32 {
    if ratio > 1.0 {
        color::ERROR
    } else if ratio > 0.92 {
        color::WARNING
    } else {
        color::ACCENT
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["o", "Ko", "Mo", "Go"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} o") } else { format!("{v:.1} {}", UNITS[u]) }
}

/// 1234567 -> "1 234 567"
pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    out
}

/// Block / item icon at `size` points, or a colour swatch when textures are
/// not available (yet).
pub fn block_icon(ui: &mut Ui, icon: Option<&egui::TextureHandle>, fallback: [u8; 3], size: f32) -> egui::Response {
    match icon {
        Some(tex) => ui.add(egui::Image::new((tex.id(), Vec2::splat(size)))),
        None => {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
            let r = rect.shrink(size * 0.12);
            ui.painter().rect_filled(r, 3, Color32::from_rgb(fallback[0], fallback[1], fallback[2]));
            ui.painter().rect_stroke(r, 3, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
            resp
        }
    }
}

/// A rounded pill showing an active state, with an optional close button.
/// Returns true when the close button was clicked.
pub fn chip(ui: &mut Ui, glyph: &str, text: &str, closable: bool) -> bool {
    let mut closed = false;
    egui::Frame::new()
        .fill(color::ACCENT_DIM.gamma_multiply(0.5))
        .stroke(Stroke::new(1.0, color::ACCENT.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 1))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(icon(glyph, 12.0).color(color::ACCENT));
                ui.label(RichText::new(text).size(12.0));
                if closable {
                    let b = egui::Button::new(icon(crate::icons::X, 11.0)).frame(false);
                    closed = ui.add(b).on_hover_text("Retirer ce filtre").clicked();
                }
            });
        });
    closed
}

/// Square icon button for toolbars; `selected` shows it as toggled on.
pub fn tool_button(ui: &mut Ui, glyph: &str, selected: bool, tooltip: &str) -> egui::Response {
    let fg = if selected { color::ACCENT } else { color::TEXT };
    let b = egui::Button::new(icon(glyph, 17.0).color(fg))
        .fill(if selected { color::ACCENT_DIM.gamma_multiply(0.7) } else { Color32::TRANSPARENT })
        .stroke(Stroke::NONE)
        .min_size(Vec2::splat(30.0));
    ui.add(b).on_hover_text(tooltip)
}

/// On/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let size = Vec2::new(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let radius = rect.height() / 2.0;
    let bg = if *on { color::ACCENT } else { color::WIDGET_BORDER };
    let p = ui.painter();
    p.rect_filled(rect, radius, if response.hovered() { bg.gamma_multiply(1.15) } else { bg });
    let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
    p.circle_filled(egui::pos2(x, rect.center().y), radius - 3.0, if *on { color::BG } else { color::TEXT });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small coloured pill (rule names, percentages...).
pub fn badge(ui: &mut Ui, text: impl Into<String>, fg: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(fg.gamma_multiply(0.14))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| ui.label(RichText::new(text.into()).color(fg).size(11.5)))
        .response
}

/// Colour for a similarity in 0..=1.
pub fn similarity_color(s: f32) -> Color32 {
    if s >= 0.85 {
        color::ACCENT
    } else if s >= 0.65 {
        color::WARNING
    } else {
        color::ERROR
    }
}

/// Bar pinned to the bottom of a tool panel, for its main actions (call it
/// before the panel's scrolling content).
pub fn footer<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Panel::bottom(format!("footer-{id}"))
        .frame(egui::Frame::new().fill(color::PANEL).inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 }))
        .show_separator_line(true)
        .show(ui, |ui| ui.with_layout(egui::Layout::top_down(egui::Align::Min), add).inner)
        .inner
}

/// Segmented control: one selectable label per option, in a row.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for &(v, label) in options {
            if ui.selectable_label(*value == v, label).clicked() && *value != v {
                *value = v;
                changed = true;
            }
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(format_count(1234567), "1\u{202F}234\u{202F}567");
        assert_eq!(format_count(12), "12");
        assert_eq!(format_bytes(512), "512 o");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 Mo");
    }
}
