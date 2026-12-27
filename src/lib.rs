//! OpenRustau: OpenUtau's worldline render engine in Rust, with the same C
//! interface. See worldline.h in OpenUtau for the contract of each function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments, clippy::needless_range_loop)]

mod analysis;
mod codec;
mod continuous;
mod effects;
mod fft;
#[cfg(windows)]
mod original;
mod pool;
mod rng;
mod simd;
mod synthesis;

use rayon::prelude::*;
use std::borrow::Cow;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice::{from_raw_parts, from_raw_parts_mut};

#[repr(C)]
pub struct AnalysisConfig {
    pub fs: i32,
    pub hop_size: i32,
    pub fft_size: i32,
    pub f0_floor: f32,
    pub frame_ms: f64,
}

/// Runs on the worker pool. A panic must not cross into the caller: it is
/// logged to %TEMP%\openrustau.log, and the caller fills in a safe result.
fn run<T: Send>(name: &str, f: impl FnOnce() -> T + Send) -> Option<T> {
    catch_unwind(AssertUnwindSafe(|| pool::pool().install(f)))
        .map_err(|e| {
            let what = e
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| e.downcast_ref::<&str>().copied())
                .unwrap_or("unknown error");
            log(&format!("{name}: {what}"));
        })
        .ok()
}

fn log(line: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("openrustau.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Frames whose f0 can't be a pitch (NaN, negative, above fs / 4) count as
/// unvoiced.
fn clean_f0(f0: &[f64], fs: i32) -> Cow<'_, [f64]> {
    let valid = |f: &f64| (0.0..=fs as f64 / 4.0).contains(f);
    if f0.iter().all(valid) {
        return Cow::Borrowed(f0);
    }
    Cow::Owned(f0.iter().map(|f| if valid(f) { *f } else { 0.0 }).collect())
}

/// Near-silent, fully aperiodic frames.
const SILENT_POWER: f64 = 1e-16;

#[no_mangle]
pub extern "C" fn F0FrameCount(length: i32, fs: i32, frame_period: f64, method: i32) -> i32 {
    if length <= 0 {
        return 0;
    }
    let count = (1000.0 * length as f64 / fs as f64 / frame_period) as i32 + 1;
    if method == 2 {
        let hop = ((fs as f64 * frame_period / 1000.0).round() as i32).max(1);
        return count.max(length / hop);
    }
    count
}

#[no_mangle]
pub unsafe extern "C" fn InitAnalysisConfig(
    config: *mut AnalysisConfig, fs: i32, hop_size: i32, fft_size: i32,
) {
    config.write(AnalysisConfig {
        fs,
        hop_size,
        fft_size,
        f0_floor: analysis::f0_floor(fs, fft_size as usize) as f32,
        frame_ms: hop_size as f64 * 1000.0 / fs as f64,
    });
}

#[no_mangle]
pub unsafe extern "C" fn DecodeMgc(
    f0_length: i32, mgc: *const f64, mgc_size: i32, fft_size: i32, fs: i32, spectrogram: *mut f64,
) {
    if f0_length <= 0 {
        return;
    }
    let (n, dims, fft) = (f0_length as usize, mgc_size as usize, fft_size as usize);
    let mgc = from_raw_parts(mgc, n * dims);
    let sp = from_raw_parts_mut(spectrogram, n * (fft / 2 + 1));
    if run("DecodeMgc", || codec::decode_mgc(mgc, dims, fs, fft, sp)).is_none() {
        sp.fill(SILENT_POWER);
    }
}

#[no_mangle]
pub unsafe extern "C" fn DecodeBap(
    f0_length: i32, bap: *const f64, fft_size: i32, fs: i32, aperiodicity: *mut f64,
) {
    if f0_length <= 0 {
        return;
    }
    let (n, fft) = (f0_length as usize, fft_size as usize);
    let bap = from_raw_parts(bap, n * analysis::number_of_aperiodicities(fs));
    let ap = from_raw_parts_mut(aperiodicity, n * (fft / 2 + 1));
    if run("DecodeBap", || codec::decode_bap(bap, fs, fft, ap)).is_none() {
        ap.fill(1.0);
    }
}

fn to_f64(x: &[f32]) -> Vec<f64> {
    x.iter().map(|v| *v as f64).collect()
}

#[no_mangle]
pub unsafe extern "C" fn WorldAnalysisF0In(
    config: *const AnalysisConfig, samples: *const f32, num_samples: i32, f0_in: *const f64,
    num_frames: i32, sp_env_out: *mut f64, ap_out: *mut f64,
) {
    if num_samples <= 0 || num_frames <= 0 {
        return;
    }
    let c = &*config;
    let (frames, fft) = (num_frames as usize, c.fft_size as usize);
    let x = to_f64(from_raw_parts(samples, num_samples as usize));
    let f0 = &*clean_f0(from_raw_parts(f0_in, frames), c.fs);
    let sp = from_raw_parts_mut(sp_env_out, frames * (fft / 2 + 1));
    let ap = from_raw_parts_mut(ap_out, frames * (fft / 2 + 1));
    let frame_s = c.frame_ms / 1000.0;
    let done = run("WorldAnalysisF0In", || {
        analysis::cheap_trick(&x, c.fs, frame_s, f0, fft, sp);
        analysis::d4c(&x, c.fs, frame_s, f0, fft, ap);
    });
    if done.is_none() {
        sp.fill(SILENT_POWER);
        ap.fill(1.0);
    }
}

#[no_mangle]
pub extern "C" fn WorldSynthesisSampleCount(f0_length: i32, frame_period: f64, fs: i32) -> i32 {
    synthesis::sample_count(f0_length.max(0) as usize, frame_period, fs) as i32
}

struct Curves<'a> {
    gender: Option<&'a [f64]>,
    tension: Option<&'a [f64]>,
    breathiness: Option<&'a [f64]>,
    voicing: Option<&'a [f64]>,
}

