//! Le pédalier : planche en bois, appareils, câbles physiques et branchements.
//!
//! Les positions sont en « unités planche » ; la vue les met à l'échelle.
//! Le chemin suivi par le son part de la guitare et suit les câbles : seul ce
//! chemin est envoyé au moteur.

use crate::catalog::*;
use crate::widgets::{meter_bar, DIM};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Id, Painter, Pos2, Rect,
    Response, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use openamp_dsp::tuner::{Pitch, STRINGS};
use openamp_dsp::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;

// ---------------------------------------------------------------- modèle

/// Prise de sortie : d'où vient le son.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Src {
    Guitar,
    Dev(Kind),
}

/// Prise d'entrée : où va le son.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dst {
    Output,
    Dev(Kind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Link {
    pub from: Src,
    pub to: Dst,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub kind: Kind,
    pub pos: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub devices: Vec<Placed>,
    pub input: [f32; 2],
    pub output: [f32; 2],
    pub links: Vec<Link>,
}

impl Default for Board {
    fn default() -> Self {
        let mut b = Board {
            devices: vec![],
            input: [20.0, 70.0],
            output: [880.0, 320.0],
            links: vec![Link { from: Src::Guitar, to: Dst::Output }],
        };
        let at = [
            (Kind::Tuner, [150.0, 40.0]),
            (Kind::Fx(Node::Gate), [320.0, 40.0]),
            (Kind::Fx(Node::Drive), [490.0, 40.0]),
            (Kind::Fx(Node::Amp), [150.0, 300.0]),
            (Kind::Fx(Node::Cab), [610.0, 300.0]),
            (Kind::Fx(Node::Delay), [660.0, 40.0]),
            (Kind::Fx(Node::Reverb), [830.0, 40.0]),
        ];
        for (kind, pos) in at {
            b.insert(kind, Some(pos));
        }
        b
    }
}

impl Board {
    pub fn has(&self, kind: Kind) -> bool {
        self.devices.iter().any(|d| d.kind == kind)
    }

    /// Appareils traversés depuis la guitare, et vrai si on arrive à la sortie.
    pub fn path(&self) -> (Vec<Kind>, bool) {
        let mut path = vec![];
        let mut at = Src::Guitar;
        while path.len() <= self.devices.len() {
            match self.links.iter().find(|l| l.from == at).map(|l| l.to) {
                Some(Dst::Output) => return (path, true),
                Some(Dst::Dev(k)) if !path.contains(&k) && self.has(k) => {
                    path.push(k);
                    at = Src::Dev(k);
                }
                _ => break,
            }
        }
        (path, false)
    }

    pub fn chain(&self) -> Chain {
        let (path, complete) = self.path();
        let nodes: Vec<Node> = path
            .iter()
            .filter_map(|k| match k {
                Kind::Fx(n) => Some(*n),
                Kind::Tuner => None,
            })
            .collect();
        Chain::new(&nodes, complete)
    }

    /// Pose un appareil et le branche à sa place habituelle dans la chaîne.
    pub fn insert(&mut self, kind: Kind, pos: Option<[f32; 2]>) {
        if self.has(kind) {
            return;
        }
        let (path, complete) = self.path();
        let next = path.iter().copied().find(|k| k.rank() > kind.rank());
        let prev = match next {
            Some(n) => path.iter().position(|&k| k == n).and_then(|i| i.checked_sub(1)).map(|i| path[i]),
            None => path.last().copied(),
        };
        let pos = pos.unwrap_or_else(|| self.free_spot(kind, prev));
        self.devices.push(Placed { kind, pos });
        let from = prev.map_or(Src::Guitar, Src::Dev);
        let to = match next {
            Some(n) => Some(Dst::Dev(n)),
            None if complete => Some(Dst::Output),
            None => None,
        };
        self.links.retain(|l| l.from != from);
        self.links.push(Link { from, to: Dst::Dev(kind) });
        if let Some(to) = to {
            self.links.retain(|l| l.to != to);
            self.links.push(Link { from: Src::Dev(kind), to });
        }
    }

    /// Retire un appareil en reliant ses deux voisins.
    pub fn remove(&mut self, kind: Kind) {
        let before = self.links.iter().find(|l| l.to == Dst::Dev(kind)).map(|l| l.from);
        let after = self.links.iter().find(|l| l.from == Src::Dev(kind)).map(|l| l.to);
        self.links.retain(|l| l.to != Dst::Dev(kind) && l.from != Src::Dev(kind));
        if let (Some(from), Some(to)) = (before, after) {
            self.links.push(Link { from, to });
        }
        self.devices.retain(|d| d.kind != kind);
    }

    fn rects(&self) -> Vec<Rect> {
        let mut r: Vec<Rect> = self
            .devices
            .iter()
            .map(|d| Rect::from_min_size(d.pos.into(), size(d.kind)))
            .collect();
        r.push(Rect::from_min_size(self.input.into(), INPUT_SIZE));
        r.push(Rect::from_min_size(self.output.into(), OUTPUT_SIZE));
        r
    }

    /// Première place libre à droite du voisin, puis sur les rangées suivantes.
    fn free_spot(&self, kind: Kind, near: Option<Kind>) -> [f32; 2] {
        let s = size(kind);
        let rects = self.rects();
        let start = near
            .and_then(|k| self.devices.iter().find(|d| d.kind == k))
            .map_or(pos2(150.0, 40.0), |d| pos2(d.pos[0] + size(d.kind).x + 30.0, d.pos[1]));
        for row in 0..12 {
            for col in 0..40 {
                let p = pos2(start.x + col as f32 * 20.0, start.y + row as f32 * 130.0);
                let r = Rect::from_min_size(p, s).expand(14.0);
                if !rects.iter().any(|o| o.intersects(r)) {
                    return [p.x, p.y];
                }
            }
        }
        [start.x, start.y + 600.0]
    }

    pub fn bounds(&self) -> Rect {
        self.rects().into_iter().reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO)
    }
}

// ---------------------------------------------------------------- géométrie

const INPUT_SIZE: Vec2 = vec2(104.0, 156.0);
const OUTPUT_SIZE: Vec2 = vec2(116.0, 176.0);
const JACK_Y: f32 = 50.0;

