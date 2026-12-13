//! Look and feel: four visual styles (each with dark and light mode), the global egui style,
//! an optional painted backdrop, and small custom widgets.

use eframe::egui::{
    self, Align2, Color32, FontId, Margin, Pos2, Response, RichText, Rounding, Sense, Shadow, Stroke, TextStyle, Ui, Vec2,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Style {
    Rokit,
    Glass,
    Material,
    Apple,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Rokit, Style::Glass, Style::Material, Style::Apple];

    pub fn name(self) -> &'static str {
        match self {
            Style::Rokit => "Rokit",
            Style::Glass => "Glass",
            Style::Material => "Material",
            Style::Apple => "Apple-style",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Style::Rokit => "Clean indigo, the default",
            Style::Glass => "Frosted, see-through panels",
            Style::Material => "Soft tonal colours, pill buttons",
            Style::Apple => "Grouped cards, system blue",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub style: Style,
    pub bg: Color32,
    pub header: Color32,
    pub side: Color32,
    pub surface: Color32,
    pub widget: Color32,
    pub widget_hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    /// Selected segment in segmented controls, and its text.
    pub seg_on: Color32,
    pub seg_on_text: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub shadow: Color32,
    pub card_round: f32,
    pub ctl_round: f32,
    pub btn_round: f32,
    pub card_stroke: bool,
    /// Coloured light blobs painted behind translucent panels.
    pub blobs: Option<[Color32; 3]>,
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
fn rgba(hex: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}

impl Palette {
    pub fn new(style: Style, dark: bool) -> Self {
        let base = Self {
            style,
            bg: rgb(0x0E1016),
            header: rgb(0x161922),
            side: rgb(0x12141C),
            surface: rgb(0x161922),
            widget: rgb(0x1F2330),
            widget_hover: rgb(0x292E3E),
            border: rgb(0x262B38),
            text: rgb(0xE8EAF0),
            muted: rgb(0x8A91A3),
            accent: rgb(0x7C6CFF),
            accent_hover: rgb(0x9386FF),
            accent_soft: rgba(0x7C6CFF, 40),
            on_accent: Color32::WHITE,
            seg_on: rgb(0x7C6CFF),
            seg_on_text: Color32::WHITE,
            success: rgb(0x34D399),
            danger: rgb(0xF87171),
            danger_soft: rgba(0xF87171, 28),
            shadow: Color32::from_black_alpha(90),
            card_round: 14.0,
            ctl_round: 10.0,
            btn_round: 12.0,
            card_stroke: true,
            blobs: None,
        };
        match (style, dark) {
            (Style::Rokit, true) => base,
            (Style::Rokit, false) => Self {
                bg: rgb(0xF4F5F9),
                header: Color32::WHITE,
                side: rgb(0xECEEF4),
                surface: Color32::WHITE,
                widget: rgb(0xEEF0F5),
                widget_hover: rgb(0xE2E5EE),
                border: rgb(0xE1E4EC),
                text: rgb(0x151822),
                muted: rgb(0x6B7284),
                accent: rgb(0x5B4BF5),
                accent_hover: rgb(0x4A3AE0),
                accent_soft: rgba(0x5B4BF5, 30),
                seg_on: rgb(0x5B4BF5),
                success: rgb(0x0E9F6E),
                danger: rgb(0xDC2626),
                danger_soft: rgba(0xDC2626, 20),
                shadow: Color32::from_black_alpha(18),
                ..base
            },
            (Style::Glass, true) => Self {
                bg: rgb(0x0A0C18),
                header: rgba(0x0A0C18, 120),
                side: rgba(0x0A0C18, 90),
                surface: rgba(0x14162E, 165),
                widget: rgba(0x05060F, 120),
                widget_hover: rgba(0x2A2D4A, 170),
                border: Color32::from_white_alpha(34),
                text: rgb(0xF3F4FA),
                muted: rgb(0xB4BAD0),
                accent: rgb(0x9D90FF),
                accent_hover: rgb(0xB2A8FF),
                accent_soft: rgba(0x6D5DFF, 90),
                seg_on: rgb(0x8B7BFF),
                seg_on_text: Color32::WHITE,
                shadow: Color32::from_black_alpha(60),
                card_round: 20.0,
                ctl_round: 12.0,
                btn_round: 16.0,
                blobs: Some([rgba(0x7C3AED, 70), rgba(0x06B6D4, 60), rgba(0xEC4899, 55)]),
                ..base
            },
            (Style::Glass, false) => Self {
                bg: rgb(0xE8EBF7),
                header: Color32::from_white_alpha(110),
                side: Color32::from_white_alpha(70),
                surface: rgba(0xFFFFFF, 150),
                widget: rgba(0x2A2F55, 22),
                widget_hover: rgba(0x2A2F55, 40),
                border: Color32::from_white_alpha(230),
                text: rgb(0x141726),
                muted: rgb(0x5D6480),
                accent: rgb(0x5B4BF5),
                accent_hover: rgb(0x4A3AE0),
                accent_soft: rgba(0x5B4BF5, 35),
                seg_on: Color32::WHITE,
                seg_on_text: rgb(0x141726),
                success: rgb(0x0E9F6E),
                danger: rgb(0xDC2626),
                danger_soft: rgba(0xDC2626, 25),
                shadow: Color32::from_black_alpha(14),
                card_round: 20.0,
                ctl_round: 12.0,
                btn_round: 16.0,
                blobs: Some([rgba(0xA78BFA, 120), rgba(0x67E8F9, 110), rgba(0xF9A8D4, 110)]),
                ..base
            },
            (Style::Material, true) => Self {
                bg: rgb(0x141218),
                header: rgb(0x1D1B20),
                side: rgb(0x1D1B20),
                surface: rgb(0x211F26),
                widget: rgb(0x2B2930),
                widget_hover: rgb(0x36343B),
                border: rgb(0x49454F),
                text: rgb(0xE6E0E9),
                muted: rgb(0xCAC4D0),
                accent: rgb(0xD0BCFF),
                accent_hover: rgb(0xDCCBFF),
                accent_soft: rgba(0xD0BCFF, 36),
                on_accent: rgb(0x381E72),
                seg_on: rgb(0x4A4458),
                seg_on_text: rgb(0xE8DEF8),
                success: rgb(0x7DD99C),
                danger: rgb(0xF2B8B5),
                danger_soft: rgba(0xF2B8B5, 30),
                shadow: Color32::from_black_alpha(110),
                card_round: 24.0,
                ctl_round: 99.0,
                btn_round: 99.0,
                card_stroke: false,
                ..base
            },
            (Style::Material, false) => Self {
                bg: rgb(0xFEF7FF),
                header: rgb(0xF7F2FA),
                side: rgb(0xF7F2FA),
                surface: rgb(0xF3EDF7),
                widget: rgb(0xE7E0EC),
                widget_hover: rgb(0xDED8E1),
                border: rgb(0xCAC4D0),
                text: rgb(0x1D1B20),
                muted: rgb(0x49454F),
                accent: rgb(0x6750A4),
                accent_hover: rgb(0x7965AF),
                accent_soft: rgba(0x6750A4, 28),
                on_accent: Color32::WHITE,
                seg_on: rgb(0xE8DEF8),
                seg_on_text: rgb(0x1D192B),
                success: rgb(0x386A20),
                danger: rgb(0xB3261E),
                danger_soft: rgba(0xB3261E, 22),
                shadow: Color32::from_black_alpha(22),
                card_round: 24.0,
                ctl_round: 99.0,
                btn_round: 99.0,
                card_stroke: false,
                ..base
            },
            (Style::Apple, true) => Self {
                bg: rgb(0x000000),
                header: rgb(0x161618),
                side: rgb(0x0C0C0E),
                surface: rgb(0x1C1C1E),
                widget: rgb(0x2C2C2E),
                widget_hover: rgb(0x3A3A3C),
                border: rgb(0x38383A),
                text: Color32::WHITE,
                muted: rgb(0x8E8E93),
                accent: rgb(0x0A84FF),
                accent_hover: rgb(0x409CFF),
                accent_soft: rgba(0x0A84FF, 40),
                seg_on: rgb(0x636366),
                seg_on_text: Color32::WHITE,
                success: rgb(0x30D158),
                danger: rgb(0xFF453A),
                danger_soft: rgba(0xFF453A, 30),
                shadow: Color32::TRANSPARENT,
                card_round: 12.0,
                ctl_round: 8.0,
                btn_round: 12.0,
                card_stroke: false,
                ..base
            },
            (Style::Apple, false) => Self {
                bg: rgb(0xF2F2F7),
                header: rgb(0xF9F9FB),
                side: rgb(0xEBEBF0),
                surface: Color32::WHITE,
                widget: rgb(0xE9E9EE),
                widget_hover: rgb(0xDCDCE1),
                border: rgb(0xD1D1D6),
                text: Color32::BLACK,
                muted: rgb(0x6C6C70),
                accent: rgb(0x007AFF),
                accent_hover: rgb(0x0066D6),
                accent_soft: rgba(0x007AFF, 28),
                seg_on: Color32::WHITE,
                seg_on_text: Color32::BLACK,
                success: rgb(0x248A3D),
                danger: rgb(0xD70015),
                danger_soft: rgba(0xD70015, 20),
                shadow: Color32::from_black_alpha(10),
                card_round: 12.0,
                ctl_round: 8.0,
                btn_round: 12.0,
                card_stroke: false,
                ..base
            },
        }
    }
}

pub fn apply_style(ctx: &egui::Context, p: &Palette, dark: bool) {
    let mut s = (*ctx.style()).clone();
    s.text_styles = [
        (TextStyle::Heading, FontId::proportional(22.0)),
        (TextStyle::Body, FontId::proportional(14.5)),
        (TextStyle::Button, FontId::proportional(14.5)),
        (TextStyle::Small, FontId::proportional(12.0)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();
    s.spacing.item_spacing = egui::vec2(8.0, 10.0);
    s.spacing.button_padding = egui::vec2(14.0, 7.0);
    s.spacing.interact_size.y = 32.0;
    s.spacing.slider_width = 260.0;
    s.spacing.scroll = egui::style::ScrollStyle::thin();

    let v = &mut s.visuals;
    *v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    // Popups and text fields need solid colours even when the style is translucent.
    let solid = |c: Color32| if c.a() < 255 { if dark { rgb(0x1A1C2A) } else { rgb(0xF8F9FD) } } else { c };
    v.window_fill = solid(p.surface);
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.extreme_bg_color = solid(p.widget);
    v.faint_bg_color = p.side;
    v.window_rounding = Rounding::same(p.card_round.min(16.0));
    v.menu_rounding = Rounding::same(p.card_round.min(14.0));
    v.popup_shadow = Shadow { offset: egui::vec2(0.0, 6.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(if dark { 120 } else { 30 }) };
    v.window_shadow = v.popup_shadow;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0_f32, p.on_accent);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.hyperlink_color = p.accent;
    v.error_fg_color = p.danger;
    let r = Rounding::same(p.ctl_round.min(12.0));
    for (w, fill) in [
        (&mut v.widgets.noninteractive, p.surface),
        (&mut v.widgets.inactive, p.widget),
        (&mut v.widgets.hovered, p.widget_hover),
        (&mut v.widgets.active, p.widget_hover),
        (&mut v.widgets.open, p.widget),
    ] {
        w.rounding = r;
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0_f32, p.text);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.muted);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    ctx.set_style(s);
}

/// Paints the window background; for Glass, soft coloured light blobs that show through panels.
pub fn paint_backdrop(ctx: &egui::Context, p: &Palette) {
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(rect, Rounding::ZERO, p.bg);
    let Some(blobs) = p.blobs else { return };
    let size = rect.size();
    let spots = [(Pos2::new(0.12, 0.18), 0.40, blobs[0]), (Pos2::new(0.90, 0.28), 0.34, blobs[1]), (Pos2::new(0.60, 0.95), 0.42, blobs[2])];
    for (c, r, col) in spots {
        let center = rect.min + egui::vec2(c.x * size.x, c.y * size.y);
        let radius = r * size.x.max(size.y);
        // Fake blur: many faint concentric discs, denser towards the middle.
        let steps = 32;
        let a = ((col.a() as f32 / steps as f32) * 1.4).max(1.0) as u8;
        let c2 = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a);
        for i in 0..steps {
            painter.circle_filled(center, radius * (1.0 - i as f32 / steps as f32), c2);
        }
    }
}

fn card_frame(p: &Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.surface)
        .rounding(Rounding::same(p.card_round))
        .stroke(if p.card_stroke { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE })
        .shadow(Shadow { offset: egui::vec2(0.0, 2.0), blur: 12.0, spread: 0.0, color: p.shadow })
}

/// Plain surface frame (for list rows and small panels).
pub fn surface(p: &Palette) -> egui::Frame {
    card_frame(p).inner_margin(Margin::same(14.0)).rounding(Rounding::same(p.card_round.min(16.0)))
}

/// A rounded surface with an icon + title row, an optional value badge on the right, then content.
pub fn card(ui: &mut Ui, p: &Palette, icon: &str, title: &str, badge: Option<String>, add: impl FnOnce(&mut Ui)) {
    card_frame(p).inner_margin(Margin::symmetric(16.0, 14.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).size(15.0).color(p.accent));
            ui.label(RichText::new(title).size(14.5).strong().color(p.text));
            if let Some(b) = badge {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    pill(ui, &b, p.accent_soft, p.accent);
                });
            }
        });
        ui.add_space(2.0);
        add(ui);
    });
}

