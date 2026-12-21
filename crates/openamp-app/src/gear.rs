//! Habillage des appareils : chaque façade est calculée pixel par pixel
//! (cuir, toile, métal, peinture usée, lampes…) puis gardée en texture.
//!
//! Les dessins sont originaux : ils reprennent des matières et des époques,
//! jamais une marque ni un logo.

use crate::board::size;
use crate::catalog::{AmpModel, Kind, KnobStyle};
use eframe::egui::{
    self, pos2, vec2, Color32, ColorImage, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect,
    TextureHandle, TextureOptions, Vec2,
};
use openamp_dsp::{Channel, Node};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- polices

/// Lettrages des appareils. Ce sont des polices de Windows, lues sur la
/// machine ; à défaut, la police normale de l'interface prend le relais.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Affiche de concert.
    Poster,
    /// Signature penchée des amplis américains.
    Script,
    /// Capitales larges.
    Wide,
    /// Romain gras.
    Serif,
}

const FACES: [(Face, &str, &str); 4] = [
    (Face::Poster, "poster", "impact.ttf"),
    (Face::Script, "script", "segoescb.ttf"),
    (Face::Wide, "wide", "ariblk.ttf"),
    (Face::Serif, "serif", "georgiab.ttf"),
];

pub fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let base = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (_, name, file) in FACES {
        let mut list = base.clone();
        if let Ok(bytes) = std::fs::read(format!("{dir}\\Fonts\\{file}")) {
            defs.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            list.insert(0, name.into());
        }
        defs.families.insert(FontFamily::Name(name.into()), list);
    }
    ctx.set_fonts(defs);
}

pub fn face(f: Face, px: f32) -> FontId {
    let name = FACES.iter().find(|x| x.0 == f).map_or("poster", |x| x.1);
    FontId::new(px.round().max(4.0), FontFamily::Name(name.into()))
}

// ---------------------------------------------------------------- bruit

type C3 = [f32; 3];

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h = (h ^ (h >> 15)).wrapping_mul(2246822519);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

fn noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(x - xi), s(y - yi));
    let (i, j) = (xi as i32, yi as i32);
    let a = mix(hash(i, j), hash(i + 1, j), fx);
    let b = mix(hash(i, j + 1), hash(i + 1, j + 1), fx);
    mix(a, b, fy)
}

fn fbm(x: f32, y: f32) -> f32 {
    noise(x, y) * 0.55 + noise(x * 2.1 + 7.3, y * 2.1 + 1.7) * 0.3 + noise(x * 4.3 + 3.1, y * 4.3 + 9.2) * 0.15
}

/// Distances aux deux germes les plus proches : grain de cuir, craquelures.
fn cells(x: f32, y: f32) -> (f32, f32) {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (mut a, mut b) = (9.0f32, 9.0f32);
    for dj in -1..=1 {
        for di in -1..=1 {
            let (u, v) = (i + di, j + dj);
            let dx = u as f32 + hash(u, v) - x;
            let dy = v as f32 + hash(u + 911, v - 377) - y;
            let d = dx * dx + dy * dy;
            if d < a {
                b = a;
                a = d;
            } else if d < b {
                b = d;
            }
        }
    }
    (a.sqrt(), b.sqrt())
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: C3, b: C3, t: f32) -> C3 {
    let t = t.clamp(0.0, 1.0);
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}
fn mul(c: C3, k: f32) -> C3 {
    [c[0] * k, c[1] * k, c[2] * k]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn grey(v: f32) -> C3 {
    [v, v, v]
}
/// Couleur prise dans une suite de paliers (position, couleur).
fn ramp(stops: &[(f32, C3)], t: f32) -> C3 {
    for w in stops.windows(2) {
        if t <= w[1].0 {
            return mix3(w[0].1, w[1].1, (t - w[0].0) / (w[1].0 - w[0].0));
        }
    }
    stops[stops.len() - 1].1
}

// ---------------------------------------------------------------- formes

fn sd_rect(x: f32, y: f32, r: Rect, round: f32) -> f32 {
    let (c, h) = (r.center(), r.size() / 2.0);
    let (qx, qy) = ((x - c.x).abs() - h.x + round, (y - c.y).abs() - h.y + round);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
}
/// Rectangle aux coins coupés.
fn sd_cut(x: f32, y: f32, r: Rect, cut: f32) -> f32 {
    let (c, h) = (r.center(), r.size() / 2.0);
    let (ax, ay) = ((x - c.x).abs(), (y - c.y).abs());
    (ax - h.x).max(ay - h.y).max((ax + ay - h.x - h.y + cut) * 0.7071)
}
fn sd_seg(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py, bx, by) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    (px - bx * t).hypot(py - by * t)
}
fn sd_convex(x: f32, y: f32, pts: &[(f32, f32)]) -> f32 {
    let n = pts.len();
    let area: f32 = (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum();
    let mut d = f32::MIN;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let l = ex.hypot(ey).max(1e-6);
        d = d.max(((x - a.0) * ey - (y - a.1) * ex) / l * area.signum());
    }
    d
}
/// Baie gothique : montants droits et sommet en ogive.
fn sd_arch(x: f32, y: f32, half: f32, spring: f32, bottom: f32) -> f32 {
    let ax = x.abs();
    let side = if y < spring { (ax + half).hypot(y - spring) - 2.0 * half } else { ax - half };
    side.max(y - bottom)
}

/// Lettrage « métal » en pointes : chaque lettre est un groupe de lames.
fn blades(ch: char) -> &'static [&'static [(f32, f32)]] {
    const STEM: &[(f32, f32)] = &[(0.0, -0.14), (0.24, 0.04), (0.22, 0.94), (0.02, 1.12)];
    match ch {
        'V' => &[
            &[(-0.06, -0.12), (0.24, 0.02), (0.47, 0.72), (0.45, 1.22)],
            &[(0.94, -0.12), (0.64, 0.02), (0.41, 0.72), (0.43, 1.22)],
        ],
        'O' => &[
            &[(0.0, 0.5), (0.42, -0.1), (0.42, 0.17), (0.22, 0.5)],
            &[(0.84, 0.5), (0.42, -0.1), (0.42, 0.17), (0.62, 0.5)],
            &[(0.0, 0.5), (0.42, 1.1), (0.42, 0.83), (0.22, 0.5)],
            &[(0.84, 0.5), (0.42, 1.1), (0.42, 0.83), (0.62, 0.5)],
        ],
        'L' => &[STEM, &[(0.04, 1.02), (0.16, 0.76), (0.86, 1.12)]],
        'C' => &[
            &[(0.0, 0.5), (0.42, -0.08), (0.42, 0.17), (0.22, 0.5)],
            &[(0.4, -0.08), (0.84, 0.2), (0.4, 0.18)],
            &[(0.0, 0.5), (0.42, 1.08), (0.42, 0.83), (0.22, 0.5)],
            &[(0.4, 1.08), (0.84, 0.8), (0.4, 0.82)],
        ],
        'A' => &[
            &[(0.42, -0.2), (0.48, 0.22), (0.24, 0.98), (-0.06, 1.12)],
            &[(0.42, -0.2), (0.36, 0.22), (0.6, 0.98), (0.9, 1.12)],
            &[(0.2, 0.6), (0.64, 0.6), (0.68, 0.74), (0.16, 0.74)],
        ],
        'N' => &[
            STEM,
            &[(0.0, -0.14), (0.26, 0.04), (0.84, 1.14), (0.58, 0.9)],
            &[(0.62, 0.02), (0.86, -0.18), (0.84, 1.14), (0.64, 0.9)],
        ],
        'R' => &[
            STEM,
            &[(0.1, 0.0), (0.82, 0.26), (0.58, 0.32), (0.18, 0.19)],
            &[(0.82, 0.26), (0.18, 0.6), (0.18, 0.44), (0.54, 0.26)],
            &[(0.2, 0.44), (0.44, 0.44), (0.9, 1.16), (0.52, 0.94)],
        ],
        'E' => &[
            STEM,
            &[(0.08, 0.0), (0.84, -0.04), (0.18, 0.22)],
            &[(0.14, 0.4), (0.66, 0.5), (0.14, 0.59)],
            &[(0.08, 1.0), (0.86, 1.06), (0.16, 0.77)],
        ],
        'B' => &[
            STEM,
            &[(0.1, 0.0), (0.74, 0.24), (0.52, 0.29), (0.18, 0.18)],
            &[(0.74, 0.24), (0.18, 0.54), (0.18, 0.4), (0.5, 0.25)],
            &[(0.18, 0.44), (0.84, 0.74), (0.6, 0.78), (0.18, 0.6)],
            &[(0.84, 0.74), (0.1, 1.04), (0.18, 0.84), (0.58, 0.74)],
        ],
        _ => &[],
    }
}

const ADVANCE: f32 = 0.96;

fn sd_blades(x: f32, y: f32, text: &str, center: (f32, f32), h: f32) -> f32 {
    let n = text.chars().count() as f32;
    let u = (x - center.0) / h + n * ADVANCE / 2.0 - 0.06;
    let v = (y - center.1) / h + 0.5;
    let mut d = 9.0f32;
    for (i, ch) in text.chars().enumerate() {
        let lx = u - i as f32 * ADVANCE;
        if (-1.6..2.6).contains(&lx) {
            for b in blades(ch) {
                d = d.min(sd_convex(lx, v, b));
            }
        }
    }
    d * h
}

// ---------------------------------------------------------------- toile de calcul

/// Marge autour de l'appareil, pour l'ombre et la poignée.
const MARGIN: f32 = 16.0;
/// Pixels par unité de planche.
const SCALE: f32 = 3.0;

struct Canvas {
    w: usize,
    h: usize,
    s: f32,
    /// Couleurs prémultipliées, de 0 à 255 ; alpha de 0 à 1.
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(size: Vec2, s: f32) -> Self {
        let (w, h) = (((size.x + 2.0 * MARGIN) * s) as usize, ((size.y + 2.0 * MARGIN) * s) as usize);
        Self { w, h, s, px: vec![[0.0; 4]; w * h] }
    }

