use std::f64::consts::PI;

/// Rampe linéaire vers une cible, pour changer un gain sans clic.
#[derive(Clone, Copy)]
pub struct Smooth {
    value: f32,
    target: f32,
    step: f32,
    left: u32,
    len: u32,
}

impl Smooth {
    pub fn new(value: f32, sample_rate: f32, ms: f32) -> Self {
        let len = (sample_rate * ms / 1000.0).max(1.0) as u32;
        Self { value, target: value, step: 0.0, left: 0, len }
    }
    pub fn set(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.left = self.len;
            self.step = (target - self.value) / self.len as f32;
        }
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 { self.target } else { self.value + self.step };
        }
        self.value
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Vrai si la valeur vaut zéro et y reste.
    pub fn is_off(&self) -> bool {
        self.left == 0 && self.value == 0.0
    }
}

/// Coefficients RBJ normalisés.
#[derive(Clone, Copy)]
pub struct Coefs {
    b: [f64; 3],
    a: [f64; 2],
}

impl Coefs {
    pub const IDENTITY: Self = Self { b: [1.0, 0.0, 0.0], a: [0.0, 0.0] };

    fn norm(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|x| x / a[0]), a: [a[1] / a[0], a[2] / a[0]] }
    }
    fn wc(sr: f32, f: f32, q: f32) -> (f64, f64) {
        let w = 2.0 * PI * (f as f64).min(sr as f64 * 0.49) / sr as f64;
        (w.cos(), w.sin() / (2.0 * q as f64))
    }
    pub fn lowpass(sr: f32, f: f32, q: f32) -> Self {
        let (c, al) = Self::wc(sr, f, q);
        Self::norm([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    pub fn highpass(sr: f32, f: f32, q: f32) -> Self {
        let (c, al) = Self::wc(sr, f, q);
        Self::norm([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    pub fn peak(sr: f32, f: f32, q: f32, db: f32) -> Self {
        let (c, al) = Self::wc(sr, f, q);
        let g = 10f64.powf(db as f64 / 40.0);
        Self::norm([1.0 + al * g, -2.0 * c, 1.0 - al * g], [1.0 + al / g, -2.0 * c, 1.0 - al / g])
    }
    pub fn low_shelf(sr: f32, f: f32, db: f32) -> Self {
        Self::shelf(sr, f, db, 1.0)
    }
    pub fn high_shelf(sr: f32, f: f32, db: f32) -> Self {
        Self::shelf(sr, f, db, -1.0)
    }
    /// `s` vaut 1 pour les graves, -1 pour les aigus (formules symétriques).
    fn shelf(sr: f32, f: f32, db: f32, s: f64) -> Self {
        let (c, al) = Self::wc(sr, f, 0.707);
        let g = 10f64.powf(db as f64 / 40.0);
        let k = 2.0 * g.sqrt() * al;
        let (p, m) = (g + 1.0, g - 1.0);
        Self::norm(
            [g * (p - s * m * c + k), s * 2.0 * g * (m - s * p * c), g * (p - s * m * c - k)],
            [p + s * m * c + k, -s * 2.0 * (m + s * p * c), p + s * m * c - k],
        )
    }
}

#[derive(Clone, Copy)]
pub struct Biquad {
    pub c: Coefs,
    z: [f64; 2],
}

impl Biquad {
    pub fn new(c: Coefs) -> Self {
        Self { c, z: [0.0; 2] }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.c.b[0] * x + self.z[0];
        self.z[0] = self.c.b[1] * x - self.c.a[0] * y + self.z[1];
        self.z[1] = self.c.b[2] * x - self.c.a[1] * y;
        y as f32
    }
    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

/// Passe-bas du premier ordre. `hp` renvoie le complément (passe-haut).
#[derive(Clone, Copy)]
pub struct OnePole {
    k: f32,
    z: f32,
}

impl OnePole {
    pub fn new(sr: f32, f: f32) -> Self {
        let mut s = Self { k: 0.0, z: 0.0 };
        s.set(sr, f);
        s
    }
    pub fn set(&mut self, sr: f32, f: f32) {
        self.k = 1.0 - (-2.0 * std::f32::consts::PI * f / sr).exp();
    }
    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.z += self.k * (x - self.z);
        self.z
    }
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.lp(x)
    }
    pub fn reset(&mut self) {
        self.z = 0.0;
    }
}

/// Coefficient d'un suiveur d'enveloppe pour un temps donné.
pub fn time_coef(sr: f32, ms: f32) -> f32 {
    (-1.0 / (sr * ms.max(0.01) / 1000.0)).exp()
}
