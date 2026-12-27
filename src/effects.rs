//! Gender and tension, ported from worldline's effects.cpp. The spline is an
//! independent implementation of the textbook natural cubic spline.

use crate::simd;

/// The curve value in [0, 1] as the integer percentage the effects take.
pub fn percent(v: f64) -> f64 {
    ((v - 0.5) * 200.0).round()
}

/// Output bin i samples the envelope at bin i * 2^(value / 100).
pub fn shift_gender(src: &[f64], value: f64, out: &mut [f64]) {
    let width = src.len();
    let ratio = (value * 0.01).exp2();
    if ratio == 1.0 || ratio <= 0.0 || width < 2 {
        out.copy_from_slice(src);
        return;
    }
    for (i, o) in out.iter_mut().enumerate() {
        let p = (i as f64 * ratio).min(width as f64 - 1.0);
        let b = (p as usize).min(width - 2);
        let t = p - b as f64;
        *o = src[b] * (1.0 - t) + src[b + 1] * t;
    }
}

/// Power gain per bin, or None when tension leaves the frame unchanged.
pub fn tension(f0: f64, fs: i32, value: f64, width: usize) -> Option<Vec<f64>> {
    if f0 < 50.0 || value == 0.0 {
        return None;
    }
    let v = value * 0.01;
    let s0 = -1.5 * v;
    let s1 = if v < 0.0 { 4.0 * v } else { 2.0 * v };
    let step = f0 / (fs / 2) as f64 * width as f64;
    let (mut px, mut py) = (vec![0.0, step], vec![s0, s0]);
    let mut x = 4;
    while x as f64 * step < 250.0 {
        px.push(x as f64 * step);
        py.push(s1);
        x += 1;
    }
    while x as f64 * step < 350.0 {
        x += 1;
    }
    while x as f64 * step < width as f64 + step {
        px.push(x as f64 * step);
        py.push(0.0);
        x += 1;
    }
    if px.len() < 3 {
        return None;
    }
    let log = spline(&px, &py, width);
    let mut out = vec![0.0; width];
    simd::exp_scaled(&log, 1.0, &mut out);
    Some(out)
}

/// Natural cubic spline through (x, y), evaluated at 0, 1, .., n - 1.
fn spline(x: &[f64], y: &[f64], n: usize) -> Vec<f64> {
    let m = x.len();
    let h: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
    let slope: Vec<f64> = (0..m - 1).map(|i| (y[i + 1] - y[i]) / h[i]).collect();
    // Tridiagonal system for the quadratic coefficients; c[0] = c[m - 1] = 0.
    let (mut c, mut up) = (vec![0.0; m], vec![0.0; m]);
    for i in 1..m - 1 {
        let (a, b) = (h[i - 1] / 3.0, h[i] / 3.0);
        let d = 2.0 * (a + b) - a * up[i - 1];
        up[i] = b / d;
        c[i] = (slope[i] - slope[i - 1] - a * c[i - 1]) / d;
    }
    for i in (1..m - 1).rev() {
        c[i] -= up[i] * c[i + 1];
    }
    let mut k = 0;
    (0..n)
        .map(|i| {
            let t = i as f64;
            while k + 2 < m && x[k + 1] < t {
                k += 1;
            }
            let u = t - x[k];
            let b = slope[k] - (2.0 * c[k] + c[k + 1]) * h[k] / 3.0;
            let d = (c[k + 1] - c[k]) / (3.0 * h[k]);
            ((d * u + c[k]) * u + b) * u + y[k]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gender_samples_scaled_bin() {
        let src: Vec<f64> = (0..1025).map(|i| i as f64).collect();
        let mut out = vec![0.0; 1025];
        for v in [-100.0, -50.0, -15.0, 0.0, 15.0, 50.0, 100.0] {
            shift_gender(&src, v, &mut out);
            for (i, o) in out.iter().enumerate() {
                assert!((o - (i as f64 * (v * 0.01f64).exp2()).min(1024.0)).abs() < 1e-9);
            }
        }
    }
}
