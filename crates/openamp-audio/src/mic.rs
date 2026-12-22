//! Micro virtuel : une copie du son traité part vers un second périphérique
//! Windows, en général l'entrée d'un câble virtuel. L'autre bout du câble est un
//! micro que n'importe quel logiciel (stream, appel, enregistrement) peut choisir.
//!
//! Le flux principal écrit dans [`Tap`] sans jamais attendre : ouvrir, fermer ou
//! perdre le micro virtuel ne change ni son rythme ni sa latence.

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, FromSample, SampleFormat, SizedSample, StreamConfig, I24};
use openamp_dsp::db_to_lin;
use openamp_dsp::dynamics::Limiter;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;

use crate::{find, Backend};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicConfig {
    pub on: bool,
    /// Périphérique de lecture Windows qui reçoit la copie.
    pub device: String,
    pub gain_db: f32,
}

/// Périphérique de lecture Windows où l'on peut envoyer la copie du son.
#[derive(Clone, Debug, PartialEq)]
pub struct MicTarget {
    pub name: String,
    /// Micro du même pilote : celui à choisir dans l'autre logiciel.
    pub mic: Option<String>,
    /// Câble virtuel reconnu, et non de vraies enceintes.
    pub is_virtual: bool,
    /// Ce câble recopie les données sans les convertir, et Windows n'a pas réglé
    /// ses deux bouts au même format : le son arriverait ralenti et haché.
    pub mismatch: bool,
}

/// Liste les sorties Windows, câbles virtuels d'abord. Possible pendant que le son tourne.
pub fn list_mic_targets() -> Result<Vec<MicTarget>, String> {
    let devices = crate::list_devices(Backend::Wasapi)?;
    let inputs: Vec<&str> = devices.iter().filter(|d| d.inputs > 0).map(|d| d.name.as_str()).collect();
    let mut targets: Vec<_> = devices
        .iter()
        .filter(|d| d.outputs > 0)
        .map(|d| {
            let mut t = target(&d.name, &inputs);
            let mic = devices.iter().find(|m| m.inputs > 0 && Some(&m.name) == t.mic.as_ref());
            t.mismatch = is_raw(&t.name)
                && mic.is_some_and(|m| (m.sample_rate, m.inputs) != (d.sample_rate, d.outputs));
            t
        })
        .collect();
    targets.sort_by_key(|t| (!t.is_virtual, is_raw(&t.name)));
    Ok(targets)
}

/// Le pilote de Steam ne convertit rien entre ses deux bouts, contrairement à VB-CABLE.
fn is_raw(name: &str) -> bool {
    name.to_lowercase().contains("steam streaming microphone")
}

/// Windows nomme les deux bouts d'un câble « Nom (Pilote) » : même pilote, même câble.
fn target(name: &str, inputs: &[&str]) -> MicTarget {
    fn driver(name: &str) -> Option<&str> {
        let inner = name.strip_suffix(')')?;
        Some(&inner[inner.find('(')? + 1..])
    }
    let mic = driver(name).and_then(|d| inputs.iter().find(|i| driver(i) == Some(d))).map(|m| m.to_string());
    let low = name.to_lowercase();
    let known = ["virtual", "virtuel", "vb-audio", "voicemeeter", "steam streaming microphone"];
    MicTarget { name: name.into(), is_virtual: mic.is_some() && known.iter().any(|k| low.contains(k)), mic, mismatch: false }
}

/// Trames gardées : plus d'une demi-seconde, même à 96 kHz.
const TAP_FRAMES: usize = 1 << 16;

/// Anneau où le rappel principal recopie sa sortie. L'écrivain ne regarde jamais
/// le lecteur : sans lecteur, les vieilles trames sont simplement écrasées.
pub struct Tap {
    /// Gauche et droite dans un même mot, pour ne jamais lire une trame à moitié écrite.
    frames: Box<[AtomicU64]>,
    /// Nombre total de trames écrites.
    written: AtomicU64,
    block: AtomicU32,
    pub sample_rate: u32,
}

impl Tap {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            frames: (0..TAP_FRAMES).map(|_| AtomicU64::new(0)).collect(),
            written: AtomicU64::new(0),
            block: AtomicU32::new(0),
            sample_rate,
        }
    }

    /// À appeler depuis un seul thread. N'alloue pas et ne bloque pas.
    pub fn write(&self, left: &[f32], right: &[f32]) {
        let w = self.written.load(Relaxed);
        for (i, (l, r)) in left.iter().zip(right).enumerate() {
            let frame = (l.to_bits() as u64) << 32 | r.to_bits() as u64;
            self.frames[(w as usize + i) % TAP_FRAMES].store(frame, Relaxed);
        }
        self.block.store(left.len() as u32, Relaxed);
        self.written.store(w + left.len() as u64, Release);
    }

    fn get(&self, i: u64) -> [f32; 2] {
        let f = self.frames[i as usize % TAP_FRAMES].load(Relaxed);
        [f32::from_bits((f >> 32) as u32), f32::from_bits(f as u32)]
    }
}

