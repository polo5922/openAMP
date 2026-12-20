//! Convolution sans latence : la tête de l'IR est calculée directement, la suite
//! par FFT en blocs partitionnés, terminée juste avant d'être nécessaire.

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

const P: usize = 128;
const BINS: usize = P + 1;

pub struct Convolver {
    /// Tête de l'IR, inversée pour un produit scalaire contigu.
    head: [f32; P],
    /// Historique doublé : toujours P échantillons contigus disponibles.
    hist: [f32; 2 * P],
    pos: usize,
    parts: Vec<[Complex32; BINS]>,
    spectra: Vec<[Complex32; BINS]>,
    newest: usize,
    prev: [f32; P],
    cur: [f32; P],
    tail: [f32; P],
    time: Vec<f32>,
    acc: Vec<Complex32>,
    scratch: Vec<Complex32>,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
}

impl Convolver {
    pub fn new(ir: &[f32]) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(2 * P);
        let inv = planner.plan_fft_inverse(2 * P);
        let mut scratch =
            vec![Complex32::default(); fwd.get_scratch_len().max(inv.get_scratch_len())];
        let mut head = [0.0; P];
        for (i, &v) in ir.iter().take(P).enumerate() {
            head[P - 1 - i] = v;
        }
        let mut time = vec![0.0; 2 * P];
        let parts: Vec<_> = ir
            .get(P..)
            .unwrap_or(&[])
            .chunks(P)
            .map(|c| {
                time.fill(0.0);
                for (t, v) in time.iter_mut().zip(c) {
                    // realfft ne normalise pas l'aller-retour.
                    *t = v / (2 * P) as f32;
                }
                let mut out = [Complex32::default(); BINS];
                fwd.process_with_scratch(&mut time, &mut out, &mut scratch)
                    .expect("tailles fixes");
                out
            })
            .collect();
        Self {
            head,
            hist: [0.0; 2 * P],
            pos: 0,
            spectra: vec![[Complex32::default(); BINS]; parts.len()],
            parts,
            newest: 0,
            prev: [0.0; P],
            cur: [0.0; P],
            tail: [0.0; P],
            time,
            acc: vec![Complex32::default(); BINS],
            scratch,
            fwd,
            inv,
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let i = self.pos;
        self.hist[i] = x;
        self.hist[i + P] = x;
        self.cur[i] = x;
        let window = &self.hist[i + 1..i + 1 + P];
        // Somme par voies de 8 pour que le compilateur vectorise.
        let mut lanes = [0.0f32; 8];
        for (h, w) in self.head.chunks_exact(8).zip(window.chunks_exact(8)) {
            for k in 0..8 {
                lanes[k] += h[k] * w[k];
            }
        }
        let y = lanes.iter().sum::<f32>() + self.tail[i];
        self.pos += 1;
        if self.pos == P {
            self.pos = 0;
            self.compute_tail();
        }
        y
    }

    /// Un bloc de P échantillons vient d'être reçu : prépare la queue du suivant.
    fn compute_tail(&mut self) {
        if self.parts.is_empty() {
            return;
        }
        let n = self.parts.len();
        self.time[..P].copy_from_slice(&self.prev);
        self.time[P..].copy_from_slice(&self.cur);
        self.prev = self.cur;
        self.newest = (self.newest + n - 1) % n;
        let _ = self.fwd.process_with_scratch(
            &mut self.time,
            &mut self.spectra[self.newest],
            &mut self.scratch,
        );
        self.acc.fill(Complex32::default());
        for (k, part) in self.parts.iter().enumerate() {
            let spec = &self.spectra[(self.newest + k) % n];
            for ((a, p), s) in self.acc.iter_mut().zip(part).zip(spec) {
                *a += p * s;
            }
        }
        // La transformée inverse exige des extrémités réelles.
        self.acc[0].im = 0.0;
        self.acc[P].im = 0.0;
        let _ = self.inv.process_with_scratch(&mut self.acc, &mut self.time, &mut self.scratch);
        self.tail.copy_from_slice(&self.time[P..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_direct_convolution() {
        let mut seed = 1u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        for len in [1, 100, 128, 129, 1000] {
            let ir: Vec<f32> = (0..len).map(|_| rnd() * 0.1).collect();
            let x: Vec<f32> = (0..3000).map(|_| rnd()).collect();
            let mut c = Convolver::new(&ir);
            for n in 0..x.len() {
                let y = c.tick(x[n]);
                let want: f32 = (0..len.min(n + 1)).map(|k| ir[k] * x[n - k]).sum();
                assert!((y - want).abs() < 1e-4, "IR {len}, échantillon {n} : {y} / {want}");
            }
        }
    }
}
