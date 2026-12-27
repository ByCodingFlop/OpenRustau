//! Compares two worldline libraries on the same input: how far apart their
//! results are, and how long each takes.
//!
//! cargo run --release --example compare -- ORIGINAL.dll NEW.dll [VOICE.wav]
//!
//! Without a recording it uses a synthetic voice. Only 16-bit PCM is read.
#![cfg_attr(not(windows), allow(unused))]

use std::ffi::{c_char, c_void, CString};
use std::time::Instant;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[repr(C)]
#[derive(Default)]
struct Config {
    fs: i32,
    hop: i32,
    fft: i32,
    floor: f32,
    ms: f64,
}

type Pd = *const f64;
type Md = *mut f64;
type FrameCount = unsafe extern "C" fn(i32, i32, f64, i32) -> i32;
type F0 = unsafe extern "C" fn(*const f32, i32, i32, f64, i32, Md) -> i32;
type Init = unsafe extern "C" fn(*mut Config, i32, i32, i32);
type Analysis = unsafe extern "C" fn(*const Config, *const f32, i32, Pd, i32, Md, Md);
type Hn = unsafe extern "C" fn(*const Config, *const f32, *const f32, i32, Pd, i32, Md, Md, Md);
type SampleCount = unsafe extern "C" fn(i32, f64, i32) -> i32;
type Synthesis = unsafe extern "C" fn(
    Pd, i32, Pd, u8, i32, Pd, u8, i32, f64, i32, Md, Pd, Pd, Pd, Pd,
) -> i32;
type Continuous = unsafe extern "C" fn(
    Pd, i32, Pd, Pd, Pd, Pd, i32, i32, i32, u64, Md, Pd, Pd, Pd, Pd,
) -> i32;
type Mgc = unsafe extern "C" fn(i32, Pd, i32, i32, i32, Md);
type Bap = unsafe extern "C" fn(i32, Pd, i32, i32, Md);

struct Lib(*mut c_void);

impl Lib {
    fn open(path: &str) -> Self {
        let full = std::fs::canonicalize(path).expect(path);
        let name: Vec<u16> = full.to_str().unwrap().encode_utf16().chain([0]).collect();
        let m = unsafe { LoadLibraryW(name.as_ptr()) };
        assert!(!m.is_null(), "cannot load {path}");
        Self(m)
    }
    /// T must be the type of the exported function.
    unsafe fn get<T: Copy>(&self, name: &str) -> T {
        let c = CString::new(name).unwrap();
        let p = GetProcAddress(self.0, c.as_ptr());
        assert!(!p.is_null(), "missing {name}");
        std::mem::transmute_copy(&p)
    }
}

fn read_wav(path: &str) -> (i32, Vec<f32>) {
    let b = std::fs::read(path).unwrap();
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut i, mut channels, mut fs) = (12, 1, 44100);
    while i + 8 <= b.len() {
        let size = u32_at(i + 4) as usize;
        if &b[i..i + 4] == b"fmt " {
            channels = u16_at(i + 10) as usize;
            fs = u32_at(i + 12) as i32;
            assert_eq!(u16_at(i + 22), 16, "only 16-bit WAV");
        } else if &b[i..i + 4] == b"data" {
            let data = &b[i + 8..(i + 8 + size).min(b.len())];
            let x = data
                .chunks_exact(2 * channels)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .collect();
            return (fs, x);
        }
        i += 8 + size + size % 2;
    }
    panic!("no data in {path}");
}

fn synthetic(fs: i32, seconds: usize) -> Vec<f32> {
    let (mut phase, mut r) = (0f64, 1u32);
    (0..fs as usize * seconds)
        .map(|i| {
            let t = i as f64 / fs as f64;
            phase += std::f64::consts::TAU * (220.0 + 8.0 * (t * 34.5).sin()) / fs as f64;
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            let s: f64 = (1..30).map(|h| (phase * h as f64).sin() / h as f64).sum();
            (0.15 * s + 0.005 * (r as f64 / 4294967296.0 - 0.5)) as f32
        })
        .collect()
}

