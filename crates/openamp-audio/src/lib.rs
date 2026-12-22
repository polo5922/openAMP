//! Lien entre la carte son et le moteur : flux d'entrée et de sortie, mesures.
//!
//! En ASIO, les deux rappels s'exécutent l'un après l'autre sur le même thread
//! du pilote, entrée d'abord : le son traverse donc le logiciel dans le même bloc.

mod mic;
pub use mic::{list_mic_targets, MicConfig, MicTarget, Tap, VirtualMic};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, HostId, SampleFormat, SizedSample, StreamConfig, I24};
use openamp_dsp::{Engine, Handle, Params};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;

/// Plus grand bloc que les rappels savent traiter sans allouer.
const MAX_FRAMES: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    Asio,
    Wasapi,
}

impl Backend {
    pub fn all() -> &'static [Backend] {
        &[Backend::Asio, Backend::Wasapi]
    }
    pub fn name(self) -> &'static str {
        match self {
            Backend::Asio => "ASIO (latence minimale)",
            Backend::Wasapi => "WASAPI (Windows)",
        }
    }
    fn host(self) -> Result<cpal::Host, String> {
        let id = match self {
            Backend::Asio => HostId::Asio,
            Backend::Wasapi => HostId::Wasapi,
        };
        cpal::host_from_id(id).map_err(|e| format!("{} indisponible : {e}", self.name()))
    }
}

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String,
    pub inputs: u16,
    pub outputs: u16,
    pub sample_rate: u32,
    /// Tailles de bloc acceptées, si le pilote les indique.
    pub buffer_range: Option<(u32, u32)>,
}

