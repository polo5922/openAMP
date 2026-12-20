//! Vérifie la chaîne complète comme la carte son l'utilise.

use assert_no_alloc::{assert_no_alloc, AllocDisabler};
use openhamp_dsp::engine::NamAmp;
use openhamp_dsp::*;

// Interrompt le test si le thread audio alloue ou libère de la mémoire.
#[global_allocator]
static ALLOC: AllocDisabler = AllocDisabler;

const SR: f32 = 48000.0;

/// Accord joué toutes les demi-secondes, au niveau d'une vraie guitare.
fn guitar(i: usize) -> f32 {
    let t = (i % 24000) as f32 / SR;
    let tone = |f: f32| {
        (1..8).map(|h| (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32).sum::<f32>()
    };
    0.06 * (-4.0 * t).exp() * (tone(82.4) + tone(123.5) + tone(164.8))
}

fn all_on() -> Params {
    let mut p = Params::default();
    p.comp.on = true;
    p.drive.on = true;
    p.eq.on = true;
    p.chorus.on = true;
    p.delay.on = true;
    p.reverb.on = true;
    p
}

/// Petit WaveNet de même forme que les captures NAM « standard ».
fn fake_nam() -> NamAmp {
    let layer = |input: usize, channels: usize, head: usize, bias: bool| {
        format!(
            r#"{{"input_size":{input},"condition_size":1,"head_size":{head},"channels":{channels},
            "kernel_size":3,"dilations":[1,2,4,8,16,32,64,128,256,512],"activation":"Tanh",
            "gated":false,"head_bias":{bias}}}"#
        )
    };
    let count = |input: usize, c: usize, head: usize, bias: bool| {
        // rechannel + 10 couches (conv, mélange de la condition, 1x1) + tête
        input * c + 10 * ((3 * c * c + c) + c + (c * c + c)) + c * head + if bias { head } else { 0 }
    };
    let n = count(1, 16, 8, false) + count(16, 8, 1, true);
    let mut weights: Vec<String> =
        (0..n).map(|i| format!("{:.5}", ((i as f32 * 12.9898).sin() * 43758.547).fract() * 0.15)).collect();
    weights.push("0.02".into());
    let json = format!(
        r#"{{"version":"0.5.4","architecture":"WaveNet","config":{{"layers":[{},{}],"head":null,
        "head_scale":0.02}},"weights":[{}],"sample_rate":48000}}"#,
        layer(1, 16, 8, false),
        layer(16, 8, 1, true),
        weights.join(",")
    );
    NamAmp::new(Model::from_nam(&NamModel::from_json_str(&json).unwrap()).unwrap())
}

fn run(e: &mut Engine, from: usize, n: usize, block: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
    let mut i = from;
    while out.len() < n {
        let x: Vec<f32> = (i..i + block).map(guitar).collect();
        assert_no_alloc(|| e.process(&x, &mut l, &mut r));
        out.extend_from_slice(&l);
        i += block;
    }
    out
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
}

#[test]
fn every_setting_stays_finite_and_below_ceiling() {
    for channel in [Channel::Clean, Channel::Crunch, Channel::Lead] {
        for k in [0.0, 1.0] {
            let mut p = all_on();
            p.output_db = 12.0;
            p.amp = AmpParams {
                channel, gain: k, bass: k, mid: k, treble: k, presence: k, master: k, ..p.amp
            };
            p.drive.drive = k;
            p.delay.feedback = k;
            p.reverb.decay = k;
            let (mut e, _h) = Engine::new(SR, p);
            let y = run(&mut e, 0, 48000 * 4, 64);
            assert!(y.iter().all(|v| v.is_finite() && v.abs() <= 0.951), "{channel:?} {k}");
        }
    }
}

#[test]
fn channels_have_usable_and_similar_levels() {
    let mut levels = vec![];
    for channel in [Channel::Clean, Channel::Crunch, Channel::Lead] {
        let mut p = Params::default();
        p.amp.channel = channel;
        let (mut e, _h) = Engine::new(SR, p);
        let y = run(&mut e, 0, 96000, 64);
        levels.push(lin_to_db(rms(&y)));
    }
    println!("niveaux Clean/Crunch/Lead (dB RMS) : {levels:?}");
    let max = levels.iter().cloned().fold(f32::MIN, f32::max);
    let min = levels.iter().cloned().fold(f32::MAX, f32::min);
    assert!(max - min < 9.0 && min > -45.0 && max < -12.0, "{levels:?}");
}

