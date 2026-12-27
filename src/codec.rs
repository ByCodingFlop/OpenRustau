//! Decoding of WORLD's coded envelopes and aperiodicity.

use crate::analysis::{blank_bands, number_of_aperiodicities, BandAxis};
use crate::simd;
use rayon::prelude::*;
use rustfft::{num_complex::Complex64, FftPlanner};
use std::f64::consts::PI;

pub fn decode_bap(bap: &[f64], fs: i32, fft_size: usize, ap: &mut [f64]) {
    let bands = number_of_aperiodicities(fs);
    let axis = BandAxis::new(fs, fft_size);
    let blank = blank_bands(fs);
    ap.par_chunks_mut(fft_size / 2 + 1).zip(bap.par_chunks(bands)).with_min_len(16).for_each_init(
        || (blank.clone(), vec![]),
        |(coarse, tmp), (out, b)| {
            if b.iter().sum::<f64>() / bands as f64 > -0.5 {
                out.fill(1.0 - 1e-12);
                return;
            }
            coarse[1..=bands].copy_from_slice(b);
            axis.expand(coarse, tmp, out);
        },
    );
}

pub fn decode_mgc(mgc: &[f64], dims: usize, fs: i32, fft_size: usize, sp: &mut [f64]) {
    const M0: f64 = 1127.01048;
    const F0: f64 = 700.0;
    let n = fft_size / 2;
    let mel = |f: f64| M0 * (f / F0 + 1.0).ln();
    let (floor, ceil) = (mel(40.0), mel((fs as f64 / 2.0).min(20000.0)));
    let mut axis = vec![0.0];
    axis.extend((0..n).map(|i| {
        F0 * ((((ceil - floor) * i as f64 / n as f64 + floor) / M0).exp() - 1.0)
    }));
    axis.push(fs as f64 / 2.0);
    let mut k = 0;
    let at: Vec<(usize, f64)> = (0..=n)
        .map(|i| {
            let f = i as f64 * fs as f64 / fft_size as f64;
            while k + 2 < axis.len() && f >= axis[k + 1] {
                k += 1;
            }
            (k, (f - axis[k]) / (axis[k + 1] - axis[k]))
        })
        .collect();
    let norm = (fft_size as f64).sqrt() * (n as f64).sqrt();
    let dims_used = dims.min(n);
    let weight: Vec<Complex64> = (0..dims_used)
        .map(|i| {
            let (s, c) = (i as f64 * PI / fft_size as f64).sin_cos();
            let c = if i == 0 { c / 2f64.sqrt() } else { c };
            Complex64::new(c * norm, -s * norm)
        })
        .collect();
    // WORLD passes conjugated weights, so its "backward" FFT has the forward sign.
    let fft = FftPlanner::new().plan_fft_forward(n);
    sp.par_chunks_mut(n + 1).zip(mgc.par_chunks(dims)).with_min_len(16).for_each_init(
        || (vec![Complex64::default(); n], vec![0.0; n + 2], vec![0.0; n + 1]),
        |(z, m, log), (out, c)| {
            z.fill(Complex64::default());
            for ((z, w), c) in z.iter_mut().zip(&weight).zip(c) {
                *z = w * c;
            }
            fft.process(z);
            for i in 0..n / 2 {
                m[2 * i + 1] = z[i].re;
                m[2 * i + 2] = z[n - i - 1].re;
            }
            m[0] = m[1];
            m[n + 1] = m[n];
            for (o, &(b, t)) in log.iter_mut().zip(&at) {
                *o = m[b] + t * (m[b + 1] - m[b]);
            }
            simd::exp_scaled(log, 1.0 / n as f64, out);
        },
    );
}
