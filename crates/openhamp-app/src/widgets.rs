//! Couleurs communes et vu-mètre.

use eframe::egui::{Color32, CornerRadius, Painter, Rect};

pub const ACCENT: Color32 = Color32::from_rgb(255, 170, 60);
pub const DIM: Color32 = Color32::from_rgb(130, 134, 140);

/// Vu-mètre vertical : vert, jaune au-dessus de -12 dB, rouge au-dessus de -3 dB.
pub fn meter_bar(p: &Painter, bar: Rect, peak: f32) {
    p.rect_filled(bar, CornerRadius::same(2), Color32::from_gray(18));
    let db = openhamp_dsp::lin_to_db(peak).clamp(-60.0, 0.0);
    let t = (db + 60.0) / 60.0;
    if t <= 0.0 {
        return;
    }
    let mut fill = bar.shrink(1.0);
    fill.min.y = fill.max.y - fill.height() * t;
    let color = if db > -3.0 {
        Color32::from_rgb(230, 70, 60)
    } else if db > -12.0 {
        Color32::from_rgb(230, 200, 60)
    } else {
        Color32::from_rgb(90, 200, 110)
    };
    p.rect_filled(fill, CornerRadius::same(2), color);
}
