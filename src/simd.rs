//! Branch-free `exp`, `ln` and `sincos` that the compiler can vectorize, plus
//! the slice kernels built on them. AVX2/FMA is selected at run time, so the
//! same DLL also runs on CPUs without it.

const MAGIC: f64 = 6755399441055744.0; // 1.5 * 2^52
const LN2_HI: f64 = 6.931_471_803_691_238e-1;
const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
const PIO2_HI: f64 = 1.570_796_326_734_125_6;
const PIO2_LO: f64 = 6.077_100_506_506_192e-11;

#[inline(always)]
fn fm<const F: bool>(a: f64, b: f64, c: f64) -> f64 {
    if F {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

#[inline(always)]
fn exp1<const F: bool>(x: f64) -> f64 {
    let x = x.clamp(-708.0, 709.0);
    let t = fm::<F>(x, std::f64::consts::LOG2_E, MAGIC);
    let k = t - MAGIC;
    let r = fm::<F>(k, -LN2_LO, fm::<F>(k, -LN2_HI, x));
    let mut p = 1.0 / 479001600.0;
    p = fm::<F>(p, r, 1.0 / 39916800.0);
    p = fm::<F>(p, r, 1.0 / 3628800.0);
    p = fm::<F>(p, r, 1.0 / 362880.0);
    p = fm::<F>(p, r, 1.0 / 40320.0);
    p = fm::<F>(p, r, 1.0 / 5040.0);
    p = fm::<F>(p, r, 1.0 / 720.0);
    p = fm::<F>(p, r, 1.0 / 120.0);
    p = fm::<F>(p, r, 1.0 / 24.0);
    p = fm::<F>(p, r, 1.0 / 6.0);
    p = fm::<F>(p, r, 0.5);
    p = fm::<F>(p, r, 1.0);
    p = fm::<F>(p, r, 1.0);
    p * f64::from_bits(t.to_bits().wrapping_add(1023) << 52)
}

/// Natural logarithm of a positive finite number.
#[inline(always)]
fn ln1<const F: bool>(x: f64) -> f64 {
    const SQRT_HALF: u64 = 0x3fe6_a09e_667f_3bcd;
    let t = x.to_bits().wrapping_add(0x3ff0_0000_0000_0000 - SQRT_HALF);
    let k = f64::from_bits((t >> 52) | 0x4330_0000_0000_0000) - (4503599627370496.0 + 1023.0);
    let m = f64::from_bits((t & 0x000f_ffff_ffff_ffff) + SQRT_HALF);
    let s = (m - 1.0) / (m + 1.0);
    let z = s * s;
    let mut p = 1.0 / 21.0;
    p = fm::<F>(p, z, 1.0 / 19.0);
    p = fm::<F>(p, z, 1.0 / 17.0);
    p = fm::<F>(p, z, 1.0 / 15.0);
    p = fm::<F>(p, z, 1.0 / 13.0);
    p = fm::<F>(p, z, 1.0 / 11.0);
    p = fm::<F>(p, z, 1.0 / 9.0);
    p = fm::<F>(p, z, 1.0 / 7.0);
    p = fm::<F>(p, z, 1.0 / 5.0);
    p = fm::<F>(p, z, 1.0 / 3.0);
    let s2 = 2.0 * s;
    k * LN2_HI + (s2 + (s2 * z * p + k * LN2_LO))
}

#[inline(always)]
fn sincos1<const F: bool>(x: f64) -> (f64, f64) {
    let t = fm::<F>(x, std::f64::consts::FRAC_2_PI, MAGIC);
    let q = t - MAGIC;
    let r = fm::<F>(q, -PIO2_LO, fm::<F>(q, -PIO2_HI, x));
    let z = r * r;
    let mut s = -1.0 / 1307674368000.0;
    s = fm::<F>(s, z, 1.0 / 6227020800.0);
    s = fm::<F>(s, z, -1.0 / 39916800.0);
    s = fm::<F>(s, z, 1.0 / 362880.0);
    s = fm::<F>(s, z, -1.0 / 5040.0);
    s = fm::<F>(s, z, 1.0 / 120.0);
    s = fm::<F>(s, z, -1.0 / 6.0);
    let s = fm::<F>(s * z, r, r);
    let mut c = 1.0 / 20922789888000.0;
    c = fm::<F>(c, z, -1.0 / 87178291200.0);
    c = fm::<F>(c, z, 1.0 / 479001600.0);
    c = fm::<F>(c, z, -1.0 / 3628800.0);
    c = fm::<F>(c, z, 1.0 / 40320.0);
    c = fm::<F>(c, z, -1.0 / 720.0);
    c = fm::<F>(c, z, 1.0 / 24.0);
    c = fm::<F>(c, z, -0.5);
    let c = fm::<F>(c, z, 1.0);
    let bits = t.to_bits();
    let swap = 0u64.wrapping_sub(bits & 1);
    let (sb, cb) = (s.to_bits(), c.to_bits());
    let sin = ((sb & !swap) | (cb & swap)) ^ ((bits & 2) << 62);
    let cos = ((cb & !swap) | (sb & swap)) ^ ((bits.wrapping_add(1) & 2) << 62);
    (f64::from_bits(sin), f64::from_bits(cos))
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn has_fma() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

macro_rules! kernel {
    ($(#[$m:meta])* $name:ident($($a:ident: $t:ty),*) $body:block) => {
        $(#[$m])*
        pub fn $name($($a: $t),*) {
            #[inline(always)]
            fn imp<const F: bool>($($a: $t),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                unsafe fn fast($($a: $t),*) { imp::<true>($($a),*) }
                if has_fma() {
                    // SAFETY: the CPU features were just checked.
                    return unsafe { fast($($a),*) };
                }
            }
            imp::<false>($($a),*)
        }
    };
}

kernel!(/// `x = scale * ln(x)`
ln_scaled(x: &mut [f64], scale: f64) {
    for v in x.iter_mut() { *v = ln1::<F>(*v) * scale; }
});

kernel!(/// `out = exp(scale * x)`
exp_scaled(x: &[f64], scale: f64, out: &mut [f64]) {
    for (o, v) in out.iter_mut().zip(x) { *o = exp1::<F>(*v * scale); }
});

kernel!(/// `(re, im) = exp(re + i * im)`, in place
cexp(re: &mut [f64], im: &mut [f64]) {
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        let m = exp1::<F>(*r);
        let (s, c) = sincos1::<F>(*i);
        *r = m * c;
        *i = m * s;
    }
});

kernel!(/// `sin[i], cos[i]` of `step * (first + i)`
sincos_ramp(first: f64, step: f64, sin: &mut [f64], cos: &mut [f64]) {
    let n = sin.len().min(cos.len()).min(i32::MAX as usize) as i32;
    let (sin, cos) = (&mut sin[..n as usize], &mut cos[..n as usize]);
    for i in 0..n {
        let (s, c) = sincos1::<F>(step * (first + i as f64));
        sin[i as usize] = s;
        cos[i as usize] = c;
    }
});

kernel!(/// Hann window `0.5 cos(step * i) + 0.5` for i in -h..=h
hann(step: f64, w: &mut [f64]) {
    let n = w.len() as i32;
    let h = n / 2;
    for i in 0..n {
        w[i as usize] = 0.5 * sincos1::<F>(step * (i - h) as f64).1 + 0.5;
    }
});

kernel!(/// Blackman window for i in -h..=h; cos(2a) = 2 cos(a)^2 - 1
blackman(step: f64, w: &mut [f64]) {
    let n = w.len() as i32;
    let h = n / 2;
    for i in 0..n {
        let c = sincos1::<F>(step * (i - h) as f64).1;
        w[i as usize] = 0.42 + 0.5 * c + 0.08 * (2.0 * c * c - 1.0);
    }
});

kernel!(/// `out = a * (1 - t) + b * t`
lerp(a: &[f64], b: &[f64], t: f64, out: &mut [f64]) {
    for ((o, a), b) in out.iter_mut().zip(a).zip(b) { *o = (1.0 - t) * *a + t * *b; }
});

kernel!(/// `y += x`
add(y: &mut [f64], x: &[f64]) {
    for (y, x) in y.iter_mut().zip(x) { *y += *x; }
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_std() {
        for i in 1..20000 {
            let x = i as f64 * 0.013 - 130.0;
            let p = (x * 2.0).exp();
            let (s, c) = sincos1::<false>(x);
            assert!((s - x.sin()).abs() < 1e-14 && (c - x.cos()).abs() < 1e-14, "{x}");
            assert!((exp1::<false>(x) / x.exp() - 1.0).abs() < 1e-13, "{x}");
            assert!((ln1::<false>(p) - p.ln()).abs() < 1e-13 * p.ln().abs().max(1.0), "{x}");
        }
    }
}
