use crate::filters::{OnePole, Smooth};
use crate::{ChorusParams, DelayParams};

/// Ligne à retard circulaire avec interpolation d'Hermite.
struct Line {
    buf: Vec<f32>,
    pos: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.next_power_of_two()], pos: 0 }
    }
    #[inline]
    fn push(&mut self, x: f32) {
        self.pos = (self.pos + 1) & (self.buf.len() - 1);
        self.buf[self.pos] = x;
    }
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let d = delay.clamp(1.0, (self.buf.len() - 4) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let at = |k: usize| self.buf[self.pos.wrapping_sub(k) & (self.buf.len() - 1)];
        let (a, b, c, e) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let c1 = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * e;
        let c3 = 0.5 * (e - a) + 1.5 * (b - c);
        ((c3 * f + c2) * f + c1) * f + b
    }
}

/// Chorus : deux voix en quadrature, pour une image stéréo large.
pub struct Chorus {
    sr: f32,
    line: Line,
    phase: f32,
    inc: f32,
    depth: Smooth,
    mix: Smooth,
}

impl Chorus {
    pub fn new(sr: f32) -> Self {
        let mut c = Self {
            sr,
            line: Line::new((sr * 0.03) as usize),
            phase: 0.0,
            inc: 0.0,
            depth: Smooth::new(0.0, sr, 50.0),
            mix: Smooth::new(0.0, sr, 30.0),
        };
        c.set(&ChorusParams::default());
        c
    }
    pub fn set(&mut self, p: &ChorusParams) {
        self.inc = p.rate_hz / self.sr;
        self.depth.set(p.depth * 0.004 * self.sr);
        self.mix.set(if p.on { p.mix } else { 0.0 });
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.line.push(0.5 * (l + r));
        let mix = self.mix.next();
        let depth = self.depth.next();
        self.phase = (self.phase + self.inc).fract();
        if self.mix.is_off() {
            return (l, r);
        }
        let a = std::f32::consts::TAU * self.phase;
        let base = 0.007 * self.sr;
        let wl = self.line.read(base + depth * a.sin());
        let wr = self.line.read(base + depth * a.cos());
        let dry = 1.0 - 0.5 * mix;
        (l * dry + wl * mix, r * dry + wr * mix)
    }
}

/// Delay avec répétitions de plus en plus sombres, comme une bande.
pub struct Delay {
    sr: f32,
    lines: [Line; 2],
    tone: [OnePole; 2],
    low_cut: [OnePole; 2],
    time: f32,
    target: f32,
    feedback: Smooth,
    mix: Smooth,
    send: Smooth,
}

impl Delay {
    pub const MAX_MS: f32 = 1500.0;

    pub fn new(sr: f32) -> Self {
        let line = || Line::new((sr * (Self::MAX_MS / 1000.0 + 0.1)) as usize);
        let mut d = Self {
            sr,
            lines: [line(), line()],
            tone: [OnePole::new(sr, 3000.0); 2],
            low_cut: [OnePole::new(sr, 90.0); 2],
            time: 0.0,
            target: 0.0,
            feedback: Smooth::new(0.0, sr, 30.0),
            mix: Smooth::new(0.0, sr, 30.0),
            send: Smooth::new(0.0, sr, 30.0),
        };
        d.set(&DelayParams::default());
        d.time = d.target;
        d
    }
    pub fn set(&mut self, p: &DelayParams) {
        self.target = p.time_ms.clamp(20.0, Self::MAX_MS) * self.sr / 1000.0;
        self.feedback.set(p.feedback.clamp(0.0, 0.95));
        self.mix.set(p.mix);
        // Coupé, il finit ses répétitions au lieu de s'arrêter net.
        self.send.set(if p.on { 1.0 } else { 0.0 });
        for t in &mut self.tone {
            t.set(self.sr, 1200.0 * 8f32.powf(p.tone));
        }
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.time += (self.target - self.time) * (8.0 / self.sr);
        let (fb, mix, send) = (self.feedback.next(), self.mix.next(), self.send.next());
        let mut out = [l, r];
        for (c, o) in out.iter_mut().enumerate() {
            // Léger décalage à droite pour ouvrir le son.
            let wet = self.lines[c].read(self.time * (1.0 + 0.012 * c as f32));
            let wet = self.tone[c].lp(wet);
            let repeat = self.low_cut[c].hp(wet) * fb;
            self.lines[c].push(*o * send + repeat);
            *o += wet * mix;
        }
        (out[0], out[1])
    }
}