fn shift_all<'a>(sp: &'a [f64], bins: usize, gender: Option<&[f64]>) -> Cow<'a, [f64]> {
    match gender {
        Some(g) if g.iter().any(|v| effects::percent(*v) != 0.0) => {
            let mut out = vec![0.0; sp.len()];
            out.par_chunks_mut(bins)
                .zip(sp.par_chunks(bins))
                .zip(g)
                .with_min_len(16)
                .for_each(|((o, s), g)| effects::shift_gender(s, effects::percent(*g), o));
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(sp),
    }
}

/// Gain on the aperiodic part: [0, 0.5] -> [0, 1], (0.5, 1] -> (1, 3].
fn breath_gain(b: f64) -> f64 {
    if b > 0.5 { b * 4.0 - 1.0 } else { b * 2.0 }
}

fn world_synthesis(
    f0: &[f64], sp: &[f64], ap: &[f64], fft_size: usize, frame_ms: f64, fs: i32, c: &Curves,
    y: &mut [f64],
) {
    let bins = fft_size / 2 + 1;
    let sp = shift_all(sp, bins, c.gender);
    let tension: Vec<Option<Vec<f64>>> = match c.tension {
        Some(t) => f0
            .par_iter()
            .zip(t)
            .with_min_len(16)
            .map(|(f, t)| effects::tension(*f, fs, effects::percent(*t), bins))
            .collect(),
        None => vec![None; f0.len()],
    };
    let breathiness: Vec<f64> = match c.breathiness {
        Some(b) => b.iter().map(|b| breath_gain(*b)).collect(),
        None => vec![1.0; f0.len()],
    };
    let ones = vec![1.0; f0.len()];
    let p = synthesis::Params {
        f0,
        sp: &sp,
        ap,
        fft_size,
        frame_ms,
        fs,
        tension: &tension,
        breathiness: &breathiness,
        voicing: c.voicing.unwrap_or(&ones),
    };
    synthesis::synthesize(&p, y);
}

unsafe fn optional<'a>(p: *const f64, n: usize) -> Option<&'a [f64]> {
    (!p.is_null()).then(|| from_raw_parts(p, n))
}

/// The flags are C++ `bool`, of which only the low byte is defined.
#[no_mangle]
pub unsafe extern "C" fn WorldSynthesis(
    f0: *const f64, f0_length: i32, mgc_or_sp: *const f64, is_mgc: u8, mgc_size: i32,
    bap_or_ap: *const f64, is_bap: u8, fft_size: i32, frame_period: f64, fs: i32, y: *mut f64,
    gender: *const f64, tension: *const f64, breathiness: *const f64, voicing: *const f64,
) -> i32 {
    if f0_length <= 0 {
        return 0;
    }
    let (n, fft) = (f0_length as usize, fft_size as usize);
    let bins = fft / 2 + 1;
    let length = synthesis::sample_count(n, frame_period, fs);
    let f0 = &*clean_f0(from_raw_parts(f0, n), fs);
    let sp_width = if is_mgc != 0 { mgc_size as usize } else { bins };
    let ap_width = if is_bap != 0 { analysis::number_of_aperiodicities(fs) } else { bins };
    let sp = from_raw_parts(mgc_or_sp, n * sp_width);
    let ap = from_raw_parts(bap_or_ap, n * ap_width);
    let y = from_raw_parts_mut(y, length);
    let curves = Curves {
        gender: optional(gender, n),
        tension: optional(tension, n),
        breathiness: optional(breathiness, n),
        voicing: optional(voicing, n),
    };
    let done = run("WorldSynthesis", || {
        let mut sp = Cow::Borrowed(sp);
        if is_mgc != 0 {
            let mut out = vec![0.0; n * bins];
            codec::decode_mgc(&sp, sp_width, fs, fft, &mut out);
            sp = Cow::Owned(out);
        }
        let mut ap = Cow::Borrowed(ap);
        if is_bap != 0 {
            let mut out = vec![0.0; n * bins];
            codec::decode_bap(&ap, fs, fft, &mut out);
            ap = Cow::Owned(out);
        }
        world_synthesis(f0, &sp, &ap, fft, frame_period, fs, &curves, y);
    });
    if done.is_none() {
        y.fill(0.0);
    }
    length as i32
}

