//! Deterministic PRNG (xorshift64*), no external crates. Every case derives its own generator from
//! `(seed, case number)` so a case can be replayed on its own and threads do not interact.

#[derive(Clone, Debug)]
pub struct Rng(u64);

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut s = splitmix(seed);
        if s == 0 {
            s = 0x1234_5678_9ABC_DEF1;
        }
        Rng(s)
    }

    /// Generator of case `case` under `seed` (independent of every other case).
    pub fn for_case(seed: u64, case: u64) -> Rng {
        Rng::new(
            splitmix(seed) ^ splitmix(case.wrapping_mul(0xA24B_AED4_963E_E407).wrapping_add(1)),
        )
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform in `0..n` (`n == 0` gives 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as usize) as i64
    }

    pub fn chance(&mut self, num: usize, den: usize) -> bool {
        self.below(den) < num
    }

    pub fn byte(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }

    /// `n` random bytes where `n` is uniform in `0..max`.
    pub fn rbytes(&mut self, max: usize) -> Vec<u8> {
        let n = self.below(max);
        self.bytes(n)
    }

    /// `n` random bytes where `n` is uniform in `1..=max`.
    pub fn rbytes1(&mut self, max: usize) -> Vec<u8> {
        let n = 1 + self.below(max);
        self.bytes(n)
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.byte()).collect()
    }

    /// A "boundary" 32-bit value: 0, 1, small, powers of two +-1, 0x7fffffff, 0xffffffff, random.
    pub fn interesting_u32(&mut self) -> u32 {
        match self.below(10) {
            0 => 0,
            1 => 1,
            2 => self.below(300) as u32,
            3 => 1u32 << self.below(32),
            4 => (1u32 << self.below(32)).wrapping_sub(1),
            5 => (1u32 << self.below(32)).wrapping_add(1),
            6 => 0x7fff_ffff,
            7 => 0xffff_ffff,
            8 => 0x8000_0000,
            _ => self.u32(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic() {
        let mut a = Rng::for_case(1, 5);
        let mut b = Rng::for_case(1, 5);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut c = Rng::for_case(1, 6);
        assert_ne!(Rng::for_case(1, 5).next_u64(), c.next_u64());
    }

    #[test]
    fn below_in_range() {
        let mut r = Rng::new(3);
        for _ in 0..1000 {
            assert!(r.below(7) < 7);
            let v = r.range(-3, 3);
            assert!((-3..=3).contains(&v));
        }
    }
}
