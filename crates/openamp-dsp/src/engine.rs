use crate::amp::Amp;
use crate::convolver::Convolver;
use crate::dynamics::{Compressor, Drive, Gate, Limiter};
use crate::filters::{Biquad, Coefs, Smooth};
use crate::modulation::{Chorus, Delay};
use crate::reverb::Reverb;
use crate::{db_to_lin, ir, AmpSource, Node, Params};
use nam_rs::Model;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

/// Taille maximale traitée d'un coup ; les blocs plus grands sont découpés.
const MAX_BLOCK: usize = 256;

/// Capture NAM prête à jouer, avec sa correction de volume.
pub struct NamAmp {
    model: Model,
    gain: f32,
}

impl NamAmp {
    pub fn new(model: Model) -> Self {
        // Aligne toutes les captures sur le même volume perçu.
        let gain = model.loudness().map_or(1.0, |l| db_to_lin((-18.0 - l).clamp(-30.0, 30.0)));
        Self { model, gain }
    }
}

enum Load {
    Nam(Option<Box<NamAmp>>),
    Cab(Box<Convolver>),
}

/// Niveaux lus par l'interface.
#[derive(Default)]
pub struct Meters {
    input: AtomicU32,
    output: AtomicU32,
    gate_open: AtomicBool,
}

impl Meters {
    fn raise(cell: &AtomicU32, v: f32) {
        if v > f32::from_bits(cell.load(Relaxed)) {
            cell.store(v.to_bits(), Relaxed);
        }
    }
    /// Crêtes (entrée, sortie) depuis le dernier appel.
    pub fn take_peaks(&self) -> (f32, f32) {
        (f32::from_bits(self.input.swap(0, Relaxed)), f32::from_bits(self.output.swap(0, Relaxed)))
    }
    pub fn gate_open(&self) -> bool {
        self.gate_open.load(Relaxed)
    }
}

/// Côté interface : envoie réglages et captures au moteur, sans jamais le bloquer.
pub struct Handle {
    params: Producer<Params>,
    loads: Producer<Load>,
    trash: Consumer<Load>,
    pub tuner: Consumer<f32>,
    pub meters: Arc<Meters>,
    pub sample_rate: f32,
}

impl Handle {
    /// Renvoie faux si la file est pleine : réessayer à l'image suivante.
    pub fn set_params(&mut self, p: Params) -> bool {
        self.params.push(p).is_ok()
    }
    pub fn load_nam(&mut self, amp: Option<NamAmp>) -> bool {
        self.loads.push(Load::Nam(amp.map(Box::new))).is_ok()
    }
    /// `None` remet le baffle par défaut.
    pub fn load_ir(&mut self, ir: Option<&[f32]>) -> bool {
        let conv = match ir {
            Some(ir) => Convolver::new(ir),
            None => Convolver::new(&ir::default_cab(self.sample_rate)),
        };
        self.loads.push(Load::Cab(Box::new(conv))).is_ok()
    }
    /// Libère ici ce que le thread audio n'utilise plus.
    pub fn collect(&mut self) {
        while self.trash.pop().is_ok() {}
    }
}

pub struct Engine {
    params: Params,
    rx_params: Consumer<Params>,
    rx_loads: Consumer<Load>,
    trash: Producer<Load>,
    tuner: Producer<f32>,
    meters: Arc<Meters>,
    sr: f32,

    input: Smooth,
    gate: Gate,
    gate_mix: Smooth,
    comp: Compressor,
    comp_mix: Smooth,
    drive: Drive,
    drive_mix: Smooth,
    amp: Amp,
    nam: Option<Box<NamAmp>>,
    amp_in: Smooth,
    amp_out: Smooth,
    nam_dc: Biquad,
    /// Source réellement jouée ; change uniquement sortie coupée.
    source: AmpSource,
    cab: Box<Convolver>,
    cab_mix: Smooth,
    cab_level: Smooth,
    eq: [Biquad; 4],
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
    output: Smooth,
    /// Coupure brève qui masque un changement d'ampli ou de baffle.
    duck: Smooth,
    limiter: Limiter,
    left: [f32; MAX_BLOCK],
    right: [f32; MAX_BLOCK],
}

