//! Vérifie un câble virtuel de bout en bout, sans carte son ni guitare : envoie un
//! la 440 par le micro virtuel et le réenregistre à l'autre bout du câble.
//! Usage : cargo run --release -p openamp-audio --example mic_loop -- [secondes] [fichier brut f32]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use openamp_audio::*;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn main() {
    let secs: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let targets = list_mic_targets().expect("WASAPI");
    for t in &targets {
        println!("{} {} -> {:?}{}", if t.is_virtual { "[virtuel]" } else { "[  réel ]" }, t.name, t.mic, if t.mismatch { " (formats différents)" } else { "" });
    }
    let t = targets.into_iter().find(|t| t.is_virtual).expect("aucun câble virtuel");
    let tap = Arc::new(Tap::new(48000));
    let mic = VirtualMic::start(&MicConfig { on: true, device: t.name, gain_db: 0.0 }, tap.clone()).expect("micro virtuel");

    let host = cpal::host_from_id(cpal::HostId::Wasapi).unwrap();
    let name = t.mic.unwrap();
    let dev = host.devices().unwrap().find(|d| d.description().is_ok_and(|n| n.name() == name)).unwrap();
    let cfg = dev.default_input_config().unwrap();
    let (rate, ch) = (cfg.sample_rate() as f64, cfg.channels() as usize);
    let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
    let h = heard.clone();
    let rec = dev
        .build_input_stream::<f32, _, _>(
            cfg.config(),
            move |d: &[f32], _: &_| h.lock().unwrap().extend(d.iter().step_by(ch)),
            |e| println!("enregistrement : {e}"),
            None,
        )
        .unwrap();
    rec.play().unwrap();

    let start = Instant::now();
    let mut written = 0usize;
    while start.elapsed().as_secs_f64() < secs {
        let due = (start.elapsed().as_secs_f64() * 48000.0) as usize;
        while written + 64 <= due {
            let x: Vec<f32> = (written..written + 64).map(|i| (0.3 * (TAU * 440.0 * i as f64 / 48000.0).sin()) as f32).collect();
            tap.write(&x, &x);
            written += 64;
        }
        // Une pause durerait jusqu'à 15 ms : bien moins régulier qu'une carte son.
        std::thread::yield_now();
    }
    println!("micro virtuel : {} Hz, crête {:.3}, coupures {}, arrêté {}", mic.sample_rate, mic.take_peak(), mic.gaps(), mic.failed());
    let x = heard.lock().unwrap().clone();
    // Par tranches de 100 ms : niveau, et part du signal qui est bien un la 440.
    if let Some(path) = std::env::args().nth(2) {
        std::fs::write(path, x.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    }
    let part = rate as usize / 10;
    let (mut good, mut total, mut level) = (0, 0, 0.0);
    for p in x.chunks_exact(part).skip(10) {
        let (mut a, mut b, mut e) = (0.0, 0.0, 0.0);
        for (i, &s) in p.iter().enumerate() {
            let w = TAU * 440.0 * i as f64 / rate;
            a += s as f64 * w.sin();
            b += s as f64 * w.cos();
            e += (s as f64).powi(2);
        }
        let pure = 2.0 * (a * a + b * b) / part as f64 / e.max(1e-12);
        total += 1;
        good += (pure > 0.98 && e > 1e-3) as u32;
        level = (2.0 * e / part as f64).sqrt();
    }
    println!("« {name} » : {rate} Hz, {:.1} s reçues, amplitude {level:.3}, tranches propres {good}/{total}", x.len() as f64 / rate);
}
