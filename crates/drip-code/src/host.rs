//! What a run reads from the phone without a pause: the clock and random numbers. Both are ready before a run begins, so reading them
//! is one step, and a replay with the same clock and seed reads the same.

/// What a [`Op::Now`](crate::Op::Now) reads, by its `k`.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Now {
    /// a: Int = milliseconds since 1970
    Clock,
    /// a: Int = a random number from b: Int to before c: Int, or b when there is none
    Int,
    /// a: Num = a random number from 0 to before 1
    Num,
}

impl Now {
    pub const ALL: [Now; 3] = [Now::Clock, Now::Int, Now::Num];

    /// The one that `k` names.
    pub fn of(k: i32) -> Option<Now> {
        Self::ALL.get(usize::try_from(k).ok()?).copied()
    }

    /// The effect with this name in the language.
    pub fn named(effect: &str) -> Option<Now> {
        Self::ALL.into_iter().find(|it| it.name() == effect)
    }

    pub fn name(self) -> &'static str {
        match self {
            Now::Clock => "Clock.now",
            Now::Int => "Random.int",
            Now::Num => "Random.num",
        }
    }
}

/// A random number that a script got.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rolled {
    Int(i64),
    Num(f64),
}

/// The clock and the random numbers of an app. Whoever runs it sets the clock between runs, so it stands still during one.
#[derive(Clone, Debug, Default)]
pub struct Host {
    /// Milliseconds since 1970.
    pub clock: i64,
    /// The state of SplitMix64. Games and lists need nothing better, and what has to be secret comes from a plugin.
    seed: u64,
    /// How often each was read, by its place in [`Now::ALL`].
    reads: [u64; 3],
    /// What the numbers were, when somebody asked for them with [`keep`](Self::keep).
    rolled: Option<Vec<Rolled>>,
}

impl Host {
    pub fn new(clock: i64, seed: u64) -> Self {
        Host {
            clock,
            seed,
            ..Host::default()
        }
    }

    /// From now on, [`rolled`](Self::rolled) has each number.
    pub fn keep(&mut self) {
        self.rolled = Some(Vec::new());
    }

    /// The numbers since the last call.
    pub fn rolled(&mut self) -> Vec<Rolled> {
        self.rolled.as_mut().map(std::mem::take).unwrap_or_default()
    }

    pub fn reads(&self, now: Now) -> u64 {
        self.reads[now as usize]
    }

    pub fn clock(&mut self) -> i64 {
        self.reads[Now::Clock as usize] += 1;
        self.clock
    }

    /// From `from` to before `to`, as in `for i in from..to`.
    pub fn int(&mut self, from: i64, to: i64) -> i64 {
        self.reads[Now::Int as usize] += 1;
        let number = if to <= from {
            from
        } else {
            let count = to.abs_diff(from);
            // The high half of the product. It favours no number by more than 1 in 2^64 / `count`.
            let part = (u128::from(self.bits()) * u128::from(count)) >> 64;
            from.wrapping_add_unsigned(crate::fits!(part, u64))
        };
        if let Some(all) = &mut self.rolled {
            all.push(Rolled::Int(number));
        }
        number
    }

    /// From 0 to before 1, with as many bits as a `num` has.
    pub fn num(&mut self) -> f64 {
        self.reads[Now::Num as usize] += 1;
        let number = (self.bits() >> 11) as f64 / (1u64 << 53) as f64;
        if let Some(all) = &mut self.rolled {
            all.push(Rolled::Num(number));
        }
        number
    }

    fn bits(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.seed;
        bits = (bits ^ bits >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ bits >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^ bits >> 31
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first numbers of SplitMix64 for the seed 0, as everybody else has them. A recording only holds the seed.
    #[test]
    fn the_same_seed_always_gives_the_same_numbers() {
        let mut host = Host::new(0, 0);
        assert_eq!(host.bits(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(host.bits(), 0x6e78_9e6a_a1b9_65f4);
        let mut host = Host::new(0, 0);
        host.keep();
        assert_eq!(host.int(0, 1000), 883);
        let num = host.num();
        assert_eq!(
            num,
            (0x6e78_9e6a_a1b9_65f4_u64 >> 11) as f64 / 2f64.powi(53)
        );
        assert_eq!(host.rolled(), [Rolled::Int(883), Rolled::Num(num)]);
        assert_eq!(host.rolled(), []);
    }

    #[test]
    fn a_number_is_in_its_range() {
        let mut host = Host::new(0, 7);
        for (from, to) in [
            (0, 1),
            (-3, 4),
            (i64::MIN, i64::MAX),
            (i64::MAX - 1, i64::MAX),
        ] {
            for _ in 0..200 {
                let number = host.int(from, to);
                assert!((from..to).contains(&number), "{number}");
            }
        }
        // Without a number in it, nothing is rolled.
        let seed = host.seed;
        assert_eq!((host.int(5, 5), host.int(5, -5)), (5, 5));
        assert_eq!(host.seed, seed);
        assert_eq!(host.reads(Now::Int), 802);
        assert!((0..200).all(|_| (0.0..1.0).contains(&host.num())));
    }

    #[test]
    fn each_has_its_number_and_name() {
        for (k, now) in (0..).zip(Now::ALL) {
            assert_eq!((now as i32, Now::of(k)), (k, Some(now)));
            assert_eq!(Now::named(now.name()), Some(now));
        }
        assert_eq!((Now::of(-1), Now::of(3)), (None, None));
    }
}