    fn paint(&mut self, bb: Rect, f: impl Fn(f32, f32) -> (C3, f32)) {
        let lim = |v: f32, m: usize| ((v + MARGIN) * self.s).clamp(0.0, m as f32) as usize;
        let (x0, x1) = (lim(bb.min.x, self.w), lim(bb.max.x + 1.0 / self.s, self.w));
        let (y0, y1) = (lim(bb.min.y, self.h), lim(bb.max.y + 1.0 / self.s, self.h));
        for j in y0..y1 {
            let y = (j as f32 + 0.5) / self.s - MARGIN;
            for i in x0..x1 {
                let x = (i as f32 + 0.5) / self.s - MARGIN;
                let (c, a) = f(x, y);
                if a <= 0.0 {
                    continue;
                }
                let a = a.min(1.0);
                let p = &mut self.px[j * self.w + i];
                for k in 0..3 {
                    p[k] = c[k].clamp(0.0, 255.0) * a + p[k] * (1.0 - a);
                }
                p[3] = a + p[3] * (1.0 - a);
            }
        }
    }

    /// Remplit une forme ; la matière reçoit aussi la distance au bord.
    fn shape(&mut self, bb: Rect, sdf: impl Fn(f32, f32) -> f32, mat: impl Fn(f32, f32, f32) -> C3) {
        let s = self.s;
        self.paint(bb.expand(1.0), |x, y| {
            let d = sdf(x, y);
            let a = (0.5 - d * s).clamp(0.0, 1.0);
            if a > 0.0 { (mat(x, y, d), a) } else { ([0.0; 3], 0.0) }
        });
    }

    fn shadow(&mut self, bb: Rect, sdf: impl Fn(f32, f32) -> f32, off: (f32, f32), blur: f32, alpha: f32) {
        self.paint(bb.expand(blur).translate(vec2(off.0, off.1)), |x, y| {
            let d = sdf(x - off.0, y - off.1);
            ([0.0; 3], alpha * (1.0 - smooth(-blur, blur, d)))
        });
    }

    /// Relief du bord, éclairé d'en haut à gauche : clair en haut, sombre en bas.
    fn bevel(&mut self, bb: Rect, sdf: impl Fn(f32, f32) -> f32, width: f32, k: f32) {
        let s = self.s;
        self.paint(bb.expand(1.0), |x, y| {
            let d = sdf(x, y);
            if d < -width || d > 0.5 / s {
                return ([0.0; 3], 0.0);
            }
            let l = lit(&sdf, x, y) * (1.0 + d / width).clamp(0.0, 1.0) * k;
            let a = (0.5 - d * s).clamp(0.0, 1.0);
            if l > 0.0 { ([255.0, 250.0, 240.0], l * a) } else { ([0.0; 3], -l * a * 1.2) }
        });
    }

    /// Halo de lumière ajouté.
    fn glow(&mut self, c: (f32, f32), r: f32, color: C3, alpha: f32) {
        let bb = Rect::from_center_size(pos2(c.0, c.1), Vec2::splat(r * 5.0));
        self.paint(bb, |x, y| {
            let d = (x - c.0).hypot(y - c.1) / r;
            (color, alpha * (-d * d).exp())
        });
    }

    fn screw(&mut self, x: f32, y: f32) {
        let bb = Rect::from_center_size(pos2(x, y), Vec2::splat(9.0));
        let disc = move |u: f32, v: f32| (u - x).hypot(v - y) - 3.3;
        self.shadow(bb, disc, (0.5, 0.9), 1.4, 0.6);
        let a = hash(x as i32, y as i32) * PI;
        self.shape(bb, disc, |u, v, d| {
            let (dx, dy) = (u - x, v - y);
            let (p, q) = (dx * a.cos() + dy * a.sin(), dy * a.cos() - dx * a.sin());
            let slot = (p.abs() < 0.45 && q.abs() < 2.0) || (q.abs() < 0.45 && p.abs() < 2.0);
            let l = 150.0 - 16.0 * (dx * 0.5 + dy) + if d > -0.6 { -45.0 } else { 0.0 };
            grey(if slot { 34.0 } else { l })
        });
    }

    fn rivet(&mut self, x: f32, y: f32, r: f32, color: C3) {
        let bb = Rect::from_center_size(pos2(x, y), Vec2::splat(r * 2.0 + 3.0));
        let disc = move |u: f32, v: f32| (u - x).hypot(v - y) - r;
        self.shadow(bb, disc, (0.3, 0.6), 0.9, 0.55);
        self.shape(bb, disc, |u, v, _| {
            let l = 1.0 - 0.5 * ((u - x) * 0.5 + (v - y)) / r;
            let spot = (-((u - x + r * 0.3).powi(2) + (v - y + r * 0.35).powi(2)) / (r * r * 0.12)).exp();
            mix3(mul(color, l), grey(255.0), spot * 0.8)
        });
    }

    /// Éclats de peinture : le métal nu apparaît surtout sur les arêtes.
    fn wear(&mut self, bb: Rect, sdf: impl Fn(f32, f32) -> f32, amount: f32, seed: f32) {
        self.paint(bb, |x, y| {
            let d = sdf(x, y);
            if d > 0.0 {
                return ([0.0; 3], 0.0);
            }
            let n = fbm(x * 0.17 + seed, y * 0.17 + seed * 1.7);
            let fine = noise(x * 1.3 + seed, y * 1.3);
            let edge = (n - 0.44) * 24.0 * amount + (fine - 0.5) * 2.2 + d;
            // Rayures obliques isolées.
            let u = (x * 0.83 + y * 0.55 + seed * 13.0) * 0.9;
            let v = (y * 0.83 - x * 0.55) * 0.06 + seed;
            let scratch = noise(u * 2.2, v) > 0.93 - 0.05 * amount && noise(u * 0.2, v * 5.0) > 0.6;
            if edge > 0.0 {
                let l = 150.0 + 60.0 * noise(x * 0.4, y * 4.0) - 14.0 * fine;
                (mul([1.0, 0.98, 0.94], l), smooth(0.0, 0.5, edge))
            } else if edge > -0.7 {
                ([18.0, 14.0, 12.0], 0.4)
            } else if scratch {
                (grey(215.0), 0.22 * amount)
            } else {
                ([0.0; 3], 0.0)
            }
        });
    }

    /// Lumière d'ensemble : reflet en haut, crasse sur les bords.
    fn finish(&mut self, bb: Rect, sdf: impl Fn(f32, f32) -> f32, gloss: f32) {
        self.paint(bb, |x, y| {
            let d = sdf(x, y);
            if d > 0.0 {
                return ([0.0; 3], 0.0);
            }
            let t = (y - bb.top()) / bb.height();
            let sheen = gloss * (1.0 - smooth(0.0, 0.34, t + (x - bb.center().x) / bb.width() * 0.16));
            let grime = 0.34 * (d / 9.0).exp() + 0.16 * smooth(0.6, 1.0, t);
            let grime = grime * (0.6 + 0.8 * fbm(x * 0.06, y * 0.06));
            if sheen > grime { (grey(255.0), sheen - grime) } else { ([6.0, 4.0, 3.0], grime - sheen) }
        });
    }

    fn image(&self) -> ColorImage {
        let px = self
            .px
            .iter()
            .map(|p| Color32::from_rgba_premultiplied(p[0] as u8, p[1] as u8, p[2] as u8, (p[3] * 255.0 + 0.5) as u8))
            .collect();
        ColorImage::new([self.w, self.h], px)
    }
}

/// Orientation du bord par rapport à la lumière, de −1 à 1.
fn lit(sdf: &impl Fn(f32, f32) -> f32, x: f32, y: f32) -> f32 {
    let e = 0.3;
    let gx = (sdf(x + e, y) - sdf(x - e, y)) / (2.0 * e);
    let gy = (sdf(x, y + e) - sdf(x, y - e)) / (2.0 * e);
    -(gx * 0.42 + gy * 0.9)
}

// ---------------------------------------------------------------- matières

/// Revêtement grainé des amplis.
fn tolex(x: f32, y: f32, base: C3, grain: f32) -> C3 {
    let h = |x: f32, y: f32| {
        let (a, b) = cells(x / grain, y / grain);
        (b - a).min(0.4) / 0.4
    };
    let here = h(x, y);
    let l = 0.62 + 0.34 * here + 0.42 * (here - h(x - 0.35, y - 0.5)) + 0.3 * (fbm(x * 0.03, y * 0.03) - 0.4);
    let shine = (here - h(x - 0.35, y - 0.5)).max(0.0) * 26.0;
    let c = mul(base, l);
    [c[0] + shine, c[1] + shine, c[2] + shine]
}

fn brushed(x: f32, y: f32, base: C3) -> C3 {
    let s = noise(x * 0.07, y * 7.0) * 0.5 + noise(x * 0.25 + 40.0, y * 15.0) * 0.5;
    mul(base, 0.84 + 0.3 * s)
}

/// Tôle larmée : losanges en relief, un sur deux tourné.
fn tread(x: f32, y: f32, base: C3) -> C3 {
    let h = |x: f32, y: f32| {
        let p = 8.0;
        let (i, j) = ((x / p).floor(), (y / p).floor());
        let (u, v) = (x - (i + 0.5) * p, y - (j + 0.5) * p);
        let sg = if (i + j).rem_euclid(2.0) < 1.0 { 1.0 } else { -1.0 };
        let (a, b) = ((u + sg * v) * 0.7071, (v - sg * u) * 0.7071);
        (1.0 - ((a / 4.9).powi(2) + (b / 1.7).powi(2)).sqrt()).clamp(0.0, 0.5) * 2.0
    };
    let here = h(x, y);
    let slope = here - h(x - 0.5, y - 0.8);
    let l = 0.7 + 0.25 * here + 0.9 * slope + 0.22 * (noise(x * 0.5, y * 0.5) - 0.5);
    let c = mul(base, l.max(0.12));
    let hi = slope.max(0.0) * 130.0;
    [c[0] + hi, c[1] + hi, c[2] + hi]
}

