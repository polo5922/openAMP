//! Fait tourner la chaîne complète sur la carte son, sortie coupée, et affiche les mesures.
//! Usage : cargo run --release --example stability -- [secondes] [taille de bloc] [mic]
//! Avec `mic`, envoie aussi le son au premier câble virtuel trouvé.
use openamp_audio::*;
use openamp_dsp::Params;
use std::sync::atomic::Ordering::Relaxed;

fn main() {
    let mut args = std::env::args().skip(1);
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    let buffer: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(64);
    let with_mic = args.next().is_some_and(|s| s == "mic");
    let device = list_devices(Backend::Asio).expect("ASIO").into_iter().next().expect("aucun pilote ASIO");
    let cfg = AudioConfig { input: device.name.clone(), buffer, ..Default::default() };
    let mut p = Params::default();
    // Tous les effets, mais l'accordeur coupe la sortie : rien n'arrive aux enceintes.
    p.tuner = true;
    (p.comp.on, p.drive.on, p.eq.on, p.chorus.on, p.delay.on, p.reverb.on) = (true, true, true, true, true, true);
    let (run, _handle) = start(&cfg, p).expect("démarrage");
    println!("{} : {} Hz, bloc {} (forcé : {})", run.input_name, run.sample_rate, run.buffer, run.buffer_forced);
    let mic = with_mic.then(|| {
        let t = list_mic_targets().expect("WASAPI").into_iter().find(|t| t.is_virtual).expect("aucun câble virtuel");
        println!("micro virtuel : {}", t.name);
        VirtualMic::start(&MicConfig { on: true, device: t.name, gain_db: 0.0 }, run.tap.clone()).expect("micro virtuel")
    });
    let mut peak = 0.0f32;
    for s in 1..=secs {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let (avg, max) = run.stats.take_load();
        peak = peak.max(max);
        println!(
            "{s:>3} s  charge moy {:>5.1} %  pointe {:>5.1} %  craquements {}  latence pilote {:.2} + {:.2} ms  estimée {:.2} ms{}",
            avg * 100.0, max * 100.0, run.stats.xruns.load(Relaxed),
            run.stats.input_latency_us.load(Relaxed) as f32 / 1000.0,
            run.stats.output_latency_us.load(Relaxed) as f32 / 1000.0,
            run.estimated_latency_ms(),
            if run.stats.failed.load(Relaxed) { "  FLUX ARRÊTÉ" } else { "" }
        );
    }
    if let Some(m) = &mic {
        println!("micro virtuel : coupures {}, arrêté {}", m.gaps(), m.failed());
    }
    println!("échantillons traités : {}, pointe max {:.1} %", run.stats.frames.load(Relaxed), peak * 100.0);
}
