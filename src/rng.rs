//! WORLD's `randn()` and the 64-bit Mersenne Twister.

use std::borrow::Cow;
use std::sync::OnceLock;

struct XorShift([u32; 4]);

impl XorShift {
    fn new() -> Self {
        Self([123456789, 362436069, 521288629, 88675123])
    }
    fn next(&mut self) -> u32 {
        let [x, y, z, w] = self.0;
        let t = x ^ (x << 11);
        let n = (w ^ (w >> 19)) ^ (t ^ (t >> 8));
        self.0 = [y, z, w, n];
        n
    }
    /// The sum WORLD's randn() scales; it always fits 32 bits.
    fn raw(&mut self) -> u32 {
        (0..12).fold(0u32, |a, _| a.wrapping_add(self.next() >> 4))
    }
}

fn generate(n: usize) -> Vec<u32> {
    let mut g = XorShift::new();
    (0..n).map(|_| g.raw()).collect()
}

const TABLE: usize = 1 << 20;

/// WORLD reseeds before every analysis and synthesis, so all of them consume
/// the same sequence: keeping it lets frames run in parallel and still get the
/// numbers the serial code would give them.
fn table() -> &'static [u32] {
    static T: OnceLock<Vec<u32>> = OnceLock::new();
    T.get_or_init(|| generate(TABLE))
}

#[inline(always)]
pub fn scale(v: u32) -> f64 {
    v as f64 / 268435456.0 - 6.0
}

/// The first `n` numbers of the sequence.
pub fn sequence(n: usize) -> Cow<'static, [u32]> {
    if n <= TABLE {
        Cow::Borrowed(&table()[..n])
    } else {
        Cow::Owned(generate(n))
    }
}

/// `n` numbers from `offset`, repeating after 2^20. Only for the 1e-12
/// safeguard noise of the analysis, where the repetition is irrelevant.
pub fn safeguard(offset: usize, n: usize) -> &'static [u32] {
    let t = table();
    let o = offset % (TABLE - 16384);
    &t[o..o + n]
}

/// std::mt19937_64
pub struct Mt64 {
    s: [u64; 312],
    i: usize,
}

impl Mt64 {
    pub fn new(seed: u64) -> Self {
        let mut s = [0u64; 312];
        s[0] = seed;
        for i in 1..312 {
            s[i] = 6364136223846793005u64
                .wrapping_mul(s[i - 1] ^ (s[i - 1] >> 62))
                .wrapping_add(i as u64);
        }
        Self { s, i: 312 }
    }
    pub fn next(&mut self) -> u64 {
        if self.i == 312 {
            for i in 0..312 {
                let x = (self.s[i] & 0xffff_ffff_8000_0000) | (self.s[(i + 1) % 312] & 0x7fff_ffff);
                let mag = if x & 1 == 1 { 0xB502_6F5A_A966_19E9 } else { 0 };
                self.s[i] = self.s[(i + 156) % 312] ^ (x >> 1) ^ mag;
            }
            self.i = 0;
        }
        let mut x = self.s[self.i];
        self.i += 1;
        x ^= (x >> 29) & 0x5555_5555_5555_5555;
        x ^= (x << 17) & 0x71D6_7FFF_EDA6_0000;
        x ^= (x << 37) & 0xFFF7_EEE0_0000_0000;
        x ^ (x >> 43)
    }
    /// Uniform in (0, 1).
    pub fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) * (1.0 / 9007199254740992.0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mt64_reference() {
        // The C++ standard fixes the 10000th output of the default seed.
        let mut g = super::Mt64::new(5489);
        let v = (0..10000).map(|_| g.next()).last().unwrap();
        assert_eq!(v, 9981545732273789042);
    }
}