#[test]
fn live_changes_do_not_allocate_or_click() {
    let (mut e, mut h) = Engine::new(SR, all_on());
    run(&mut e, 0, 48000, 64);
    assert!(h.load_nam(Some(fake_nam())));
    assert!(h.load_ir(Some(&[0.5, 0.2, -0.1])));
    let mut p = all_on();
    p.amp.source = AmpSource::Nam;
    h.set_params(p);
    let nam = run(&mut e, 48000, 48000, 64);
    assert!(rms(&nam[9600..]) > 1e-5, "la capture NAM est muette");
    p.amp.source = AmpSource::Builtin;
    p.amp.channel = Channel::Lead;
    h.set_params(p);
    assert!(h.load_nam(None));
    let y = run(&mut e, 96000, 48000, 64);
    assert!(y.iter().all(|v| v.is_finite()));
    h.collect();
}

#[test]
fn block_size_does_not_change_the_sound() {
    let out: Vec<_> = [32, 64, 1024]
        .iter()
        .map(|&b| run(&mut Engine::new(SR, all_on()).0, 0, 24576, b))
        .collect();
    for o in &out[1..] {
        assert!(out[0].iter().zip(o).all(|(a, b)| (a - b).abs() < 1e-5));
    }
}

#[test]
fn added_latency_is_below_half_a_millisecond() {
    for nam in [false, true] {
        let mut p = all_on();
        p.gate.on = false;
        p.chorus.on = false;
        p.delay.on = false;
        p.reverb.on = false;
        p.amp.source = if nam { AmpSource::Off } else { AmpSource::Builtin };
        let (mut e, _h) = Engine::new(SR, p);
        let mut x = vec![0.0; 9600];
        x[4800] = 0.5;
        let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
        e.process(&x, &mut l, &mut r);
        let peak = l[4800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // Premier instant où la réponse devient nettement audible.
        let at = l[4800..].iter().position(|v| v.abs() > peak * 0.25).unwrap();
        println!("retard du traitement : {at} échantillons ({:.2} ms)", at as f32 / 48.0);
        assert!(at < 24, "{at}");
    }
}

/// À lancer en release : `cargo test --release -- --nocapture cpu`.
#[test]
fn cpu_fits_in_small_buffers() {
    for nam in [false, true] {
        for block in [32usize, 64, 128] {
            let mut p = all_on();
            p.amp.source = if nam { AmpSource::Nam } else { AmpSource::Builtin };
            let (mut e, mut h) = Engine::new(SR, p);
            if nam {
                h.load_nam(Some(fake_nam()));
            }
            run(&mut e, 0, 48000, block);
            let blocks = 5 * 48000 / block;
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            let mut times: Vec<f64> = (0..blocks)
                .map(|b| {
                    let x: Vec<f32> = (b * block..(b + 1) * block).map(guitar).collect();
                    let t = std::time::Instant::now();
                    e.process(&x, &mut l, &mut r);
                    t.elapsed().as_secs_f64()
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let budget = block as f64 / SR as f64;
            let load = |q: f64| 100.0 * times[((times.len() - 1) as f64 * q) as usize] / budget;
            println!(
                "{} bloc {block:>3} : médiane {:.1} %, 99,9e centile {:.1} % du temps disponible",
                if nam { "NAM   " } else { "intégré" },
                load(0.5),
                load(0.999)
            );
            if !cfg!(debug_assertions) {
                assert!(load(0.99) < 50.0);
            }
        }
    }
}

#[test]
fn chain_order_matters_and_incomplete_chain_is_silent() {
    let render = |chain: Chain| {
        let mut p = all_on();
        p.chain = chain;
        let (mut e, _h) = Engine::new(SR, p);
        run(&mut e, 0, 48000, 64)
    };
    let normal = render(Chain::default());
    let mut reversed = Node::ALL;
    reversed.reverse();
    let reversed = render(Chain::new(&reversed, true));
    assert!(rms(&normal[24000..]) > 0.01 && rms(&reversed[24000..]) > 0.01);
    let diff: Vec<f32> = normal.iter().zip(&reversed).map(|(a, b)| a - b).collect();
    assert!(rms(&diff[24000..]) > 0.01, "l'ordre ne change rien");
    assert!(reversed.iter().all(|v| v.is_finite() && v.abs() <= 0.951));

    // Guitare branchée directement sur la sortie : le son passe.
    assert!(rms(&render(Chain::new(&[], true))[24000..]) > 0.005);
    // Câble débranché : rien ne sort.
    assert!(render(Chain::new(&[Node::Amp], false))[4800..].iter().all(|v| v.abs() < 1e-4));
}

#[test]
fn chain_survives_json() {
    let c = Chain::new(&[Node::Drive, Node::Amp, Node::Drive, Node::Reverb], true);
    assert_eq!(c.nodes(), [Node::Drive, Node::Amp, Node::Reverb]);
    let back: Chain = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(back, c);
}
