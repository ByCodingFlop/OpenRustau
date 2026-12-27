//! CheapTrick (spectral envelope) and D4C (aperiodicity), ported from WORLD.

use crate::fft::Fft;
use crate::{rng, simd};
use rayon::prelude::*;
use std::f64::consts::PI;

const SAFEGUARD: f64 = 1e-12;
const DEFAULT_F0: f64 = 500.0;
const FLOOR_F0_D4C: f64 = 47.0;
const LOWEST_F0_LOVETRAIN: f64 = 40.0;
const FREQUENCY_INTERVAL: f64 = 3000.0;
const UPPER_LIMIT: f64 = 15000.0;

pub fn f0_floor(fs: i32, fft_size: usize) -> f64 {
    3.0 * fs as f64 / (fft_size as f64 - 3.0)
}

pub fn number_of_aperiodicities(fs: i32) -> usize {
    (UPPER_LIMIT.min(fs as f64 / 2.0 - FREQUENCY_INTERVAL) / FREQUENCY_INTERVAL).max(0.0) as usize
}

fn round(x: f64) -> i64 {
    if x > 0.0 { (x + 0.5) as i64 } else { (x - 0.5) as i64 }
}

/// Adds the mirrored 0..f0 band to itself.
fn dc_correction(p: &mut [f64], f0: f64, df: f64, tmp: &mut Vec<f64>) {
    let n = 1 + (f0 / df) as usize;
    tmp.clear();
    tmp.extend((0..n).map(|i| {
        let pos = (f0 / df - i as f64).max(0.0);
        let b = pos as usize;
        p[b] + (p[b + 1] - p[b]) * (pos - b as f64)
    }));
    simd::add(&mut p[..n], tmp);
}

/// Moving average over `width` Hz: the difference of the cumulative sum at two
/// positions whose fractional parts are the same for every bin.
fn linear_smoothing(input: &[f64], width: f64, df: f64, out: &mut [f64], cum: &mut Vec<f64>) {
    let half = input.len() - 1;
    let b = (width / df) as usize + 1;
    cum.clear();
    let mut sum = 0.0;
    let mut push = |v: f64| {
        sum += v * df;
        cum.push(sum);
    };
    (0..b).for_each(|i| push(input[b - i]));
    input[..half].iter().for_each(|v| push(*v));
    (0..=b).for_each(|i| push(input[half - i]));

    let origin = b as f64 - 0.5;
    let (lo, hi) = (origin - width / 2.0 / df, origin + width / 2.0 / df);
    let (l, h) = (lo as usize, hi as usize);
    let (lf, hf) = (lo - l as f64, hi - h as f64);
    let n = half + 1;
    let (l0, l1) = (&cum[l..l + n], &cum[l + 1..l + 1 + n]);
    let (h0, h1) = (&cum[h..h + n], &cum[h + 1..h + 1 + n]);
    let out = &mut out[..n];
    for i in 0..n {
        let low = l0[i] + (l1[i] - l0[i]) * lf;
        let high = h0[i] + (h1[i] - h0[i]) * hf;
        out[i] = (high - low) / width;
    }
}

/// x around `position` times the window, minus the weighted mean.
fn windowed(x: &[f64], fs: f64, position: f64, w: &[f64], noise: &[u32], out: &mut [f64]) {
    let h = (w.len() / 2) as i64;
    let first = round(position * fs + 0.001) - h;
    let last = x.len() as i64 - 1;
    let n = w.len();
    if first >= 0 && first + n as i64 <= x.len() as i64 {
        let x = &x[first as usize..first as usize + n];
        for i in 0..n {
            out[i] = x[i] * w[i] + rng::scale(noise[i]) * SAFEGUARD;
        }
    } else {
        for i in 0..n {
            out[i] = x[(first + i as i64).clamp(0, last) as usize] * w[i]
                + rng::scale(noise[i]) * SAFEGUARD;
        }
    }
    let k = out[..n].iter().sum::<f64>() / w.iter().sum::<f64>();
    for i in 0..n {
        out[i] -= w[i] * k;
    }
    out[n..].fill(0.0);
}

/// Start of each frame's share of the random sequence, given each frame's use.
fn offsets(f0: &[f64], used: impl Fn(f64) -> usize) -> Vec<usize> {
    let mut sum = 0;
    f0.iter()
        .map(|&f| {
            let o = sum;
            sum += used(f);
            o
        })
        .collect()
}

struct CheapTrick {
    fft: Fft,
    window: Vec<f64>,
    tmp: Vec<f64>,
    sin: Vec<f64>,
    cos: Vec<f64>,
}