impl Engine {
    pub fn new(sr: f32, params: Params) -> (Self, Handle) {
        let (tx_params, rx_params) = RingBuffer::new(64);
        let (tx_loads, rx_loads) = RingBuffer::new(8);
        let (tx_trash, rx_trash) = RingBuffer::new(16);
        let (tx_tuner, rx_tuner) = RingBuffer::new(sr as usize / 2);
        let meters = Arc::new(Meters::default());
        let flag = || Smooth::new(0.0, sr, 8.0);
        let mut e = Self {
            params,
            rx_params,
            rx_loads,
            trash: tx_trash,
            tuner: tx_tuner,
            meters: meters.clone(),
            sr,
            input: Smooth::new(1.0, sr, 20.0),
            gate: Gate::new(sr),
            gate_mix: flag(),
            comp: Compressor::new(sr),
            comp_mix: flag(),
            drive: Drive::new(sr),
            drive_mix: flag(),
            amp: Amp::new(sr),
            nam: None,
            amp_in: Smooth::new(1.0, sr, 20.0),
            amp_out: Smooth::new(1.0, sr, 20.0),
            nam_dc: Biquad::new(Coefs::highpass(sr, 10.0, 0.707)),
            source: params.amp.source,
            cab: Box::new(Convolver::new(&ir::default_cab(sr))),
            cab_mix: flag(),
            cab_level: Smooth::new(1.0, sr, 20.0),
            eq: [Biquad::new(Coefs::IDENTITY); 4],
            chorus: Chorus::new(sr),
            delay: Delay::new(sr),
            reverb: Reverb::new(sr),
            output: Smooth::new(0.0, sr, 30.0),
            duck: Smooth::new(1.0, sr, 4.0),
            limiter: Limiter::new(sr),
            left: [0.0; MAX_BLOCK],
            right: [0.0; MAX_BLOCK],
        };
        e.amp.set_channel(params.amp.channel);
        e.apply(params);
        let handle = Handle {
            params: tx_params,
            loads: tx_loads,
            trash: rx_trash,
            tuner: rx_tuner,
            meters,
            sample_rate: sr,
        };
        (e, handle)
    }

    fn apply(&mut self, p: Params) {
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        self.params = p;
        self.input.set(db_to_lin(p.input_db));
        let muted = p.tuner || !p.chain.complete;
        self.output.set(if muted { 0.0 } else { db_to_lin(p.output_db) });
        self.gate.set(&p.gate);
        self.gate_mix.set(on(p.gate.on));
        self.comp.set(&p.comp);
        self.comp_mix.set(on(p.comp.on));
        self.drive.set(&p.drive);
        self.drive_mix.set(on(p.drive.on));
        self.amp.set(&p.amp);
        self.amp_in.set(db_to_lin(p.amp.input_db));
        self.amp_out.set(db_to_lin(p.amp.output_db));
        self.cab_mix.set(on(p.cab.on));
        self.cab_level.set(db_to_lin(p.cab.level_db));
        let g = |db: f32| if p.eq.on { db } else { 0.0 };
        self.eq[0].c = Coefs::low_shelf(self.sr, 110.0, g(p.eq.low_db));
        self.eq[1].c = Coefs::peak(self.sr, 400.0, 0.8, g(p.eq.low_mid_db));
        self.eq[2].c = Coefs::peak(self.sr, 1600.0, 0.8, g(p.eq.high_mid_db));
        self.eq[3].c = Coefs::high_shelf(self.sr, 4500.0, g(p.eq.high_db));
        self.chorus.set(&p.chorus);
        self.delay.set(&p.delay);
        self.reverb.set(&p.reverb);
    }

    /// Reçoit les réglages et échange les captures quand la sortie est coupée.
    fn update(&mut self) {
        let mut latest = None;
        while let Ok(p) = self.rx_params.pop() {
            latest = Some(p);
        }
        if let Some(p) = latest {
            self.apply(p);
        }
        let want = self.params.amp;
        let pending = !self.rx_loads.is_empty()
            || self.source != want.source
            || self.amp.channel() != want.channel;
        self.duck.set(if pending { 0.0 } else { 1.0 });
        if !(pending && self.duck.is_off()) {
            return;
        }
        self.source = want.source;
        if self.amp.channel() != want.channel {
            self.amp.set_channel(want.channel);
            self.amp.set(&want);
        }
        while !self.trash.is_full() {
            let old = match self.rx_loads.pop() {
                Ok(Load::Nam(n)) => Load::Nam(std::mem::replace(&mut self.nam, n)),
                Ok(Load::Cab(c)) => Load::Cab(std::mem::replace(&mut self.cab, c)),
                Err(_) => break,
            };
            let _ = self.trash.push(old);
        }
    }

    /// Traite un bloc mono vers stéréo. Les trois tranches ont la même longueur.
    pub fn process(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let _ftz = FlushDenormals::new();
        for ((i, l), r) in input
            .chunks(MAX_BLOCK)
            .zip(left.chunks_mut(MAX_BLOCK))
            .zip(right.chunks_mut(MAX_BLOCK))
        {
            self.block(i, l, r);
        }
    }

