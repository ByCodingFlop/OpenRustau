//! WORLD's synthesis with worldline's tension, breathiness and voicing.

use crate::fft::Fft;
use crate::{rng, simd};
use rayon::prelude::*;
use std::f64::consts::PI;

const SAFEGUARD: f64 = 1e-12;
const DEFAULT_F0: f64 = 500.0;
/// Pulses per parallel task. Fixed, so the output doesn't depend on the
/// number of threads.
const CHUNK: usize = 24;

pub struct Params<'a> {
    pub f0: &'a [f64],
    /// Envelopes and aperiodicity, `fft_size / 2 + 1` bins per frame.
    pub sp: &'a [f64],
    pub ap: &'a [f64],
    pub fft_size: usize,
    pub frame_ms: f64,
    pub fs: i32,
    /// Per frame power gain, None for 1.
    pub tension: &'a [Option<Vec<f64>>],
    pub breathiness: &'a [f64],
    pub voicing: &'a [f64],
}

struct Pulse {
    index: usize,
    shift: f64,
    voiced: bool,
}

pub fn sample_count(frames: usize, frame_ms: f64, fs: i32) -> usize {
    if frames == 0 {
        return 0;
    }
    1 + ((frames - 1) as f64 * frame_ms / 1000.0 * fs as f64) as usize
}

fn pulses(p: &Params, length: usize) -> Vec<Pulse> {
    let fs = p.fs as f64;
    let frame_s = p.frame_ms / 1000.0;
    let lowest = (p.fs as usize / p.fft_size) as f64 + 1.0;
    let mut f0: Vec<f64> = p.f0.iter().map(|&f| if f < lowest { 0.0 } else { f }).collect();
    let mut vuv: Vec<f64> = f0.iter().map(|&f| if f == 0.0 { 0.0 } else { 1.0 }).collect();
    for v in [&mut f0, &mut vuv] {
        let last = v[v.len() - 1];
        let before = v[v.len().saturating_sub(2)];
        v.push(last * 2.0 - before);
    }

    let mut out = vec![];
    let (mut k, mut phase, mut before, mut before_voiced) = (0, 0.0, 0.0, false);
    for i in 0..length {
        let t = i as f64 / fs;
        while k + 2 < f0.len() && t >= (k + 1) as f64 * frame_s {
            k += 1;
        }
        let x0 = k as f64 * frame_s;
        let s = (t - x0) / ((k + 1) as f64 * frame_s - x0);
        let voiced = vuv[k] + s * (vuv[k + 1] - vuv[k]) > 0.5;
        let f = if voiced { f0[k] + s * (f0[k + 1] - f0[k]) } else { DEFAULT_F0 };
        phase += 2.0 * PI * f / fs;
        let wrapped = phase % (2.0 * PI);
        if i > 0 && (wrapped - before).abs() > PI {
            // Where the phase crossed 2 pi between samples i - 1 and i.
            let y1 = before - 2.0 * PI;
            out.push(Pulse { index: i - 1, shift: -y1 / (wrapped - y1) / fs, voiced: before_voiced });
        }
        before = wrapped;
        before_voiced = voiced;
    }
    out
}

fn dc_remover(n: usize) -> Vec<f64> {
    let mut r: Vec<f64> = (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * (i.min(n - 1 - i) as f64 + 1.0) / (1.0 + n as f64)).cos())
        .collect();
    let sum: f64 = r.iter().sum();
    r.iter_mut().for_each(|v| *v /= sum);
    r
}

struct Worker {
    fft: Fft,
    sp: Vec<f64>,
    ap: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    response: Vec<f64>,
}

impl Worker {
    /// `self.re` holds the log amplitude; leaves the minimum phase spectrum in
    /// `self.re` and `self.im`. The cepstrum of the mirrored log amplitude is
    /// real, so both transforms are real ones.
    fn minimum_phase(&mut self) {
        let n = self.fft.time.len();
        let half = n / 2;
        self.fft.time[..=half].copy_from_slice(&self.re);
        for k in 1..half {
            self.fft.time[n - k] = self.re[k];
        }
        self.fft.forward();
        let t = &mut self.fft.time;
        let scale = 1.0 / n as f64;
        for (t, c) in t.iter_mut().zip(&self.fft.freq) {
            *t = c.re * 2.0 * scale;
        }
        t[0] *= 0.5;
        t[half] *= 0.5;
        t[half + 1..].fill(0.0);
        self.fft.forward();
        for ((r, i), c) in self.re.iter_mut().zip(self.im.iter_mut()).zip(&self.fft.freq) {
            *r = c.re;
            *i = c.im;
        }
        simd::cexp(&mut self.re, &mut self.im);
    }

    fn periodic(&mut self, tension: Option<&[f64]>, shift: f64, dc: &[f64], gain: f64) {
        match tension {
            None => {
                for ((o, s), a) in self.re.iter_mut().zip(&self.sp).zip(&self.ap) {
                    *o = s * (1.0 - a) + SAFEGUARD;
                }
            }
            Some(t) => {
                for (((o, s), a), t) in self.re.iter_mut().zip(&self.sp).zip(&self.ap).zip(t) {
                    *o = s * (1.0 - a) * t + SAFEGUARD;
                }
            }
        }
        simd::ln_scaled(&mut self.re, 0.5);
        self.minimum_phase();
        // Fractional delay: a phase ramp by complex rotation.
        let n = self.fft.time.len();
        let (ds, dc_) = (2.0 * PI * shift / n as f64).sin_cos();
        let (mut s, mut c) = (0.0f64, 1.0f64);
        for ((o, re), im) in self.fft.freq.iter_mut().zip(&self.re).zip(&self.im) {
            o.re = re * c + im * s;
            o.im = im * c - re * s;
            (s, c) = (s * dc_ + c * ds, c * dc_ - s * ds);
        }
        self.fft.inverse();
        // The first half of the shifted response is replaced by the DC remover's.
        let half = n / 2;
        let t = &self.fft.time[..half];
        let sum: f64 = t.iter().sum();
        let (first, second) = self.response.split_at_mut(half);
        for (o, d) in first.iter_mut().zip(dc) {
            *o -= sum * d * gain;
        }
        for ((o, v), d) in second.iter_mut().zip(t).zip(&dc[half..]) {
            *o += (v - sum * d) * gain;
        }
    }