/// Spectral envelopes of x at frames `frame_s` apart, `fft_size / 2 + 1` bins each.
pub fn cheap_trick(x: &[f64], fs: i32, frame_s: f64, f0: &[f64], fft_size: usize, sp: &mut [f64]) {
    const Q1: f64 = -0.15;
    let bins = fft_size / 2 + 1;
    let floor = f0_floor(fs, fft_size);
    let fs = fs as f64;
    let df = fs / fft_size as f64;
    let used = |f: f64| if f <= floor { DEFAULT_F0 } else { f };
    let window_length = |f: f64| 2 * round(1.5 * fs / f) as usize + 1;
    let offset = offsets(f0, |f| window_length(used(f)) + bins);

    sp.par_chunks_mut(bins).zip(f0).enumerate().with_min_len(4).for_each_init(
        || CheapTrick {
            fft: Fft::new(fft_size),
            window: vec![],
            tmp: vec![],
            sin: vec![0.0; bins],
            cos: vec![0.0; bins],
        },
        |c, (i, (out, &f))| {
            let f = used(f);
            let n = window_length(f);
            let noise = rng::safeguard(offset[i], n + bins);
            c.window.resize(n, 0.0);
            simd::hann(PI * f / 1.5 / fs, &mut c.window);
            let norm = c.window.iter().map(|w| w * w).sum::<f64>().sqrt();
            c.window.iter_mut().for_each(|w| *w /= norm);
            windowed(x, fs, i as f64 * frame_s, &c.window, &noise[..n], &mut c.fft.time);
            c.fft.forward();
            c.fft.power(out);
            dc_correction(out, f, df, &mut c.tmp);

            let t = &mut c.fft.time;
            linear_smoothing(out, f * 2.0 / 3.0, df, &mut t[..bins], &mut c.tmp);
            for (v, r) in t[..bins].iter_mut().zip(&noise[n..]) {
                *v = (*v + rng::scale(*r).abs() * f64::EPSILON).max(f64::MIN_POSITIVE);
            }
            simd::ln_scaled(&mut t[..bins], 1.0);
            for k in 1..bins - 1 {
                t[fft_size - k] = t[k];
            }
            c.fft.forward();

            // Smoothing and compensation lifters, with cos(2a) = 1 - 2 sin(a)^2.
            let step = PI * f / fs;
            simd::sincos_ramp(0.0, step, &mut c.sin, &mut c.cos);
            let scale = 1.0 / fft_size as f64;
            for (k, v) in c.fft.freq.iter_mut().enumerate() {
                let s = c.sin[k];
                let smoothing = if k == 0 { 1.0 } else { s / (step * k as f64) };
                let compensation = 1.0 - 4.0 * Q1 * s * s;
                v.re *= smoothing * compensation * scale;
                v.im = 0.0;
            }
            c.fft.inverse();
            simd::exp_scaled(&c.fft.time[..bins], 1.0, out);
        },
    );
}

struct D4c {
    fft: Fft,
    window: Vec<f64>,
    ramp: Vec<f64>,
    tmp: Vec<f64>,
    centroid: Vec<f64>,
    power: Vec<f64>,
    delay: Vec<f64>,
    first: Vec<rustfft::num_complex::Complex64>,
}

impl D4c {
    /// Adds the energy centroid at `position` to `self.centroid`.
    fn add_centroid(&mut self, x: &[f64], fs: f64, position: f64, noise: &[u32]) {
        windowed(x, fs, position, &self.window, noise, &mut self.fft.time);
        let n = self.window.len();
        let t = &mut self.fft.time;
        let norm = 1.0 / t[..n].iter().map(|v| v * v).sum::<f64>().sqrt();
        for i in 0..n {
            t[i] *= norm;
            self.ramp[i] = t[i] * (i as f64 + 1.0);
        }
        self.fft.forward();
        std::mem::swap(&mut self.fft.freq, &mut self.first);
        self.fft.time[..n].copy_from_slice(&self.ramp[..n]);
        self.fft.time[n..].fill(0.0);
        self.fft.forward();
        for ((c, a), b) in self.centroid.iter_mut().zip(&self.first).zip(&self.fft.freq) {
            *c += a.re * b.re + a.im * b.im;
        }
    }
}

/// Precomputed interpolation from the 3 kHz bands to the bins, in log scale.
pub struct BandAxis(Vec<(usize, f64)>);

impl BandAxis {
    pub fn new(fs: i32, fft_size: usize) -> Self {
        let n = number_of_aperiodicities(fs);
        let nyquist = fs as f64 / 2.0;
        let axis = |i: usize| if i <= n { i as f64 * FREQUENCY_INTERVAL } else { nyquist };
        Self(
            (0..=fft_size / 2)
                .map(|k| {
                    let f = k as f64 * fs as f64 / fft_size as f64;
                    let b = ((f / FREQUENCY_INTERVAL) as usize).min(n);
                    (b, (f - axis(b)) / (axis(b + 1) - axis(b)))
                })
                .collect(),
        )
    }
    /// `bands` in dB, including the 0 Hz and Nyquist entries.
    pub fn expand(&self, bands: &[f64], tmp: &mut Vec<f64>, out: &mut [f64]) {
        tmp.clear();
        tmp.extend(self.0.iter().map(|&(b, t)| bands[b] + t * (bands[b + 1] - bands[b])));
        simd::exp_scaled(tmp, std::f64::consts::LN_10 / 20.0, out);
    }
}