#[no_mangle]
pub unsafe extern "C" fn HnAnalysisF0In(
    config: *const AnalysisConfig, samples: *const f32, harmonic: *const f32, num_samples: i32,
    f0_in: *const f64, num_frames: i32, sp_env_out: *mut f64, sp_harmonic_out: *mut f64,
    ap_out: *mut f64,
) {
    if num_samples <= 0 || num_frames <= 0 {
        return;
    }
    let c = &*config;
    let (frames, fft, hop) = (num_frames as usize, c.fft_size as usize, c.hop_size as usize);
    let bins = fft / 2 + 1;
    let x = to_f64(from_raw_parts(samples, num_samples as usize));
    let h = to_f64(from_raw_parts(harmonic, num_samples as usize));
    let f0 = &*clean_f0(from_raw_parts(f0_in, frames), c.fs);
    let sp = from_raw_parts_mut(sp_env_out, frames * bins);
    let sp_h = from_raw_parts_mut(sp_harmonic_out, frames * bins);
    let ap = from_raw_parts_mut(ap_out, frames * bins);
    let frame_s = c.frame_ms / 1000.0;
    let done = run("HnAnalysisF0In", || {
        analysis::cheap_trick(&x, c.fs, frame_s, f0, fft, sp);
        analysis::cheap_trick(&h, c.fs, frame_s, f0, fft, sp_h);
        let noise: Vec<f64> = x.iter().zip(&h).map(|(x, h)| x - h).collect();
        let width = (400.0 / (c.fs as f64 / fft as f64)).round() as usize;
        let mut ph = continuous::stft_power(&h, hop, frames, fft);
        let mut pn = continuous::stft_power(&noise, hop, frames, fft);
        continuous::smooth_freq(&mut ph, bins, width);
        continuous::smooth_freq(&mut pn, bins, width);
        for (i, row) in ap.chunks_mut(bins).enumerate() {
            if f0[i] <= c.f0_floor as f64 {
                row.fill(1.0 - 1e-3);
                continue;
            }
            for (k, o) in row.iter_mut().enumerate() {
                let (h, n) = (ph[i * bins + k], pn[i * bins + k]);
                *o = (n / (h + n + 1e-20)).clamp(1e-3, 1.0 - 1e-3);
            }
        }
    });
    if done.is_none() {
        sp.fill(SILENT_POWER);
        sp_h.fill(SILENT_POWER);
        ap.fill(1.0 - 1e-3);
    }
}

