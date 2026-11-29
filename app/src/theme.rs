//! Look and feel: colours, spacing and a handful of custom widgets (segmented control, switch, meters, cards).

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Id, Rect, Response, Rounding, Sense, Stroke, Ui};

pub const ACCENTS: [(&str, [u8; 3]); 7] = [
    ("Teal", [45, 212, 191]),
    ("Violet", [139, 124, 255]),
    ("Cyan", [34, 211, 238]),
    ("Mint", [52, 211, 153]),
    ("Amber", [251, 191, 36]),
    ("Rose", [251, 113, 133]),
    ("Blue", [96, 165, 250]),
];

#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub red: Color32,
    pub green: Color32,
    pub light: bool,
}

pub fn pal(light: bool, accent: usize) -> Pal {
    let a = ACCENTS[accent.min(6)].1;
    let accent = Color32::from_rgb(a[0], a[1], a[2]);
    if light {
        Pal {
            bg: Color32::from_rgb(247, 247, 248),
            surface: Color32::from_rgb(255, 255, 255),
            surface2: Color32::from_rgb(238, 238, 240),
            border: Color32::from_rgb(224, 224, 228),
            text: Color32::from_rgb(20, 20, 22),
            dim: Color32::from_rgb(112, 114, 120),
            accent,
            on_accent: Color32::from_rgb(12, 14, 22),
            red: Color32::from_rgb(222, 52, 68),
            green: Color32::from_rgb(30, 160, 100),
            light,
        }
    } else {
        Pal {
            bg: Color32::from_rgb(13, 14, 16),
            surface: Color32::from_rgb(19, 20, 23),
            surface2: Color32::from_rgb(28, 30, 34),
            border: Color32::from_rgb(38, 40, 45),
            text: Color32::from_rgb(236, 236, 238),
            dim: Color32::from_rgb(139, 142, 148),
            accent,
            on_accent: Color32::from_rgb(4, 32, 28),
            red: Color32::from_rgb(240, 68, 82),
            green: Color32::from_rgb(52, 211, 153),
            light,
        }
    }
}

pub fn apply(ctx: &egui::Context, p: &Pal) {
    let mut v = if p.light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface;
    v.faint_bg_color = p.surface2;
    v.override_text_color = Some(p.text);
    v.window_stroke = Stroke::new(1.0f32, p.border);
    v.window_rounding = Rounding::same(14.0);
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0f32, p.accent);
    v.hyperlink_color = p.accent;
    let r = Rounding::same(8.0);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = r;
    }
    v.widgets.noninteractive.bg_fill = p.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, p.border);
    v.widgets.inactive.bg_fill = p.surface2;
    v.widgets.inactive.weak_bg_fill = p.surface2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0f32, p.border);
    v.widgets.hovered.bg_fill = p.surface2;
    v.widgets.hovered.weak_bg_fill = p.surface2;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0f32, p.accent.gamma_multiply(0.8));
    v.widgets.active.bg_fill = p.accent.gamma_multiply(0.5);
    v.widgets.active.weak_bg_fill = p.accent.gamma_multiply(0.5);
    v.widgets.active.bg_stroke = Stroke::new(1.0f32, p.accent);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_width = 150.0;
        s.spacing.combo_width = 160.0;
        s.visuals.slider_trailing_fill = true;
    });
}

pub fn fmt_bytes(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.2} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1} MB", f / 1e6)
    } else {
        format!("{:.0} KB", f / 1e3)
    }
}

/// A rounded section with a small title.
pub fn card(ui: &mut Ui, p: &Pal, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    ui.scope(|ui| {
        ui.set_width(ui.available_width());
        if !title.is_empty() {
            ui.label(egui::RichText::new(title.to_uppercase()).size(11.0).color(p.dim).strong());
            ui.add_space(2.0);
        }
        add(ui);
    });
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), ui.cursor().min.y, Stroke::new(1.0f32, p.border));
    ui.add_space(6.0);
}

/// Label on the left, control on the right.
pub fn row(ui: &mut Ui, p: &Pal, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(p.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add(ui));
    });
}

pub fn hint(ui: &mut Ui, p: &Pal, text: &str) {
    ui.label(egui::RichText::new(text).size(12.0).color(p.dim));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Danger,
    Soft,
}

