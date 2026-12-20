use crate::filters::{time_coef, Biquad, Coefs, OnePole, Smooth};
use crate::oversample::Oversampler4;
use crate::{db_to_lin, CompParams, DriveParams, GateParams};

/// Noise gate avec hystérésis et maintien, pour ne pas hacher les fins de notes.
pub struct Gate {
    sr: f32,
    env: f32,
    env_rel: f32,
    gain: f32,
    open_at: f32,
    close_at: f32,
    attack: f32,
    release: f32,
    open: bool,
    hold: u32,
    hold_len: u32,
}

impl Gate {
    pub fn new(sr: f32) -> Self {
        let mut g = Self {
            sr,
            env: 0.0,
            env_rel: time_coef(sr, 15.0),
            gain: 0.0,
            open_at: 0.0,
            close_at: 0.0,
            attack: time_coef(sr, 0.3),
            release: 0.0,
            open: false,
            hold: 0,
            hold_len: (sr * 0.03) as u32,
        };
        g.set(&GateParams::default());
        g
    }
    pub fn set(&mut self, p: &GateParams) {
        self.open_at = db_to_lin(p.threshold_db);
        self.close_at = db_to_lin(p.threshold_db - 6.0);
        self.release = time_coef(self.sr, p.release_ms);
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.env = x.abs().max(self.env * self.env_rel);
        if self.env > self.open_at {
            self.open = true;
            self.hold = self.hold_len;
        } else if self.env < self.close_at && self.open {
            if self.hold == 0 {
                self.open = false;
            } else {
                self.hold -= 1;
            }
        }
        let (target, k) = if self.open { (1.0, self.attack) } else { (0.0, self.release) };
        self.gain = target + (self.gain - target) * k;
        x * self.gain
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// Compresseur façon pédale : « sustain » baisse le seuil et compense le niveau.
pub struct Compressor {
    sr: f32,
    env: f32,
    attack: f32,
    release: f32,
    threshold: f32,
    makeup: Smooth,
}

impl Compressor {
    const SLOPE: f32 = 1.0 - 1.0 / 5.0;

    pub fn new(sr: f32) -> Self {
        let mut c = Self {
            sr,
            env: 0.0,
            attack: 0.0,
            release: time_coef(sr, 160.0),
            threshold: 1.0,
            makeup: Smooth::new(1.0, sr, 20.0),
        };
        c.set(&CompParams::default());
        c
    }
    pub fn set(&mut self, p: &CompParams) {
        let threshold_db = -12.0 - 30.0 * p.sustain;
        self.threshold = db_to_lin(threshold_db);
        self.attack = time_coef(self.sr, 0.5 * 80f32.powf(p.attack));
        self.makeup.set(db_to_lin(p.level_db - threshold_db * Self::SLOPE * 0.4));
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let k = if a > self.env { self.attack } else { self.release };
        self.env = a + (self.env - a) * k;
        let g = if self.env > self.threshold { (self.threshold / self.env).powf(Self::SLOPE) } else { 1.0 };
        x * g * self.makeup.next()
    }
}

/// Overdrive : seuls les médiums sont saturés, le grave reste net.
pub struct Drive {
    sr: f32,
    os: Oversampler4,
    hp: OnePole,
    tone: OnePole,
    dc: Biquad,
    gain: Smooth,
    level: Smooth,
}

impl Drive {
    pub fn new(sr: f32) -> Self {
        let mut d = Self {
            sr,
            os: Oversampler4::default(),
            hp: OnePole::new(sr, 720.0),
            tone: OnePole::new(sr, 3000.0),
            dc: Biquad::new(Coefs::highpass(sr, 20.0, 0.707)),
            gain: Smooth::new(1.0, sr, 20.0),
            level: Smooth::new(1.0, sr, 20.0),
        };
        d.set(&DriveParams::default());
        d
    }
    pub fn set(&mut self, p: &DriveParams) {
        self.gain.set(db_to_lin(12.0 + 36.0 * p.drive));
        self.tone.set(self.sr, 900.0 * 8f32.powf(p.tone));
        self.level.set(db_to_lin(p.level_db - 6.0));
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let pushed = self.hp.hp(x) * self.gain.next();
        // Diodes légèrement asymétriques.
        let clipped = self.os.tick(pushed, |v| if v > 0.0 { v.tanh() } else { 0.85 * (v / 0.85).tanh() });
        self.dc.tick(self.tone.lp(x + clipped)) * self.level.next()
    }
}

/// Protection finale : attaque immédiate, donc sans retard, jamais au-dessus du plafond.
pub struct Limiter {
    gain: f32,
    release: f32,
}

impl Limiter {
    const CEILING: f32 = 0.95;

    pub fn new(sr: f32) -> Self {
        Self { gain: 1.0, release: 1.0 - time_coef(sr, 80.0) }
    }
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        self.gain += (1.0 - self.gain) * self.release;
        if peak * self.gain > Self::CEILING {
            self.gain = Self::CEILING / peak;
        }
        (l * self.gain, r * self.gain)
    }
}