pub fn size(kind: Kind) -> Vec2 {
    match kind {
        Kind::Tuner => vec2(140.0, 200.0),
        Kind::Fx(Node::Amp) => vec2(420.0, 184.0),
        Kind::Fx(Node::Cab) => vec2(200.0, 204.0),
        Kind::Fx(Node::Eq | Node::Delay) => vec2(136.0, 200.0),
        Kind::Fx(_) => vec2(136.0, 200.0),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Port {
    Out(Src),
    In(Dst),
}

impl Board {
    /// Point de la prise, sur le bord de l'appareil.
    fn jack(&self, port: Port) -> Option<Pos2> {
        let dev = |k: Kind| self.devices.iter().find(|d| d.kind == k).map(|d| (Pos2::from(d.pos), size(k)));
        Some(match port {
            Port::Out(Src::Guitar) => Pos2::from(self.input) + vec2(INPUT_SIZE.x, JACK_Y),
            Port::In(Dst::Output) => Pos2::from(self.output) + vec2(0.0, JACK_Y),
            Port::Out(Src::Dev(k)) => {
                let (p, s) = dev(k)?;
                p + vec2(s.x, JACK_Y)
            }
            Port::In(Dst::Dev(k)) => dev(k)?.0 + vec2(0.0, JACK_Y),
        })
    }

    fn ports(&self) -> Vec<Port> {
        let mut v = vec![Port::Out(Src::Guitar), Port::In(Dst::Output)];
        for d in &self.devices {
            v.push(Port::In(Dst::Dev(d.kind)));
            v.push(Port::Out(Src::Dev(d.kind)));
        }
        v
    }
}

fn side(port: Port) -> f32 {
    match port {
        Port::Out(_) => 1.0,
        Port::In(_) => -1.0,
    }
}

/// Bout du câble, derrière la fiche.
const PLUG: f32 = 26.0;

// ---------------------------------------------------------------- câbles

const SEGS: usize = 20;

/// Câble simulé (intégration de Verlet avec contraintes de longueur).
struct Rope {
    p: Vec<Pos2>,
    prev: Vec<Pos2>,
}

impl Rope {
    fn new(a: Pos2, b: Pos2) -> Self {
        let p: Vec<Pos2> = (0..=SEGS)
            .map(|i| {
                let t = i as f32 / SEGS as f32;
                a.lerp(b, t) + vec2(0.0, 30.0 * (PI * t).sin())
            })
            .collect();
        Self { prev: p.clone(), p }
    }

    /// Avance la simulation ; `da`/`db` orientent la sortie des fiches.
    /// Renvoie le mouvement total, pour savoir s'il faut continuer d'animer.
    fn step(&mut self, a: Pos2, da: Option<Vec2>, b: Pos2, db: Option<Vec2>, dt: f32) -> f32 {
        let n = SEGS;
        let len = (b - a).length() * 1.04 + 70.0;
        let seg = len / n as f32;
        let g = vec2(0.0, 1500.0) * dt * dt;
        let mut moved = 0.0;
        for i in 1..n {
            let v = (self.p[i] - self.prev[i]) * 0.965;
            self.prev[i] = self.p[i];
            self.p[i] += v + g;
            moved += v.length();
        }
        let pin = |p: &mut Vec<Pos2>| {
            p[0] = a;
            p[n] = b;
            if let Some(d) = da {
                p[1] = a + d * seg.min(10.0);
            }
            if let Some(d) = db {
                p[n - 1] = b + d * seg.min(10.0);
            }
        };
        for _ in 0..18 {
            pin(&mut self.p);
            for i in 0..n {
                let d = self.p[i + 1] - self.p[i];
                let l = d.length().max(1e-3);
                let corr = d * ((l - seg) / l * 0.5);
                let fixed = |j: usize| j == 0 || j == n || (j == 1 && da.is_some()) || (j == n - 1 && db.is_some());
                match (fixed(i), fixed(i + 1)) {
                    (false, false) => {
                        self.p[i] += corr;
                        self.p[i + 1] -= corr;
                    }
                    (true, false) => self.p[i + 1] -= corr * 2.0,
                    (false, true) => self.p[i] += corr * 2.0,
                    (true, true) => {}
                }
            }
        }
        pin(&mut self.p);
        moved
    }
}

fn cable_color(from: Src) -> Color32 {
    match from {
        Src::Guitar => Color32::from_rgb(24, 24, 26),
        Src::Dev(k) => {
            const C: [Color32; 5] = [
                Color32::from_rgb(150, 36, 32),
                Color32::from_rgb(32, 34, 38),
                Color32::from_rgb(36, 72, 140),
                Color32::from_rgb(196, 140, 40),
                Color32::from_rgb(40, 110, 70),
            ];
            C[k.rank() as usize % C.len()]
        }
    }
}

fn cable_shapes(out: &mut Vec<Shape>, pts: Vec<Pos2>, color: Color32, z: f32, guitar: bool) {
    let w = if guitar { 7.0 } else { 5.5 } * z;
    let shadow: Vec<Pos2> = pts.iter().map(|p| *p + vec2(3.0, 5.0) * z).collect();
    out.push(Shape::line(shadow, Stroke::new(w, Color32::from_black_alpha(70))));
    out.push(Shape::line(pts.clone(), Stroke::new(w + 1.5 * z, Color32::from_black_alpha(200))));
    out.push(Shape::line(pts.clone(), Stroke::new(w, color)));
    let shine: Vec<Pos2> = pts.iter().map(|p| *p - vec2(0.0, w * 0.22)).collect();
    out.push(Shape::line(shine, Stroke::new(w * 0.25, Color32::from_white_alpha(40))));
}

/// Fiche jack : corps métallique et manchon.
fn plug_shapes(out: &mut Vec<Shape>, view: &View, jack: Pos2, side: f32, color: Color32) {
    let z = view.z;
    let r = |a: f32, b: f32, h: f32| {
        let (x0, x1) = (jack.x + side * a, jack.x + side * b);
        view.rect(Rect::from_min_max(pos2(x0.min(x1), jack.y - h), pos2(x0.max(x1), jack.y + h)))
    };
    out.push(Shape::rect_filled(r(0.0, 4.0, 3.0), 0.0, Color32::from_gray(210)));
    out.push(Shape::rect_filled(r(4.0, 16.0, 5.5), CornerRadius::same((2.0 * z) as u8), Color32::from_gray(176)));
    out.push(Shape::rect_filled(r(6.0, 8.0, 5.5), 0.0, Color32::from_gray(120)));
    out.push(Shape::rect_filled(r(16.0, PLUG, 4.2), CornerRadius::same((2.0 * z) as u8), color.gamma_multiply(0.8)));
    out.push(Shape::rect_filled(r(16.0, PLUG, 1.2), 0.0, Color32::from_white_alpha(25)));
}

// ---------------------------------------------------------------- vue

#[derive(Clone, Copy)]
pub struct View {
    pub origin: Pos2,
    pub z: f32,
}

impl View {
    pub fn p(&self, v: Pos2) -> Pos2 {
        self.origin + v.to_vec2() * self.z
    }
    pub fn d(&self, x: f32) -> f32 {
        x * self.z
    }
    pub fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.p(r.min), self.p(r.max))
    }
    pub fn inv(&self, s: Pos2) -> Pos2 {
        ((s - self.origin) / self.z).to_pos2()
    }
    pub fn font(&self, px: f32) -> FontId {
        FontId::proportional((px * self.z).round().max(4.0))
    }
    pub fn mono(&self, px: f32) -> FontId {
        FontId::monospace((px * self.z).round().max(4.0))
    }
}

// ---------------------------------------------------------------- état d'affichage

pub enum Action {
    PickIr,
    DefaultIr,
    PickNam,
    InputChannel(u16),
    OpenAudio,
}

enum Menu {
    Cable(Link),
    Background,
}

struct Pending {
    fixed: Port,
    rope: Rope,
}

pub struct BoardUi {
    ropes: HashMap<Link, Rope>,
    pending: Option<Pending>,
    pan: Vec2,
    zoom: f32,
    fit: bool,
    wood: Option<TextureHandle>,
    menu: Option<Menu>,
}

impl Default for BoardUi {
    fn default() -> Self {
        Self { ropes: HashMap::new(), pending: None, pan: Vec2::ZERO, zoom: 1.0, fit: true, wood: None, menu: None }
    }
}

impl BoardUi {
    pub fn fit_next_frame(&mut self) {
        self.fit = true;
    }
}

/// Ce dont le pédalier a besoin du reste de l'application.
pub struct Ctx<'a> {
    pub board: &'a mut Board,
    pub params: &'a mut Params,
    pub meters: (f32, f32),
    pub pitch: Option<Pitch>,
    pub a4: &'a mut f32,
    pub input_channel: u16,
    pub inputs: u16,
    pub ir_name: &'a str,
    pub nam_name: &'a str,
    pub actions: Vec<Action>,
}

// ---------------------------------------------------------------- affichage

