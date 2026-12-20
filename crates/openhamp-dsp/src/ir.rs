//! Chargement et préparation des réponses impulsionnelles de baffle.

use crate::filters::{Biquad, Coefs};
use std::f64::consts::PI;
use std::path::Path;

/// 200 ms suffisent largement pour un baffle micro proche.
const MAX_SECONDS: f32 = 0.2;

/// Baffle 4x12 générique synthétisé, pour jouer sans fichier IR.
pub fn default_cab(sr: f32) -> Vec<f32> {
    let mut chain = [
        Coefs::highpass(sr, 78.0, 0.9),
        Coefs::peak(sr, 115.0, 1.2, 3.5),
        Coefs::peak(sr, 420.0, 0.9, -4.0),
        Coefs::peak(sr, 1500.0, 1.4, 1.5),
        Coefs::peak(sr, 2700.0, 1.3, 5.5),
        Coefs::peak(sr, 3900.0, 3.0, -4.0),
        Coefs::lowpass(sr, 4900.0, 0.9),
        Coefs::lowpass(sr, 5600.0, 0.6),
    ]
    .map(Biquad::new);
    let ir = (0..(sr * 0.05) as usize)
        .map(|i| chain.iter_mut().fold(if i == 0 { 1.0 } else { 0.0 }, |v, f| f.tick(v)))
        .collect();
    finish(ir, sr)
}

/// Lit un WAV (premier canal) et l'adapte à la fréquence du moteur.
pub fn load_wav(path: &Path, sample_rate: f32) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("WAV illisible : {e}"))?;
    let spec = r.spec();
    let step = spec.channels.max(1) as usize;
    let limit = (spec.sample_rate as f32 * MAX_SECONDS * 2.0) as usize;
    let data: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().step_by(step).take(limit).collect(),
        hound::SampleFormat::Int => {
            let k = 1.0 / (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().step_by(step).take(limit).map(|s| s.map(|v| v as f32 * k)).collect()
        }
    };
    let data = data.map_err(|e| format!("WAV illisible : {e}"))?;
    let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak < 1e-6 || data.iter().any(|v| !v.is_finite()) {
        return Err("Cette IR est vide ou invalide".into());
    }
    // Le silence avant l'impulsion serait de la latence pure.
    let start = data.iter().position(|v| v.abs() > peak * 0.01).unwrap_or(0);
    let data = resample(&data[start..], spec.sample_rate as f64, sample_rate as f64);
    Ok(finish(data, sample_rate))
}

/// Rééchantillonnage par sinc fenêtré, hors temps réel.
fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let ratio = from / to;
    let cut = (to / from).min(1.0);
    let width = 32.0 / cut;
    (0..((x.len() as f64 / ratio) as usize).max(1))
        .map(|i| {
            let t = i as f64 * ratio;
            let lo = (t - width).ceil().max(0.0) as usize;
            let hi = ((t + width) as usize).min(x.len() - 1);
            let sum: f64 = (lo..=hi)
                .map(|k| {
                    let d = t - k as f64;
                    let s = if d == 0.0 { 1.0 } else { (PI * d * cut).sin() / (PI * d * cut) };
                    x[k] as f64 * s * (0.5 + 0.5 * (PI * d / width).cos())
                })
                .sum();
            // `ratio` conserve le gain de la convolution à la nouvelle fréquence.
            (sum * cut * ratio) as f32
        })
        .collect()
}

/// Coupe, adoucit la fin et égalise le volume entre IR.
fn finish(mut ir: Vec<f32>, sr: f32) -> Vec<f32> {
    ir.truncate((sr * MAX_SECONDS) as usize);
    let n = ir.len();
    let fade = n / 10;
    for i in 0..fade {
        ir[n - 1 - i] *= i as f32 / fade as f32;
    }
    let energy = ir.iter().map(|v| v * v).sum::<f32>().sqrt();
    if energy > 0.0 {
        ir.iter_mut().for_each(|v| *v *= 0.5 / energy);
    }
    ir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_frequency_response() {
        let gain = |ir: &[f32], sr: f64, f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &v) in ir.iter().enumerate() {
                let p = 2.0 * PI * f * i as f64 / sr;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        let ir = default_cab(44100.0);
        for to in [48000.0, 96000.0, 32000.0] {
            let out = resample(&ir, 44100.0, to);
            for f in [120.0, 1000.0, 4000.0] {
                let db = 20.0 * (gain(&out, to, f) / gain(&ir, 44100.0, f)).log10();
                assert!(db.abs() < 0.5, "{to} Hz, {f} Hz : {db} dB");
            }
        }
    }
}
