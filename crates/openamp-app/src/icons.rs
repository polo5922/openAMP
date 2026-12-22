//! Icônes dessinées au trait, à la place des émojis : elles suivent la couleur du texte
//! et restent nettes à toutes les tailles.

use eframe::egui::{
    self, pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextStyle, TextWrapMode, Ui, WidgetText,
};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Stop,
    Back,
    Forward,
    Reload,
    Home,
    Close,
    Gear,
    Tab,
    PanelLeft,
    PanelRight,
    Tip,
    Pick,
    Check,
    Warning,
    Volume,
    Mute,
    Mic,
    Up,
    Down,
}

/// Taille des icônes à côté du texte des boutons et des libellés.
pub const SIZE: f32 = 14.0;

/// Dessine `icon` dans `rect` (carré conseillé), de la couleur `color`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    // Coordonnées dans un carré de -1 à 1.
    let at = |x: f32, y: f32| pos2(c.x + x * s / 2.0, c.y + y * s / 2.0);
    let w = (s * 0.11).max(1.2);
    let line = Stroke::new(w, color);
    let poly = |pts: Vec<Pos2>| Shape::convex_polygon(pts, color, Stroke::NONE);
    let path = |pts: Vec<Pos2>| Shape::line(pts, line);
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let n = 20;
        (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                at(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect::<Vec<_>>()
    };
    match icon {
        Icon::Play => {
            p.add(poly(vec![at(-0.55, -0.75), at(0.75, 0.0), at(-0.55, 0.75)]));
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(at(-0.6, -0.6), at(0.6, 0.6)), s * 0.08, color);
        }
        Icon::Back => {
            p.add(path(vec![at(0.3, -0.7), at(-0.4, 0.0), at(0.3, 0.7)]));
        }
        Icon::Forward => {
            p.add(path(vec![at(-0.3, -0.7), at(0.4, 0.0), at(-0.3, 0.7)]));
        }
        Icon::Reload => {
            p.add(path(arc(0.0, 0.0, 0.68, -PI * 0.35, PI * 1.45)));
            let tip = at(0.68 * (-PI * 0.35f32).cos(), 0.68 * (-PI * 0.35f32).sin());
            p.add(poly(vec![
                tip + vec2(-s * 0.04, -s * 0.24),
                tip + vec2(s * 0.24, s * 0.08),
                tip + vec2(-s * 0.2, s * 0.12),
            ]));
        }
        Icon::Home => {
            p.add(path(vec![at(-0.8, -0.05), at(0.0, -0.8), at(0.8, -0.05)]));
            p.add(path(vec![at(-0.55, -0.25), at(-0.55, 0.75), at(0.55, 0.75), at(0.55, -0.25)]));
            p.rect_filled(Rect::from_min_max(at(-0.15, 0.25), at(0.15, 0.75)), 0.0, color);
        }
        Icon::Close => {
            p.line_segment([at(-0.6, -0.6), at(0.6, 0.6)], line);
            p.line_segment([at(0.6, -0.6), at(-0.6, 0.6)], line);
        }
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                p.line_segment(
                    [at(0.55 * a.cos(), 0.55 * a.sin()), at(0.88 * a.cos(), 0.88 * a.sin())],
                    Stroke::new(w * 1.7, color),
                );
            }
            p.circle_stroke(c, s * 0.31, line);
            p.circle_filled(c, s * 0.1, color);
        }
        Icon::Tab => {
            // Portée de tablature avec deux notes.
            for y in [-0.6, -0.2, 0.2, 0.6] {
                p.line_segment([at(-0.85, y), at(0.85, y)], Stroke::new(w * 0.7, color.gamma_multiply(0.6)));
            }
            p.circle_filled(at(-0.35, -0.2), s * 0.15, color);
            p.circle_filled(at(0.35, 0.2), s * 0.15, color);
        }
        Icon::PanelLeft | Icon::PanelRight => {
            let r = Rect::from_min_max(at(-0.8, -0.7), at(0.8, 0.7));
            p.rect_stroke(r, s * 0.08, line, StrokeKind::Inside);
            let side = if icon == Icon::PanelLeft {
                Rect::from_min_max(at(-0.8, -0.7), at(-0.2, 0.7))
            } else {
                Rect::from_min_max(at(0.2, -0.7), at(0.8, 0.7))
            };
            p.rect_filled(side, s * 0.08, color);
        }
        Icon::Tip => {
            // Ampoule : globe, culot plein, deux rayons.
            p.add(path(arc(0.0, -0.22, 0.48, PI * 0.72, PI * 2.28)));
            p.rect_filled(Rect::from_min_max(at(-0.24, 0.32), at(0.24, 0.52)), s * 0.03, color);
            p.rect_filled(Rect::from_min_max(at(-0.14, 0.6), at(0.14, 0.78)), s * 0.05, color);
            p.line_segment([at(-0.75, -0.75), at(-0.6, -0.6)], line);
            p.line_segment([at(0.75, -0.75), at(0.6, -0.6)], line);
        }
        Icon::Pick => {
            // Médiator plein, pointe en bas.
            let pts: Vec<Pos2> = (0..32)
                .map(|i| {
                    let t = i as f32 / 32.0 * TAU;
                    let (x, y) = (t.sin(), -t.cos());
                    // Large en haut, effilé en bas.
                    let k = 1.0 - 0.45 * ((y + 1.0) / 2.0).powf(1.5);
                    at(0.78 * x * k, -0.1 + 0.8 * y)
                })
                .collect();
            p.add(poly(pts));
        }
        Icon::Check => {
            p.add(path(vec![at(-0.7, 0.05), at(-0.2, 0.55), at(0.75, -0.55)]));
        }
        Icon::Warning => {
            p.add(Shape::closed_line(vec![at(0.0, -0.8), at(0.85, 0.7), at(-0.85, 0.7)], line));
            p.line_segment([at(0.0, -0.25), at(0.0, 0.2)], line);
            p.circle_filled(at(0.0, 0.45), w * 0.7, color);
        }
        Icon::Volume | Icon::Mute => {
            p.add(poly(vec![at(-0.85, -0.25), at(-0.45, -0.25), at(0.05, -0.7), at(0.05, 0.7), at(-0.45, 0.25), at(-0.85, 0.25)]));
            if icon == Icon::Volume {
                p.add(path(arc(0.05, 0.0, 0.38, -PI * 0.3, PI * 0.3)));
                p.add(path(arc(0.05, 0.0, 0.72, -PI * 0.3, PI * 0.3)));
            } else {
                p.line_segment([at(0.3, -0.3), at(0.85, 0.3)], line);
                p.line_segment([at(0.85, -0.3), at(0.3, 0.3)], line);
            }
        }
        Icon::Mic => {
            // Capsule, étrier et pied.
            p.rect_filled(Rect::from_min_max(at(-0.28, -0.9), at(0.28, 0.2)), s * 0.14, color);
            p.add(path(arc(0.0, -0.08, 0.56, 0.0, PI)));
            p.line_segment([at(0.0, 0.48), at(0.0, 0.85)], line);
            p.line_segment([at(-0.35, 0.85), at(0.35, 0.85)], line);
        }
        Icon::Up => {
            p.add(poly(vec![at(0.0, -0.6), at(0.7, 0.5), at(-0.7, 0.5)]));
        }
        Icon::Down => {
            p.add(poly(vec![at(-0.7, -0.5), at(0.7, -0.5), at(0.0, 0.6)]));
        }
    }
}