    fn block(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        self.update();
        let n = input.len();
        let mut peak_in = 0.0f32;
        for (b, &x) in self.left.iter_mut().zip(input) {
            let x = if x.is_finite() { x } else { 0.0 };
            if self.params.tuner {
                let _ = self.tuner.push(x);
            }
            let x = x * self.input.next();
            peak_in = peak_in.max(x.abs());
            *b = x;
        }

        // Le signal reste mono jusqu'au premier effet stéréo ; un effet mono
        // placé ensuite reçoit la somme des deux côtés, comme une vraie pédale.
        let mut stereo = false;
        let chain = self.params.chain;
        for &node in chain.nodes() {
            if node.is_stereo() {
                if !stereo {
                    self.right[..n].copy_from_slice(&self.left[..n]);
                    stereo = true;
                }
            } else if stereo {
                for (l, r) in self.left[..n].iter_mut().zip(&self.right[..n]) {
                    *l = 0.5 * (*l + r);
                }
                stereo = false;
            }
            self.run(node, n);
        }
        if !stereo {
            self.right[..n].copy_from_slice(&self.left[..n]);
        }

        let mut peak_out = 0.0f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let g = self.output.next() * self.duck.next();
            let (a, b) = self.limiter.tick(self.left[i] * g, self.right[i] * g);
            peak_out = peak_out.max(a.abs()).max(b.abs());
            (*l, *r) = (a, b);
        }
        Meters::raise(&self.meters.input, peak_in);
        Meters::raise(&self.meters.output, peak_out);
        self.meters.gate_open.store(self.gate.is_open(), Relaxed);
    }

    /// Passe les `n` premiers échantillons dans un effet.
    fn run(&mut self, node: Node, n: usize) {
        let buf = &mut self.left[..n];
        match node {
            Node::Gate => {
                for x in buf {
                    let g = self.gate.tick(*x);
                    *x += (g - *x) * self.gate_mix.next();
                }
            }
            Node::Comp => {
                for x in buf {
                    let mix = self.comp_mix.next();
                    if !self.comp_mix.is_off() {
                        *x += (self.comp.tick(*x) - *x) * mix;
                    }
                }
            }
            Node::Drive => {
                for x in buf {
                    let mix = self.drive_mix.next();
                    if !self.drive_mix.is_off() {
                        *x += (self.drive.tick(*x) - *x) * mix;
                    }
                }
            }
            Node::Amp => match (self.source, &mut self.nam) {
                (AmpSource::Builtin, _) => {
                    for x in buf {
                        let y = self.amp.tick(*x * self.amp_in.next());
                        *x = y * self.amp_out.next();
                    }
                }
                (AmpSource::Nam, Some(nam)) => {
                    buf.iter_mut().for_each(|x| *x *= self.amp_in.next());
                    nam.model.process_buffer(buf);
                    for x in buf.iter_mut() {
                        *x = self.nam_dc.tick(*x) * nam.gain * self.amp_out.next();
                    }
                }
                // Pas de capture chargée : le son direct passe.
                (AmpSource::Nam, None) | (AmpSource::Off, _) => {}
            },
            Node::Cab => {
                for x in buf {
                    let wet = self.cab.tick(*x) * self.cab_level.next();
                    *x += (wet - *x) * self.cab_mix.next();
                }
            }
            Node::Eq => {
                for x in buf {
                    for f in &mut self.eq {
                        *x = f.tick(*x);
                    }
                }
            }
            Node::Chorus | Node::Delay | Node::Reverb => {
                let right = &mut self.right[..n];
                for (l, r) in buf.iter_mut().zip(right) {
                    (*l, *r) = match node {
                        Node::Chorus => self.chorus.tick(*l, *r),
                        Node::Delay => self.delay.tick(*l, *r),
                        _ => self.reverb.tick(*l, *r),
                    };
                }
            }
        }
    }
}

/// Met à zéro les nombres dénormalisés, qui ralentissent fortement le processeur
/// quand une réverbération s'éteint. Restaure l'état à la fin du bloc.
struct FlushDenormals(#[cfg(target_arch = "x86_64")] u32);

impl FlushDenormals {
    fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut old = 0u32;
            // SAFETY : SSE est toujours présent en x86_64 ; seuls les bits FTZ et DAZ changent.
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut old, options(nostack));
                let new = old | 0x8040;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &new, options(nostack, readonly));
            }
            Self(old)
        }
        #[cfg(not(target_arch = "x86_64"))]
        Self()
    }
}

impl Drop for FlushDenormals {
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        // SAFETY : restaure la valeur lue dans `new`.
        unsafe {
            std::arch::asm!("ldmxcsr [{}]", in(reg) &self.0, options(nostack, readonly));
        }
    }
}
