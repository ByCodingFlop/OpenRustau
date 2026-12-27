//! Worldline-R1.1's continuous noise, ported from continuous_noise.cpp.

use crate::fft::Fft;
use crate::rng::Mt64;
use crate::simd;
use rayon::prelude::*;
use std::f64::consts::PI;

const CHUNK: usize = 32;

fn window(hop: usize) -> Vec<f64> {
    let n = 2 * hop;
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / (n as f64 - 1.0)).cos()).collect()
}

pub fn window_power(hop: usize) -> f64 {
    window(hop).iter().map(|v| v * v).sum()
}

/// Frame i's windowed samples in the middle of the zeroed buffer.
fn load_frame(y: &[f64], i: usize, hop: usize, w: &[f64], time: &mut [f64]) {
    time.fill(0.0);
    let start = time.len() / 2 - w.len() / 2;
    let lo = (i * hop) as i64 - (w.len() / 2) as i64;
    let from = (-lo).clamp(0, w.len() as i64) as usize;
    let to = (y.len() as i64 - lo).clamp(from as i64, w.len() as i64) as usize;
    for j in from..to {
        time[start + j] = y[(lo + j as i64) as usize] * w[j];
    }
}

pub fn stft_power(y: &[f64], hop: usize, frames: usize, fft_size: usize) -> Vec<f64> {
    let bins = fft_size / 2 + 1;
    let w = window(hop);
    let mut out = vec![0.0; frames * bins];
    out.par_chunks_mut(bins).enumerate().with_min_len(8).for_each_init(
        || Fft::new(fft_size),
        |fft, (i, row)| {
            load_frame(y, i, hop, &w, &mut fft.time);
            fft.forward();
            fft.power(row);
        },
    );
    out
}

/// Moving average over `width` bins with replicated edges, for every row.
pub fn smooth_freq(power: &mut [f64], bins: usize, width: usize) {
    if width <= 1 || bins == 0 {
        return;
    }
    power
        .par_chunks_mut(bins)
        .with_min_len(16)
        .for_each_init(Vec::new, |row, p| smooth_row(p, width, row));
}

fn smooth_row(p: &mut [f64], width: usize, row: &mut Vec<f64>) {
    let (bins, pad) = (p.len(), width / 2);
    row.clear();
    row.resize(pad, p[0]);
    row.extend_from_slice(p);
    row.resize(bins + 2 * pad, p[bins - 1]);
    let mut sum: f64 = row.iter().take(width).sum();
    for k in 0..bins {
        p[k] = sum / width as f64;
        if k + width < row.len() {
            sum += row[k + width] - row[k];
        }
    }
}

/// White noise shaped to `target`; see worldline.h for `alpha`.
pub fn continuous_noise(
    target: &[f64], frames: usize, hop: usize, length: usize, alpha: &[f64], seed: u64,
    fft_size: usize,
) -> Vec<f64> {
    let bins = fft_size / 2 + 1;
    let w = window(hop);
    let expected = window_power(hop);
    let log_expected = expected.ln();

    let mut engine = Mt64::new(seed);
    let mut excitation = vec![0.0; length];
    for pair in excitation.chunks_mut(2) {
        let r = (-2.0 * engine.uniform().ln()).sqrt();
        let (s, c) = (2.0 * PI * engine.uniform()).sin_cos();
        pair[0] = r * c;
        if let Some(v) = pair.get_mut(1) {
            *v = r * s;
        }
    }

    const FADE: usize = 16;
    let mut fade = vec![1.0 / fft_size as f64; fft_size];
    for j in 0..FADE {
        let v = j as f64 / FADE as f64;
        fade[j] *= v;
        fade[fft_size - 1 - j] *= 1.0 - (FADE - 1 - j) as f64 / FADE as f64;
    }

    // Overlap-add buffers start at sample `first * hop - fft_size / 2`.
    let parts: Vec<Vec<f64>> = (0..frames.div_ceil(CHUNK))
        .into_par_iter()
        .map_init(
            || (Fft::new(fft_size), vec![0.0; bins], vec![0.0; bins], vec![]),
            |(fft, measured, reference, row), chunk| {
                let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(frames);
                let mut buffer = vec![0.0; (range.len() - 1) * hop + fft_size];
                for (n, i) in range.enumerate() {
                    load_frame(&excitation, i, hop, &w, &mut fft.time);
                    fft.forward();
                    fft.power(measured);
                    smooth_row(measured, 3, row);
                    let a = alpha[i];
                    if a >= 1.0 {
                        reference.iter_mut().zip(measured.iter()).for_each(|(r, m)| *r = m + 1e-12);
                    } else if a <= 0.0 {
                        reference.fill(expected);
                    } else {
                        measured.iter_mut().for_each(|m| *m += 1e-12);
                        simd::ln_scaled(measured, a);
                        measured.iter_mut().for_each(|m| *m += (1.0 - a) * log_expected);
                        simd::exp_scaled(measured, 1.0, reference);
                    }
                    let t = &target[i * bins..(i + 1) * bins];
                    for ((c, t), r) in fft.freq.iter_mut().zip(t).zip(reference.iter()) {
                        *c *= (t / (r + 1e-12)).sqrt();
                    }
                    fft.inverse();
                    let out = &mut buffer[n * hop..][..fft_size];
                    for ((o, v), f) in out.iter_mut().zip(&fft.time).zip(&fade) {
                        *o += v * f;
                    }
                }
                buffer
            },
        )
        .collect();
    let mut ola = vec![0.0; length + fft_size];
    for (chunk, part) in parts.iter().enumerate() {
        if let Some(out) = ola.get_mut(chunk * CHUNK * hop..) {
            simd::add(out, part);
        }
    }
    let mut y = ola[fft_size / 2..fft_size / 2 + length].to_vec();
    relevel(&mut y, target, frames, hop, fft_size);
    y
}

/// Matches the power over the target's loudest quarter of entries.
fn relevel(y: &mut [f64], target: &[f64], frames: usize, hop: usize, fft_size: usize) {
    if target.is_empty() {
        return;
    }
    let mut sorted = target.to_vec();
    let q = (0.75 * (target.len() - 1) as f64) as usize;
    let threshold = *sorted.select_nth_unstable_by(q, f64::total_cmp).1;
    let got = stft_power(y, hop, frames, fft_size);
    let (mut want, mut have) = (0.0, 0.0);
    for (t, g) in target.iter().zip(&got) {
        if *t >= threshold {
            want += t;
            have += g;
        }
    }
    if want > 0.0 && have > 0.0 {
        let gain = (want / have).sqrt();
        y.iter_mut().for_each(|v| *v *= gain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_replicates_edges() {
        let mut p = vec![0.0, 3.0, 6.0, 9.0];
        smooth_freq(&mut p, 4, 3);
        assert_eq!(p, [1.0, 3.0, 6.0, 8.0]);
    }

    #[test]
    fn matches_world_noise_level() {
        let (hop, fft_size, frames, s) = (441, 2048, 400, 1e-4);
        let length = (frames - 1) * hop;
        let target = vec![s * window_power(hop); frames * (fft_size / 2 + 1)];
        for a in [1.0, 0.5, 0.0] {
            let y = continuous_noise(&target, frames, hop, length, &vec![a; frames], 7, fft_size);
            let mid = &y[length / 10..length * 9 / 10];
            let power = mid.iter().map(|v| v * v).sum::<f64>() / mid.len() as f64;
            assert!((10.0 * (power / s).log10()).abs() < 0.5, "alpha {a}");
        }
    }
}