const TAPS: usize = 32;
const HALF: u64 = TAPS as u64 / 2;
const PHASES: usize = 256;
/// Écart de vitesse maximal pour suivre l'autre horloge : 5 centièmes de demi-ton.
const MAX_TRIM: f64 = 0.003;

/// Lit [`Tap`] à la fréquence d'une autre carte. Les deux horloges ne battent pas
/// exactement pareil : la vitesse de lecture suit la quantité d'avance disponible.
struct Reader {
    tap: Arc<Tap>,
    /// Filtre sinus cardinal fenêtré, une ligne par position entre deux trames.
    kernel: Box<[[f32; TAPS]]>,
    /// Trames lues par trame produite, sans correction.
    ratio: f64,
    trim: f64,
    out_rate: f64,
    pos: u64,
    frac: f64,
    limit: u64,
    /// Avance visée et avance moyenne, en trames de l'anneau.
    target: f64,
    lag: f64,
    biggest: usize,
    /// Réserve pour les retards de Windows, en secondes : grandit après une coupure.
    margin: f64,
    playing: bool,
    /// Rend les coupures et reprises sans clic.
    fade: f32,
    last: [f32; 2],
    hold: [f32; 2],
    gaps: u32,
}

impl Reader {
    fn new(tap: Arc<Tap>, out_rate: u32) -> Self {
        let ratio = tap.sample_rate as f64 / out_rate as f64;
        // Coupe sous la moitié de la plus basse des deux fréquences.
        let cut = 0.94 * (1.0 / ratio).min(1.0);
        let kernel = (0..=PHASES)
            .map(|p| {
                let mut row = [0.0f64; TAPS];
                for (k, c) in row.iter_mut().enumerate() {
                    let x = k as f64 - (HALF as f64 - 1.0) - p as f64 / PHASES as f64;
                    let a = std::f64::consts::PI * x * cut;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    let u = std::f64::consts::PI * x / HALF as f64;
                    *c = sinc * (0.42 + 0.5 * u.cos() + 0.08 * (2.0 * u).cos());
                }
                let sum: f64 = row.iter().sum();
                row.map(|c| (c / sum) as f32)
            })
            .collect();
        let pos = tap.written.load(Acquire);
        Self {
            tap,
            kernel,
            ratio,
            trim: 0.0,
            out_rate: out_rate as f64,
            pos,
            frac: 0.0,
            limit: pos,
            target: 0.0,
            lag: 0.0,
            biggest: 0,
            margin: 0.008,
            playing: false,
            fade: 0.0,
            last: [0.0; 2],
            hold: [0.0; 2],
            gaps: 0,
        }
    }

    /// Prépare la lecture de `n` trames.
    fn begin(&mut self, n: usize) {
        self.limit = self.tap.written.load(Acquire);
        self.biggest = self.biggest.max(n);
        let rate = self.tap.sample_rate as f64;
        // Un bloc de chaque côté, plus la réserve.
        self.target = self.biggest as f64 * self.ratio
            + self.tap.block.load(Relaxed) as f64
            + rate * self.margin
            + TAPS as f64;
        let lag = (self.limit - self.pos) as f64;
        if self.playing && lag > self.target + rate * 0.1 {
            self.stop();
        }
        if !self.playing {
            if lag < self.target {
                return;
            }
            self.pos = self.limit - self.target as u64;
            (self.frac, self.lag, self.trim) = (0.0, self.target, 0.0);
            (self.playing, self.fade) = (true, 0.0);
            return;
        }
        // Moyenne sur une seconde : l'avance monte et descend à chaque bloc.
        self.lag += (lag - self.lag) * (n as f64 / self.out_rate).min(1.0);
        // Retour à la cible en 5 secondes environ, sans que cela s'entende.
        self.trim = ((self.lag - self.target) / (5.0 * rate)).clamp(-MAX_TRIM, MAX_TRIM);
    }

    fn stop(&mut self) {
        self.playing = false;
        self.hold = self.last;
        self.gaps += 1;
    }