fn chrome(t: f32) -> f32 {
    let s = [(0.0, 250.0), (0.32, 196.0), (0.48, 70.0), (0.54, 96.0), (0.8, 190.0), (1.0, 236.0)];
    for w in s.windows(2) {
        if t <= w[1].0 {
            return mix(w[0].1, w[1].1, ((t - w[0].0) / (w[1].0 - w[0].0)).max(0.0));
        }
    }
    236.0
}

/// Toile argentée à fils brillants et filets turquoise.
fn cloth_silver(x: f32, y: f32) -> C3 {
    let p = 1.5;
    let (i, j) = ((x / p).floor() as i32, (y / p).floor() as i32);
    let weave = 0.55 + 0.45 * ((x / p * PI).sin() * (y / p * PI).sin()).abs();
    let thread = match i.rem_euclid(6) {
        0 => [76.0, 140.0, 156.0],
        3 => [70.0, 78.0, 88.0],
        _ if (i + j) % 2 == 0 => [222.0, 228.0, 232.0],
        _ => [146.0, 154.0, 164.0],
    };
    let spark = hash(i, j);
    mul(thread, weave * (0.72 + 0.26 * spark + if spark > 0.95 { 0.4 } else { 0.0 }))
}

/// Toile « poivre et sel » des baffles anglais.
fn cloth_pepper(x: f32, y: f32) -> C3 {
    let p = 1.35;
    let (i, j) = ((x / p).floor() as i32, (y / p).floor() as i32);
    let weave = 0.5 + 0.5 * ((x / p * PI).sin() * (y / p * PI).sin()).abs();
    let v = hash(i, j) * 0.7 + 0.3 * hash(i / 2, j);
    let check = ((i.div_euclid(2) + j.div_euclid(2)) % 2 == 0) as i32 as f32;
    let c = mix3([44.0, 36.0, 28.0], [186.0, 168.0, 130.0], 0.62 * check + 0.38 * v);
    mul(c, weave)
}

/// Grille d'acier perforée en nid d'abeille ; `back` est ce qu'on voit derrière.
fn mesh(x: f32, y: f32, steel: C3, back: C3) -> C3 {
    let p = 5.0;
    let row = (y / (p * 0.866)).round();
    let off = if row.rem_euclid(2.0) < 1.0 { 0.0 } else { p / 2.0 };
    let cx = ((x - off) / p).round() * p + off;
    let (dx, dy) = (x - cx, y - row * p * 0.866);
    let d = dx.hypot(dy) - 1.85;
    let edge = if d.abs() < 0.45 { -(dx * 0.4 + dy) * 0.22 } else { 0.0 };
    let l = 0.86 + 0.3 * (noise(x * 0.3, y * 2.5) - 0.5) - edge;
    mix3(back, mul(steel, l), smooth(-0.2, 0.2, d))
}

const GOLD: C3 = [214.0, 170.0, 84.0];
const CREAM: C3 = [236.0, 222.0, 188.0];

/// Reflets tournants d'une pièce usinée au tour.
fn spun(dx: f32, dy: f32) -> f32 {
    let a = dy.atan2(dx);
    let r = dx.hypot(dy);
    let fan = (2.0 * (a + 0.9)).cos().abs().powi(5);
    0.62 + 0.52 * fan + 0.08 * (noise(r * 9.0, 3.0) - 0.5)
}

// ---------------------------------------------------------------- catalogue des images

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Img {
    Amp(u8),
    Cab(u8),
    Pedal(Kind),
    Input,
    Output,
    Knob(KnobStyle),
    Switch,
    Lamp,
    Socket,
}

pub const INPUT_SIZE: Vec2 = vec2(104.0, 156.0);
pub const OUTPUT_SIZE: Vec2 = vec2(116.0, 176.0);
/// Rayon des petites pièces dans leur image.
const PART: f32 = 20.0;

impl Img {
    fn all() -> Vec<Img> {
        let mut v = vec![Img::Input, Img::Output, Img::Switch, Img::Lamp, Img::Socket];
        for i in 0..4 {
            v.push(Img::Amp(i));
            v.push(Img::Cab(i));
        }
        v.extend(Kind::PEDALS.map(Img::Pedal));
        v.extend(KnobStyle::ALL.map(Img::Knob));
        v
    }

    fn size(self) -> Vec2 {
        match self {
            Img::Amp(_) => size(Kind::Fx(Node::Amp)),
            Img::Cab(_) => size(Kind::Fx(Node::Cab)),
            Img::Pedal(k) => size(k),
            Img::Input => INPUT_SIZE,
            Img::Output => OUTPUT_SIZE,
            _ => Vec2::splat(PART * 2.0),
        }
    }

    fn render(self) -> ColorImage {
        let mut c = Canvas::new(self.size(), SCALE);
        match self {
            Img::Amp(0) => azur(&mut c),
            Img::Amp(1) => tamise(&mut c),
            Img::Amp(2) => volcan(&mut c),
            Img::Amp(_) => capture(&mut c),
            Img::Cab(i) => cabinet(&mut c, i),
            Img::Pedal(k) => stomp(&mut c, k),
            Img::Input | Img::Output => stage_box(&mut c, self.size()),
            Img::Knob(s) => knob(&mut c, s),
            Img::Switch => switch(&mut c),
            Img::Lamp => lamp(&mut c),
            Img::Socket => socket(&mut c),
        }
        c.image()
    }
}

pub fn amp_index(m: AmpModel) -> u8 {
    match m {
        AmpModel::Builtin(Channel::Clean) => 0,
        AmpModel::Builtin(Channel::Crunch) => 1,
        AmpModel::Builtin(Channel::Lead) => 2,
        AmpModel::Nam => 3,
    }
}

/// Moitié de la taille, par moyenne : évite le scintillement quand on dézoome.
fn half(src: &ColorImage) -> ColorImage {
    let [w, h] = src.resolution();
    let pixels = src.pixels();
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut px = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        for x in 0..nw {
            let mut s = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let c = pixels[(2 * y + dy).min(h - 1) * w + (2 * x + dx).min(w - 1)].to_array();
                for k in 0..4 {
                    s[k] += c[k] as u32;
                }
            }
            let f = |k: usize| ((s[k] + 2) / 4) as u8;
            px.push(Color32::from_rgba_premultiplied(f(0), f(1), f(2), f(3)));
        }
    }
    ColorImage::new([nw, nh], px)
}

/// Calcule toutes les images, réparties sur les cœurs de la machine.
fn render_all() -> Vec<(Img, Vec<ColorImage>)> {
    let list = Img::all();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                while let Some(&img) = list.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let full = img.render();
                    let mid = half(&full);
                    let small = half(&mid);
                    out.lock().unwrap().push((img, vec![full, mid, small]));
                }
            });
        }
    });
    out.into_inner().unwrap()
}

thread_local! {
    static CACHE: RefCell<HashMap<Img, Vec<TextureHandle>>> = RefCell::new(HashMap::new());
}

/// Pose l'image d'un appareil : `r` est son corps à l'écran, `z` son échelle.
pub fn paint(p: &Painter, r: Rect, z: f32, img: Img) {
    paint_tint(p, r, z, img, Color32::WHITE);
}

fn paint_tint(p: &Painter, r: Rect, z: f32, img: Img, tint: Color32) {
    CACHE.with_borrow_mut(|cache| {
        if cache.is_empty() {
            for (key, levels) in render_all() {
                let tex = levels
                    .into_iter()
                    .map(|im| p.ctx().load_texture(format!("{key:?}"), im, TextureOptions::LINEAR))
                    .collect();
                cache.insert(key, tex);
            }
        }
        let Some(levels) = cache.get(&img) else { return };
        let need = z * p.ctx().pixels_per_point();
        let level = if need > SCALE * 0.5 { 0 } else if need > SCALE * 0.25 { 1 } else { 2 };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(levels[level].id(), r.expand(MARGIN * z), uv, tint);
    });
}

/// Petite pièce centrée en `c`, de rayon `r` à l'écran, dessinée au rayon `drawn`.
fn part(p: &Painter, c: Pos2, r: f32, drawn: f32, img: Img) {
    let z = r / drawn;
    paint(p, Rect::from_center_size(c, Vec2::splat(PART * 2.0 * z)), z, img);
}
pub fn paint_knob_body(p: &Painter, c: Pos2, r: f32, style: KnobStyle) {
    part(p, c, r, 15.0, Img::Knob(style));
}
pub fn paint_switch(p: &Painter, c: Pos2, r: f32) {
    part(p, c, r, 15.0, Img::Switch);
}
pub fn paint_lamp(p: &Painter, c: Pos2, r: f32) {
    part(p, c, r, 15.0, Img::Lamp);
}
pub fn paint_socket(p: &Painter, c: Pos2, r: f32) {
    part(p, c, r, 15.0, Img::Socket);
}

// ---------------------------------------------------------------- amplis

const AW: f32 = 420.0;
const AH: f32 = 184.0;