    fn aperiodic(&mut self, voiced: bool, noise: &[u32], gain: f64) {
        if voiced {
            for ((o, s), a) in self.re.iter_mut().zip(&self.sp).zip(&self.ap) {
                *o = s * a;
            }
        } else {
            self.re.copy_from_slice(&self.sp);
        }
        simd::ln_scaled(&mut self.re, 0.5);
        self.minimum_phase();
        let n = self.fft.time.len();
        // Longer pulses than the FFT can't be represented, as in WORLD.
        let noise = &noise[..noise.len().min(n)];
        let mut sum = 0.0;
        for (t, v) in self.fft.time.iter_mut().zip(noise) {
            *t = rng::scale(*v);
            sum += *t;
        }
        let mean = sum / noise.len() as f64;
        self.fft.time[..noise.len()].iter_mut().for_each(|t| *t -= mean);
        self.fft.time[noise.len()..].fill(0.0);
        self.fft.forward();
        for ((c, re), im) in self.fft.freq.iter_mut().zip(&self.re).zip(&self.im) {
            let (a, b) = (c.re, c.im);
            c.re = re * a - im * b;
            c.im = re * b + im * a;
        }
        self.fft.inverse();
        let half = n / 2;
        let (first, second) = self.response.split_at_mut(half);
        for (o, v) in first.iter_mut().zip(&self.fft.time[half..]) {
            *o += v * gain;
        }
        for (o, v) in second.iter_mut().zip(&self.fft.time[..half]) {
            *o += v * gain;
        }
    }
}

pub fn synthesize(p: &Params, y: &mut [f64]) {
    y.fill(0.0);
    let n = p.fft_size;
    let bins = n / 2 + 1;
    let frames = p.f0.len();
    let pulses = pulses(p, y.len());
    if pulses.len() < 2 {
        return;
    }
    let base = pulses[0].index;
    let noise = rng::sequence(pulses[pulses.len() - 1].index - base);
    let dc = dc_remover(n);
    let frame_s = p.frame_ms / 1000.0;
    let fs = p.fs as f64;
    let length = y.len();

    // The last pulse has no length, and so no energy.
    let count = pulses.len() - 1;
    let parts: Vec<(usize, Vec<f64>)> = (0..count.div_ceil(CHUNK))
        .into_par_iter()
        .map_init(
            || Worker {
                fft: Fft::new(n),
                sp: vec![0.0; bins],
                ap: vec![0.0; bins],
                re: vec![0.0; bins],
                im: vec![0.0; bins],
                response: vec![0.0; n],
            },
            |w, chunk| {
                let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(count);
                // Buffer position 0 is sample `start - n / 2 + 1`.
                let start = pulses[range.start].index;
                let mut buffer = vec![0.0; pulses[range.end - 1].index - start + n];
                for i in range {
                    let pulse = &pulses[i];
                    let next = pulses[i + 1].index;
                    let position = pulse.index as f64 / fs / frame_s;
                    let frame = (position as usize).min(frames - 1);
                    let ceil = (position.ceil() as usize).min(frames - 1);
                    let (breathiness, voicing) = (p.breathiness[frame], p.voicing[frame]);

                    let t = if frame == ceil { 0.0 } else { position - frame as f64 };
                    let row = |a: &'static str, f: usize| {
                        let m = if a == "sp" { p.sp } else { p.ap };
                        &m[f * bins..(f + 1) * bins]
                    };
                    simd::lerp(row("sp", frame), row("sp", ceil), t, &mut w.sp);
                    w.sp.iter_mut().for_each(|v| *v = v.abs().max(f64::MIN_POSITIVE));
                    for ((o, a), b) in w.ap.iter_mut().zip(row("ap", frame)).zip(row("ap", ceil)) {
                        let safe = |v: f64| v.min(0.999999999999).max(0.001);
                        let v = (1.0 - t) * safe(*a) + t * safe(*b);
                        *o = v * v;
                    }

                    w.response.fill(0.0);
                    let noise_size = (next - pulse.index) as f64;
                    if pulse.voiced && w.ap[0] <= 0.999 && voicing != 0.0 {
                        let gain = voicing * noise_size.sqrt() / n as f64;
                        w.periodic(p.tension[frame].as_deref(), pulse.shift * fs, &dc, gain);
                    }
                    if breathiness != 0.0 {
                        let noise = &noise[pulse.index - base..next - base];
                        w.aperiodic(pulse.voiced, noise, breathiness / n as f64);
                    }
                    simd::add(&mut buffer[pulse.index - start..][..n], &w.response);
                }
                (start, buffer)
            },
        )
        .collect();

    for (start, buffer) in parts {
        let offset = start as i64 - n as i64 / 2 + 1;
        let skip = (-offset).max(0) as usize;
        let at = offset.max(0) as usize;
        if at < length && skip < buffer.len() {
            simd::add(&mut y[at..], &buffer[skip..]);
        }
    }
}