    fn next(&mut self) -> [f32; 2] {
        if self.playing && self.pos + HALF >= self.limit {
            self.margin = (self.margin + 0.004).min(0.04);
            self.stop();
        }
        let mut out = [0.0; 2];
        if self.playing {
            let p = self.frac * PHASES as f64;
            let (row, t) = (p as usize, p.fract() as f32);
            let (a, b) = (&self.kernel[row], &self.kernel[row + 1]);
            let first = self.pos - (HALF - 1);
            for k in 0..TAPS {
                let c = a[k] + (b[k] - a[k]) * t;
                let x = self.tap.get(first + k as u64);
                out[0] += c * x[0];
                out[1] += c * x[1];
            }
            self.fade = (self.fade + 1.0 / 256.0).min(1.0);
            self.frac += self.ratio * (1.0 + self.trim);
            let whole = self.frac as u64;
            self.pos += whole;
            self.frac -= whole as f64;
        }
        for (o, h) in out.iter_mut().zip(&mut self.hold) {
            *o = *o * self.fade + *h;
            *h *= 0.98;
        }
        self.last = out;
        out
    }
}

/// Mesures du micro virtuel, lues par l'interface.
#[derive(Default)]
struct Shared {
    gain: AtomicU32,
    peak: AtomicU32,
    gaps: AtomicU32,
    failed: AtomicBool,
}

/// Micro virtuel en marche. Il s'arrête quand cette valeur est détruite.
pub struct VirtualMic {
    _stream: cpal::Stream,
    shared: Arc<Shared>,
    pub sample_rate: u32,
}

impl VirtualMic {
    pub fn start(cfg: &MicConfig, tap: Arc<Tap>) -> Result<Self, String> {
        if cfg.device.is_empty() {
            return Err("Choisis d'abord un câble virtuel".into());
        }
        let host = Backend::Wasapi.host()?;
        let dev = find(&host, &cfg.device, false)
            .map_err(|_| format!("« {} » est introuvable", cfg.device))?;
        let def = dev.default_output_config().map_err(|e| e.to_string())?;
        let stream_cfg = StreamConfig {
            channels: def.channels(),
            sample_rate: def.sample_rate(),
            buffer_size: BufferSize::Default,
        };
        let shared = Arc::new(Shared::default());
        let reader = Reader::new(tap, def.sample_rate());
        let s = shared.clone();
        let stream = match def.sample_format() {
            SampleFormat::I16 => build::<i16>(&dev, stream_cfg, reader, s),
            SampleFormat::I24 => build::<I24>(&dev, stream_cfg, reader, s),
            SampleFormat::I32 => build::<i32>(&dev, stream_cfg, reader, s),
            SampleFormat::F32 => build::<f32>(&dev, stream_cfg, reader, s),
            f => return Err(format!("format non pris en charge : {f:?}")),
        }
        .map_err(|e| e.to_string())?;
        let mic = Self { _stream: stream, shared, sample_rate: def.sample_rate() };
        mic.set_gain(cfg.gain_db);
        mic._stream.play().map_err(|e| e.to_string())?;
        Ok(mic)
    }

    pub fn set_gain(&self, db: f32) {
        self.shared.gain.store(db_to_lin(db).to_bits(), Relaxed);
    }
    /// Crête depuis le dernier appel.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Relaxed))
    }
    /// Coupures depuis le démarrage.
    pub fn gaps(&self) -> u32 {
        self.shared.gaps.load(Relaxed)
    }
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Relaxed)
    }
}