fn rc(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

/// Caisse d'ampli : ombre, poignée, revêtement et relief.
fn shell(c: &mut Canvas, body: Rect, round: f32, cover: impl Fn(f32, f32) -> C3, metal: C3, handle: bool) {
    let sdf = move |x: f32, y: f32| sd_rect(x, y, body, round);
    c.shadow(body, sdf, (3.0, 6.0), 8.0, 0.62);
    if handle {
        let m = body.center().x;
        let strap = rc(m - 52.0, -9.0, m + 52.0, 6.0);
        let f = move |x: f32, y: f32| sd_rect(x, y, strap, 5.0);
        c.shape(strap, f, |x, y, d| {
            let stitch = (d + 2.2).abs() < 0.35 && (x * 0.9).sin() > 0.0;
            if stitch { [150.0, 134.0, 104.0] } else { tolex(x, y, [44.0, 40.0, 38.0], 1.6) }
        });
        c.bevel(strap, f, 3.0, 0.4);
        for x in [m - 52.0, m + 52.0] {
            let cap = rc(x - 9.0, -8.0, x + 9.0, 8.0);
            let f = move |x: f32, y: f32| sd_rect(x, y, cap, 3.0);
            c.shape(cap, f, |_, y, _| mul(metal, chrome((y + 8.0) / 16.0) / 210.0));
            c.bevel(cap, f, 1.4, 0.5);
        }
    }
    c.shape(body, sdf, |x, y, _| cover(x, y));
    c.bevel(body, sdf, 5.0, 0.34);
    c.finish(body, sdf, 0.05);
}

/// Coins de protection vissés.
fn corners(c: &mut Canvas, body: Rect, round: f32, len: f32, metal: C3, rivet: C3) {
    for (sx, sy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let k = pos2(mix(body.left(), body.right(), sx), mix(body.top(), body.bottom(), sy));
        let (dx, dy) = (1.0 - 2.0 * sx, 1.0 - 2.0 * sy);
        let bb = Rect::from_two_pos(k, k + vec2(dx, dy) * len);
        // Équerre arrondie : le bord intérieur est creusé.
        let f = move |x: f32, y: f32| {
            let (u, v) = ((x - k.x) * dx, (y - k.y) * dy);
            let bite = len * 1.05 - (u - len * 1.25).hypot(v - len * 1.25);
            sd_rect(x, y, body, round).max(u - len).max(v - len).max(bite)
        };
        c.shadow(bb, f, (0.6, 1.0), 1.6, 0.6);
        c.shape(bb, f, |x, y, _| {
            let t = ((x - bb.left()) * 0.35 + (y - bb.top())) / (len * 1.35);
            mul(metal, chrome(t) / 205.0)
        });
        c.bevel(bb, f, 1.4, 0.5);
        c.rivet(k.x + dx * len * 0.3, k.y + dy * len * 0.3, 1.7, rivet);
    }
}

/// Façade creusée (toile, tôle…) avec son ombre intérieure et son passepoil.
fn recess(c: &mut Canvas, r: Rect, mat: impl Fn(f32, f32) -> C3, piping: C3, depth: f32) {
    let f = move |x: f32, y: f32| sd_rect(x, y, r, 3.0);
    c.shape(r, f, |x, y, _| mat(x, y));
    c.paint(r, |x, y| {
        let d = -sd_rect(x, y - 3.0, r.expand2(vec2(0.0, 3.0)), 3.0);
        let top = 0.8 * (-(y - r.top()) / depth).exp();
        ([0.0; 3], (top + 0.5 * (-d / (depth * 0.6)).exp()).min(0.9))
    });
    let pipe = move |x: f32, y: f32| (sd_rect(x, y, r.expand(1.4), 4.0)).abs() - 1.3;
    let bb = r.expand(4.0);
    c.shadow(bb, pipe, (0.5, 1.0), 1.4, 0.5);
    c.shape(bb, pipe, |x, y, _| {
        let twist = 0.86 + 0.2 * ((x + y) * 1.6).sin();
        mul(piping, twist)
    });
    c.bevel(bb, pipe, 1.2, 0.55);
}

/// Bandeau de commande vissé.
fn faceplate(c: &mut Canvas, r: Rect, mat: impl Fn(f32, f32) -> C3) {
    let f = move |x: f32, y: f32| sd_rect(x, y, r, 3.0);
    c.shadow(r, f, (0.8, 1.6), 2.6, 0.6);
    c.shape(r, f, |x, y, _| mat(x, y));
    c.bevel(r, f, 1.6, 0.5);
}

/// Azur 65 : tête américaine des années 60, façade noire et toile argentée.
fn azur(c: &mut Canvas) {
    let body = rc(0.0, 0.0, AW, AH);
    shell(c, body, 8.0, |x, y| tolex(x, y, [52.0, 52.0, 56.0], 2.3), grey(210.0), true);
    let cloth = rc(17.0, 82.0, AW - 17.0, 169.0);
    recess(c, cloth, |x, y| {
        let light = 1.08 - 0.35 * ((x - AW / 2.0) / AW * 2.0).powi(2);
        mul(cloth_silver(x, y), light)
    }, [206.0, 210.0, 214.0], 8.0);
    let plate = rc(15.0, 11.0, AW - 15.0, 73.0);
    faceplate(c, plate, |x, y| {
        let t = (y - plate.top()) / plate.height();
        mul(brushed(x, y, [26.0, 27.0, 31.0]), 1.35 - 0.5 * t)
    });
    // Filets d'aluminium en haut et en bas de la façade.
    for y in [15.0, 69.0] {
        c.paint(rc(20.0, y - 0.6, AW - 20.0, y + 0.6), |x, _| (brushed(x, y, grey(200.0)), 0.8));
    }
    corners(c, body, 8.0, 21.0, grey(212.0), grey(170.0));
}

/// Tamise 50 : tête anglaise, cuir sang de bœuf, passepoil et façade dorés.
fn tamise(c: &mut Canvas) {
    let body = rc(0.0, 0.0, AW, AH);
    shell(c, body, 9.0, |x, y| tolex(x, y, [148.0, 26.0, 24.0], 2.8), GOLD, true);
    let cloth = rc(18.0, 15.0, AW - 18.0, 91.0);
    recess(c, cloth, cloth_pepper, GOLD, 9.0);
    let plate = rc(18.0, 103.0, AW - 18.0, 170.0);
    faceplate(c, plate, |x, y| {
        let u = (x - 150.0 - (y - 103.0) * 0.8) / 90.0;
        let v = (x - 330.0 - (y - 103.0) * 0.8) / 40.0;
        let flare = 0.86 + 0.26 * (-u * u).exp() + 0.16 * (-v * v).exp();
        let tarnish = 0.06 * smooth(0.52, 0.8, fbm(x * 0.03, y * 0.05));
        mul(brushed(x, y, GOLD), flare - tarnish)
    });
    // Double filet gravé.
    for (e, a) in [(3.0, 0.55), (4.4, 0.25)] {
        let f = move |x: f32, y: f32| sd_rect(x, y, plate.shrink(e), 2.0).abs() - 0.35;
        c.paint(plate, |x, y| ([46.0, 28.0, 8.0], if f(x, y) < 0.0 { a } else { 0.0 }));
    }
    corners(c, body, 9.0, 22.0, GOLD, [240.0, 214.0, 150.0]);
}

/// Lampe de puissance allumée, posée sur son culot.
fn tube(c: &mut Canvas, x: f32, top: f32, bottom: f32, half: f32) {
    let glass = rc(x - half, top, x + half, bottom);
    let f = move |u: f32, v: f32| sd_rect(u, v, glass, half * 0.9);
    c.glow((x, mix(top, bottom, 0.6)), half * 2.4, [255.0, 96.0, 18.0], 0.55);
    c.shape(glass, f, |u, v, d| {
        let t = (v - top) / (bottom - top);
        let e = (u - x) / half;
        let mut col = mix3([60.0, 18.0, 6.0], [255.0, 128.0, 30.0], (1.0 - e.abs()) * smooth(0.12, 0.7, t));
        // Plaque sombre et filaments incandescents.
        if e.abs() < 0.62 && (0.3..0.86).contains(&t) {
            col = mul([92.0, 40.0, 22.0], 0.8 + 0.5 * (1.0 - e.abs()));
            let slit = (e.abs() - 0.3).abs() < 0.09 || e.abs() < 0.07;
            if slit {
                col = [255.0, 214.0, 120.0];
            }
        }
        // Dépôt argenté au sommet.
        let col = mix3(col, grey(190.0), 1.0 - smooth(0.1, 0.24, t));
        let rim = smooth(-1.2, 0.0, d) * 0.35;
        mix3(col, [255.0, 200.0, 150.0], rim)
    });
    c.paint(glass, |u, v| {
        let d = sd_seg(u, v, (x - half * 0.55, top + half), (x - half * 0.55, bottom - half));
        (grey(255.0), 0.6 * (1.0 - smooth(0.2, 1.0, d)))
    });
}

fn magma(t: f32) -> C3 {
    ramp(&[(0.0, [60.0, 6.0, 2.0]), (0.35, [200.0, 30.0, 8.0]), (0.7, [255.0, 130.0, 20.0]), (1.0, [255.0, 236.0, 150.0])], t)
}

/// Volcan 100 : tôle larmée, lampes derrière des barreaux, roche en fusion.
fn volcan(c: &mut Canvas) {
    let body = rc(0.0, 0.0, AW, AH);
    shell(c, body, 5.0, |x, y| tolex(x, y, [40.0, 38.0, 40.0], 3.4), grey(150.0), true);
    let plate = rc(16.0, 13.0, AW - 16.0, 93.0);
    recess(c, plate, |x, y| tread(x, y, [70.0, 71.0, 76.0]), [120.0, 120.0, 126.0], 5.0);
    for x0 in [27.0, AW - 27.0 - 78.0] {
        let win = rc(x0, 22.0, x0 + 78.0, 84.0);
        let f = move |x: f32, y: f32| sd_cut(x, y, win, 8.0);
        c.shape(win, f, |x, y, _| {
            let g = (-((y - 66.0) / 26.0).powi(2)).exp();
            mix3([10.0, 5.0, 5.0], [120.0, 30.0, 8.0], g * (0.6 + 0.4 * noise(x * 0.1, y * 0.1)))
        });
        for i in 0..3 {
            tube(c, x0 + 15.0 + 24.0 * i as f32, 27.0, 80.0, 8.6);
        }
        // Barreaux et cadre d'acier.
        for i in 0..4 {
            let bx = x0 + 3.0 + 24.0 * i as f32;
            let bar = rc(bx - 1.5, 22.0, bx + 1.5, 84.0);
            c.paint(bar, |x, _| (grey(112.0 - 44.0 * (x - bx)), 1.0));
        }
        let frame = move |x: f32, y: f32| (sd_cut(x, y, win, 8.0)).abs() - 2.2;
        let bb = win.expand(4.0);
        c.shadow(bb, frame, (0.6, 1.2), 1.8, 0.7);
        c.shape(bb, frame, |x, y, _| brushed(x, y, [104.0, 104.0, 110.0]));
        c.bevel(bb, frame, 1.8, 0.6);
        for (x, y) in [(x0 + 12.0, 22.0), (x0 + 66.0, 22.0), (x0 + 12.0, 84.0), (x0 + 66.0, 84.0)] {
            c.rivet(x, y, 1.5, grey(170.0));
        }
    }
    blade_logo(c, "VOLCAN", (AW / 2.0, 48.0), 34.0, |t| {
        ramp(&[(0.0, [255.0, 244.0, 226.0]), (0.4, [214.0, 200.0, 190.0]), (0.52, [96.0, 14.0, 10.0]), (0.8, [214.0, 34.0, 16.0]), (1.0, [255.0, 150.0, 40.0])], t)
    }, [255.0, 60.0, 10.0]);
    let panel = rc(16.0, 102.0, AW - 16.0, 171.0);
    faceplate(c, panel, |x, y| {
        let rock = mul([34.0, 31.0, 33.0], 0.7 + 0.6 * fbm(x * 0.12, y * 0.12));
        let (a, b) = cells(x / 17.0 + 0.4 * fbm(x * 0.1, y * 0.1), y / 13.0);
        let heat = smooth(150.0, 172.0, y) + 0.8 * smooth(AW - 60.0, AW - 16.0, x) + 0.8 * (1.0 - smooth(16.0, 40.0, x));
        let crack = (1.0 - smooth(0.0, 0.1, b - a)) * heat.min(1.0);
        let halo = (1.0 - smooth(0.0, 0.42, b - a)) * heat.min(1.0) * 0.4;
        mix3(mix3(rock, [150.0, 26.0, 8.0], halo), magma(crack), smooth(0.05, 0.5, crack))
    });
    corners(c, body, 5.0, 24.0, [112.0, 112.0, 118.0], grey(200.0));
}

/// Logo en lames : halo, contour noir, dégradé métallique et arêtes.
fn blade_logo(c: &mut Canvas, text: &str, at: (f32, f32), h: f32, fill: impl Fn(f32) -> C3, halo: C3) {
    let w = text.chars().count() as f32 * ADVANCE * h;
    let bb = Rect::from_center_size(pos2(at.0, at.1), vec2(w + h * 0.5, h * 1.6));
    let f = |x: f32, y: f32| sd_blades(x, y, text, at, h);
    c.paint(bb.expand(h * 0.8), |x, y| (halo, 0.5 * (-f(x, y).max(0.0) / (h * 0.14)).exp()));
    c.shadow(bb, |x, y| f(x, y) - h * 0.05, (h * 0.03, h * 0.06), h * 0.06, 0.95);
    c.shape(bb, |x, y| f(x, y) - h * 0.045, |_, _, _| [8.0, 5.0, 6.0]);
    c.shape(bb, f, |_, y, _| fill(((y - at.1) / h + 0.6) / 1.2));
    c.bevel(bb, f, h * 0.05, 0.6);
}

/// Capture NAM : flight-case de tournée, écran de laboratoire au centre.
fn capture(c: &mut Canvas) {
    let body = rc(0.0, 0.0, AW, AH);
    shell(c, body, 6.0, |x, y| {
        // Stratifié noir, finement grené.
        mul([40.0, 46.0, 50.0], 0.8 + 0.35 * noise(x * 1.8, y * 1.8))
    }, grey(200.0), true);
    // Profilés d'aluminium rivetés.
    let ring = move |x: f32, y: f32| {
        let d = sd_rect(x, y, body, 6.0);
        d.max(-d - 11.0)
    };
    c.shape(body, ring, |x, y, d| {
        let across = if d > -5.5 { 1.08 } else { 0.8 };
        let along = if (x - body.center().x).abs() / AW > (y - body.center().y).abs() / AH { brushed(y, x, grey(176.0)) } else { brushed(x, y, grey(176.0)) };
        mul(along, across)
    });
    c.bevel(body, ring, 2.0, 0.5);
    for i in 0..13 {
        let x = 34.0 + 29.33 * i as f32;
        for y in [6.0, AH - 6.0] {
            c.rivet(x, y, 1.6, grey(190.0));
        }
    }
    for y in [76.0, 104.0, 132.0] {
        c.rivet(6.0, y, 1.6, grey(190.0));
        c.rivet(AW - 6.0, y, 1.6, grey(190.0));
    }
    // Lueur derrière la grille perforée.
    let front = rc(17.0, 17.0, AW - 17.0, AH - 17.0);
    recess(c, front, |x, y| {
        let g = (-((x - AW / 2.0) / 150.0).powi(2) - ((y - 110.0) / 50.0).powi(2)).exp();
        mesh(x, y, [64.0, 76.0, 80.0], mix3([5.0, 9.0, 11.0], [20.0, 150.0, 150.0], g))
    }, [92.0, 100.0, 104.0], 6.0);
    // Plaques des boutons et du titre.
    for r in [rc(28.0, 60.0, 90.0, 158.0), rc(AW - 90.0, 60.0, AW - 28.0, 158.0), rc(28.0, 24.0, AW - 28.0, 52.0)] {
        faceplate(c, r, |x, y| brushed(x, y, [44.0, 50.0, 54.0]));
        for (x, y) in [(r.left() + 5.0, r.top() + 5.0), (r.right() - 5.0, r.top() + 5.0), (r.left() + 5.0, r.bottom() - 5.0), (r.right() - 5.0, r.bottom() - 5.0)] {
            c.rivet(x, y, 1.3, grey(170.0));
        }
    }
    // Écran : grille et onde.
    let scr = rc(104.0, 64.0, AW - 104.0, 154.0);
    let bez = scr.expand(4.0);
    faceplate(c, bez, |x, y| brushed(x, y, grey(120.0)));
    let f = move |x: f32, y: f32| sd_rect(x, y, scr, 5.0);
    c.shape(scr, f, |x, y, d| {
        let (u, v) = ((x - 210.0) / 106.0, (y - 109.0) / 45.0);
        let mut col = mix3([6.0, 40.0, 42.0], [2.0, 10.0, 12.0], (u * u + v * v) * 0.7);
        let grid = ((x - 210.0).rem_euclid(15.0) < 0.5) || ((y - 109.0).rem_euclid(15.0) < 0.5);
        if grid {
            col = mix3(col, [40.0, 130.0, 130.0], 0.35);
        }
        let env = (-(u * 1.5).powi(2)).exp();
        let w = |x: f32| 104.0 + env * (12.0 * ((x - 210.0) * 0.17).sin() + 5.0 * ((x - 210.0) * 0.41).sin());
        let slope = (w(x + 0.5) - w(x - 0.5)).abs();
        let e = (y - w(x)).abs() / (1.0 + slope * slope).sqrt();
        col = mix3(col, [30.0, 200.0, 190.0], 0.7 * (-e / 3.0).exp());
        col = mix3(col, [210.0, 255.0, 246.0], 1.0 - smooth(0.4, 1.0, e));
        mul(col, if d > -3.0 { 0.6 } else { 1.0 })
    });
    c.paint(scr, |x, y| {
        let band = (x - 150.0 + (y - 64.0) * 0.7) / 34.0;
        (grey(255.0), if f(x, y) < 0.0 { 0.07 * (1.0 - smooth(0.7, 1.0, band.abs())) } else { 0.0 })
    });
    // Coins boule.
    for (x, y) in [(9.0, 9.0), (AW - 9.0, 9.0), (9.0, AH - 9.0), (AW - 9.0, AH - 9.0)] {
        let bb = Rect::from_center_size(pos2(x, y), Vec2::splat(30.0));
        let ball = move |u: f32, v: f32| (u - x).hypot(v - y) - 12.5;
        c.shadow(bb, ball, (1.5, 2.6), 3.0, 0.7);
        c.shape(bb, ball, |u, v, _| {
            let (dx, dy) = ((u - x) / 12.5, (v - y) / 12.5);
            let nz = (1.0 - dx * dx - dy * dy).max(0.0).sqrt();
            let l = (-0.4 * dx - 0.65 * dy + 0.65 * nz).max(0.0);
            grey(46.0 + 150.0 * l + 120.0 * l.powi(18))
        });
    }
}

/// Crâne d'acier, emblème du baffle haut gain.
fn skull(c: &mut Canvas, at: (f32, f32), k: f32) {
    let f = move |x: f32, y: f32| {
        let (u, v) = (((x - at.0) / k).abs(), (y - at.1) / k);
        let dome = (u / 1.0).hypot((v + 0.25) / 0.95) - 1.0;
        let jaw = sd_rect(u, v, rc(-0.56, 0.2, 0.56, 1.22), 0.18);
        let bone = dome.min(jaw);
        let eye = 0.31 - ((u - 0.43) / 1.05).hypot((v + 0.05 - (u - 0.43) * 0.35) / 0.92);
        let nose = -sd_convex(u, v, &[(0.0, 0.26), (0.15, 0.56), (-0.15, 0.56)]);
        let teeth = if (0.8..1.08).contains(&v) { 0.035 - (u.rem_euclid(0.22) - 0.11).abs() } else { -1.0 };
        bone.max(eye).max(nose).max(teeth) * k
    };
    let bb = Rect::from_center_size(pos2(at.0, at.1), Vec2::splat(k * 2.7));
    c.shadow(bb, move |x, y| (x - at.0).hypot(y - at.1) - k * 1.15, (0.6, 1.4), k * 0.5, 0.85);
    c.shape(bb, f, |x, y, _| {
        let t = (y - at.1) / k * 0.42 + 0.5 + 0.1 * (x - at.0) / k;
        mul([1.0, 0.98, 0.95], 60.0 + 0.7 * chrome(t))
    });
    c.bevel(bb, f, k * 0.16, 0.65);
}

/// Baffle 2×12 assorti à l'ampli branché.
fn cabinet(c: &mut Canvas, style: u8) {
    let (w, h) = (200.0, 204.0);
    let body = rc(0.0, 0.0, w, h);
    let (cover, grain, metal, pipe): (C3, f32, C3, C3) = match style {
        0 => ([52.0, 52.0, 56.0], 2.3, grey(212.0), [206.0, 210.0, 214.0]),
        1 => ([148.0, 26.0, 24.0], 2.8, GOLD, GOLD),
        2 => ([40.0, 38.0, 40.0], 3.4, [112.0, 112.0, 118.0], [120.0, 120.0, 126.0]),
        _ => ([40.0, 46.0, 50.0], 1.2, grey(180.0), [92.0, 100.0, 104.0]),
    };
    shell(c, body, 8.0, |x, y| tolex(x, y, cover, grain), metal, false);
    let front = rc(13.0, 12.0, w - 13.0, 154.0);
    // Haut-parleurs devinés derrière la toile.
    let cones = |x: f32, y: f32| {
        let r = (x - w / 2.0).hypot(y - 48.0).min((x - w / 2.0).hypot(y - 118.0));
        let ring = 1.0 - 0.28 * (-((r - 32.0) / 1.6).powi(2)).exp();
        let cone = if r < 32.0 { 0.52 + 0.2 * (r / 32.0) } else { 0.94 };
        let cap = if r < 11.0 { 0.12 * (1.0 - r / 11.0) } else { 0.0 };
        (cone + cap) * ring
    };
    recess(c, front, |x, y| {
        let k = cones(x, y);
        match style {
            0 => mul(cloth_silver(x, y), k),
            1 => mul(cloth_pepper(x, y), 0.25 + 0.8 * k),
            2 => mesh(x, y, [84.0, 85.0, 90.0], mul([40.0, 34.0, 34.0], k * 0.7)),
            _ => mesh(x, y, [64.0, 76.0, 80.0], mul([18.0, 84.0, 86.0], k * 0.8)),
        }
    }, pipe, 7.0);
    if style == 2 {
        skull(c, (w / 2.0, 80.0), 27.0);
    }
    let plate = rc(13.0, 160.0, w - 13.0, 199.0);
    faceplate(c, plate, |x, y| match style {
        1 => brushed(x, y, GOLD),
        0 => brushed(x, y, [34.0, 35.0, 40.0]),
        2 => mul([34.0, 31.0, 33.0], 0.7 + 0.6 * fbm(x * 0.12, y * 0.12)),
        _ => brushed(x, y, [44.0, 50.0, 54.0]),
    });
    corners(c, body, 8.0, 19.0, metal, mul(metal, 0.95));
}

// ---------------------------------------------------------------- pédales

/// Langues de feu « hot-rod » montant du bas ; renvoie l'intensité (< 0 : dehors).
fn flames(x: f32, y: f32, bottom: f32, height: f32, pitch: f32, seed: i32) -> f32 {
    let t = (bottom - y) / height;
    let sway = (y * 0.075 + seed as f32).sin() * 9.0 * t + (y * 0.16 + seed as f32 * 2.0).sin() * 3.0 * t;
    let u = (x + sway) / pitch;
    // Union douce : les creux entre deux langues restent arrondis.
    let mut sum = 0.0f32;
    for i in (u.floor() as i32 - 2)..=(u.floor() as i32 + 2) {
        let tall = 0.6 + 0.5 * hash(i, seed);
        let off = (u - i as f32 - 0.5).abs() / 0.78;
        sum += (18.0 * tall * (1.0 - off.powf(0.85))).exp();
    }
    sum.ln() / 18.0 - t
}

/// Distance approchée au contour des flammes, pour un filet d'épaisseur égale.
fn flame_edge(f: impl Fn(f32, f32) -> f32, x: f32, y: f32) -> f32 {
    let (v, e) = (f(x, y), 0.25);
    v.abs() / ((f(x + e, y) - v) / e).hypot((f(x, y + e) - v) / e).max(1e-4)
}

/// Bobine de magnétophone.
fn reel(c: &mut Canvas, x: f32, y: f32, r: f32) {
    let bb = Rect::from_center_size(pos2(x, y), Vec2::splat(r * 2.0));
    let disc = move |u: f32, v: f32| (u - x).hypot(v - y) - r;
    c.shadow(bb, disc, (0.8, 1.6), 2.4, 0.7);
    c.shape(bb, disc, |u, v, d| {
        let (dx, dy) = (u - x, v - y);
        let q = (d + r) / r;
        let a = (dy.atan2(dx) + 0.4).rem_euclid(2.0 * PI / 3.0) - PI / 3.0;
        let hole = (q * a.cos() - 0.56).hypot(q * a.sin()) < 0.25;
        if q < 0.12 {
            grey(40.0)
        } else if hole {
            mul([70.0, 36.0, 20.0], 0.7 + 0.5 * noise(q * 60.0, 1.0))
        } else {
            mul([232.0, 228.0, 218.0], spun(dx, dy) * 0.86)
        }
    });
    c.bevel(bb, disc, 1.2, 0.5);
}

fn stomp(c: &mut Canvas, kind: Kind) {
    let sz = size(kind);
    let (w, h) = (sz.x, sz.y);
    let body = rc(0.0, 0.0, w, h);
    let m = w / 2.0;
    let shape: Box<dyn Fn(f32, f32) -> f32> = match kind {
        Kind::Fx(Node::Gate) => Box::new(move |x, y| sd_cut(x, y, body, 13.0)),
        Kind::Fx(Node::Chorus) => Box::new(move |x, y| sd_rect(x, y, body, 20.0)),
        Kind::Fx(Node::Eq) | Kind::Tuner => Box::new(move |x, y| sd_rect(x, y, body, 6.0)),
        Kind::Fx(Node::Reverb) => Box::new(move |x, y| sd_cut(x, y, body, 7.0)),
        _ => Box::new(move |x, y| sd_rect(x, y, body, 11.0)),
    };
    let sdf = &*shape;
    c.shadow(body, sdf, (3.0, 6.0), 7.0, 0.65);
    let mut worn = 0.55;
    let mut gloss = 0.12;
    match kind {
        // Peinture noire craquelée, repose-pied en tôle larmée.
        Kind::Tuner => {
            c.shape(body, sdf, |x, y, _| {
                if y > 139.0 {
                    tread(x, y, [120.0, 122.0, 128.0])
                } else {
                    tolex(x, y, [46.0, 47.0, 52.0], 1.5)
                }
            });
            c.paint(rc(0.0, 137.0, w, 140.5), |x, y| (grey(if y < 139.0 { 175.0 } else { 20.0 }), if sdf(x, y) < 0.0 { 0.9 } else { 0.0 }));
            let bez = rc(10.0, 12.0, w - 10.0, 100.0);
            let f = move |x: f32, y: f32| sd_rect(x, y, bez, 7.0);
            c.shadow(bez, f, (0.8, 1.6), 2.4, 0.7);
            c.shape(bez, f, |_, y, _| grey(chrome((y - 12.0) / 88.0) * 0.9));
            c.bevel(bez, f, 2.0, 0.6);
            worn = 0.4;
            gloss = 0.05;
        }
        // Acier d'usine et bandes de danger.
        Kind::Fx(Node::Gate) => {
            c.shape(body, sdf, |x, y, _| {
                if y > 134.0 {
                    let k = ((x + y) / 13.0).rem_euclid(2.0);
                    let edge = smooth(0.0, 0.05, k) * (1.0 - smooth(1.0, 1.05, k));
                    mix3([24.0, 23.0, 22.0], [240.0, 184.0, 22.0], edge)
                } else {
                    brushed(x, y, [82.0, 86.0, 92.0])
                }
            });
            c.paint(rc(0.0, 131.0, w, 135.0), |x, y| (mul(grey(150.0), 1.3 - (y - 131.0) * 0.25), if sdf(x, y) < 0.0 { 1.0 } else { 0.0 }));
            for i in 0..7 {
                c.rivet(14.0 + 18.0 * i as f32, 126.0, 1.9, grey(160.0));
            }
            worn = 0.95;
        }
        // Bleu pailleté de muscle car, doubles bandes noires.
        Kind::Fx(Node::Comp) => {
            c.shape(body, sdf, |x, y, _| {
                let r = ((x - m) / 90.0).hypot((y - 80.0) / 130.0);
                let base = mix3([30.0, 104.0, 226.0], [6.0, 22.0, 84.0], r);
                let flake = hash((x * 2.2) as i32, (y * 2.2) as i32);
                let col = mul(base, 0.8 + 0.4 * flake + if flake > 0.975 { 1.1 } else { 0.0 });
                let b = (x - m).abs();
                let stripe = smooth(3.4, 3.8, b) * (1.0 - smooth(21.0, 21.4, b));
                let pin = smooth(23.0, 23.3, b) * (1.0 - smooth(24.2, 24.5, b));
                mix3(mix3(col, [12.0, 13.0, 18.0], stripe), CREAM, pin)
            });
            gloss = 0.24;
        }
        // Laque noire et flammes.
        Kind::Fx(Node::Drive) => {
            c.shape(body, sdf, |x, y, _| {
                let r = ((x - m) / 90.0).hypot((y - 70.0) / 130.0);
                let base = mix3([64.0, 12.0, 14.0], [16.0, 6.0, 8.0], r);
                let fb = |x: f32, y: f32| flames(x + 11.0, y, h, 128.0, 30.0, 5);
                let ff = |x: f32, y: f32| flames(x, y, h, 100.0, 34.0, 2);
                let (back, front) = (fb(x, y), ff(x, y));
                let mut col = base;
                if back > 0.0 {
                    col = mix3([120.0, 14.0, 10.0], [206.0, 44.0, 12.0], back * 2.2);
                }
                if front > 0.0 {
                    col = ramp(&[(0.0, [236.0, 60.0, 12.0]), (0.25, [255.0, 132.0, 20.0]), (0.6, [255.0, 206.0, 60.0]), (1.0, [255.0, 240.0, 170.0])], front * 1.7);
                }
                // Filet peint à la main sur le contour.
                let pin = flame_edge(ff, x, y) < 0.7 || (front < 0.0 && flame_edge(fb, x, y) < 0.45);
                if pin { [255.0, 236.0, 190.0] } else { col }
            });
            gloss = 0.22;
        }
        // Fuselage de bombardier : aluminium nu, rivets, éclair ailé peint au pochoir.
        Kind::Fx(Node::Eq) => {
            c.shape(body, sdf, |x, y, _| {
                let tone = if y < 100.0 { 1.0 } else if x < m { 0.93 } else { 0.97 };
                let stain = 0.09 * smooth(0.5, 0.8, fbm(x * 0.05, y * 0.03 + 4.0));
                mul(brushed(y, x, [190.0, 192.0, 194.0]), tone - stain)
            });
            let faded = |x: f32, y: f32| 0.72 + 0.28 * smooth(0.3, 0.5, fbm(x * 0.35, y * 0.35));
            let at = (m, 161.0);
            let red = [186.0, 30.0, 24.0];
            // Ailes : trois plumes de plus en plus courtes.
            c.paint(body, |x, y| {
                let u = (x - m).abs();
                let mut d = 9.0f32;
                for i in 0..3 {
                    let (top, len) = (146.0 + 11.0 * i as f32, 64.0 - 8.0 * i as f32);
                    d = d.min(sd_convex(u, y, &[(20.0, top + 1.0), (len, top - 5.0), (len - 7.0, top + 7.0), (20.0, top + 9.0)]));
                }
                let col = if d < -1.1 { red } else { [24.0, 24.0, 28.0] };
                (col, if d < 0.0 { 0.94 * faded(x, y) } else { 0.0 })
            });
            let area = rc(m - 38.0, 123.0, m + 38.0, 199.0);
            for (r, col) in [(35.0, [24.0, 24.0, 28.0]), (32.5, CREAM), (28.5, [24.0, 24.0, 28.0])] {
                c.shape(area, move |x, y| (x - at.0).hypot(y - at.1) - r, |x, y, _| mix3([176.0, 178.0, 182.0], col, faded(x, y)));
            }
            let bolt = move |x: f32, y: f32| {
                let (u, v) = (x - at.0, y - at.1);
                sd_convex(u, v, &[(6.0, -36.0), (22.0, -36.0), (6.0, 4.0), (-16.0, 4.0)])
                    .min(sd_convex(u, v, &[(-6.0, -5.0), (18.0, -5.0), (-12.0, 32.0)]))
            };
            c.shape(area, move |x, y| bolt(x, y) - 1.8, |_, _, _| [20.0, 18.0, 20.0]);
            c.shape(area, bolt, |x, y, _| mix3([190.0, 180.0, 150.0], [252.0, 196.0, 30.0], faded(x, y)));
            for (a, b) in [((0.0, 100.0), (w, 100.0)), ((m, 100.0), (m, 124.0))] {
                let bb = Rect::from_two_pos(pos2(a.0, a.1), pos2(b.0, b.1)).expand(1.5);
                c.paint(bb, |x, y| (grey(if x + y > a.0 + a.1 + x.min(w) && y > 100.4 { 235.0 } else { 40.0 }), if sdf(x, y) < 0.0 { 0.7 * (1.0 - smooth(0.3, 0.9, sd_seg(x, y, a, b))) } else { 0.0 }));
            }
            for i in 0..11 {
                let x = 9.0 + 11.8 * i as f32;
                c.rivet(x, 96.0, 1.2, grey(186.0));
                c.rivet(x, 104.0, 1.2, grey(186.0));
            }
            worn = 0.3;
        }
        // Affiche psychédélique : vagues liquides.
        Kind::Fx(Node::Chorus) => {
            const POP: [C3; 5] = [[20.0, 70.0, 92.0], [44.0, 178.0, 186.0], [246.0, 232.0, 190.0], [244.0, 146.0, 54.0], [222.0, 60.0, 92.0]];
            c.shape(body, sdf, |x, y, _| {
                let line = 76.0 + 6.0 * (x * 0.09).sin();
                let teal = mix3([20.0, 84.0, 104.0], [12.0, 48.0, 66.0], y / 90.0);
                if y < line {
                    return teal;
                }
                let wx = 18.0 * (fbm(x * 0.022 + 3.0, y * 0.022) - 0.5) + 7.0 * (y * 0.07 + x * 0.03).sin();
                let wy = 26.0 * (fbm(x * 0.022 + 9.0, y * 0.022 + 5.0) - 0.5) + 6.0 * (x * 0.1).sin();
                let v = ((x + wx - m).hypot((y + wy - 176.0) * 0.9) / 11.5).max(0.0);
                let i = v.floor() as usize;
                let edge = smooth(0.92, 1.0, v.fract());
                let col = mix3(POP[i % 5], POP[(i + 1) % 5], edge);
                if y < line + 2.2 { CREAM } else { mul(col, 0.94 + 0.12 * (1.0 - v.fract())) }
            });
            gloss = 0.18;
        }
        // Écho à bande des années 50 : crème vieilli, cuir et bobines.
        Kind::Fx(Node::Delay) => {
            c.shape(body, sdf, |x, y, _| {
                if y > 134.0 {
                    tolex(x, y, [112.0, 66.0, 38.0], 2.4)
                } else {
                    let age = fbm(x * 0.05, y * 0.05);
                    let crackle = cells(x / 9.0, y / 9.0);
                    let fine = if crackle.1 - crackle.0 < 0.035 { 0.9 } else { 1.0 };
                    mul(mix3([238.0, 220.0, 176.0], [206.0, 176.0, 120.0], age), fine)
                }
            });
            c.paint(rc(0.0, 131.5, w, 135.0), |x, y| (mul(GOLD, 1.35 - (y - 131.5) * 0.22), if sdf(x, y) < 0.0 { 1.0 } else { 0.0 }));
            // Bande magnétique entre les bobines.
            c.paint(rc(20.0, 140.0, w - 20.0, 198.0), |x, y| {
                let d = sd_seg(x, y, (25.0, 183.6), (m, 196.0)).min(sd_seg(x, y, (m, 196.0), (w - 25.0, 183.6)));
                ([44.0, 22.0, 14.0], 1.0 - smooth(0.7, 1.2, d))
            });
            reel(c, 25.0, 164.0, 19.0);
            reel(c, w - 25.0, 164.0, 19.0);
            worn = 0.35;
        }
        // Nuit de cathédrale : vitraux allumés et lettrage en lames.
        _ => {
            c.shape(body, sdf, |x, y, _| {
                let night = mix3([66.0, 34.0, 104.0], [16.0, 9.0, 30.0], y / 130.0);
                let mist = fbm(x * 0.03, y * 0.05);
                let stone = mul([46.0, 40.0, 58.0], 0.7 + 0.5 * fbm(x * 0.3, y * 0.3));
                let joint = (y - 128.0).rem_euclid(12.0) < 0.7
                    || (x + if ((y - 128.0) / 12.0).floor() as i32 % 2 == 0 { 0.0 } else { 11.0 }).rem_euclid(22.0) < 0.7;
                let wall = if joint { mul(stone, 0.55) } else { stone };
                mix3(mul(night, 0.75 + 0.6 * mist), wall, smooth(118.0, 134.0, y))
            });
            for (cx, half, spring) in [(24.0, 14.0, 158.0), (w - 24.0, 14.0, 158.0), (m, 23.0, 164.0)] {
                let bb = rc(cx - half - 4.0, spring - 2.0 * half - 4.0, cx + half + 4.0, 195.0);
                let f = move |x: f32, y: f32| sd_arch(x - cx, y, half, spring, 191.0);
                c.paint(bb.expand(8.0), |x, y| ([190.0, 90.0, 255.0], if sdf(x, y) < 0.0 { 0.5 * (-f(x, y).max(0.0) / 5.0).exp() } else { 0.0 }));
                c.shape(bb, |x, y| f(x, y) - 2.4, |x, y, _| mul([120.0, 112.0, 136.0], 0.8 + 0.4 * noise(x, y)));
                c.bevel(bb, |x, y| f(x, y) - 2.4, 2.0, 0.5);
                c.shape(bb, f, |x, y, _| {
                    let (i, j) = (((x - cx) / 7.0).floor() as i32, ((y + (x - cx).abs() * 0.8) / 8.0).floor() as i32);
                    let pane: C3 = match (hash(i, j + cx as i32) * 5.0) as i32 {
                        0 => [255.0, 176.0, 70.0],
                        1 => [226.0, 60.0, 120.0],
                        2 => [96.0, 90.0, 240.0],
                        3 => [170.0, 80.0, 240.0],
                        _ => [80.0, 180.0, 230.0],
                    };
                    let lead = ((x - cx).rem_euclid(7.0) < 0.9) || ((y + (x - cx).abs() * 0.8).rem_euclid(8.0) < 0.9);
                    if lead { [16.0, 10.0, 24.0] } else { mul(pane, 0.75 + 0.4 * noise(x * 0.4, y * 0.4)) }
                });
            }
            blade_logo(c, "REVERB", (m, 91.0), 19.0, |t| {
                ramp(&[(0.0, [255.0, 250.0, 255.0]), (0.45, [206.0, 190.0, 226.0]), (0.55, [96.0, 66.0, 140.0]), (1.0, [214.0, 160.0, 255.0])], t)
            }, [150.0, 70.0, 255.0]);
            worn = 0.3;
        }
    }
    c.wear(body, sdf, worn, 1.0 + crate::catalog::Kind::rank(kind) as f32 * 3.7);
    c.bevel(body, sdf, 4.5, 0.5);
    c.finish(body, sdf, gloss);
    let e = if matches!(kind, Kind::Fx(Node::Gate)) { 13.0 } else { 9.0 };
    for (x, y) in [(e, e), (w - e, e), (e, h - e), (w - e, h - e)] {
        c.screw(x, y);
    }
}

/// Boîtiers d'entrée et de sortie : boîte de scène en fonte martelée.
fn stage_box(c: &mut Canvas, sz: Vec2) {
    let body = Rect::from_min_size(Pos2::ZERO, sz);
    let sdf = move |x: f32, y: f32| sd_rect(x, y, body, 8.0);
    c.shadow(body, sdf, (3.0, 6.0), 7.0, 0.65);
    c.shape(body, sdf, |x, y, _| {
        let h = |x: f32, y: f32| cells(x / 4.2, y / 4.2).0;
        let slope = h(x, y) - h(x - 0.6, y - 0.9);
        mul([70.0, 73.0, 80.0], 0.86 + 0.5 * slope + 0.2 * (fbm(x * 0.05, y * 0.05) - 0.5))
    });
    c.wear(body, sdf, 0.6, 8.0 + sz.x);
    c.bevel(body, sdf, 4.0, 0.5);
    c.finish(body, sdf, 0.08);
    let e = 8.0;
    for (x, y) in [(e, e), (sz.x - e, e), (e, sz.y - e), (sz.x - e, sz.y - e)] {
        c.screw(x, y);
    }
}

// ---------------------------------------------------------------- petites pièces

/// Bouton de rayon 15, vu de face ; l'index est dessiné à part.
fn knob(c: &mut Canvas, style: KnobStyle) {
    let o = PART;
    let bb = Rect::from_center_size(pos2(o, o), Vec2::splat(33.0));
    let ring = move |r: f32| move |x: f32, y: f32| (x - o).hypot(y - o) - r;
    c.shadow(bb, ring(15.0), (1.6, 3.6), 4.0, 0.75);
    // Flanc cannelé : éclairage selon l'angle.
    let flute = move |x: f32, y: f32, n: f32, base: C3| {
        let a = (y - o).atan2(x - o);
        let light = 0.75 - 0.45 * (0.42 * a.cos() + 0.9 * a.sin());
        mul(base, light * (0.75 + 0.45 * (a * n).cos()))
    };
    let turned = move |x: f32, y: f32, base: C3| mul(base, spun(x - o, y - o));
    match style {
        KnobStyle::Knurled => {
            c.shape(bb, ring(15.0), |x, y, _| flute(x, y, 40.0, grey(74.0)));
            c.shape(bb, ring(11.4), |x, y, d| if d > -0.8 { grey(150.0) } else { turned(x, y, grey(62.0)) });
        }
        KnobStyle::SilverTop => {
            c.shape(bb, ring(15.0), |x, y, d| {
                let gl = (1.0 - ((x - o + 5.0).hypot(y - o + 7.0) / 14.0)).max(0.0);
                grey(if d > -0.8 { 70.0 } else { 26.0 + 60.0 * gl })
            });
            c.shape(bb, ring(10.6), |x, y, _| flute(x, y, 22.0, grey(66.0)));
            c.shape(bb, ring(8.0), |x, y, d| if d > -0.6 { grey(110.0) } else { turned(x, y, grey(226.0)) });
        }
        KnobStyle::GoldTop => {
            c.shape(bb, ring(15.0), |x, y, _| flute(x, y, 26.0, grey(62.0)));
            c.shape(bb, ring(12.2), |_, _, _| grey(22.0));
            c.shape(bb, ring(10.2), |x, y, d| if d > -0.7 { [120.0, 84.0, 30.0] } else { turned(x, y, GOLD) });
        }
        KnobStyle::Cream => {
            c.shape(bb, ring(15.0), |x, y, _| flute(x, y, 20.0, [244.0, 226.0, 184.0]));
            c.shape(bb, ring(11.6), |x, y, _| {
                let l = 1.02 - 0.012 * ((x - o) * 0.5 + (y - o)) * 1.4;
                mul([240.0, 226.0, 192.0], l)
            });
            c.glow((o - 4.0, o - 5.0), 3.4, grey(255.0), 0.5);
        }
        KnobStyle::Chrome => {
            c.shape(bb, ring(15.0), |x, y, _| flute(x, y, 34.0, grey(190.0)));
            c.shape(bb, ring(12.4), |x, y, d| {
                if d > -0.7 { grey(70.0) } else { grey(chrome(((y - o) + 0.3 * (x - o)) / 27.0 + 0.5) * 0.92) }
            });
        }
        KnobStyle::Forge => {
            // Volant à huit crans, façon outillage.
            let gear = move |x: f32, y: f32| {
                let a = (y - o).atan2(x - o);
                (x - o).hypot(y - o) - 14.2 - 0.9 * (a * 8.0).cos().clamp(-0.6, 0.6)
            };
            c.shape(bb, gear, |x, y, _| flute(x, y, 0.0, grey(62.0)));
            c.bevel(bb, gear, 1.6, 0.6);
            c.shape(bb, ring(10.4), |x, y, d| if d > -1.0 { [150.0, 26.0, 16.0] } else { turned(x, y, grey(56.0)) });
        }
        KnobStyle::Chicken | KnobStyle::Bone => {
            let base = if style == KnobStyle::Bone { [226.0, 206.0, 164.0] } else { grey(52.0) };
            c.shape(bb, ring(14.2), |x, y, _| flute(x, y, 0.0, base));
            c.shape(bb, ring(12.6), |x, y, _| mul(base, 0.86 - 0.012 * (y - o) - 0.006 * (x - o)));
        }
    }
    c.bevel(bb, ring(15.0), 1.2, if matches!(style, KnobStyle::Forge | KnobStyle::Chicken | KnobStyle::Bone) { 0.0 } else { 0.4 });
}

/// Interrupteur au pied : écrou hexagonal et poussoir chromé.
fn switch(c: &mut Canvas) {
    let o = PART;
    let bb = Rect::from_center_size(pos2(o, o), Vec2::splat(38.0));
    let hex = move |x: f32, y: f32| {
        let (u, v) = ((x - o).abs(), (y - o).abs());
        (u * 0.866 + v * 0.5).max(v) - 15.4
    };
    c.shadow(bb, hex, (1.4, 3.0), 4.0, 0.8);
    c.shape(bb, hex, |x, y, _| brushed(x, y, grey(150.0)));
    c.bevel(bb, hex, 2.0, 0.6);
    let disc = |r: f32| move |x: f32, y: f32| (x - o).hypot(y - o) - r;
    c.shape(bb, disc(13.6), |_, _, d| grey(60.0 + 60.0 * (-d / 2.0).min(1.0)));
    c.shadow(bb, disc(11.2), (0.8, 1.8), 2.0, 0.8);
    c.shape(bb, disc(11.6), |x, y, _| {
        let (dx, dy) = ((x - o) / 11.6, (y - o) / 11.6);
        let r = dx.hypot(dy);
        let l = chrome((dy + 0.25 * dx) * 0.42 + 0.5);
        grey(mix(l, 232.0 - 60.0 * dy, 1.0 - smooth(0.62, 0.8, r)))
    });
    c.bevel(bb, disc(11.6), 1.6, 0.5);
    c.glow((o - 3.4, o - 4.0), 2.8, grey(255.0), 0.75);
}

/// Collerette chromée des voyants (le verre est dessiné à part).
fn lamp(c: &mut Canvas) {
    let o = PART;
    let bb = Rect::from_center_size(pos2(o, o), Vec2::splat(33.0));
    let disc = |r: f32| move |x: f32, y: f32| (x - o).hypot(y - o) - r;
    c.shadow(bb, disc(15.0), (1.0, 2.6), 4.0, 0.7);
    c.shape(bb, disc(15.0), |x, y, _| grey(chrome(((y - o) + 0.4 * (x - o)) / 34.0 + 0.5)));
    c.bevel(bb, disc(15.0), 2.0, 0.5);
    c.shape(bb, disc(11.2), |_, _, _| grey(16.0));
}

fn socket(c: &mut Canvas) {
    let o = PART;
    let bb = Rect::from_center_size(pos2(o, o), Vec2::splat(33.0));
    let hex = move |x: f32, y: f32| {
        let (u, v) = ((x - o).abs(), (y - o).abs());
        (u * 0.5 + v * 0.866).max(u) - 13.4
    };
    c.shadow(bb, hex, (1.0, 2.4), 4.0, 0.7);
    c.shape(bb, hex, |x, y, _| brushed(x, y, grey(158.0)));
    c.bevel(bb, hex, 2.2, 0.6);
    let disc = |r: f32| move |x: f32, y: f32| (x - o).hypot(y - o) - r;
    c.shape(bb, disc(10.4), |x, y, _| grey(210.0 * spun(x - o, y - o)));
    c.shape(bb, disc(6.6), |_, y, _| grey(8.0 + 2.0 * (y - o).max(0.0)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_opaque_inside() {
        for (img, levels) in render_all() {
            let im = &levels[0];
            let mid = im.pixels()[im.resolution()[1] / 2 * im.resolution()[0] + im.resolution()[0] / 2];
            assert_eq!(mid.a(), 255, "{img:?}");
            if let Ok(dir) = std::env::var("GEAR_DUMP") {
                let mut out = format!("P6 {} {} 255\n", im.resolution()[0], im.resolution()[1]).into_bytes();
                for p in im.pixels() {
                    let k = 255 - p.a() as u32;
                    out.extend([p.r() as u32 + 110 * k / 255, p.g() as u32 + 72 * k / 255, p.b() as u32 + 42 * k / 255].map(|v| v.min(255) as u8));
                }
                let name: String = format!("{img:?}").chars().filter(|c| c.is_alphanumeric()).collect();
                std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
            }
        }
    }
}