/// Bouton avec une icône et un texte facultatif. `selected` le dessine enfoncé (bascule) ;
/// `frameless` ne dessine le fond qu'au survol, comme une bascule non choisie.
fn framed(ui: &mut Ui, icon: Icon, text: Option<WidgetText>, selected: bool, frameless: bool) -> Response {
    let pad = ui.spacing().button_padding;
    let galley = text.map(|t| t.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button));
    let gap = if galley.is_some() { 6.0 } else { 0.0 };
    let text_size = galley.as_ref().map_or(vec2(0.0, 0.0), |g| g.size());
    let inner = vec2(SIZE + gap + text_size.x, SIZE.max(text_size.y));
    let mut size = inner + 2.0 * pad;
    size.y = size.y.max(ui.spacing().interact_size.y);
    if galley.is_none() {
        size.x = size.x.max(size.y);
    }
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&resp, selected);
        if !frameless || selected || resp.hovered() || resp.has_focus() {
            ui.painter().rect(rect.expand(v.expansion), v.corner_radius, v.weak_bg_fill, v.bg_stroke, StrokeKind::Inside);
        }
        let color = v.text_color();
        let left = rect.center().x - inner.x / 2.0;
        paint(ui.painter(), Rect::from_center_size(pos2(left + SIZE / 2.0, rect.center().y), vec2(SIZE, SIZE)), icon, color);
        if let Some(g) = galley {
            let at = pos2(left + SIZE + gap, rect.center().y - g.size().y / 2.0);
            ui.painter().galley(at, g, color);
        }
    }
    resp
}

/// Bouton icône + texte.
pub fn button(ui: &mut Ui, icon: Icon, text: impl Into<WidgetText>) -> Response {
    framed(ui, icon, Some(text.into()), false, false)
}

/// Bouton carré avec seulement une icône ; mettre une bulle d'aide.
pub fn icon_button(ui: &mut Ui, icon: Icon) -> Response {
    framed(ui, icon, None, false, false)
}

/// Petite icône cliquable sans cadre (fond au survol).
pub fn icon_flat(ui: &mut Ui, icon: Icon) -> Response {
    framed(ui, icon, None, false, true)
}

/// Bascule icône + texte, comme `toggle_value`.
pub fn toggle(ui: &mut Ui, on: &mut bool, icon: Icon, text: impl Into<WidgetText>) -> Response {
    let mut r = framed(ui, icon, Some(text.into()), *on, true);
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r
}

/// Libellé précédé d'une icône de la couleur `color`. Le texte passe à la ligne si besoin.
pub fn label(ui: &mut Ui, icon: Icon, text: egui::RichText, color: Color32) -> Response {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let h = ui.text_style_height(&TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(vec2(SIZE, h), Sense::hover());
        paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(SIZE - 1.0, SIZE - 1.0)), icon, color);
        ui.add(egui::Label::new(text.color(color)).wrap());
    })
    .response
}