/// A filled rounded button. Returns the response.
pub fn button(ui: &mut Ui, p: &Pal, text: &str, kind: Kind, width: Option<f32>) -> Response {
    let font = FontId::proportional(14.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.text);
    let w = width.unwrap_or(galley.size().x + 28.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let hover = resp.hovered();
    let (bg, fg, stroke) = match kind {
        Kind::Primary => (p.accent, p.on_accent, Stroke::NONE),
        Kind::Danger => (p.red, Color32::WHITE, Stroke::NONE),
        Kind::Soft => (p.surface2, p.text, Stroke::new(1.0f32, if hover { p.accent } else { p.border })),
    };
    let bg = if resp.is_pointer_button_down_on() { bg.gamma_multiply(0.8) } else if hover && kind != Kind::Soft { bg.gamma_multiply(1.12) } else { bg };
    ui.painter().rect(rect, Rounding::same(10.0), bg, stroke);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A big round-cornered button with a drawn icon.
pub fn big_button(ui: &mut Ui, p: &Pal, text: &str, kind: Kind, icon: Icon) -> Response {
    let font = FontId::proportional(16.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let hover = resp.hovered();
    let (bg, fg) = match kind {
        Kind::Primary => (p.accent, p.on_accent),
        Kind::Danger => (p.red, Color32::WHITE),
        Kind::Soft => (p.surface2, p.text),
    };
    let bg = if resp.is_pointer_button_down_on() { bg.gamma_multiply(0.8) } else if hover { bg.gamma_multiply(1.1) } else { bg };
    ui.painter().rect(rect, Rounding::same(12.0), bg, if kind == Kind::Soft { Stroke::new(1.0f32, p.border) } else { Stroke::NONE });
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), fg);
    let total = galley.size().x + 28.0;
    let x0 = rect.center().x - total / 2.0;
    draw_icon(ui, icon, Rect::from_center_size(pos2(x0 + 9.0, rect.center().y), vec2(18.0, 18.0)), fg);
    ui.painter().text(pos2(x0 + 28.0, rect.center().y), Align2::LEFT_CENTER, text, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Record,
    Stop,
    Pause,
    Play,
    Camera,
    Replay,
    Live,
    Library,
    Settings,
    Folder,
    Trash,
    Scissors,
    Pin,
    Refresh,
}

pub fn draw_icon(ui: &Ui, icon: Icon, r: Rect, col: Color32) {
    let p = ui.painter();
    let c = r.center();
    let s = r.width().min(r.height());
    let st = Stroke::new((s / 9.0).max(1.5), col);
    match icon {
        Icon::Record => {
            p.circle_filled(c, s * 0.42, col);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(s * 0.72, s * 0.72)), Rounding::same(s * 0.12), col);
        }
        Icon::Pause => {
            let w = s * 0.24;
            p.rect_filled(Rect::from_center_size(c - vec2(s * 0.2, 0.0), vec2(w, s * 0.76)), Rounding::same(2.0), col);
            p.rect_filled(Rect::from_center_size(c + vec2(s * 0.2, 0.0), vec2(w, s * 0.76)), Rounding::same(2.0), col);
        }
        Icon::Play => {
            let pts = vec![pos2(c.x - s * 0.28, c.y - s * 0.4), pos2(c.x + s * 0.4, c.y), pos2(c.x - s * 0.28, c.y + s * 0.4)];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::Camera => {
            p.rect_stroke(Rect::from_center_size(c + vec2(0.0, s * 0.06), vec2(s * 0.9, s * 0.62)), Rounding::same(s * 0.12), st);
            p.circle_stroke(c + vec2(0.0, s * 0.06), s * 0.17, st);
            p.line_segment([pos2(c.x - s * 0.18, c.y - s * 0.28), pos2(c.x + s * 0.18, c.y - s * 0.28)], st);
        }
        Icon::Replay => {
            p.circle_stroke(c, s * 0.38, st);
            p.line_segment([c, c + vec2(0.0, -s * 0.24)], st);
            p.line_segment([c, c + vec2(s * 0.17, s * 0.1)], st);
        }
        Icon::Live => {
            p.circle_filled(c, s * 0.16, col);
            p.circle_stroke(c, s * 0.34, Stroke::new(st.width * 0.8, col.gamma_multiply(0.75)));
            p.circle_stroke(c, s * 0.5, Stroke::new(st.width * 0.7, col.gamma_multiply(0.45)));
        }
        Icon::Library => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                p.rect_filled(Rect::from_center_size(c + vec2(dx * s * 0.24, dy * s * 0.24), vec2(s * 0.38, s * 0.38)), Rounding::same(s * 0.08), col);
            }
        }
        Icon::Settings => {
            for (i, k) in [(-1.0f32, 0.3f32), (0.0, -0.25), (1.0, 0.1)] {
                let y = c.y + i * s * 0.28;
                p.line_segment([pos2(c.x - s * 0.42, y), pos2(c.x + s * 0.42, y)], st);
                p.circle_filled(pos2(c.x + k * s, y), s * 0.12, col);
            }
        }
        Icon::Folder => {
            p.rect_stroke(Rect::from_center_size(c + vec2(0.0, s * 0.05), vec2(s * 0.9, s * 0.6)), Rounding::same(s * 0.1), st);
            p.line_segment([pos2(c.x - s * 0.45, c.y - s * 0.18), pos2(c.x - s * 0.1, c.y - s * 0.18)], st);
        }
        Icon::Trash => {
            p.rect_stroke(Rect::from_center_size(c + vec2(0.0, s * 0.1), vec2(s * 0.55, s * 0.62)), Rounding::same(2.0), st);
            p.line_segment([pos2(c.x - s * 0.4, c.y - s * 0.22), pos2(c.x + s * 0.4, c.y - s * 0.22)], st);
        }
        Icon::Scissors => {
            p.line_segment([pos2(c.x - s * 0.35, c.y - s * 0.4), pos2(c.x + s * 0.4, c.y + s * 0.3)], st);
            p.line_segment([pos2(c.x - s * 0.35, c.y + s * 0.4), pos2(c.x + s * 0.4, c.y - s * 0.3)], st);
        }
        Icon::Pin => {
            p.circle_stroke(c + vec2(0.0, -s * 0.12), s * 0.26, st);
            p.line_segment([c + vec2(0.0, s * 0.14), c + vec2(0.0, s * 0.45)], st);
        }
        Icon::Refresh => {
            p.circle_stroke(c, s * 0.34, st);
            p.add(egui::Shape::convex_polygon(vec![pos2(c.x + s * 0.34, c.y - s * 0.3), pos2(c.x + s * 0.5, c.y - s * 0.02), pos2(c.x + s * 0.12, c.y - s * 0.1)], col, Stroke::NONE));
        }
    }
}

