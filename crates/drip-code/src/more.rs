//! What a `+=` or `-=` did, for the notes of an engine.

/// What a `+=` added, or a `-=` with its sign changed. An [`Engine`](crate::border::Engine) keeps it with the old value, so that taking back an older change can
/// add it again to what is there without that one. It's the only case in which the engine works with a value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum More {
    Int(i64),
    Num(f64),
}

impl More {
    /// The bits of the sum with these. One that is too large for an Int stops at the last one there is: a change that was taken back
    /// can't be a bug of those that stay.
    pub fn on(self, old: u64) -> u64 {
        match self {
            More::Int(more) => old.cast_signed().saturating_add(more).cast_unsigned(),
            More::Num(more) => (f64::from_bits(old) + more).to_bits(),
        }
    }

    /// Both at once. The last digit of a Num can differ from adding one after the other.
    #[must_use]
    pub fn and(self, then: More) -> More {
        match (self, then) {
            (More::Int(a), More::Int(b)) => More::Int(a.saturating_add(b)),
            (More::Num(a), More::Num(b)) => More::Num(a + b),
            _ => unreachable!("a cell has one type"),
        }
    }
}
