//! Deterministic SplitMix64 generator, identical across platforms and CPU counts.

/// SplitMix64, as in `drip-android` and `drip-engine`.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    /// Derives a deterministic seed for one `(master_seed, test_index, run_index)` tuple.
    pub fn for_run(master: u64, test: usize, run: usize) -> Self {
        let mut s = master
            .wrapping_add((test as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .wrapping_add((run as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9));
        s = mix(s);
        s = mix(s.wrapping_add(test as u64));
        s = mix(s.wrapping_add(run as u64));
        Rng(s)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// Uniform in `0..count`. Panics when `count == 0`.
    pub fn below(&mut self, count: usize) -> usize {
        ((u128::from(self.next_u64()) * u128::from(count as u64)) >> 64) as usize
    }

    /// True with probability `percent / 100`.
    pub fn percent(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    /// Inclusive range `[lo, hi]`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            return lo;
        }
        let span = hi - lo + 1;
        lo + (((u128::from(self.next_u64()) * u128::from(span)) >> 64) as u64)
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