/// Small section caption, e.g. "QUEUE".
pub fn caption(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(11.5).strong().color(p.muted));
}

/// Small rounded label with a tinted background.
pub fn pill(ui: &mut Ui, text: &str, fill: Color32, color: Color32) -> Response {
    egui::Frame::none()
        .fill(fill)
        .rounding(Rounding::same(99.0))
        .inner_margin(Margin::symmetric(10.0, 3.0))
        .show(ui, |ui| ui.label(RichText::new(text).size(12.0).strong().color(color)))
        .response
}

/// Segmented control. Returns true when the selection changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, p: &Palette, value: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    let enabled = ui.is_enabled();
    let pillish = p.ctl_round > 50.0;
    let outer = if pillish { 99.0 } else { p.ctl_round + 3.0 };
    let inner = if pillish { 99.0 } else { p.ctl_round };
    egui::Frame::none().fill(p.widget).rounding(Rounding::same(outer)).inner_margin(Margin::same(3.0)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let n = items.len().max(1) as f32;
        let w = ((ui.available_width() - 3.0 * (n - 1.0)) / n).max(36.0);
        ui.horizontal(|ui| {
            for (val, label) in items {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
                let selected = *value == *val;
                let fill = if selected {
                    p.seg_on
                } else if resp.hovered() && enabled {
                    p.widget_hover
                } else {
                    Color32::TRANSPARENT
                };
                if selected && p.shadow.a() > 0 {
                    ui.painter().rect_filled(rect.translate(egui::vec2(0.0, 1.0)), Rounding::same(inner), p.shadow.gamma_multiply(0.6));
                }
                ui.painter().rect_filled(rect, Rounding::same(inner), fill);
                let mut color = if selected { p.seg_on_text } else { p.text };
                if !enabled {
                    color = color.gamma_multiply(0.4);
                }
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, *label, FontId::proportional(13.5), color);
                if resp.clicked() && !selected {
                    *value = *val;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Compact clickable chip; highlighted when `active`.
pub fn chip(ui: &mut Ui, p: &Palette, label: &str, active: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), p.text);
    let size = galley.size() + egui::vec2(20.0, 10.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (fill, stroke, color) = if active {
        (p.accent_soft, Stroke::new(1.0_f32, p.accent), p.accent)
    } else if resp.hovered() {
        (p.widget_hover, Stroke::new(1.0_f32, p.border), p.text)
    } else {
        (p.widget, Stroke::new(1.0_f32, p.border), p.muted)
    };
    let round = if p.style == Style::Material { 8.0 } else { 99.0 }; // Material uses squarer filter chips
    ui.painter().rect(rect, Rounding::same(round), fill, stroke);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.5), color);
    resp
}

/// Large filled call-to-action button.
pub fn primary_button(ui: &mut Ui, p: &Palette, label: &str, size: Vec2, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let round = Rounding::same(p.btn_round.min(size.y / 2.0));
    let fill = if !enabled {
        p.widget
    } else if resp.hovered() && !resp.is_pointer_button_down_on() {
        p.accent_hover
    } else {
        p.accent
    };
    if enabled && p.shadow.a() > 0 {
        ui.painter().rect_filled(rect.translate(egui::vec2(0.0, 3.0)).expand(1.0), round, p.accent.gamma_multiply(0.25));
    }
    ui.painter().rect_filled(rect, round, fill);
    let color = if enabled { p.on_accent } else { p.muted };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(15.5), color);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Secondary button with a soft fill.
pub fn ghost_button(ui: &mut Ui, p: &Palette, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(p.text))
            .fill(p.widget)
            .stroke(if p.card_stroke { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE })
            .rounding(Rounding::same(p.ctl_round.min(18.0))),
    )
}

/// On/off switch; flips `on` when clicked.
pub fn toggle(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    let size = egui::vec2(42.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let on_color = if p.style == Style::Apple { p.success } else { p.accent };
    let mut track = if *on { on_color } else { p.widget_hover };
    if !ui.is_enabled() {
        track = track.gamma_multiply(0.5);
    }
    ui.painter().rect_filled(rect, Rounding::same(12.0), track);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp
}

/// Thin rounded progress bar, `frac` in 0..=1.
pub fn progress_bar(ui: &mut Ui, p: &Palette, frac: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    let r = Rounding::same(height / 2.0);
    ui.painter().rect_filled(rect, r, p.widget_hover);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * f).max(height));
        ui.painter().rect_filled(fill, r, p.accent);
    }
}