/// Dessine le pédalier et gère les interactions. Renvoie vrai s'il faut
/// redessiner bientôt (câbles en mouvement).
pub fn show(ui: &mut Ui, st: &mut BoardUi, cx: &mut Ctx) -> bool {
    let rect = ui.available_rect_before_wrap();
    let bg = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    if st.fit {
        let b = cx.board.bounds().expand(40.0);
        st.zoom = (rect.width() / b.width()).min(rect.height() / b.height()).clamp(0.35, 1.4);
        st.pan = rect.center() - rect.min - b.center().to_vec2() * st.zoom;
        st.fit = false;
    }
    if bg.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let f = pinch * (scroll * 0.0015).exp();
        if (f - 1.0).abs() > 1e-4 {
            if let Some(m) = bg.hover_pos() {
                let nz = (st.zoom * f).clamp(0.3, 2.5);
                let origin = rect.min + st.pan;
                st.pan = (m - rect.min) - (m - origin) * (nz / st.zoom);
                st.zoom = nz;
            }
        }
    }
    if bg.dragged() {
        st.pan += bg.drag_delta();
    }
    if bg.double_clicked() {
        st.fit = true;
    }
    // Boutons de zoom dans le coin bas-droit de la planche.
    let zoom_ui = zoom_buttons(ui, rect, st.zoom);
    if let Some(f) = zoom_ui {
        if f == 0.0 {
            st.fit = true;
        } else {
            let nz = (st.zoom * f).clamp(0.3, 2.5);
            let m = rect.center();
            let origin = rect.min + st.pan;
            st.pan = (m - rect.min) - (m - origin) * (nz / st.zoom);
            st.zoom = nz;
        }
    }
    let view = View { origin: rect.min + st.pan, z: st.zoom };

    paint_wood(ui, &painter, st, rect, &view);
    let rope_slot = painter.add(Shape::Noop);

    let (path, complete) = cx.board.path();
    let mut remove = None;
    let mut animate = false;

    // Appareils.
    for i in 0..cx.board.devices.len() {
        let Placed { kind, pos } = cx.board.devices[i];
        let r = view.rect(Rect::from_min_size(pos.into(), size(kind)));
        let body = ui.interact(r, Id::unique(("dev", kind)), Sense::click_and_drag());
        if body.dragged() {
            let d = body.drag_delta() / view.z;
            cx.board.devices[i].pos = [pos[0] + d.x, pos[1] + d.y];
            animate = true;
        }
        let r = view.rect(Rect::from_min_size(cx.board.devices[i].pos.into(), size(kind)));
        let live = path.contains(&kind);
        match kind {
            Kind::Fx(Node::Amp) => amp(ui, &painter, &view, r, cx),
            Kind::Fx(Node::Cab) => cab(ui, &painter, &view, r, cx),
            Kind::Tuner => tuner(ui, &painter, &view, r, cx),
            _ => pedal(ui, &painter, &view, r, kind, cx),
        }
        if !live {
            painter.rect_filled(r, CornerRadius::same(view.d(8.0) as u8), Color32::from_black_alpha(90));
            painter.text(
                r.center_bottom() + vec2(0.0, view.d(12.0)),
                Align2::CENTER_CENTER,
                "non branché",
                view.font(11.0),
                Color32::from_rgb(255, 210, 150),
            );
        }
        let body = if live {
            body
        } else {
            body.on_hover_text("Non branché : le son ne passe pas par cet appareil. Relie ses prises avec des câbles.")
        };
        body.context_menu(|ui| {
            device_menu(ui, kind, cx);
            ui.separator();
            if ui.button("Retirer du pédalier").clicked() {
                remove = Some(kind);
                ui.close();
            }
        });
    }

    // Entrée guitare et sortie.
    io_block(ui, &painter, &view, cx, true, &mut animate);
    io_block(ui, &painter, &view, cx, false, &mut animate);

    // Prises : glisser pour brancher ou débrancher.
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for port in cx.board.ports() {
        let Some(j) = cx.board.jack(port) else { continue };
        let hit = Rect::from_center_size(view.p(j + vec2(side(port) * 10.0, 0.0)), Vec2::splat(view.d(26.0)));
        let resp = ui.interact(hit, Id::unique(("jack", port)), Sense::drag());
        let resp = resp.on_hover_text(match port {
            Port::Out(_) => "Sortie : glisse un câble vers une entrée",
            Port::In(_) => "Entrée : glisse un câble vers une sortie",
        });
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if resp.drag_started() && st.pending.is_none() {
            let existing = cx.board.links.iter().position(|l| match port {
                Port::Out(s) => l.from == s,
                Port::In(d) => l.to == d,
            });
            st.pending = Some(match existing {
                Some(i) => {
                    let l = cx.board.links.remove(i);
                    let rope = st.ropes.remove(&l);
                    let fixed = match port {
                        Port::Out(_) => Port::In(l.to),
                        Port::In(_) => Port::Out(l.from),
                    };
                    let j = cx.board.jack(fixed).unwrap_or(j);
                    Pending { fixed, rope: rope.unwrap_or_else(|| Rope::new(j, j)) }
                }
                None => Pending { fixed: port, rope: Rope::new(j, j) },
            });
        }
    }

    // Câble en cours de branchement.
    let mut top = vec![];
    let mut target = None;
    if let Some(pend) = &mut st.pending {
        animate = true;
        let fj = cx.board.jack(pend.fixed).unwrap_or_default();
        let tail = fj + vec2(side(pend.fixed) * PLUG, 0.0);
        let dir = Some(vec2(side(pend.fixed), 0.0));
        let mouse = pointer.map_or(tail, |m| view.inv(m));
        target = nearest_port(cx.board, &view, pointer, pend.fixed);
        let dt = ui.input(|i| i.stable_dt).min(1.0 / 30.0);
        match pend.fixed {
            Port::Out(_) => pend.rope.step(tail, dir, mouse, None, dt),
            Port::In(_) => pend.rope.step(mouse, None, tail, dir, dt),
        };
        let color = match pend.fixed {
            Port::Out(s) => cable_color(s),
            Port::In(_) => Color32::from_rgb(32, 34, 38),
        };
        let pts = pend.rope.p.iter().map(|p| view.p(*p)).collect();
        cable_shapes(&mut top, pts, color, view.z, false);
        plug_shapes(&mut top, &view, fj, side(pend.fixed), color);
        if let Some(t) = target.and_then(|t| cx.board.jack(t)) {
            top.push(Shape::circle_stroke(view.p(t), view.d(11.0), Stroke::new(2.0, Color32::from_rgb(120, 230, 140))));
        }
    }
    if st.pending.is_some() && ui.input(|i| i.pointer.any_released()) {
        if let Some(pend) = st.pending.take() {
            let link = match (pend.fixed, target) {
                (Port::Out(from), Some(Port::In(to))) => Some(Link { from, to }),
                (Port::In(to), Some(Port::Out(from))) => Some(Link { from, to }),
                _ => None,
            };
            if let Some(l) = link {
                cx.board.links.retain(|o| o.from != l.from && o.to != l.to);
                cx.board.links.push(l);
                st.ropes.insert(l, pend.rope);
            }
        }
    }

    // Simulation et dessin des câbles posés.
    let dt = ui.input(|i| i.stable_dt).min(1.0 / 30.0);
    st.ropes.retain(|l, _| cx.board.links.contains(l));
    let mut under = vec![];
    let mut plugs = vec![];
    for l in cx.board.links.clone() {
        let (Some(a), Some(b)) = (cx.board.jack(Port::Out(l.from)), cx.board.jack(Port::In(l.to))) else {
            continue;
        };
        let (ta, tb) = (a + vec2(PLUG, 0.0), b - vec2(PLUG, 0.0));
        let rope = st.ropes.entry(l).or_insert_with(|| Rope::new(ta, tb));
        let mut moved = 0.0;
        for _ in 0..2 {
            moved += rope.step(ta, Some(vec2(1.0, 0.0)), tb, Some(vec2(-1.0, 0.0)), dt * 0.5);
        }
        if moved > 0.05 {
            animate = true;
        }
        let color = cable_color(l.from);
        let pts = rope.p.iter().map(|p| view.p(*p)).collect();
        cable_shapes(&mut under, pts, color, view.z, l.from == Src::Guitar);
        plug_shapes(&mut plugs, &view, a, 1.0, color);
        plug_shapes(&mut plugs, &view, b, -1.0, color);
    }
    painter.set(rope_slot, Shape::Vec(under));
    painter.extend(plugs);
    painter.extend(top);

    // Appareil déposé depuis un panneau.
    if let Some(kind) = bg.dnd_release_payload::<Kind>() {
        let at = pointer.map(|m| view.inv(m) - size(*kind) / 2.0);
        cx.board.insert(*kind, at.map(|p| [p.x, p.y]));
    }
    if let Some(kind) = bg.dnd_hover_payload::<Kind>() {
        if let Some(m) = pointer {
            let r = Rect::from_center_size(m, size(*kind) * view.z);
            painter.rect_stroke(r, CornerRadius::same(8), Stroke::new(2.0, Color32::from_white_alpha(120)), StrokeKind::Outside);
        }
    }

    // Menus du clic droit sur un câble ou la planche.
    if bg.secondary_clicked() {
        st.menu = Some(match pointer.and_then(|m| cable_under(st, cx.board, &view, m)) {
            Some(l) => Menu::Cable(l),
            None => Menu::Background,
        });
    }
    let mut unplug = None;
    let mut fit = false;
    let mut reset = false;
    bg.context_menu(|ui| match st.menu {
        Some(Menu::Cable(l)) => {
            if l.from == Src::Guitar {
                input_menu(ui, cx);
                ui.separator();
            }
            if ui.button("Débrancher ce câble").clicked() {
                unplug = Some(l);
                ui.close();
            }
        }
        _ => {
            if ui.button("Ajuster la vue").clicked() {
                fit = true;
                ui.close();
            }
            if ui.button("Pédalier par défaut").clicked() {
                reset = true;
                ui.close();
            }
        }
    });
    if let Some(l) = unplug {
        cx.board.links.retain(|o| *o != l);
    }
    if let Some(k) = remove {
        cx.board.remove(k);
        if k == Kind::Tuner {
            cx.params.tuner = false;
        }
    }
    if reset {
        *cx.board = Board::default();
        fit = true;
    }
    st.fit |= fit;

    // Bandeau d'état.
    let msg = if !complete {
        Some(("Branche la chaîne jusqu'à la SORTIE pour entendre le son", Color32::from_rgb(240, 150, 70)))
    } else if cx.params.tuner {
        Some(("Accordage : la sortie est coupée", Color32::from_rgb(120, 200, 255)))
    } else {
        None
    };
    if let Some((text, color)) = msg {
        let g = painter.layout_no_wrap(text.into(), FontId::proportional(14.0), color);
        let r = Rect::from_center_size(rect.center_top() + vec2(0.0, 24.0), g.size() + vec2(28.0, 14.0));
        painter.rect_filled(r, CornerRadius::same(14), Color32::from_black_alpha(190));
        painter.galley(r.center() - g.size() / 2.0, g, color);
    }
    painter.text(
        rect.left_bottom() + vec2(10.0, -8.0),
        Align2::LEFT_BOTTOM,
        "Molette ou pincement : zoom · glisser la planche : déplacer · double-clic : tout voir · clic droit : menus",
        FontId::proportional(11.0),
        Color32::from_white_alpha(110),
    );
    paint_zoom_buttons(&painter, ui, rect, st.zoom);
    animate
}

