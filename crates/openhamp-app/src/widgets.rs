//! Boutons rotatifs, vu-mètres et cadres de pédale.

use eframe::egui::{
    self, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Response, RichText, Sense, Shape, Stroke,
    Ui,
};
use std::ops::RangeInclusive;

pub const ACCENT: Color32 = Color32::from_rgb(255, 170, 60);
pub const PANEL: Color32 = Color32::from_rgb(34, 36, 40);
pub const DIM: Color32 = Color32::from_rgb(120, 124, 130);

const START: f32 = 0.75 * std::f32::consts::PI;
const SWEEP: f32 = 1.5 * std::f32::consts::PI;

/// Bouton rotatif : glisser vers le haut ou le bas, Maj pour un réglage fin,
/// double-clic pour revenir à la valeur par défaut.
pub fn knob(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    text: impl Fn(f32) -> String,
) -> Response {
    let (lo, hi) = (*range.start(), *range.end());
    let size = vec2(64.0, 86.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let delta = -resp.drag_delta().y / 180.0 * (hi - lo) * fine;
        let new = (*value + delta).clamp(lo, hi);
        if new != *value {
            *value = new;
            resp.mark_changed();
        }
    }
    if resp.double_clicked() && *value != default {
        *value = default;
        resp.mark_changed();
    }
    let enabled = ui.is_enabled();
    let p = ui.painter_at(rect);
    let center = Pos2::new(rect.center().x, rect.top() + 28.0);
    let r = 21.0;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let steps = 40;
        (0..=steps)
            .map(|i| {
                let a = from + (to - from) * i as f32 / steps as f32;
                center + r * vec2(a.cos(), a.sin())
            })
            .collect()
    };
    let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
    let color = if enabled { ACCENT } else { DIM };
    p.add(Shape::line(arc(START, START + SWEEP), Stroke::new(4.0, Color32::from_gray(60))));
    p.add(Shape::line(arc(START, START + SWEEP * t), Stroke::new(4.0, color)));
    let hover = resp.hovered() || resp.dragged();
    p.circle_filled(center, r - 6.0, Color32::from_gray(if hover { 70 } else { 52 }));
    let a = START + SWEEP * t;
    p.line_segment(
        [center + (r - 15.0) * vec2(a.cos(), a.sin()), center + (r - 7.0) * vec2(a.cos(), a.sin())],
        Stroke::new(2.5, Color32::WHITE),
    );
    let label_color = if enabled { Color32::from_gray(220) } else { DIM };
    p.text(
        Pos2::new(center.x, rect.top() + 60.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        label_color,
    );
    p.text(
        Pos2::new(center.x, rect.top() + 76.0),
        Align2::CENTER_CENTER,
        text(*value),
        FontId::proportional(11.0),
        DIM,
    );
    resp.on_hover_text("Glisser pour régler · Maj : réglage fin · double-clic : valeur par défaut")
}

/// Bouton de 0 à 10, la convention des amplis.
pub fn knob10(ui: &mut Ui, label: &str, value: &mut f32, default: f32) -> Response {
    knob(ui, label, value, 0.0..=1.0, default, |v| format!("{:.1}", v * 10.0))
}

pub fn knob_db(ui: &mut Ui, label: &str, value: &mut f32, range: RangeInclusive<f32>) -> Response {
    knob(ui, label, value, range, 0.0, |v| format!("{v:+.1} dB"))
}

/// Vu-mètre vertical avec zone rouge au-dessus de -3 dB.
pub fn meter(ui: &mut Ui, peak: f32, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 86.0), Sense::hover());
    let p = ui.painter_at(rect);
    let bar = rect.shrink2(vec2(3.0, 0.0)).with_max_y(rect.bottom() - 14.0);
    p.rect_filled(bar, CornerRadius::same(2), Color32::from_gray(25));
    let db = openhamp_dsp::lin_to_db(peak).clamp(-60.0, 0.0);
    let t = (db + 60.0) / 60.0;
    let mut fill = bar;
    fill.min.y = bar.max.y - bar.height() * t;
    let color = if db > -3.0 {
        Color32::from_rgb(230, 70, 60)
    } else if db > -12.0 {
        Color32::from_rgb(230, 200, 60)
    } else {
        Color32::from_rgb(90, 200, 110)
    };
    if t > 0.0 {
        p.rect_filled(fill, CornerRadius::same(2), color);
    }
    p.text(
        Pos2::new(rect.center().x, rect.bottom() - 5.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.0),
        DIM,
    );
}

/// Cadre d'une pédale avec sa diode marche/arrêt.
pub fn pedal(ui: &mut Ui, title: &str, on: Option<&mut bool>, body: impl FnOnce(&mut Ui)) -> bool {
    let mut changed = false;
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, Color32::from_gray(55)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let active = match on {
                    Some(on) => {
                        ui.horizontal(|ui| {
                            let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                            let led = if *on { Color32::from_rgb(255, 60, 50) } else { Color32::from_gray(70) };
                            ui.painter().circle_filled(rect.center(), 6.5, led);
                            let title_resp = ui.add(
                                egui::Label::new(RichText::new(title).strong().size(15.0))
                                    .sense(Sense::click()),
                            );
                            if resp.clicked() || title_resp.clicked() {
                                *on = !*on;
                                changed = true;
                            }
                            resp.on_hover_text("Allumer / éteindre");
                        });
                        *on
                    }
                    None => {
                        ui.label(RichText::new(title).strong().size(15.0));
                        true
                    }
                };
                ui.add_space(4.0);
                ui.add_enabled_ui(active, |ui| ui.horizontal(|ui| body(ui)));
            });
        });
    changed
}