pub fn blank_bands(fs: i32) -> Vec<f64> {
    let mut b = vec![0.0; number_of_aperiodicities(fs) + 2];
    b[0] = -60.0;
    *b.last_mut().unwrap() = -SAFEGUARD;
    b
}

/// Aperiodicity, as D4C with threshold 0. WORLD's "love train" voicing pass is
/// left out: with that threshold its result is never used. The random numbers
/// it would have consumed are skipped.
pub fn d4c(x: &[f64], fs_hz: i32, frame_s: f64, f0: &[f64], fft_size: usize, ap: &mut [f64]) {
    let bins = fft_size / 2 + 1;
    let fs = fs_hz as f64;
    let n4 = 2usize << ((4.0 * fs / FLOOR_F0_D4C + 1.0).ln() / std::f64::consts::LN_2) as u32;
    let bins4 = n4 / 2 + 1;
    let df = fs / n4 as f64;
    let bands = number_of_aperiodicities(fs_hz);
    let half_band = (FREQUENCY_INTERVAL * n4 as f64 / fs) as usize;
    let band_length = 2 * half_band + 1;
    let nuttall: Vec<f64> = (0..band_length)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / (band_length as f64 - 1.0);
            0.355768 - 0.487396 * t.cos() + 0.144232 * (2.0 * t).cos() - 0.012604 * (3.0 * t).cos()
        })
        .collect();
    let boundary = round(n4 as f64 * 8.0 / band_length as f64) as usize;
    let axis = BandAxis::new(fs_hz, fft_size);
    let blank = blank_bands(fs_hz);

    let window_length = |f: f64| 2 * round(2.0 * fs / f) as usize + 1;
    let love: usize = f0
        .iter()
        .filter(|f| **f != 0.0)
        .map(|f| 2 * round(1.5 * fs / f.max(LOWEST_F0_LOVETRAIN)) as usize + 1)
        .sum();
    let offset = offsets(f0, |f| if f == 0.0 { 0 } else { 3 * window_length(f.max(FLOOR_F0_D4C)) });

    ap.par_chunks_mut(bins).zip(f0).enumerate().with_min_len(4).for_each_init(
        || {
            let c = D4c {
                fft: Fft::new(n4),
                window: vec![],
                ramp: vec![0.0; n4],
                tmp: vec![],
                centroid: vec![0.0; bins4],
                power: vec![0.0; bins4],
                delay: vec![0.0; bins4],
                first: vec![Default::default(); bins4],
            };
            (c, blank.clone())
        },
        |(c, coarse), (i, (out, &f))| {
            if f == 0.0 {
                out.fill(1.0 - SAFEGUARD);
                return;
            }
            let f = f.max(FLOOR_F0_D4C);
            let t = i as f64 * frame_s;
            let n = window_length(f);
            let noise = rng::safeguard(love + offset[i], 3 * n);
            c.window.resize(n, 0.0);

            simd::blackman(PI * f / 2.0 / fs, &mut c.window);
            c.centroid.fill(0.0);
            c.add_centroid(x, fs, t - 0.25 / f, &noise[..n]);
            c.add_centroid(x, fs, t + 0.25 / f, &noise[n..2 * n]);
            dc_correction(&mut c.centroid, f, df, &mut c.tmp);

            simd::hann(PI * f / 2.0 / fs, &mut c.window);
            windowed(x, fs, t, &c.window, &noise[2 * n..], &mut c.fft.time);
            c.fft.forward();
            c.fft.power(&mut c.power);
            dc_correction(&mut c.power, f, df, &mut c.tmp);
            linear_smoothing(&c.power, f, df, &mut c.delay, &mut c.tmp);

            for (p, (g, s)) in c.power.iter_mut().zip(c.centroid.iter().zip(&c.delay)) {
                *p = g / s.max(SAFEGUARD);
            }
            linear_smoothing(&c.power, f / 2.0, df, &mut c.delay, &mut c.tmp);
            linear_smoothing(&c.delay, f, df, &mut c.power, &mut c.tmp);
            for (d, s) in c.delay.iter_mut().zip(&c.power) {
                *d -= s;
            }

            for b in 0..bands {
                let center = (FREQUENCY_INTERVAL * (b as f64 + 1.0) * n4 as f64 / fs) as usize;
                let d = &c.delay[center - half_band..][..band_length];
                for ((o, d), w) in c.fft.time.iter_mut().zip(d).zip(&nuttall) {
                    *o = d * w;
                }
                c.fft.time[band_length..].fill(0.0);
                c.fft.forward();
                c.fft.power(&mut c.power);
                // Power outside the `boundary + 1` strongest bins, over the total.
                let split = bins4 - 1 - boundary;
                c.power.select_nth_unstable_by(split, f64::total_cmp);
                let low: f64 = c.power[..split].iter().sum();
                let total = low + c.power[split..].iter().sum::<f64>();
                coarse[b + 1] = (10.0 * (low / total).log10() + (f - 100.0) / 50.0).min(0.0);
            }
            axis.expand(coarse, &mut c.tmp, out);
        },
    );
}