/// Signal over difference, in dB.
fn snr(a: &[f64], b: &[f64]) -> f64 {
    assert!(b.iter().all(|v| v.is_finite()), "the result has non-finite values");
    let s: f64 = a.iter().map(|v| v * v).sum();
    let d: f64 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
    10.0 * (s / d.max(1e-300)).log10()
}

/// Largest difference in dB between two power spectra.
fn max_db(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (10.0 * (a / b).log10()).abs()).fold(0.0, f64::max)
}

struct Report {
    ok: bool,
    old: f64,
    new: f64,
}

impl Report {
    fn row(&mut self, name: &str, times: (f64, f64), result: String, ok: bool) {
        let (a, b) = times;
        self.old += a;
        self.new += b;
        self.ok &= ok;
        let mark = if ok { "ok" } else { "DIFFERENT" };
        println!("{name:<26}{a:>9.1}{b:>9.1}{:>8.1}x  {result} {mark}", a / b);
    }
}

/// Median times in ms. The calls alternate, so load on the machine hits both.
fn time(mut a: impl FnMut(), mut b: impl FnMut()) -> (f64, f64) {
    let mut t = [vec![], vec![]];
    b(); // plans and tables
    for _ in 0..3 {
        let s = Instant::now();
        a();
        t[0].push(s.elapsed().as_secs_f64() * 1e3);
        let s = Instant::now();
        b();
        t[1].push(s.elapsed().as_secs_f64() * 1e3);
    }
    t.iter_mut().for_each(|t| t.sort_by(f64::total_cmp));
    (t[0][1], t[1][1])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (old, new) = (Lib::open(&args[1]), Lib::open(&args[2]));
    let (fs, mut x) = args.get(3).map_or_else(|| (44100, synthetic(44100, 3)), |p| read_wav(p));
    x.truncate(fs as usize * 4);
    let mut r = Report { ok: true, old: 0.0, new: 0.0 };
    unsafe { run(&old, &new, fs, &x, &mut r) };
    println!("{:<26}{:>9.1}{:>9.1}{:>8.1}x", "total", r.old, r.new, r.old / r.new);
    for callers in [1, 2, 4] {
        let (a, b) = unsafe { (throughput(&old, fs, &x, callers), throughput(&new, fs, &x, callers)) };
        let name = format!("per note, {callers} callers");
        println!("{name:<26}{a:>9.1}{b:>9.1}{:>8.1}x", a / b);
    }
    std::process::exit(if r.ok { 0 } else { 1 });
}