/// Liste les périphériques. En ASIO, cela charge les pilotes : à faire flux arrêté.
pub fn list_devices(backend: Backend) -> Result<Vec<DeviceInfo>, String> {
    let host = backend.host()?;
    let devices = host.devices().map_err(|e| e.to_string())?;
    Ok(devices
        .filter_map(|d| {
            let name = d.description().ok()?.name().to_string();
            let input = d.default_input_config().ok();
            let output = d.default_output_config().ok();
            let any = input.as_ref().or(output.as_ref())?;
            let buffer_range = match any.buffer_size() {
                cpal::SupportedBufferSize::Range { min, max } => Some((*min, *max)),
                cpal::SupportedBufferSize::Unknown => None,
            };
            Some(DeviceInfo {
                name,
                inputs: input.as_ref().map_or(0, |c| c.channels()),
                outputs: output.as_ref().map_or(0, |c| c.channels()),
                sample_rate: any.sample_rate(),
                buffer_range,
            })
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub backend: Backend,
    /// En ASIO, l'entrée et la sortie sont le même pilote.
    pub input: String,
    pub output: String,
    /// Prise de la guitare, comptée à partir de 0.
    pub input_channel: u16,
    pub sample_rate: u32,
    pub buffer: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            backend: Backend::Asio,
            input: String::new(),
            output: String::new(),
            input_channel: 0,
            sample_rate: 48000,
            buffer: 64,
        }
    }
}

/// Mesures publiées par les rappels audio, lues par l'interface.
#[derive(Default)]
pub struct Stats {
    /// Blocs incomplets (craquements) depuis le démarrage.
    pub xruns: AtomicU32,
    /// Part maximale du temps disponible utilisée, en millièmes, depuis la dernière lecture.
    load_max: AtomicU32,
    /// Moyenne glissante de la charge, en millièmes.
    load_avg: AtomicU32,
    /// Latences matérielles annoncées par le pilote, en microsecondes.
    pub input_latency_us: AtomicU32,
    pub output_latency_us: AtomicU32,
    pub frames: AtomicU64,
    /// Le flux s'est arrêté (carte débranchée, pilote réinitialisé...).
    pub failed: AtomicBool,
}

impl Stats {
    /// (moyenne, pointe depuis le dernier appel), en fraction du temps disponible.
    pub fn take_load(&self) -> (f32, f32) {
        let avg = self.load_avg.load(Relaxed) as f32 / 1000.0;
        (avg, self.load_max.swap(0, Relaxed) as f32 / 1000.0)
    }
}

/// Flux en cours. Le son s'arrête quand cette valeur est détruite.
pub struct Running {
    _input: cpal::Stream,
    _output: cpal::Stream,
    pub stats: Arc<Stats>,
    /// Copie de la sortie, pour le micro virtuel.
    pub tap: Arc<Tap>,
    pub sample_rate: u32,
    pub buffer: u32,
    /// Vrai si le pilote a refusé la taille demandée et impose la sienne.
    pub buffer_forced: bool,
    pub input_name: String,
    pub output_name: String,
}

impl Running {
    /// Latence aller-retour estimée : blocs d'entrée et de sortie plus délais du pilote.
    pub fn estimated_latency_ms(&self) -> f32 {
        let hw = (self.stats.input_latency_us.load(Relaxed)
            + self.stats.output_latency_us.load(Relaxed)) as f32
            / 1000.0;
        let blocks = 2.0 * self.buffer as f32 / self.sample_rate as f32 * 1000.0;
        // Les pilotes ASIO incluent déjà le bloc dans leurs latences.
        hw.max(blocks)
    }
}

/// Certains pilotes donnent des horodatages pris sur des horloges différentes :
/// au-delà d'une demi-seconde, ce n'est pas une latence réelle, on l'ignore.
fn plausible_us(lat: u128) -> u32 {
    if lat > 500_000 { 0 } else { lat as u32 }
}

fn find(host: &cpal::Host, name: &str, input: bool) -> Result<cpal::Device, String> {
    let mut devices = host.devices().map_err(|e| e.to_string())?;
    let found = devices.find(|d| d.description().is_ok_and(|n| n.name() == name));
    match found {
        Some(d) => Ok(d),
        None if name.is_empty() => {
            if input { host.default_input_device() } else { host.default_output_device() }
                .ok_or_else(|| "Aucun périphérique audio".to_string())
        }
        None => Err(format!("« {name} » est introuvable : la carte est-elle branchée ?")),
    }
}

/// Démarre le son. Le moteur est créé à la fréquence réellement obtenue.
pub fn start(cfg: &AudioConfig, params: Params) -> Result<(Running, Handle), String> {
    let host = cfg.backend.host()?;
    let input = find(&host, &cfg.input, true)?;
    let output = if cfg.backend == Backend::Asio {
        input.clone()
    } else {
        find(&host, &cfg.output, false)?
    };
    let in_def = input.default_input_config().map_err(|e| format!("Entrée : {e}"))?;
    let out_def = output.default_output_config().map_err(|e| format!("Sortie : {e}"))?;
    if cfg.input_channel >= in_def.channels() {
        return Err(format!("L'entrée n'a que {} prises", in_def.channels()));
    }
    let rate = if cfg.backend == Backend::Asio { cfg.sample_rate } else { out_def.sample_rate() };
    let asio = cfg.backend == Backend::Asio;

    let mut last_err = String::new();
    // Certains pilotes n'acceptent que la taille réglée dans leur panneau.
    for size in [BufferSize::Fixed(cfg.buffer), BufferSize::Default] {
        let in_cfg = StreamConfig {
            channels: in_def.channels(),
            sample_rate: if asio { rate } else { in_def.sample_rate() },
            buffer_size: size,
        };
        let out_cfg = StreamConfig { channels: out_def.channels(), sample_rate: rate, buffer_size: size };
        if !asio && in_cfg.sample_rate != rate {
            return Err(format!(
                "L'entrée tourne à {} Hz et la sortie à {} Hz : réglez-les pareil dans Windows",
                in_cfg.sample_rate, rate
            ));
        }
        let stats = Arc::new(Stats::default());
        let tap = Arc::new(Tap::new(rate));
        let (engine, handle) = Engine::new(rate as f32, params);
        let (tx, rx) = RingBuffer::new(MAX_FRAMES * 2);
        let channel = cfg.input_channel as usize;
        let built = build_input(&input, in_cfg, in_def.sample_format(), channel, tx, stats.clone())
            .and_then(|i| {
                let o = build_output(&output, out_cfg, out_def.sample_format(), engine, rx, asio, tap.clone(), stats.clone())?;
                Ok((i, o))
            });
        let (i, o) = match built {
            Ok(s) => s,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        // Entrée d'abord : en ASIO, son rappel précède alors celui de la sortie.
        i.play().map_err(|e| e.to_string())?;
        o.play().map_err(|e| e.to_string())?;
        let buffer = o.buffer_size().unwrap_or(cfg.buffer);
        return Ok((
            Running {
                _input: i,
                _output: o,
                stats,
                tap,
                sample_rate: rate,
                buffer,
                buffer_forced: buffer != cfg.buffer,
                input_name: input.description().map(|d| d.name().to_string()).unwrap_or_default(),
                output_name: output.description().map(|d| d.name().to_string()).unwrap_or_default(),
            },
            handle,
        ));
    }
    Err(format!("Impossible d'ouvrir la carte son : {last_err}"))
}

fn build_input(
    dev: &cpal::Device,
    cfg: StreamConfig,
    format: SampleFormat,
    channel: usize,
    tx: Producer<f32>,
    stats: Arc<Stats>,
) -> Result<cpal::Stream, String> {
    fn typed<T>(
        dev: &cpal::Device,
        cfg: StreamConfig,
        channel: usize,
        mut tx: Producer<f32>,
        stats: Arc<Stats>,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample + Send + 'static,
        f32: FromSample<T>,
    {
        let channels = cfg.channels as usize;
        let err_stats = stats.clone();
        dev.build_input_stream::<T, _, _>(
            cfg,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let t = info.timestamp();
                let lat = t.callback.saturating_duration_since(t.capture).as_micros();
                stats.input_latency_us.store(plausible_us(lat), Relaxed);
                for frame in data.chunks_exact(channels) {
                    // Plein : la sortie est arrêtée, on perd l'échantillon.
                    let _ = tx.push(frame[channel].to_sample::<f32>());
                }
            },
            move |e| report(&err_stats, e),
            None,
        )
    }
    match format {
        SampleFormat::I16 => typed::<i16>(dev, cfg, channel, tx, stats),
        SampleFormat::I24 => typed::<I24>(dev, cfg, channel, tx, stats),
        SampleFormat::I32 => typed::<i32>(dev, cfg, channel, tx, stats),
        SampleFormat::F32 => typed::<f32>(dev, cfg, channel, tx, stats),
        f => return Err(format!("Format d'entrée non pris en charge : {f:?}")),
    }
    .map_err(|e| format!("Entrée : {e}"))
}

fn build_output(
    dev: &cpal::Device,
    cfg: StreamConfig,
    format: SampleFormat,
    engine: Engine,
    rx: Consumer<f32>,
    asio: bool,
    tap: Arc<Tap>,
    stats: Arc<Stats>,
) -> Result<cpal::Stream, String> {
    let rate = cfg.sample_rate as f64;
    let out = Output {
        engine,
        rx,
        asio,
        primed: false,
        stats: stats.clone(),
        tap,
        input: vec![0.0; MAX_FRAMES].into_boxed_slice(),
        left: vec![0.0; MAX_FRAMES].into_boxed_slice(),
        right: vec![0.0; MAX_FRAMES].into_boxed_slice(),
        rate,
    };
    fn typed<T>(
        dev: &cpal::Device,
        cfg: StreamConfig,
        mut out: Output,
        stats: Arc<Stats>,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample + FromSample<f32> + Send + 'static,
    {
        let channels = cfg.channels as usize;
        dev.build_output_stream::<T, _, _>(
            cfg,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let t = info.timestamp();
                let lat = t.playback.saturating_duration_since(t.callback).as_micros();
                out.stats.output_latency_us.store(plausible_us(lat), Relaxed);
                for chunk in data.chunks_mut(MAX_FRAMES * channels) {
                    let n = out.render(chunk.len() / channels);
                    for (i, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                        let (l, r) = if i < n { (out.left[i], out.right[i]) } else { (0.0, 0.0) };
                        for (c, s) in frame.iter_mut().enumerate() {
                            *s = T::from_sample(match c {
                                0 => l,
                                1 => r,
                                _ => 0.0,
                            });
                        }
                        // Sortie mono : le mélange des deux côtés.
                        if channels == 1 {
                            frame[0] = T::from_sample(0.5 * (l + r));
                        }
                    }
                }
            },
            move |e| report(&stats, e),
            None,
        )
    }
    match format {
        SampleFormat::I16 => typed::<i16>(dev, cfg, out, stats),
        SampleFormat::I24 => typed::<I24>(dev, cfg, out, stats),
        SampleFormat::I32 => typed::<i32>(dev, cfg, out, stats),
        SampleFormat::F32 => typed::<f32>(dev, cfg, out, stats),
        f => return Err(format!("Format de sortie non pris en charge : {f:?}")),
    }
    .map_err(|e| format!("Sortie : {e}"))
}

fn report(stats: &Stats, e: cpal::Error) {
    // Les erreurs passagères n'arrêtent pas le flux ; seules les autres comptent.
    let fatal = !matches!(e.kind(), cpal::ErrorKind::Xrun);
    if fatal {
        stats.failed.store(true, Relaxed);
    } else {
        stats.xruns.fetch_add(1, Relaxed);
    }
}

struct Output {
    engine: Engine,
    rx: Consumer<f32>,
    asio: bool,
    /// En WASAPI, attend une petite réserve avant de jouer.
    primed: bool,
    stats: Arc<Stats>,
    tap: Arc<Tap>,
    input: Box<[f32]>,
    left: Box<[f32]>,
    right: Box<[f32]>,
    rate: f64,
}

impl Output {
    /// Produit `n` échantillons stéréo dans `left`/`right`.
    fn render(&mut self, n: usize) -> usize {
        let start = Instant::now();
        let n = n.min(MAX_FRAMES);
        let mut avail = self.rx.slots();
        if self.asio {
            // Garde exactement le bloc courant : un surplus serait de la latence en plus.
            if avail > n {
                skip(&mut self.rx, avail - n);
                avail = n;
            }
        } else {
            // Les deux horloges WASAPI dérivent : réserve d'un bloc, ni plus ni moins.
            let target = 2 * n;
            if !self.primed && avail >= target {
                self.primed = true;
            }
            if avail > target + n {
                skip(&mut self.rx, avail - target);
                avail = target;
            }
        }
        let have = if self.asio || self.primed { avail.min(n) } else { 0 };
        if have < n && (self.asio || self.primed) && self.stats.frames.load(Relaxed) > self.rate as u64 {
            // Une seconde après le démarrage, un manque est un vrai craquement.
            self.stats.xruns.fetch_add(1, Relaxed);
        }
        if let Ok(chunk) = self.rx.read_chunk(have) {
            let (a, b) = chunk.as_slices();
            self.input[..a.len()].copy_from_slice(a);
            self.input[a.len()..have].copy_from_slice(b);
            chunk.commit_all();
        }
        self.input[have..n].fill(0.0);
        self.engine.process(&self.input[..n], &mut self.left[..n], &mut self.right[..n]);
        self.tap.write(&self.left[..n], &self.right[..n]);

        let used = start.elapsed().as_secs_f64() * self.rate / n as f64;
        let milli = (used * 1000.0).min(u32::MAX as f64) as u32;
        self.stats.load_max.fetch_max(milli, Relaxed);
        let avg = self.stats.load_avg.load(Relaxed);
        self.stats.load_avg.store((avg * 31 + milli) / 32, Relaxed);
        self.stats.frames.fetch_add(n as u64, Relaxed);
        n
    }
}

fn skip(rx: &mut Consumer<f32>, k: usize) {
    if let Ok(c) = rx.read_chunk(k) {
        c.commit_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(asio: bool) -> (Output, Producer<f32>) {
        let (tx, rx) = RingBuffer::new(MAX_FRAMES * 2);
        let (engine, _) = Engine::new(48000.0, Params::default());
        let out = Output {
            engine,
            rx,
            asio,
            primed: false,
            stats: Arc::new(Stats::default()),
            tap: Arc::new(Tap::new(48000)),
            input: vec![0.0; MAX_FRAMES].into(),
            left: vec![0.0; MAX_FRAMES].into(),
            right: vec![0.0; MAX_FRAMES].into(),
            rate: 48000.0,
        };
        (out, tx)
    }

    #[test]
    fn asio_keeps_only_the_current_block() {
        let (mut out, mut tx) = output(true);
        for _ in 0..200 {
            tx.push(0.0).unwrap();
        }
        out.render(64);
        assert_eq!(out.rx.slots(), 0, "le surplus aurait ajouté de la latence");
    }

    #[test]
    fn wasapi_keeps_a_small_reserve() {
        let (mut out, mut tx) = output(false);
        for _ in 0..100 {
            for _ in 0..480 {
                tx.push(0.0).unwrap();
            }
            out.render(480);
        }
        assert!(out.rx.slots() <= 960);
        assert_eq!(out.stats.xruns.load(Relaxed), 0);
    }
}
