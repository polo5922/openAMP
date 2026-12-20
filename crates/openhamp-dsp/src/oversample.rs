//! Suréchantillonnage x4 par demi-bandes IIR polyphasées : quelques échantillons
//! de retard seulement, là où un FIR linéaire en ajouterait des dizaines.

#[derive(Clone, Copy, Default)]
struct Allpass {
    x1: f32,
    y1: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32, a: f32) -> f32 {
        let y = self.x1 + a * (x - self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Clone)]
struct HalfBand<const N: usize> {
    a: [f32; N],
    b: [f32; N],
    sa: [Allpass; N],
    sb: [Allpass; N],
}

impl<const N: usize> HalfBand<N> {
    fn new(a: [f32; N], b: [f32; N]) -> Self {
        Self { a, b, sa: [Allpass::default(); N], sb: [Allpass::default(); N] }
    }
    #[inline]
    fn chain(s: &mut [Allpass; N], c: &[f32; N], mut x: f32) -> f32 {
        for i in 0..N {
            x = s[i].tick(x, c[i]);
        }
        x
    }
    #[inline]
    fn up(&mut self, x: f32) -> [f32; 2] {
        [Self::chain(&mut self.sa, &self.a, x), Self::chain(&mut self.sb, &self.b, x)]
    }
    #[inline]
    fn down(&mut self, x: [f32; 2]) -> f32 {
        0.5 * (Self::chain(&mut self.sa, &self.a, x[1]) + Self::chain(&mut self.sb, &self.b, x[0]))
    }
}

/// Près de Nyquist : bande de transition étroite, 70 dB de réjection.
const STEEP_A: [f32; 4] = [0.077_115_08, 0.482_070_63, 0.796_820_5, 0.941_251_4];
const STEEP_B: [f32; 4] = [0.265_968_53, 0.665_104_15, 0.884_101_5, 0.982_005_4];
/// Deuxième étage : la bande utile est déjà loin de la coupure.
const SOFT_A: [f32; 2] = [0.079_866_43, 0.545_353_65];
const SOFT_B: [f32; 2] = [0.283_829_34, 0.834_411_9];

#[derive(Clone)]
pub struct Oversampler4 {
    up1: HalfBand<4>,
    up2: HalfBand<2>,
    dn2: HalfBand<2>,
    dn1: HalfBand<4>,
}

impl Default for Oversampler4 {
    fn default() -> Self {
        Self {
            up1: HalfBand::new(STEEP_A, STEEP_B),
            up2: HalfBand::new(SOFT_A, SOFT_B),
            dn2: HalfBand::new(SOFT_A, SOFT_B),
            dn1: HalfBand::new(STEEP_A, STEEP_B),
        }
    }
}

impl Oversampler4 {
    /// Applique `f` à 4 fois la fréquence d'échantillonnage.
    #[inline]
    pub fn tick(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let mut half = [0.0; 2];
        for (h, u) in half.iter_mut().zip(self.up1.up(x)) {
            let [p, q] = self.up2.up(u);
            *h = self.dn2.down([f(p), f(q)]);
        }
        self.dn1.down(half)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn passband_is_flat() {
        for f in [100.0, 1000.0, 5000.0, 12000.0, 18000.0] {
            let mut os = Oversampler4::default();
            let x: Vec<f32> =
                (0..9600).map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / 48000.0).sin() as f32).collect();
            let y: Vec<f32> = x.iter().map(|&s| os.tick(s, |v| v)).collect();
            let db = 20.0 * (rms(&y[4800..]) / rms(&x[4800..])).log10();
            assert!(db.abs() < 0.1, "{f} Hz : {db} dB");
        }
    }

    #[test]
    fn alias_is_rejected() {
        // Un cube sur 9 kHz crée 27 kHz, qui se replierait à 21 kHz sans suréchantillonnage.
        let mut os = Oversampler4::default();
        let n = 48000;
        let w = 2.0 * std::f64::consts::PI / 48000.0;
        let y: Vec<f32> =
            (0..n * 2).map(|i| os.tick((w * 9000.0 * i as f64).sin() as f32, |v| v * v * v)).collect();
        let bin = |f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..n {
                let p = w * f * i as f64;
                re += y[n + i] as f64 * p.cos();
                im += y[n + i] as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        let db = 20.0 * (bin(21000.0) / bin(9000.0)).log10();
        assert!(db < -60.0, "repliement : {db} dB");
    }
}