unsafe fn run(old: &Lib, new: &Lib, fs: i32, x: &[f32], r: &mut Report) {
    let (hop, fft) = (441, 2048);
    let bins = fft as usize / 2 + 1;
    let len = x.len() as i32;
    let (mut c, mut c2) = (Config::default(), Config::default());
    old.get::<Init>("InitAnalysisConfig")(&mut c, fs, hop, fft);
    new.get::<Init>("InitAnalysisConfig")(&mut c2, fs, hop, fft);
    assert!(c.floor == c2.floor && c.ms == c2.ms && c.hop == c2.hop && c.fft == c2.fft);
    for method in [-1, 0, 2] {
        let count = |l: &Lib| l.get::<FrameCount>("F0FrameCount")(len, fs, c.ms, method);
        assert_eq!(count(old), count(new));
    }
    let n = old.get::<FrameCount>("F0FrameCount")(len, fs, c.ms, 2);
    let frames = n as usize;
    let mut f0 = vec![0.0; frames];
    old.get::<F0>("F0")(x.as_ptr(), len, fs, c.ms, 2, f0.as_mut_ptr());
    let voiced = f0.iter().filter(|f| **f > 0.0).count();
    println!("{:.1} s at {fs} Hz, {frames} frames, {voiced} voiced", x.len() as f64 / fs as f64);
    println!("{:<26}{:>9}{:>9}{:>9}", "ms", "original", "new", "speedup");

    let m = frames * bins;
    let grid = || vec![0.0; m];
    let (mut sp, mut ap, mut sp2, mut ap2) = (grid(), grid(), grid(), grid());
    let (f, g) = (old.get::<Analysis>("WorldAnalysisF0In"), new.get::<Analysis>("WorldAnalysisF0In"));
    let t = time(
        || f(&c, x.as_ptr(), len, f0.as_ptr(), n, sp.as_mut_ptr(), ap.as_mut_ptr()),
        || g(&c, x.as_ptr(), len, f0.as_ptr(), n, sp2.as_mut_ptr(), ap2.as_mut_ptr()),
    );
    let (d, e) = (max_db(&sp, &sp2), max_db(&ap, &ap2));
    r.row("analysis", t, format!("max diff sp {d:.1e} dB, ap {e:.1e} dB"), d < 0.01 && e < 0.01);

    let count = |l: &Lib| l.get::<SampleCount>("WorldSynthesisSampleCount")(n, c.ms, fs);
    assert_eq!(count(old), count(new));
    let length = count(old) as usize;
    let curve = |v: f64| vec![v; frames];
    let wave: Vec<f64> = (0..frames).map(|i| 0.5 + 0.4 * (i as f64 * 0.05).sin()).collect();
    let (f, g) = (old.get::<Synthesis>("WorldSynthesis"), new.get::<Synthesis>("WorldSynthesis"));
    let (mut y, mut y2) = (vec![0.0; length], vec![0.0; length]);
    for (name, gender, tension, breath, voicing) in [
        ("synthesis", curve(0.5), curve(0.5), curve(0.5), curve(1.0)),
        ("synthesis, all curves", wave.clone(), wave.clone(), wave.clone(), wave.clone()),
    ] {
        // The original shifts the envelope it is given in place.
        let (mut a, mut b) = (sp.clone(), sp.clone());
        let mut call = |h: Synthesis, sp: &mut Vec<f64>, y: &mut Vec<f64>, src: &[f64]| {
            sp.copy_from_slice(src);
            h(
                f0.as_ptr(), n, sp.as_ptr(), 0, bins as i32, ap.as_ptr(), 0, fft, c.ms, fs,
                y.as_mut_ptr(), gender.as_ptr(), tension.as_ptr(), breath.as_ptr(), voicing.as_ptr(),
            );
        };
        let call = std::cell::RefCell::new(&mut call);
        let t = time(
            || (call.borrow_mut())(f, &mut a, &mut y, &sp),
            || (call.borrow_mut())(g, &mut b, &mut y2, &sp),
        );
        let s = snr(&y, &y2);
        r.row(name, t, format!("SNR {s:.0} dB"), s > 90.0);
    }

    // A crude harmonic part: a moving average.
    let h: Vec<f32> = (0..x.len())
        .map(|i| {
            let w = &x[i.saturating_sub(3)..(i + 4).min(x.len())];
            w.iter().sum::<f32>() / w.len() as f32
        })
        .collect();
    let (mut sh, mut sh2) = (grid(), grid());
    let (f, g) = (old.get::<Hn>("HnAnalysisF0In"), new.get::<Hn>("HnAnalysisF0In"));
    let (px, ph, pf) = (x.as_ptr(), h.as_ptr(), f0.as_ptr());
    let t = time(
        || f(&c, px, ph, len, pf, n, sp.as_mut_ptr(), sh.as_mut_ptr(), ap.as_mut_ptr()),
        || g(&c, px, ph, len, pf, n, sp2.as_mut_ptr(), sh2.as_mut_ptr(), ap2.as_mut_ptr()),
    );
    let d = max_db(&sp, &sp2).max(max_db(&sh, &sh2));
    let e = max_db(&ap, &ap2);
    r.row("R1.1 analysis", t, format!("max diff sp {d:.1e} dB, ap {e:.1e} dB"), d < 0.01 && e < 0.01);

    let name = "WorldSynthesisContinuousNoise";
    let (f, g) = (old.get::<Continuous>(name), new.get::<Continuous>(name));
    let stretch: Vec<f64> = (0..frames).map(|i| 0.5 + 2.0 * (i % 7) as f64 / 6.0).collect();
    let one = curve(1.0);
    let call = |h: Continuous, y: &mut Vec<f64>| {
        h(
            f0.as_ptr(), n, sp.as_ptr(), sh.as_ptr(), ap.as_ptr(), stretch.as_ptr(), fft, hop, fs,
            42, y.as_mut_ptr(), wave.as_ptr(), wave.as_ptr(), wave.as_ptr(), one.as_ptr(),
        );
    };
    let t = time(|| call(f, &mut y), || call(g, &mut y2));
    let s = snr(&y, &y2);
    r.row("R1.1 synthesis", t, format!("SNR {s:.0} dB"), s > 90.0);

    let dims = 60;
    let mgc: Vec<f64> = (0..frames * dims).map(|i| ((i * 37 % 101) as f64 - 50.0) / (1 + i % dims) as f64).collect();
    let bap: Vec<f64> = (0..frames * 5).map(|i| -((i * 13 % 40) as f64)).collect();
    let (f, g) = (old.get::<Mgc>("DecodeMgc"), new.get::<Mgc>("DecodeMgc"));
    let t = time(
        || f(n, mgc.as_ptr(), dims as i32, fft, fs, sp.as_mut_ptr()),
        || g(n, mgc.as_ptr(), dims as i32, fft, fs, sp2.as_mut_ptr()),
    );
    let d = max_db(&sp, &sp2);
    r.row("DecodeMgc", t, format!("max diff {d:.1e} dB"), d < 1e-6);
    let (f, g) = (old.get::<Bap>("DecodeBap"), new.get::<Bap>("DecodeBap"));
    let t = time(
        || f(n, bap.as_ptr(), fft, fs, ap.as_mut_ptr()),
        || g(n, bap.as_ptr(), fft, fs, ap2.as_mut_ptr()),
    );
    let d = max_db(&ap, &ap2);
    r.row("DecodeBap", t, format!("max diff {d:.1e} dB"), d < 1e-6);
}