/// Rectangles des boutons « − », pourcentage, « + », « ajuster ».
fn zoom_rects(rect: Rect) -> [Rect; 4] {
    let h = 26.0;
    let y = rect.bottom() - 10.0 - h;
    let mut x = rect.right() - 10.0;
    let mut out = [Rect::NOTHING; 4];
    for (i, w) in [(3, 44.0), (2, 28.0), (1, 52.0), (0, 28.0)] {
        x -= w;
        out[i] = Rect::from_min_size(pos2(x, y), vec2(w, h));
        x -= 3.0;
    }
    out
}

/// Gère les clics sur les boutons de zoom. Renvoie un facteur de zoom,
/// ou 0 pour « ajuster la vue ».
fn zoom_buttons(ui: &Ui, rect: Rect, zoom: f32) -> Option<f32> {
    let r = zoom_rects(rect);
    let minus = ui.interact(r[0], Id::unique("zoom-"), Sense::click()).on_hover_text("Dézoomer");
    let pct = ui.interact(r[1], Id::unique("zoom%"), Sense::click()).on_hover_text("Revenir à 100 %");
    let plus = ui.interact(r[2], Id::unique("zoom+"), Sense::click()).on_hover_text("Zoomer");
    let fit = ui.interact(r[3], Id::unique("zoomfit"), Sense::click()).on_hover_text("Ajuster la vue à tout le pédalier");
    if minus.clicked() {
        Some(1.0 / 1.2)
    } else if plus.clicked() {
        Some(1.2)
    } else if pct.clicked() {
        Some(1.0 / zoom)
    } else if fit.clicked() {
        Some(0.0)
    } else {
        None
    }
}

