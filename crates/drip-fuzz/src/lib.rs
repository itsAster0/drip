//! Random modules for tests. The same seed always gives the same module. It is never in the phone's library.

mod engine;
mod module;
mod shapes;

pub use engine::{Seen, Simple};
pub use module::{moved, random_module, random_tasks};

/// SplitMix64: small, quick, and good enough for tests.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 up to `n`, without `n`, which is above 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.bits() % n as u64) as usize
    }

    pub fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }

    /// One of `items`, which aren't empty.
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// The bytes with 1 to 4 mistakes in them. Most are small, so that many still go through `decode` and reach `check`.
pub fn damage(bytes: &[u8], seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut out = bytes.to_vec();
    for _ in 0..=rng.below(4) {
        if out.is_empty() {
            out.push(rng.bits() as u8);
            continue;
        }
        let at = rng.below(out.len());
        match rng.below(20) {
            0..=6 => out[at] = out[at].wrapping_add(rng.pick(&[1, 255])),
            7..=10 => out[at] ^= 1 << rng.below(8),
            11..=14 => out[at] = rng.bits() as u8,
            // Copies 8 bytes, the size of an instruction, to another place.
            15..=16 if out.len() >= 8 => {
                let (from, to) = (rng.below(out.len() - 7), rng.below(out.len() - 7));
                out.copy_within(from..from + 8, to);
            }
            17 => {
                let end = out.len().min(at + 4);
                out[at..end].fill(rng.pick(&[0, 0x7f, 0xff]));
            }
            18 => out.truncate(at),
            19 => {
                out.remove(at);
            }
            _ => out.insert(at, rng.bits() as u8),
        }
    }
    out
}