/// OpenUtau analyzes and renders on several threads of its own. This is the
/// time per note when `callers` of them do both at once.
unsafe fn throughput(l: &Lib, fs: i32, x: &[f32], callers: usize) -> f64 {
    let (f, g) = (l.get::<Analysis>("WorldAnalysisF0In"), l.get::<Synthesis>("WorldSynthesis"));
    let mut c = Config::default();
    l.get::<Init>("InitAnalysisConfig")(&mut c, fs, 441, 2048);
    let n = l.get::<FrameCount>("F0FrameCount")(x.len() as i32, fs, c.ms, 0);
    let length = l.get::<SampleCount>("WorldSynthesisSampleCount")(n, c.ms, fs) as usize;
    let c = &c;
    const NOTES: usize = 3;
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..callers {
            s.spawn(move || {
                let f0 = vec![220.0; n as usize];
                let half = vec![0.5; n as usize];
                let one = vec![1.0; n as usize];
                let (mut sp, mut ap) = (vec![0.0; n as usize * 1025], vec![0.0; n as usize * 1025]);
                let mut y = vec![0.0; length];
                for _ in 0..NOTES {
                    f(c, x.as_ptr(), x.len() as i32, f0.as_ptr(), n, sp.as_mut_ptr(), ap.as_mut_ptr());
                    g(
                        f0.as_ptr(), n, sp.as_ptr(), 0, 1025, ap.as_ptr(), 0, 2048, c.ms, fs,
                        y.as_mut_ptr(), half.as_ptr(), half.as_ptr(), half.as_ptr(), one.as_ptr(),
                    );
                }
            });
        }
    });
    start.elapsed().as_secs_f64() * 1e3 / (callers * NOTES) as f64
}
