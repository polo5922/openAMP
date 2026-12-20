use crate::filters::{Biquad, Coefs, OnePole, Smooth};
use crate::oversample::Oversampler4;
use crate::{db_to_lin, AmpParams, Channel};

/// Circuit de tonalité passif à trois boutons (modèle de D. Yeh), avec les vraies
/// valeurs de composants : les boutons interagissent comme sur l'ampli réel.
struct ToneStack {
    parts: [f64; 7],
    b: [f64; 4],
    a: [f64; 3],
    z: [f64; 3],
}

const BRITISH: [f64; 7] = [220e3, 1e6, 25e3, 33e3, 470e-12, 22e-9, 22e-9];
const AMERICAN: [f64; 7] = [250e3, 1e6, 25e3, 56e3, 250e-12, 20e-9, 20e-9];

impl ToneStack {
    fn new() -> Self {
        Self { parts: BRITISH, b: [0.0; 4], a: [0.0; 3], z: [0.0; 3] }
    }

    fn set(&mut self, sr: f64, bass: f32, mid: f32, treble: f32) {
        let [r1, r2, r3, r4, c1, c2, c3] = self.parts;
        let t = treble as f64;
        let m = mid as f64;
        // Potentiomètre logarithmique.
        let l = ((bass as f64 - 1.0) * 3.4).exp();
        let c123 = c1 * c2 * c3;

        let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + c1 * r3 + c2 * r3;
        let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            + c1 * c2 * r1 * r3
            + c1 * c2 * r3 * r4
            + c1 * c3 * r3 * r4;
        let b3 = l * m * c123 * (r1 * r2 * r3 + r2 * r3 * r4)
            + (m - m * m) * c123 * (r1 * r3 * r3 + r3 * r3 * r4)
            + t * (1.0 - m) * c123 * r1 * r3 * r4
            + t * l * c123 * r1 * r2 * r4;
        let a1 = c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4 + m * c3 * r3 + l * (c1 * r2 + c2 * r2);
        let a2 = m * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
            + c1 * c2 * r1 * r4
            + c1 * c3 * r1 * r4
            + c1 * c2 * r3 * r4
            + c1 * c2 * r1 * r3
            + c1 * c3 * r3 * r4
            + c2 * c3 * r3 * r4;
        let a3 = l * m * c123 * (r1 * r2 * r3 + r2 * r3 * r4)
            - m * m * c123 * (r1 * r3 * r3 + r3 * r3 * r4)
            + m * c123 * (r3 * r3 * r4 + r1 * r3 * r3 - r1 * r3 * r4)
            + l * c123 * r1 * r2 * r4
            + c123 * r1 * r3 * r4;

        // Transformation bilinéaire.
        let c = 2.0 * sr;
        let (k1, k2, k3) = (c, c * c, c * c * c);
        let poly = |p0: f64, p1: f64, p2: f64, p3: f64| {
            [
                p0 + p1 * k1 + p2 * k2 + p3 * k3,
                3.0 * p0 + p1 * k1 - p2 * k2 - 3.0 * p3 * k3,
                3.0 * p0 - p1 * k1 - p2 * k2 + 3.0 * p3 * k3,
                p0 - p1 * k1 + p2 * k2 - p3 * k3,
            ]
        };
        let num = poly(0.0, b1, b2, b3);
        let den = poly(1.0, a1, a2, a3);
        self.b = num.map(|v| v / den[0]);
        self.a = [den[1] / den[0], den[2] / den[0], den[3] / den[0]];
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y + self.z[2];
        self.z[2] = self.b[3] * x - self.a[2] * y;
        y as f32
    }
}

/// Étage de triode : compression douce d'un côté, coupure plus franche de l'autre.
#[derive(Clone, Copy)]
struct Triode {
    coupling: OnePole,
    miller: OnePole,
    bias: f32,
}

impl Triode {
    fn new(sr: f32, low_cut: f32, high_cut: f32, bias: f32) -> Self {
        Self { coupling: OnePole::new(sr, low_cut), miller: OnePole::new(sr, high_cut), bias }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let v = x + self.bias;
        let y = if v > 0.0 { v.tanh() } else { 1.4 * (v / 1.4).tanh() };
        self.miller.lp(self.coupling.hp(y))
    }
}