#[no_mangle]
pub unsafe extern "C" fn WorldSynthesisContinuousNoise(
    f0: *const f64, f0_length: i32, sp: *const f64, harmonic_sp: *const f64, ap: *const f64,
    stretch: *const f64, fft_size: i32, hop_size: i32, fs: i32, seed: u64, y: *mut f64,
    gender: *const f64, tension: *const f64, breathiness: *const f64, voicing: *const f64,
) -> i32 {
    if f0_length <= 0 {
        return 0;
    }
    let (n, fft, hop) = (f0_length as usize, fft_size as usize, hop_size as usize);
    let bins = fft / 2 + 1;
    let frame_ms = hop_size as f64 * 1000.0 / fs as f64;
    let length = synthesis::sample_count(n, frame_ms, fs);
    let f0 = &*clean_f0(from_raw_parts(f0, n), fs);
    let sp = from_raw_parts(sp, n * bins);
    let harmonic_sp = from_raw_parts(harmonic_sp, n * bins);
    let ap = from_raw_parts(ap, n * bins);
    let stretch = from_raw_parts(stretch, n);
    let gender = from_raw_parts(gender, n);
    let tension = from_raw_parts(tension, n);
    let breathiness = from_raw_parts(breathiness, n);
    let voicing = from_raw_parts(voicing, n);
    let y = from_raw_parts_mut(y, length);

    let done = run("WorldSynthesisContinuousNoise", || {
        // Periodic half: fully periodic, without WORLD's own noise.
        let curves = Curves {
            gender: Some(gender),
            tension: Some(tension),
            breathiness: Some(&vec![0.0; n]),
            voicing: Some(voicing),
        };
        world_synthesis(f0, harmonic_sp, &vec![0.0; n * bins], fft, frame_ms, fs, &curves, y);

        // Noise half. Bins below f0 count as periodic.
        let floor = analysis::f0_floor(fs, fft);
        let power = continuous::window_power(hop);
        let mut target = vec![0.0; n * bins];
        target.par_chunks_mut(bins).enumerate().with_min_len(16).for_each(|(i, row)| {
            effects::shift_gender(&sp[i * bins..][..bins], effects::percent(gender[i]), row);
            let gain = breath_gain(breathiness[i]);
            let below = if f0[i] <= floor {
                0
            } else {
                (f0[i] * fft as f64 / fs as f64).ceil() as usize
            };
            for (k, (r, a)) in row.iter_mut().zip(&ap[i * bins..]).enumerate() {
                *r *= if k < below { 1e-3 } else { *a } * power * gain * gain;
            }
        });
        let alpha: Vec<f64> = stretch.iter().map(|s| (2.0 - s).clamp(0.0, 1.0)).collect();
        let noise = continuous::continuous_noise(&target, n, hop, length, &alpha, seed, fft);
        simd::add(y, &noise);
    });
    if done.is_none() {
        y.fill(0.0);
    }
    length as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: i32 = 44100;
    const HOP: i32 = 441;
    const FFT: i32 = 2048;
    const BINS: usize = 1025;

    /// Analysis then synthesis of x with a constant f0; both must stay finite.
    fn round_trip(x: &[f32], f0: f64, frames: usize) -> Vec<f64> {
        let f0 = vec![f0; frames];
        let (mut sp, mut ap) = (vec![0.0; frames * BINS], vec![0.0; frames * BINS]);
        let mut c = AnalysisConfig { fs: 0, hop_size: 0, fft_size: 0, f0_floor: 0.0, frame_ms: 0.0 };
        let n = frames as i32;
        let mut y = vec![f64::NAN; WorldSynthesisSampleCount(n, 10.0, FS) as usize];
        let null = std::ptr::null();
        unsafe {
            InitAnalysisConfig(&mut c, FS, HOP, FFT);
            WorldAnalysisF0In(
                &c, x.as_ptr(), x.len() as i32, f0.as_ptr(), n, sp.as_mut_ptr(), ap.as_mut_ptr(),
            );
            WorldSynthesis(
                f0.as_ptr(), n, sp.as_ptr(), 0, 0, ap.as_ptr(), 0, FFT, 10.0, FS, y.as_mut_ptr(),
                null, null, null, null,
            );
        }
        assert!(sp.iter().all(|v| v.is_finite() && *v > 0.0));
        assert!(ap.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(y.iter().all(|v| v.is_finite()));
        y
    }

    #[test]
    fn edge_cases() {
        let tone: Vec<f32> = (0..FS).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
        for f0 in [0.0, 30.0, 47.0, 64.8, 220.0, 1100.0, 3000.0, 11025.0, 1e5, -5.0, f64::NAN] {
            round_trip(&tone, f0, 101);
            round_trip(&vec![0.0; FS as usize], f0, 101);
            round_trip(&tone[..1], f0, 1);
            round_trip(&tone[..500], f0, 2);
            // More frames than samples.
            round_trip(&tone[..100], f0, 50);
        }
    }

    #[test]
    fn panics_are_contained() {
        assert!(run("test", || panic!("expected by a test")).is_none());
        assert_eq!(run("test", || 7), Some(7));
    }

    #[test]
    fn repeatable() {
        let x: Vec<f32> = (0..FS).map(|i| ((i * i) as f32 * 1e-5).sin() * 0.3).collect();
        let a = round_trip(&x, 200.0, 101);
        std::thread::scope(|s| {
            let t: Vec<_> = (0..4).map(|_| s.spawn(|| round_trip(&x, 200.0, 101))).collect();
            t.into_iter().for_each(|t| assert_eq!(t.join().unwrap(), a));
        });
    }

    #[test]
    fn long_phrase_exceeds_noise_table() {
        // 30 s: more samples than the shared random sequence holds.
        let x: Vec<f32> = (0..FS * 30).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
        round_trip(&x, 220.0, 3001);
    }

    #[test]
    fn empty_input() {
        assert_eq!(F0FrameCount(0, FS, 10.0, 0), 0);
        assert_eq!(WorldSynthesisSampleCount(0, 10.0, FS), 0);
    }
}