fn paint_zoom_buttons(p: &Painter, ui: &Ui, rect: Rect, zoom: f32) {
    let r = zoom_rects(rect);
    let hover = ui.input(|i| i.pointer.hover_pos());
    let labels = ["−".to_string(), format!("{:.0} %", zoom * 100.0), "+".to_string(), "Tout".to_string()];
    for (b, t) in r.iter().zip(labels) {
        let hot = hover.is_some_and(|h| b.contains(h));
        let fill = if hot { Color32::from_black_alpha(220) } else { Color32::from_black_alpha(170) };
        p.rect_filled(*b, CornerRadius::same(6), fill);
        p.rect_stroke(*b, CornerRadius::same(6), Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
        let size = if t.chars().count() > 1 { 12.0 } else { 16.0 };
        p.text(b.center(), Align2::CENTER_CENTER, t, FontId::proportional(size), Color32::from_gray(225));
    }
}

fn nearest_port(board: &Board, view: &View, pointer: Option<Pos2>, fixed: Port) -> Option<Port> {
    let m = pointer?;
    board
        .ports()
        .into_iter()
        .filter(|p| match (fixed, *p) {
            (Port::Out(s), Port::In(d)) | (Port::In(d), Port::Out(s)) => !matches!((s, d), (Src::Dev(a), Dst::Dev(b)) if a == b),
            _ => false,
        })
        .filter_map(|p| Some((p, view.p(board.jack(p)? + vec2(side(p) * 10.0, 0.0)).distance(m))))
        .filter(|(_, d)| *d < view.d(28.0).max(14.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)
}

fn cable_under(st: &BoardUi, board: &Board, view: &View, m: Pos2) -> Option<Link> {
    let mut best = None;
    for l in &board.links {
        let Some(rope) = st.ropes.get(l) else { continue };
        for w in rope.p.windows(2) {
            let (a, b) = (view.p(w[0]), view.p(w[1]));
            let ab = b - a;
            let t = ((m - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            let d = (a + ab * t).distance(m);
            if d < 9.0 && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((*l, d));
            }
        }
    }
    best.map(|(l, _)| l)
}

fn input_menu(ui: &mut Ui, cx: &mut Ctx) {
    ui.label(RichText::new("Prise de la guitare").strong());
    for c in 0..cx.inputs.max(1) {
        if ui.selectable_label(cx.input_channel == c, format!("Entrée {}", c + 1)).clicked() {
            cx.actions.push(Action::InputChannel(c));
            ui.close();
        }
    }
    ui.add(egui::Slider::new(&mut cx.params.input_db, -24.0..=24.0).text("Niveau (dB)"));
    if ui.button("Réglages audio…").clicked() {
        cx.actions.push(Action::OpenAudio);
        ui.close();
    }
}

fn device_menu(ui: &mut Ui, kind: Kind, cx: &mut Ctx) {
    let l = look(kind);
    ui.label(RichText::new(format!("{} · {}", l.name, l.label)).strong());
    match kind {
        Kind::Tuner => {
            ui.add(egui::DragValue::new(cx.a4).range(430.0..=450.0).speed(0.1).prefix("La = ").suffix(" Hz"));
        }
        Kind::Fx(Node::Amp) => {
            for m in AMPS {
                let a = amp_look(m);
                if ui.selectable_label(current_amp(cx.params) == m, a.name).clicked() {
                    select_amp(cx.params, m);
                }
            }
            if cx.params.amp.source == AmpSource::Nam && ui.button("Charger une capture .nam…").clicked() {
                cx.actions.push(Action::PickNam);
                ui.close();
            }
        }
        Kind::Fx(Node::Cab) => {
            if ui.button("Charger une IR .wav…").clicked() {
                cx.actions.push(Action::PickIr);
                ui.close();
            }
            if ui.button("Baffle intégré").clicked() {
                cx.actions.push(Action::DefaultIr);
                ui.close();
            }
        }
        _ => {}
    }
}

pub fn select_amp(p: &mut Params, m: AmpModel) {
    match m {
        AmpModel::Builtin(c) => {
            p.amp.source = AmpSource::Builtin;
            p.amp.channel = c;
        }
        AmpModel::Nam => p.amp.source = AmpSource::Nam,
    }
}

// ---------------------------------------------------------------- bois

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Bruit lissé qui se répète tous les `px` × `py` carreaux.
fn noise(x: f32, y: f32, px: i32, py: i32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let h = |i: i32, j: i32| hash(i.rem_euclid(px), j.rem_euclid(py));
    let a = h(xi, yi) + (h(xi + 1, yi) - h(xi, yi)) * s(fx);
    let b = h(xi, yi + 1) + (h(xi + 1, yi + 1) - h(xi, yi + 1)) * s(fx);
    a + (b - a) * s(fy)
}

pub fn wood_image() -> ColorImage {
    const N: usize = 512;
    const PLANK: usize = 64;
    let tones = [[148.0, 96.0, 56.0], [132.0, 84.0, 48.0], [158.0, 106.0, 62.0], [124.0, 78.0, 44.0]];
    let mut px = Vec::with_capacity(N * N);
    for y in 0..N {
        let plank = y / PLANK;
        let joint = (hash(plank as i32, 7) * N as f32) as usize;
        let tone = tones[(plank * 3 + 1) % tones.len()];
        for x in 0..N {
            let (fx, fy) = (x as f32 / N as f32, y as f32 / N as f32);
            let warp = noise(fx * 4.0, fy * 16.0 + plank as f32 * 3.0, 4, 16) * 2.0
                + noise(fx * 8.0, fy * 32.0, 8, 32) * 0.7;
            let rings = 0.5 + 0.5 * (fy * 220.0 + warp * 6.0 + plank as f32).sin();
            let streak = noise(fx * 64.0, fy * 256.0, 64, 256);
            let mut k = 0.8 + 0.16 * rings + 0.1 * (streak - 0.5);
            let in_plank = y % PLANK;
            if in_plank < 2 {
                k *= 0.45;
            } else if in_plank < 4 {
                k *= 0.85;
            }
            if (x + N - joint) % N < 2 {
                k *= 0.5;
            }
            let c = |i: usize| (tone[i] * k * 0.9).clamp(0.0, 255.0) as u8;
            px.push(Color32::from_rgb(c(0), c(1), c(2)));
        }
    }
    ColorImage::new([N, N], px)
}

fn paint_wood(ui: &Ui, painter: &Painter, st: &mut BoardUi, rect: Rect, view: &View) {
    let tex = st
        .wood
        .get_or_insert_with(|| ui.ctx().load_texture("planche", wood_image(), TextureOptions::LINEAR_REPEAT));
    let tile = 420.0;
    let (a, b) = (view.inv(rect.min), view.inv(rect.max));
    let uv = Rect::from_min_max((a.to_vec2() / tile).to_pos2(), (b.to_vec2() / tile).to_pos2());
    painter.image(tex.id(), rect, uv, Color32::WHITE);
    // Vignettage léger sur les bords.
    for i in 0..10 {
        let w = 6.0 * i as f32;
        painter.rect_stroke(rect.shrink(w), 0.0, Stroke::new(6.0, Color32::from_black_alpha(22 - 2 * i as u8)), StrokeKind::Inside);
    }
}

// ---------------------------------------------------------------- dessin des pièces

const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;

fn shade(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| (v as f32 * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn enclosure(p: &Painter, view: &View, r: Rect, color: Color32, round: f32) {
    let cr = CornerRadius::same(view.d(round) as u8);
    p.rect_filled(r.translate(vec2(4.0, 7.0) * view.z), cr, Color32::from_black_alpha(110));
    p.rect_filled(r, cr, shade(color, 0.62));
    let inner = r.shrink(view.d(2.0));
    p.rect_filled(inner, cr, color);
    let mut top = inner;
    top.max.y = inner.min.y + inner.height() * 0.45;
    p.rect_filled(top, cr, Color32::from_white_alpha(14));
    let mut bot = inner;
    bot.min.y = inner.max.y - view.d(10.0);
    p.rect_filled(bot, cr, Color32::from_black_alpha(30));
}

fn screw(p: &Painter, view: &View, c: Pos2) {
    p.circle_filled(c, view.d(3.4), Color32::from_gray(110));
    p.circle_filled(c, view.d(2.8), Color32::from_gray(170));
    let d = vec2(1.0, -0.6).normalized() * view.d(2.4);
    p.line_segment([c - d, c + d], Stroke::new(view.d(0.9), Color32::from_gray(80)));
}

fn socket(p: &Painter, view: &View, c: Pos2) {
    p.circle_filled(c, view.d(7.5), Color32::from_gray(40));
    p.circle_filled(c, view.d(6.0), Color32::from_gray(150));
    p.circle_filled(c, view.d(3.2), Color32::from_gray(15));
}

pub fn paint_knob(p: &Painter, c: Pos2, r: f32, t: f32, style: KnobStyle, ink: Color32) {
    let a = START + SWEEP * t.clamp(0.0, 1.0);
    let dir = vec2(a.cos(), a.sin());
    // Graduations imprimées autour.
    for i in 0..11 {
        let b = START + SWEEP * i as f32 / 10.0;
        let u = vec2(b.cos(), b.sin());
        p.line_segment([c + u * (r * 1.18), c + u * (r * 1.34)], Stroke::new((r * 0.07).max(0.6), ink.gamma_multiply(0.7)));
    }
    p.circle_filled(c + vec2(r * 0.12, r * 0.22), r * 1.02, Color32::from_black_alpha(90));
    match style {
        KnobStyle::Knurled => {
            p.circle_filled(c, r, Color32::from_gray(18));
            for i in 0..28 {
                let b = i as f32 / 28.0 * 2.0 * PI;
                let u = vec2(b.cos(), b.sin());
                p.line_segment([c + u * (r * 0.8), c + u * (r * 0.98)], Stroke::new((r * 0.06).max(0.5), Color32::from_gray(58)));
            }
            p.circle_filled(c, r * 0.74, Color32::from_gray(34));
            p.circle_filled(c - vec2(r, r) * 0.22, r * 0.36, Color32::from_white_alpha(14));
            p.line_segment([c + dir * (r * 0.18), c + dir * (r * 0.95)], Stroke::new((r * 0.13).max(1.0), Color32::from_gray(240)));
        }
        KnobStyle::Cream => {
            p.circle_filled(c, r, Color32::from_gray(196));
            p.circle_stroke(c, r * 0.9, Stroke::new(r * 0.05, Color32::from_gray(150)));
            p.circle_filled(c, r * 0.7, Color32::from_rgb(236, 226, 198));
            p.circle_filled(c - vec2(r, r) * 0.2, r * 0.3, Color32::from_white_alpha(50));
            p.line_segment([c + dir * (r * 0.2), c + dir * (r * 0.68)], Stroke::new((r * 0.12).max(1.0), Color32::from_gray(30)));
            p.line_segment([c + dir * (r * 0.72), c + dir * (r * 0.98)], Stroke::new((r * 0.1).max(1.0), Color32::from_gray(40)));
        }
        KnobStyle::Chicken => {
            p.circle_filled(c, r * 0.95, Color32::from_gray(26));
            p.circle_stroke(c, r * 0.95, Stroke::new(r * 0.05, Color32::from_gray(70)));
            let n = vec2(-dir.y, dir.x);
            let pts = vec![
                c + dir * (r * 1.12),
                c + dir * (r * 0.2) + n * (r * 0.36),
                c - dir * (r * 0.72) + n * (r * 0.22),
                c - dir * (r * 0.72) - n * (r * 0.22),
                c + dir * (r * 0.2) - n * (r * 0.36),
            ];
            p.add(Shape::convex_polygon(pts, Color32::from_gray(14), Stroke::new(r * 0.04, Color32::from_gray(60))));
            p.line_segment([c, c + dir * (r * 1.02)], Stroke::new((r * 0.1).max(0.8), Color32::from_gray(236)));
        }
    }
}

/// Bouton interactif placé sur un appareil.
#[allow(clippy::too_many_arguments)]
fn knob_at(ui: &Ui, p: &Painter, view: &View, id: Id, c: Pos2, r: f32, k: crate::catalog::Knob, style: KnobStyle, ink: Color32) {
    let (lo, hi) = (*k.range.start(), *k.range.end());
    let rs = view.d(r);
    let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(rs * 2.6)), id, Sense::click_and_drag());
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        *k.value = (*k.value - resp.drag_delta().y / 160.0 * (hi - lo) * fine).clamp(lo, hi);
    }
    if resp.double_clicked() {
        *k.value = k.default;
    }
    let t = (*k.value - lo) / (hi - lo);
    paint_knob(p, c, rs, t, style, ink);
    p.text(c + vec2(0.0, rs * 1.55 + view.d(5.0)), Align2::CENTER_CENTER, k.label, view.font(if r <= 12.0 { 8.5 } else { 9.5 }), ink);
    if resp.hovered() || resp.dragged() {
        p.circle_stroke(c, rs * 1.08, Stroke::new(1.5, Color32::from_white_alpha(90)));
    }
    let value = (k.fmt)(*k.value);
    if resp.dragged() {
        let g = p.layout_no_wrap(value.clone(), FontId::proportional(12.0), Color32::WHITE);
        let at = c - vec2(0.0, rs * 1.6 + 10.0);
        p.rect_filled(Rect::from_center_size(at, g.size() + vec2(10.0, 4.0)), CornerRadius::same(4), Color32::from_black_alpha(200));
        p.galley(at - g.size() / 2.0, g, Color32::WHITE);
    }
    resp.on_hover_ui(|ui| {
        ui.set_max_width(260.0);
        ui.label(RichText::new(format!("{} : {}", k.label, value)).strong());
        ui.label(k.desc);
        ui.label(RichText::new("Glisser · Maj : réglage fin · double-clic : valeur d'usine").small().color(DIM));
    });
}

/// Interrupteur au pied ; renvoie la réponse pour les infobulles.
fn footswitch(ui: &Ui, p: &Painter, view: &View, id: Id, c: Pos2, on: &mut bool) -> Response {
    let r = view.d(15.0);
    let resp = ui.interact(Rect::from_center_size(c, Vec2::splat(r * 2.4)), id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let hex: Vec<Pos2> = (0..6).map(|i| c + vec2((i as f32 * PI / 3.0).cos(), (i as f32 * PI / 3.0).sin()) * r * 1.18).collect();
    p.add(Shape::convex_polygon(hex, Color32::from_gray(128), Stroke::new(view.d(1.0), Color32::from_gray(70))));
    p.circle_filled(c + vec2(0.0, view.d(2.0)), r * 0.86, Color32::from_black_alpha(80));
    p.circle_filled(c, r * 0.82, Color32::from_gray(if resp.is_pointer_button_down_on() { 160 } else { 196 }));
    p.circle_stroke(c, r * 0.82, Stroke::new(view.d(1.2), Color32::from_gray(110)));
    p.circle_filled(c - vec2(r, r) * 0.2, r * 0.32, Color32::from_white_alpha(70));
    resp.on_hover_text(if *on { "Appuyer pour éteindre" } else { "Appuyer pour allumer" })
}

fn led(p: &Painter, view: &View, c: Pos2, on: bool, color: Color32) {
    if on {
        p.circle_filled(c, view.d(9.0), color.gamma_multiply(0.18));
        p.circle_filled(c, view.d(5.0), color);
        p.circle_filled(c - vec2(1.2, 1.2) * view.z, view.d(1.6), Color32::from_white_alpha(170));
    } else {
        p.circle_filled(c, view.d(5.0), shade(color, 0.28));
    }
    p.circle_stroke(c, view.d(5.5), Stroke::new(view.d(1.0), Color32::from_gray(60)));
}

fn pedal(ui: &Ui, p: &Painter, view: &View, r: Rect, kind: Kind, cx: &mut Ctx) {
    let l = look(kind);
    enclosure(p, view, r, l.color, 9.0);
    let w = r.width() / view.z;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * view.z;
    for (x, y) in [(8.0, 8.0), (w - 8.0, 8.0), (8.0, 192.0), (w - 8.0, 192.0)] {
        screw(p, view, at(x, y));
    }
    socket(p, view, at(0.0, JACK_Y));
    socket(p, view, at(w, JACK_Y));

    let knobs = knobs(kind, cx.params);
    let n = knobs.len();
    let spots: Vec<(f32, f32, f32)> = match n {
        4 => vec![(w * 0.3, 30.0, 12.0), (w * 0.7, 30.0, 12.0), (w * 0.3, 74.0, 12.0), (w * 0.7, 74.0, 12.0)],
        3 => vec![(w * 0.18, 36.0, 12.0), (w * 0.5, 36.0, 12.0), (w * 0.82, 36.0, 12.0)],
        _ => (0..n).map(|i| ((i as f32 + 0.5) / n as f32 * w, 38.0, 15.0)).collect(),
    };
    for (i, (k, (x, y, rad))) in knobs.into_iter().zip(spots).enumerate() {
        knob_at(ui, p, view, Id::unique(("knob", kind, i)), at(x, y), rad, k, l.knob, l.ink);
    }
    let name_y = if n == 4 { 114.0 } else { 98.0 };
    p.text(at(w / 2.0, name_y), Align2::CENTER_CENTER, l.name, view.font(17.0), l.ink);
    p.text(at(w / 2.0, name_y + 16.0), Align2::CENTER_CENTER, l.label, view.mono(8.5), l.ink.gamma_multiply(0.75));
    if let Some(on) = switch(kind, cx.params) {
        led(p, view, at(w / 2.0, 146.0), *on, Color32::from_rgb(255, 44, 32));
        footswitch(ui, p, view, Id::unique(("fs", kind)), at(w / 2.0, 174.0), on);
    }
}

fn tuner(ui: &Ui, p: &Painter, view: &View, r: Rect, cx: &mut Ctx) {
    let l = look(Kind::Tuner);
    enclosure(p, view, r, l.color, 9.0);
    let w = r.width() / view.z;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * view.z;
    for (x, y) in [(8.0, 8.0), (w - 8.0, 8.0), (8.0, 192.0), (w - 8.0, 192.0)] {
        screw(p, view, at(x, y));
    }
    socket(p, view, at(0.0, JACK_Y));
    socket(p, view, at(w, JACK_Y));

    let screen = Rect::from_min_max(at(14.0, 16.0), at(w - 14.0, 96.0));
    p.rect_filled(screen.expand(view.d(2.0)), CornerRadius::same(view.d(5.0) as u8), Color32::from_gray(10));
    p.rect_filled(screen, CornerRadius::same(view.d(4.0) as u8), Color32::from_rgb(10, 18, 16));
    let on = cx.params.tuner;
    let pitch = if on { cx.pitch } else { None };
    let green = Color32::from_rgb(90, 240, 140);
    let amber = Color32::from_rgb(255, 176, 60);
    match pitch {
        Some(x) => {
            let (sname, _) = STRINGS[x.string];
            let close = x.string_cents.abs() < 60.0;
            let (big, cents) = if close { (sname.trim_end_matches(char::is_numeric), x.string_cents) } else { (x.note, x.cents) };
            let ok = cents.abs() < 3.0;
            let col = if ok { green } else { amber };
            p.text(screen.center_top() + vec2(0.0, view.d(24.0)), Align2::CENTER_CENTER, big, view.font(30.0), col);
            let sub = if close {
                format!("corde {} ({})", 6 - x.string, sname)
            } else {
                format!("{}{} · {:.0} Hz", x.note, x.octave, x.hz)
            };
            p.text(screen.center_top() + vec2(0.0, view.d(48.0)), Align2::CENTER_CENTER, sub, view.font(9.5), Color32::from_gray(170));
            let y = screen.bottom() - view.d(14.0);
            let (x0, x1) = (screen.left() + view.d(10.0), screen.right() - view.d(10.0));
            for i in -5..=5 {
                let x = (x0 + x1) / 2.0 + i as f32 / 5.0 * (x1 - x0) / 2.0;
                let h = if i == 0 { 7.0 } else { 3.5 };
                p.line_segment([pos2(x, y - view.d(h)), pos2(x, y + view.d(h))], Stroke::new(view.d(1.0), Color32::from_gray(90)));
            }
            let nx = (x0 + x1) / 2.0 + cents.clamp(-50.0, 50.0) / 50.0 * (x1 - x0) / 2.0;
            p.circle_filled(pos2(nx, y), view.d(4.5), col);
            let text = if ok { "accordée" } else if cents < 0.0 { "trop bas" } else { "trop haut" };
            let r = p.text(pos2((x0 + x1) / 2.0, y - view.d(12.0)), Align2::CENTER_CENTER, text, view.font(8.5), col);
            if !ok {
                // Flèche : monter la corde si elle est trop basse, la descendre sinon.
                let s = view.d(7.0);
                let icon = if cents < 0.0 { crate::icons::Icon::Up } else { crate::icons::Icon::Down };
                let at = pos2(r.right() + view.d(3.0) + s / 2.0, r.center().y);
                crate::icons::paint(p, Rect::from_center_size(at, vec2(s, s)), icon, col);
            }
        }
        None => {
            let t = if on { "Joue une corde" } else { "Appuie pour accorder" };
            p.text(screen.center(), Align2::CENTER_CENTER, t, view.font(11.0), Color32::from_gray(120));
            p.text(screen.center() + vec2(0.0, view.d(16.0)), Align2::CENTER_CENTER, "E A D G B E", view.mono(9.0), Color32::from_gray(80));
        }
    }
    p.text(at(w / 2.0, 114.0), Align2::CENTER_CENTER, l.name, view.font(16.0), l.ink);
    p.text(at(w / 2.0, 130.0), Align2::CENTER_CENTER, format!("La {:.0} Hz", cx.a4), view.mono(8.5), l.ink.gamma_multiply(0.7));
    led(p, view, at(w / 2.0, 148.0), on, Color32::from_rgb(70, 170, 255));
    footswitch(ui, p, view, Id::unique(("fs", Kind::Tuner)), at(w / 2.0, 176.0), &mut cx.params.tuner);
}

fn grille(p: &Painter, view: &View, r: Rect, color: Color32) {
    p.rect_filled(r, CornerRadius::same(view.d(3.0) as u8), color);
    let step = view.d(5.0).max(2.5);
    let mut x = r.left() - r.height();
    let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
    while x < r.right() {
        clip.line_segment([pos2(x, r.bottom()), pos2(x + r.height(), r.top())], Stroke::new(view.d(1.0), Color32::from_white_alpha(10)));
        clip.line_segment([pos2(x, r.top()), pos2(x + r.height(), r.bottom())], Stroke::new(view.d(1.0), Color32::from_black_alpha(40)));
        x += step;
    }
}

fn amp(ui: &Ui, p: &Painter, view: &View, r: Rect, cx: &mut Ctx) {
    let model = current_amp(cx.params);
    let a = amp_look(model);
    let tolex = Color32::from_rgb(28, 26, 24);
    enclosure(p, view, r, tolex, 10.0);
    let at = |x: f32, y: f32| r.min + vec2(x, y) * view.z;
    let w = r.width() / view.z;
    // Poignée.
    p.rect_filled(Rect::from_min_max(at(w / 2.0 - 50.0, -9.0), at(w / 2.0 + 50.0, 2.0)), CornerRadius::same(view.d(5.0) as u8), Color32::from_gray(20));
    // Coins métalliques.
    for (x, y) in [(0.0, 0.0), (w - 14.0, 0.0), (0.0, 170.0), (w - 14.0, 170.0)] {
        p.rect_filled(Rect::from_min_size(at(x, y), vec2(14.0, 14.0) * view.z), CornerRadius::same(view.d(4.0) as u8), Color32::from_gray(150));
    }
    let gr = Rect::from_min_max(at(16.0, 14.0), at(w - 16.0, 92.0));
    grille(p, view, gr, a.grille);
    p.rect_stroke(gr, CornerRadius::same(view.d(3.0) as u8), Stroke::new(view.d(1.5), Color32::from_rgb(190, 176, 140)), StrokeKind::Outside);
    p.text(gr.center() - vec2(0.0, view.d(8.0)), Align2::CENTER_CENTER, a.name, view.font(26.0), Color32::from_rgb(244, 234, 206));
    p.text(gr.center() + vec2(0.0, view.d(18.0)), Align2::CENTER_CENTER, a.style.to_uppercase(), view.mono(8.5), Color32::from_rgb(210, 200, 170));

    let panel = Rect::from_min_max(at(16.0, 100.0), at(w - 16.0, 170.0));
    p.rect_filled(panel, CornerRadius::same(view.d(3.0) as u8), a.panel);
    p.rect_filled(Rect::from_min_max(panel.min, pos2(panel.max.x, panel.min.y + view.d(4.0))), 0.0, Color32::from_white_alpha(30));
    socket(p, view, at(0.0, JACK_Y));
    socket(p, view, at(w, JACK_Y));

    let knobs = knobs(Kind::Fx(Node::Amp), cx.params);
    let n = knobs.len();
    let (x0, x1) = (44.0, w - 64.0);
    for (i, k) in knobs.into_iter().enumerate() {
        let x = if n <= 2 { if i == 0 { x0 + 10.0 } else { x1 - 10.0 } } else { x0 + (x1 - x0) * i as f32 / (n - 1) as f32 };
        knob_at(ui, p, view, Id::unique(("knob", Kind::Fx(Node::Amp), model_id(model), i)), at(x, 126.0), 11.0, k, KnobStyle::Chicken, a.ink);
    }
    if model == AmpModel::Nam {
        let name = if cx.nam_name.is_empty() { "clic droit : charger une capture" } else { cx.nam_name };
        p.text(at(w / 2.0 - 10.0, 128.0), Align2::CENTER_CENTER, name, view.font(10.5), a.ink);
    }
    // Voyant de mise sous tension.
    led(p, view, at(w - 34.0, 126.0), true, Color32::from_rgb(255, 60, 40));
    p.text(at(w - 34.0, 144.0), Align2::CENTER_CENTER, "ON", view.mono(8.0), a.ink);
}

fn model_id(m: AmpModel) -> u8 {
    match m {
        AmpModel::Builtin(Channel::Clean) => 0,
        AmpModel::Builtin(Channel::Crunch) => 1,
        AmpModel::Builtin(Channel::Lead) => 2,
        AmpModel::Nam => 3,
    }
}

fn cab(ui: &Ui, p: &Painter, view: &View, r: Rect, cx: &mut Ctx) {
    let l = look(Kind::Fx(Node::Cab));
    enclosure(p, view, r, Color32::from_rgb(28, 26, 24), 10.0);
    let at = |x: f32, y: f32| r.min + vec2(x, y) * view.z;
    let w = r.width() / view.z;
    let on = cx.params.cab.on;
    let gr = Rect::from_min_max(at(12.0, 12.0), at(w - 12.0, 156.0));
    grille(p, view, gr, Color32::from_rgb(52, 48, 40));
    for cy in [48.0, 116.0] {
        let c = at(w / 2.0, cy);
        p.circle_filled(c, view.d(31.0), Color32::from_black_alpha(if on { 50 } else { 25 }));
        p.circle_stroke(c, view.d(31.0), Stroke::new(view.d(1.0), Color32::from_white_alpha(12)));
        p.circle_filled(c, view.d(9.0), Color32::from_black_alpha(40));
    }
    p.rect_stroke(gr, CornerRadius::same(view.d(3.0) as u8), Stroke::new(view.d(1.2), Color32::from_rgb(160, 150, 120)), StrokeKind::Outside);
    p.text(at(w / 2.0, 82.0), Align2::CENTER_CENTER, if cx.ir_name.is_empty() { "2×12" } else { "IR" }, view.font(15.0), Color32::from_rgb(236, 226, 196));
    socket(p, view, at(0.0, JACK_Y));
    socket(p, view, at(w, JACK_Y));
    for (i, k) in knobs(Kind::Fx(Node::Cab), cx.params).into_iter().enumerate() {
        knob_at(ui, p, view, Id::unique(("knob", Kind::Fx(Node::Cab), i)), at(30.0, 176.0), 10.0, k, l.knob, l.ink);
    }
    let name = if cx.ir_name.is_empty() { "Baffle intégré" } else { cx.ir_name };
    let g = p.layout(name.into(), view.font(9.5), l.ink, view.d(96.0));
    p.galley(at(54.0, 168.0), g, l.ink);
    // Interrupteur à levier.
    let sw = Rect::from_center_size(at(w - 24.0, 178.0), vec2(16.0, 26.0) * view.z);
    let resp = ui.interact(sw, Id::unique("cab-switch"), Sense::click());
    if resp.clicked() {
        cx.params.cab.on = !on;
    }
    p.rect_filled(sw, CornerRadius::same(view.d(3.0) as u8), Color32::from_gray(30));
    let knob_y = if on { sw.top() + view.d(7.0) } else { sw.bottom() - view.d(7.0) };
    p.circle_filled(pos2(sw.center().x, knob_y), view.d(5.0), Color32::from_gray(200));
    resp.on_hover_text(if on { "Baffle allumé (cliquer pour l'éteindre)" } else { "Baffle éteint : le son de l'ampli passe brut" });
}

/// Boîtier d'entrée guitare (gauche) ou de sortie (droite).
fn io_block(ui: &Ui, p: &Painter, view: &View, cx: &mut Ctx, input: bool, animate: &mut bool) {
    let (pos, sz) = if input { (cx.board.input, INPUT_SIZE) } else { (cx.board.output, OUTPUT_SIZE) };
    let r = view.rect(Rect::from_min_size(pos.into(), sz));
    let body = ui.interact(r, Id::unique(("io", input)), Sense::click_and_drag());
    if body.dragged() {
        let d = body.drag_delta() / view.z;
        let p = if input { &mut cx.board.input } else { &mut cx.board.output };
        *p = [p[0] + d.x, p[1] + d.y];
        *animate = true;
    }
    let plate = Color32::from_rgb(70, 72, 78);
    enclosure(p, view, r, plate, 8.0);
    let at = |x: f32, y: f32| r.min + vec2(x, y) * view.z;
    let w = sz.x;
    let ink = Color32::from_gray(230);
    for (x, y) in [(8.0, 8.0), (w - 8.0, 8.0), (8.0, sz.y - 8.0), (w - 8.0, sz.y - 8.0)] {
        screw(p, view, at(x, y));
    }
    let complete = cx.params.chain.complete;
    if input {
        socket(p, view, at(w, JACK_Y));
        p.text(at(w / 2.0, 22.0), Align2::CENTER_CENTER, "GUITARE", view.mono(10.0), ink);
        p.text(at(w / 2.0 - 6.0, 38.0), Align2::CENTER_CENTER, format!("Entrée {}", cx.input_channel + 1), view.font(10.0), Color32::from_gray(190));
        let k = crate::catalog::Knob {
            label: "Niveau",
            desc: "Gain d'entrée, avant toute la chaîne. Règle-le pour que le vu-mètre monte bien \
                   sans rester dans le rouge quand tu joues fort.",
            value: &mut cx.params.input_db,
            range: -24.0..=24.0,
            default: 0.0,
            fmt: |v| format!("{v:+.1} dB"),
        };
        knob_at(ui, p, view, Id::unique("in-level"), at(44.0, 92.0), 15.0, k, KnobStyle::Knurled, ink);
        meter_bar(p, Rect::from_min_max(at(w - 22.0, 66.0), at(w - 12.0, sz.y - 18.0)), cx.meters.0);
        body.on_hover_text("Entrée de la guitare. Clic droit (ici ou sur le câble) pour choisir la prise de la carte son.")
            .context_menu(|ui| input_menu(ui, cx));
    } else {
        socket(p, view, at(0.0, JACK_Y));
        p.text(at(w / 2.0, 22.0), Align2::CENTER_CENTER, "SORTIE", view.mono(10.0), ink);
        let live = complete && !cx.params.tuner;
        led(p, view, at(w / 2.0 + 30.0, 22.0), live, Color32::from_rgb(70, 230, 110));
        let state = if !complete { "pas de signal" } else if cx.params.tuner { "coupée" } else { "active" };
        p.text(at(w / 2.0, 40.0), Align2::CENTER_CENTER, state, view.font(10.0), Color32::from_gray(190));
        let k = crate::catalog::Knob {
            label: "Volume",
            desc: "Volume final envoyé à la carte son (casque, enceintes). Un limiteur évite toute saturation numérique.",
            value: &mut cx.params.output_db,
            range: -60.0..=12.0,
            default: -12.0,
            fmt: |v| format!("{v:+.1} dB"),
        };
        knob_at(ui, p, view, Id::unique("out-level"), at(48.0, 100.0), 18.0, k, KnobStyle::Knurled, ink);
        meter_bar(p, Rect::from_min_max(at(w - 22.0, 66.0), at(w - 12.0, sz.y - 18.0)), cx.meters.1);
        body.on_hover_text("Sortie vers la carte son. Le dernier appareil de la chaîne doit être branché ici.")
            .context_menu(|ui| {
                if ui.button("Réglages audio…").clicked() {
                    cx.actions.push(Action::OpenAudio);
                    ui.close();
                }
            });
    }
}

/// Petite image d'un appareil, pour les panneaux.
pub fn thumbnail(ui: &mut Ui, kind: Kind, params: &Params, h: f32) -> Response {
    let s = size(kind);
    let z = h / s.y;
    let (rect, resp) = ui.allocate_exact_size(s * z, Sense::hover());
    let p = ui.painter_at(rect.expand(6.0));
    let view = View { origin: rect.min, z };
    let mut params = *params;
    match kind {
        Kind::Fx(Node::Amp) | Kind::Fx(Node::Cab) | Kind::Tuner => {
            let l = look(kind);
            enclosure(&p, &view, rect, if kind == Kind::Tuner { l.color } else { Color32::from_rgb(28, 26, 24) }, 9.0);
        }
        _ => {
            let l = look(kind);
            enclosure(&p, &view, rect, l.color, 9.0);
            let w = s.x;
            let ks = knobs(kind, &mut params);
            let n = ks.len();
            for (i, k) in ks.iter().enumerate() {
                let (x, y) = if n == 4 { (if i % 2 == 0 { 0.3 } else { 0.7 } * w, if i < 2 { 34.0 } else { 84.0 }) } else { ((i as f32 + 0.5) / n as f32 * w, 38.0) };
                let t = (*k.value - k.range.start()) / (k.range.end() - k.range.start());
                paint_knob(&p, rect.min + vec2(x, y) * z, view.d(13.0), t, l.knob, l.ink);
            }
            p.text(rect.min + vec2(w / 2.0, 108.0) * z, Align2::CENTER_CENTER, l.name, view.font(17.0), l.ink);
            led(&p, &view, rect.min + vec2(w / 2.0, 146.0) * z, false, Color32::from_rgb(255, 44, 32));
            p.circle_filled(rect.min + vec2(w / 2.0, 174.0) * z, view.d(13.0), Color32::from_gray(190));
        }
    }
    if kind == Kind::Tuner {
        let screen = Rect::from_min_max(rect.min + vec2(14.0, 16.0) * z, rect.min + vec2(126.0, 96.0) * z);
        p.rect_filled(screen, 2.0, Color32::from_rgb(10, 18, 16));
        p.text(screen.center(), Align2::CENTER_CENTER, "E", view.font(30.0), Color32::from_rgb(90, 240, 140));
        p.circle_filled(rect.min + vec2(70.0, 176.0) * z, view.d(13.0), Color32::from_gray(190));
    }
    resp
}
