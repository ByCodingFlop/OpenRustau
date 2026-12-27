//! Real FFTs on owned buffers, with plans shared between threads.

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
pub use rustfft::num_complex::Complex64;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type Plans = (Arc<dyn RealToComplex<f64>>, Arc<dyn ComplexToReal<f64>>);

fn plans(n: usize) -> Plans {
    static P: OnceLock<Mutex<HashMap<usize, Plans>>> = OnceLock::new();
    let mut map = P.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    map.entry(n)
        .or_insert_with(|| {
            let mut p = RealFftPlanner::new();
            (p.plan_fft_forward(n), p.plan_fft_inverse(n))
        })
        .clone()
}

pub struct Fft {
    r2c: Arc<dyn RealToComplex<f64>>,
    c2r: Arc<dyn ComplexToReal<f64>>,
    pub time: Vec<f64>,
    pub freq: Vec<Complex64>,
    scratch: Vec<Complex64>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        let (r2c, c2r) = plans(n);
        let s = r2c.get_scratch_len().max(c2r.get_scratch_len());
        Self {
            time: vec![0.0; n],
            freq: vec![Complex64::default(); n / 2 + 1],
            scratch: vec![Complex64::default(); s],
            r2c,
            c2r,
        }
    }
    /// time -> freq. Destroys time.
    pub fn forward(&mut self) {
        self.r2c.process_with_scratch(&mut self.time, &mut self.freq, &mut self.scratch).unwrap();
    }
    /// freq -> time, unnormalized. Destroys freq.
    pub fn inverse(&mut self) {
        self.freq[0].im = 0.0;
        self.freq.last_mut().unwrap().im = 0.0;
        self.c2r.process_with_scratch(&mut self.freq, &mut self.time, &mut self.scratch).unwrap();
    }
    pub fn power(&self, out: &mut [f64]) {
        for (o, c) in out.iter_mut().zip(&self.freq) {
            *o = c.re * c.re + c.im * c.im;
        }
    }
}
