//! `SortL`: the places of the items of a list, in the order in which the items come.
//!
//! Each item becomes a number that comes in the same order, with its place after it. Then no two are the same, so any sort keeps equal
//! ones in the order in which they were, and it only compares numbers that are next to each other in memory.

use super::*;
use crate::place;

/// Whole numbers, those below zero first.
pub fn of_int(value: u64) -> u64 {
    value ^ 1 << 63
}

/// Decimals. `-0` is the same as `0`, and what isn't a number comes last.
pub fn of_num(value: u64) -> u64 {
    let n = f64::from_bits(value);
    if n.is_nan() {
        return u64::MAX;
    }
    // This makes `0` of `-0`.
    let bits = (n + 0.0).to_bits();
    // Of two below zero, the one with the larger bits is the smaller one.
    if n < 0.0 { !bits } else { of_int(bits) }
}

/// The first 8 bytes. Texts for which these are the same still have to be compared.
fn of_text(text: &[u8]) -> u64 {
    let mut first = [0; 8];
    let len = text.len().min(8);
    first[..len].copy_from_slice(&text[..len]);
    u64::from_be_bytes(first)
}

/// Calls `put` with each place, in the order of these numbers.
fn places(numbers: impl ExactSizeIterator<Item = u64> + Clone, put: impl FnMut(u64)) {
    let last = (numbers.len() as u64).saturating_sub(1);
    let least = numbers.clone().min().unwrap_or(0);
    let most = numbers.clone().max().unwrap_or(0);
    let bits = u64::BITS - last.leading_zeros();
    // Mostly both fit into one number, which sorts twice as fast.
    if (most - least).leading_zeros() >= bits {
        let both = numbers.zip(0..).map(|(it, at)| (it - least) << bits | at);
        let mut all: Vec<u64> = both.collect();
        all.sort_unstable();
        all.iter().map(|it| it & ((1 << bits) - 1)).for_each(put);
    } else {
        let mut all: Vec<(u64, u64)> = numbers.zip(0..).collect();
        all.sort_unstable();
        all.iter().map(|it| it.1).for_each(put);
    }
}

impl Heap {
    /// How many steps that takes.
    pub fn steps_to_sort(&self, list: u64, texts: bool) -> u64 {
        let items = &self.lists[place(list)].items;
        let turns = u64::from(items.len().checked_ilog2().unwrap_or(0));
        // One long text can be in the list many times, and then all of them together have more bytes than fit in 32 bits.
        let bytes: u64 = match texts {
            true => (items.iter().map(|&it| self.texts[place(it)].len() as u64)).sum(),
            false => 0,
        };
        items.len() as u64 * turns / 64 + bytes * turns / 512
    }

    #[inline(never)]
    pub fn sort(&mut self, list: u64, number: fn(u64) -> u64, ty: u16) -> Result<u64, Bug> {
        self.new_order(list, ty, |heap, put| {
            let items = heap.lists[place(list)].items.iter();
            places(items.map(|&it| number(it)), put);
        })
    }

    #[inline(never)]
    pub fn sort_texts(&mut self, list: u64, ty: u16) -> Result<u64, Bug> {
        self.new_order(list, ty, |heap, put| {
            let items = &heap.lists[place(list)].items;
            let text = |at: u64| &heap.texts[place(items[place(at)])][..];
            let mut all: Vec<(u64, u64)> = (0..items.len() as u64)
                .map(|at| (of_text(text(at)), at))
                .collect();
            all.sort_unstable_by(|a, b| {
                let first = a.0.cmp(&b.0);
                let whole = first.then_with(|| text(a.1).cmp(text(b.1)));
                whole.then(a.1.cmp(&b.1))
            });
            all.iter().map(|it| it.1).for_each(put);
        })
    }

    /// A list with as many places as `list` has items. Those that `order` gives, one after the other.
    fn new_order(
        &mut self,
        list: u64,
        ty: u16,
        order: impl FnOnce(&Heap, &mut dyn FnMut(u64)),
    ) -> Result<u64, Bug> {
        let count = self.lists[place(list)].items.len();
        if count == 0 {
            return Ok(0);
        }
        let event = Self::for_event(&mut self.budget, &self.marks.lists);
        let to = self.place_list(event)?;
        let mut items = self.budget.block(event, count)?;
        order(self, &mut |at| items.push(at));
        self.lists[to].items = items;
        self.set_type(to, ty);
        Ok(to as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(numbers: &[u64]) -> Vec<u64> {
        let mut all = vec![];
        places(numbers.iter().copied(), |at| all.push(at));
        all
    }

    /// Next to the sort of the standard library, which keeps equal ones in their order.
    fn right(numbers: &[u64]) -> Vec<u64> {
        let mut all: Vec<u64> = (0..numbers.len() as u64).collect();
        all.sort_by_key(|&at| numbers[at as usize]);
        all
    }

    #[test]
    fn places_are_right() {
        let mut n = 1_u64;
        for len in [
            0,
            1,
            2,
            3,
            63,
            64,
            65,
            200,
            if cfg!(miri) { 10 } else { 5000 },
        ] {
            // So few different ones that many are equal, and so many that both don't fit into one number.
            for shift in [0, 1, 40, 52, 53, 60, 64] {
                let mut numbers = vec![];
                for _ in 0..len {
                    n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    numbers.push(n.checked_shr(shift).unwrap_or(7));
                }
                assert_eq!(sorted(&numbers), right(&numbers), "{len} {shift}");
                numbers.sort_unstable();
                assert_eq!(sorted(&numbers), right(&numbers), "{len} {shift}");
                numbers.reverse();
                assert_eq!(sorted(&numbers), right(&numbers), "{len} {shift}");
            }
        }
        assert_eq!(sorted(&[u64::MAX, 0]), [1, 0]);
    }

    #[test]
    fn numbers_keep_the_order() {
        let ints = [i64::MIN, -2, -1, 0, 1, i64::MAX].map(|n| of_int(n.cast_unsigned()));
        assert!(ints.is_sorted_by(|a, b| a < b));
        let small = f64::from_bits(1);
        let (inf, nan) = (f64::INFINITY, f64::NAN);
        let nums = [
            -inf,
            f64::MIN,
            -1.5,
            -1.0,
            -small,
            0.0,
            small,
            1.0,
            1.5,
            f64::MAX,
            inf,
            nan,
        ];
        assert!(nums.map(|n| of_num(n.to_bits())).is_sorted_by(|a, b| a < b));
        assert_eq!(of_num((-0.0_f64).to_bits()), of_num(0));
        assert_eq!(of_num((-nan).to_bits()), of_num(nan.to_bits()));
        let texts = [
            "",
            "\0",
            "a",
            "a\0",
            "ab",
            "abcdefgh",
            "abcdefghi",
            "b",
            "é",
        ];
        assert!(texts.map(|it| of_text(it.as_bytes())).is_sorted());
    }
}
