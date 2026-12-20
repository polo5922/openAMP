//! Accordeur chromatique (algorithme YIN). Tourne hors du thread audio.

pub const NOTES: [&str; 12] =
    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// Cordes d'une guitare accordée en standard : (nom, numéro MIDI).
pub const STRINGS: [(&str, i32); 6] =
    [("E2", 40), ("A2", 45), ("D3", 50), ("G3", 55), ("B3", 59), ("E4", 64)];

#[derive(Clone, Copy, Debug)]
pub struct Pitch {
    pub hz: f32,
    pub note: &'static str,
    pub octave: i32,
    /// Écart à la note juste, de -50 à +50.
    pub cents: f32,
    /// Index dans `STRINGS` de la corde la plus proche.
    pub string: usize,
    /// Écart à cette corde, en cents (peut dépasser ±50).
    pub string_cents: f32,
}

pub struct Tuner {
    sr: f32,
    buf: Vec<f32>,
    diff: Vec<f32>,
}

impl Tuner {
    const MIN_HZ: f32 = 38.0;
    const MAX_HZ: f32 = 1300.0;

    pub fn new(sr: f32) -> Self {
        let max_tau = (sr / Self::MIN_HZ) as usize + 2;
        Self { sr, buf: vec![0.0; max_tau * 3], diff: vec![0.0; max_tau] }
    }

    /// Ajoute des échantillons à la fenêtre glissante.
    pub fn push(&mut self, x: &[f32]) {
        let n = self.buf.len();
        let x = &x[x.len().saturating_sub(n)..];
        self.buf.copy_within(x.len().., 0);
        self.buf[n - x.len()..].copy_from_slice(x);
    }

    pub fn detect(&mut self, a4: f32) -> Option<Pitch> {
        let max_tau = self.diff.len();
        let w = self.buf.len() - max_tau;
        let energy = self.buf.iter().map(|v| v * v).sum::<f32>() / self.buf.len() as f32;
        if energy < 1e-7 {
            return None;
        }
        self.diff[0] = 1.0;
        let mut sum = 0.0;
        for tau in 1..max_tau {
            let d: f32 = self.buf[..w]
                .iter()
                .zip(&self.buf[tau..tau + w])
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            sum += d;
            self.diff[tau] = if sum > 0.0 { d * tau as f32 / sum } else { 1.0 };
        }
        let min_tau = (self.sr / Self::MAX_HZ) as usize;
        let mut tau = (min_tau..max_tau - 1).find(|&t| self.diff[t] < 0.12)?;
        while tau + 2 < max_tau && self.diff[tau + 1] < self.diff[tau] {
            tau += 1;
        }
        let (a, b, c) = (self.diff[tau - 1], self.diff[tau], self.diff[tau + 1]);
        let den = a - 2.0 * b + c;
        let shift = if den > 0.0 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let hz = self.sr / (tau as f32 + shift);

        let midi = 69.0 + 12.0 * (hz / a4).log2();
        let near = midi.round();
        let n = near as i32;
        let string = (0..STRINGS.len())
            .min_by(|&a, &b| {
                let d = |i: usize| (midi - STRINGS[i].1 as f32).abs();
                d(a).total_cmp(&d(b))
            })
            .unwrap_or(0);
        Some(Pitch {
            string,
            string_cents: (midi - STRINGS[string].1 as f32) * 100.0,
            hz,
            note: NOTES[n.rem_euclid(12) as usize],
            octave: n.div_euclid(12) - 1,
            cents: (midi - near) * 100.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_guitar_strings() {
        let strings = [
            (82.407, "E"),
            (110.0, "A"),
            (146.83, "D"),
            (196.0, "G"),
            (246.94, "B"),
            (329.63, "E"),
            (41.203, "E"),
        ];
        for (hz, note) in strings {
            for detune in [0.0f64, 12.0, -20.0] {
                let f = hz * 2f64.powf(detune / 1200.0);
                let mut t = Tuner::new(48000.0);
                // Harmoniques fortes, comme une vraie corde.
                let x: Vec<f32> = (0..12000)
                    .map(|i| {
                        let p = 2.0 * std::f64::consts::PI * f * i as f64 / 48000.0;
                        let s = p.sin() + 1.3 * (2.0 * p).sin() + 0.6 * (3.0 * p + 1.0).sin();
                        (0.1 * s) as f32
                    })
                    .collect();
                t.push(&x);
                let p = t.detect(440.0).expect("note détectée");
                assert_eq!(p.note, note);
                assert!((p.cents as f64 - detune).abs() < 1.5, "{note} {detune} : {p:?}");
            }
        }
    }
}