/// Small icon-only button.
pub fn icon_button(ui: &mut Ui, p: &Pal, icon: Icon, tip: &str, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let bg = if active { p.accent.gamma_multiply(0.35) } else if resp.hovered() { p.surface2 } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, Rounding::same(8.0), bg);
    draw_icon(ui, icon, Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), if active { p.accent } else { p.text });
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented control: returns true when the selection changed.
pub fn seg(ui: &mut Ui, p: &Pal, value: &mut usize, labels: &[&str]) -> bool {
    let n = labels.len().max(1);
    let total_w = ui.available_width().min(60.0 * n as f32 + 120.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 32.0), Sense::hover());
    ui.painter().rect(rect, Rounding::same(10.0), p.surface2, Stroke::new(1.0f32, p.border));
    let w = rect.width() / n as f32;
    let mut changed = false;
    for (i, l) in labels.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.min.x + w * i as f32, rect.min.y), vec2(w, rect.height())).shrink(3.0);
        let resp = ui.interact(r, Id::new(("seg", l, i, rect.min.x as i32, rect.min.y as i32)), Sense::click());
        let on = *value == i;
        if on {
            ui.painter().rect_filled(r, Rounding::same(8.0), p.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(8.0), p.border.gamma_multiply(0.6));
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, *l, FontId::proportional(13.0), if on { p.on_accent } else { p.text });
        if resp.clicked() && !on {
            *value = i;
            changed = true;
        }
    }
    changed
}

/// iOS-style switch.
pub fn toggle(ui: &mut Ui, p: &Pal, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let bg = if *on { p.accent } else { p.border };
    ui.painter().rect_filled(rect, Rounding::same(12.0), bg);
    let x = rect.min.x + 12.0 + t * 18.0;
    ui.painter().circle_filled(pos2(x, rect.center().y), 9.0, if *on { p.on_accent } else { Color32::WHITE });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Horizontal level meter, `level` 0..1.
pub fn meter(ui: &mut Ui, p: &Pal, level: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(4.0), p.surface2);
    let l = level.clamp(0.0, 1.0);
    if l > 0.0 {
        let col = if l > 0.92 { p.red } else if l > 0.75 { Color32::from_rgb(250, 190, 60) } else { p.green };
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * l, rect.height()));
        ui.painter().rect_filled(fill, Rounding::same(4.0), col);
    }
}

pub fn chip(painter: &egui::Painter, pos: egui::Pos2, text: &str, bg: Color32, fg: Color32, dot: bool) -> f32 {
    let font = FontId::proportional(12.5);
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), fg);
    let w = galley.size().x + 20.0 + if dot { 14.0 } else { 0.0 };
    let r = Rect::from_min_size(pos, vec2(w, 24.0));
    painter.rect_filled(r, Rounding::same(12.0), bg);
    let mut x = r.min.x + 10.0;
    if dot {
        painter.circle_filled(pos2(x + 3.0, r.center().y), 3.5, fg);
        x += 14.0;
    }
    painter.text(pos2(x, r.center().y), Align2::LEFT_CENTER, text, font, fg);
    w
}