pub struct Amp {
    sr: f32,
    channel: Channel,
    os: Oversampler4,
    input_hp: OnePole,
    bright: Biquad,
    stages: [Triode; 3],
    stage_count: usize,
    interstage: f32,
    tone: ToneStack,
    tone_makeup: f32,
    power_lp: OnePole,
    out_dc: Biquad,
    presence: Biquad,
    gain: Smooth,
    master: Smooth,
    level: f32,
}

impl Amp {
    pub fn new(sr: f32) -> Self {
        let hi = sr * 4.0;
        let mut a = Self {
            sr,
            channel: Channel::Crunch,
            os: Oversampler4::default(),
            input_hp: OnePole::new(sr, 60.0),
            bright: Biquad::new(Coefs::IDENTITY),
            stages: [Triode::new(hi, 30.0, 12000.0, 0.1); 3],
            stage_count: 2,
            interstage: 1.0,
            tone: ToneStack::new(),
            tone_makeup: 1.0,
            power_lp: OnePole::new(hi, 11000.0),
            out_dc: Biquad::new(Coefs::highpass(sr, 25.0, 0.707)),
            presence: Biquad::new(Coefs::IDENTITY),
            gain: Smooth::new(1.0, sr, 20.0),
            master: Smooth::new(1.0, sr, 20.0),
            level: 1.0,
        };
        a.set_channel(Channel::Crunch);
        a.set(&AmpParams::default());
        a
    }

    pub fn channel(&self) -> Channel {
        self.channel
    }

    /// Change de circuit et remet les étages à zéro : à faire sortie coupée.
    pub fn set_channel(&mut self, channel: Channel) {
        let hi = self.sr * 4.0;
        self.channel = channel;
        let (count, cut, inter, low, parts, makeup, level) = match channel {
            Channel::Clean => (1, 40.0, 1.0, 20.0, AMERICAN, 7.0, 1.4),
            Channel::Crunch => (2, 70.0, 3.5, 60.0, BRITISH, 2.6, 0.55),
            Channel::Lead => (3, 110.0, 5.0, 120.0, BRITISH, 2.6, 0.5),
        };
        self.stage_count = count;
        self.interstage = inter;
        self.tone.parts = parts;
        self.tone_makeup = makeup;
        self.level = level;
        self.input_hp.set(self.sr, cut);
        self.stages = [
            Triode::new(hi, low, 14000.0, 0.12),
            Triode::new(hi, low, 10000.0, -0.2),
            Triode::new(hi, low, 8000.0, 0.15),
        ];
    }

    pub fn set(&mut self, p: &AmpParams) {
        let (min, range) = match self.channel {
            Channel::Clean => (-6.0, 24.0),
            Channel::Crunch => (6.0, 32.0),
            Channel::Lead => (14.0, 34.0),
        };
        self.gain.set(db_to_lin(min + range * p.gain));
        // Comme le condensateur « bright » : plus d'aigus quand le gain est bas.
        self.bright.c = Coefs::high_shelf(self.sr, 1800.0, 6.0 * (1.0 - p.gain));
        self.tone.set(self.sr as f64 * 4.0, p.bass, p.mid, p.treble);
        self.master.set(db_to_lin(-24.0 + 36.0 * p.master));
        self.presence.c = Coefs::high_shelf(self.sr, 3200.0, -6.0 + 12.0 * p.presence);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = self.bright.tick(self.input_hp.hp(x)) * self.gain.next();
        let master = self.master.next();
        let Self { os, stages, stage_count, interstage, tone, tone_makeup, power_lp, .. } = self;
        let y = os.tick(x, |mut v| {
            for (i, s) in stages[..*stage_count].iter_mut().enumerate() {
                if i > 0 {
                    v *= *interstage;
                }
                v = s.tick(v);
            }
            let v = tone.tick(v) * *tone_makeup * master;
            // Push-pull : écrêtage symétrique, plus progressif que les triodes.
            power_lp.lp(v / (1.0 + v * v).sqrt())
        });
        self.presence.tick(self.out_dc.tick(y)) * self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_stack_is_stable_everywhere() {
        for parts in [BRITISH, AMERICAN] {
            for i in 0..125 {
                let k = |n: u32| (n % 5) as f32 / 4.0;
                let mut t = ToneStack::new();
                t.parts = parts;
                t.set(192000.0, k(i), k(i / 5), k(i / 25));
                let mut last = t.tick(1.0);
                for _ in 0..400_000 {
                    last = t.tick(0.0);
                }
                assert!(last.abs() < 1e-4, "réglage {i} : {last}");
            }
        }
    }
}
