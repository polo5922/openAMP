use crate::filters::{OnePole, Smooth};
use crate::ReverbParams;

struct Ring {
    buf: Vec<f32>,
    pos: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], pos: 0 }
    }
    /// Échantillon écrit il y a `len` pas.
    #[inline]
    fn oldest(&self) -> f32 {
        self.buf[self.pos]
    }
    #[inline]
    fn push(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }
}

/// Réseau de 8 retards mélangés par une matrice de Hadamard, après diffusion.
pub struct Reverb {
    sr: f32,
    low_cut: OnePole,
    diffusers: [Ring; 4],
    lines: [Ring; 8],
    damp: [OnePole; 8],
    gains: [f32; 8],
    mix: Smooth,
    send: Smooth,
}

const LINES_MS: [f32; 8] = [31.71, 37.11, 40.23, 44.14, 48.97, 53.39, 59.31, 67.77];
const DIFFUSERS_MS: [f32; 4] = [4.77, 3.59, 12.73, 9.31];

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let ring = |ms: f32| Ring::new((sr * ms / 1000.0) as usize);
        let mut r = Self {
            sr,
            low_cut: OnePole::new(sr, 140.0),
            diffusers: DIFFUSERS_MS.map(ring),
            lines: LINES_MS.map(ring),
            damp: [OnePole::new(sr, 5000.0); 8],
            gains: [0.0; 8],
            mix: Smooth::new(0.0, sr, 30.0),
            send: Smooth::new(0.0, sr, 30.0),
        };
        r.set(&ReverbParams::default());
        r
    }
    pub fn set(&mut self, p: &ReverbParams) {
        // De 0,3 s (pièce) à 8 s (nappe).
        let rt60 = 0.3 * 27f32.powf(p.decay);
        for (g, ms) in self.gains.iter_mut().zip(LINES_MS) {
            *g = 10f32.powf(-3.0 * ms / 1000.0 / rt60);
        }
        for d in &mut self.damp {
            d.set(self.sr, 1500.0 * 8f32.powf(p.tone));
        }
        self.mix.set(p.mix);
        self.send.set(if p.on { 1.0 } else { 0.0 });
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mix, send) = (self.mix.next(), self.send.next());
        let mut x = self.low_cut.hp(0.5 * (l + r)) * send;
        for d in &mut self.diffusers {
            let z = d.oldest();
            let v = x - 0.6 * z;
            d.push(v);
            x = z + 0.6 * v;
        }
        let mut v = [0.0f32; 8];
        for i in 0..8 {
            v[i] = self.damp[i].lp(self.lines[i].oldest()) * self.gains[i];
        }
        let wet_l = v[0] - v[2] + v[4] - v[6];
        let wet_r = v[1] - v[3] + v[5] - v[7];
        for step in [4, 2, 1] {
            for i in 0..8 {
                if i & step == 0 {
                    let (a, b) = (v[i], v[i + step]);
                    v[i] = a + b;
                    v[i + step] = a - b;
                }
            }
        }
        const NORM: f32 = 0.353_553_4;
        for (i, line) in self.lines.iter_mut().enumerate() {
            let s = if i & 1 == 0 { x } else { -x };
            line.push(v[i] * NORM + s * 0.5);
        }
        (l + wet_l * mix, r + wet_r * mix)
    }
}