fn build<T>(
    dev: &cpal::Device,
    cfg: StreamConfig,
    mut reader: Reader,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = cfg.channels as usize;
    let errors = shared.clone();
    let mut limiter = Limiter::new(cfg.sample_rate as f32);
    let mut gain = 0.0f32;
    dev.build_output_stream::<T, _, _>(
        cfg,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let goal = f32::from_bits(shared.gain.load(Relaxed));
            let mut peak = 0.0f32;
            reader.begin(data.len() / channels);
            for frame in data.chunks_exact_mut(channels) {
                gain += (goal - gain) * 0.002;
                let [l, r] = reader.next();
                let (l, r) = limiter.tick(l * gain, r * gain);
                peak = peak.max(l.abs()).max(r.abs());
                for (c, s) in frame.iter_mut().enumerate() {
                    *s = T::from_sample(match (channels, c) {
                        (1, _) => 0.5 * (l + r),
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => 0.0,
                    });
                }
            }
            // Des flottants positifs se comparent comme leurs bits.
            shared.peak.fetch_max(peak.to_bits(), Relaxed);
            shared.gaps.store(reader.gaps, Relaxed);
        },
        move |e| {
            use cpal::ErrorKind::*;
            if !matches!(e.kind(), Xrun | RealtimeDenied | DeviceChanged) {
                errors.failed.store(true, Relaxed);
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// Simule deux cartes : `drift` est l'erreur de l'horloge principale.
    /// Rend le lecteur et les 2 dernières secondes produites (côté gauche).
    fn simulate(rate_in: u32, block: usize, rate_out: u32, drift: f64, hz: f64, secs: f64) -> (Reader, Vec<f32>) {
        let tap = Arc::new(Tap::new(rate_in));
        let mut r = Reader::new(tap.clone(), rate_out);
        let period = rate_out as usize / 100;
        let (mut written, mut out) = (0usize, vec![]);
        for tick in 1..=(secs * 100.0) as usize {
            let due = tick as f64 / 100.0 * rate_in as f64 * (1.0 + drift);
            while (written + block) as f64 <= due {
                let x: Vec<f32> = (written..written + block)
                    .map(|i| (0.5 * (TAU * hz * i as f64 / rate_in as f64).sin()) as f32)
                    .collect();
                tap.write(&x, &x);
                written += block;
            }
            r.begin(period);
            for _ in 0..period {
                out.push(r.next()[0]);
            }
        }
        let keep = out.len() - 2 * rate_out as usize;
        (r, out.split_off(keep))
    }

    #[test]
    fn follows_the_other_clock_without_gaps() {
        for (rate, block, out, drift) in [
            (48000, 64, 48000, 0.0),
            (48000, 64, 48000, 3e-4),
            (48000, 1024, 48000, -3e-4),
            (44100, 128, 48000, 3e-4),
            (96000, 256, 44100, -3e-4),
        ] {
            let (r, _) = simulate(rate, block, out, drift, 440.0, 60.0);
            assert_eq!(r.gaps, 0, "{rate}/{block} vers {out}, dérive {drift}");
            assert!((r.trim - drift).abs() < 1e-4, "{rate} vers {out} : {} au lieu de {drift}", r.trim);
            assert!(r.target / (rate as f64) < 0.045, "trop de retard : {}", r.target);
        }
    }

    #[test]
    fn resampling_stays_clean() {
        for (rate, out) in [(48000, 48000), (44100, 48000), (96000, 48000)] {
            for hz in [1000.0, 9000.0] {
                let (r, x) = simulate(rate, 64, out, 0.0, hz, 30.0);
                // Retire la meilleure sinusoïde par petits morceaux : reste le bruit ajouté.
                let (mut noise, mut signal) = (0.0, 0.0);
                for part in x.chunks_exact(out as usize / 100) {
                    // La hauteur suit la petite correction de vitesse en cours.
                    let w = TAU * hz * (1.0 + r.trim) / out as f64;
                    let n = part.len() as f64;
                    let dot = |f: fn(f64) -> f64| -> f64 {
                        part.iter().enumerate().map(|(i, &s)| s as f64 * f(w * i as f64)).sum::<f64>() * 2.0 / n
                    };
                    let (a, b) = (dot(f64::sin), dot(f64::cos));
                    for (i, &s) in part.iter().enumerate() {
                        let fit = a * (w * i as f64).sin() + b * (w * i as f64).cos();
                        noise += (s as f64 - fit).powi(2);
                        signal += fit * fit;
                    }
                }
                let snr = 10.0 * (signal / noise).log10();
                assert!(snr > 60.0, "{rate} vers {out} à {hz} Hz : {snr:.0} dB");
                let level = (signal / x.len() as f64 * 2.0).sqrt();
                assert!((level - 0.5).abs() < 0.01, "niveau {level}");
            }
        }
    }

    #[test]
    fn a_stopped_source_fades_out_then_comes_back() {
        let tap = Arc::new(Tap::new(48000));
        let mut r = Reader::new(tap.clone(), 48000);
        let mut prev = 0.0f32;
        for tick in 0..300 {
            if !(100..200).contains(&tick) {
                tap.write(&[0.5; 480], &[0.5; 480]);
            }
            r.begin(480);
            for _ in 0..480 {
                let x = r.next()[0];
                assert!((x - prev).abs() < 0.02, "clic : {prev} puis {x}");
                prev = x;
            }
            if tick == 199 {
                assert!(prev.abs() < 1e-3);
            }
        }
        assert!((prev - 0.5).abs() < 1e-3);
        assert_eq!(r.gaps, 1);
    }

    #[test]
    fn pairs_both_ends_of_a_cable() {
        let mics = ["Analogue 1 + 2 (Focusrite USB Audio)", "CABLE Output (VB-Audio Virtual Cable)", "Microphone (Steam Streaming Microphone)"];
        let t = target("CABLE Input (VB-Audio Virtual Cable)", &mics);
        assert_eq!((t.mic.as_deref(), t.is_virtual), (Some(mics[1]), true));
        let t = target("Haut-parleurs (Steam Streaming Microphone)", &mics);
        assert_eq!((t.mic.as_deref(), t.is_virtual), (Some(mics[2]), true));
        assert!(!target("Haut-parleurs (Focusrite USB Audio)", &mics).is_virtual);
        assert!(!target("Haut-parleurs (Steam Streaming Speakers)", &mics).is_virtual);
    }
}
