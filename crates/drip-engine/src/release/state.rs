//! The file `state`: which releases the phone keeps, and what became of them. `docs/release.md` has the bytes.

use super::{Key, Name, sha256};

const START: &[u8; 4] = b"DRST";
const VERSION: u32 = 1;
/// More releases than this that failed one after the other aren't kept apart.
const FAILED: usize = 64;

/// One release: its number and the name of its list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Id {
    pub number: u64,
    pub name: Name,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct State {
    /// The first key that counts on this phone. The rest of the state is only about releases that name it.
    pub key: Key,
    /// It showed its first screen.
    pub good: Option<Id>,
    /// The good one before that, in case the good one starts to crash.
    pub before: Option<Id>,
    /// It was started, and hasn't shown its first screen yet.
    pub tried: Option<Id>,
    /// How often `tried` was started.
    pub tries: u8,
    /// All of it is here, for the next start.
    pub next: Option<Id>,
    /// The highest number that was ever good. Nothing below it is taken from the network.
    pub least: u64,
    /// The date of the newest list that this phone could take.
    pub seen: u64,
    /// Those that were undone, in order.
    pub failed: Vec<Id>,
}

impl State {
    /// Nothing that another key signed is left, and neither are the numbers that it used up.
    pub fn new(key: Key) -> Self {
        State {
            key,
            good: None,
            before: None,
            tried: None,
            tries: 0,
            next: None,
            least: 0,
            seen: 0,
            failed: Vec::new(),
        }
    }

    /// Never tries this one again.
    pub fn fail(&mut self, id: Id) {
        self.failed.push(id);
        self.failed.sort_unstable();
        if self.failed.len() > FAILED {
            // Nobody may try the forgotten one again either.
            self.least = self
                .least
                .max(self.failed.remove(0).number.saturating_add(1));
        }
    }

    pub fn shown(&mut self) {
        let Some(tried) = self.tried.take() else {
            return;
        };
        self.before = self.good.replace(tried);
        self.least = self.least.max(tried.number);
        self.failed.retain(|id| id.number >= self.least);
    }

    pub fn kept(&self) -> impl Iterator<Item = Id> {
        [self.good, self.before, self.tried, self.next]
            .into_iter()
            .flatten()
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(START);
        out.extend(VERSION.to_le_bytes());
        out.extend(self.key.turn.to_le_bytes());
        out.push(self.key.public.len() as u8);
        out.extend(&self.key.public);
        out.extend(self.least.to_le_bytes());
        out.extend(self.seen.to_le_bytes());
        out.push(self.tries);
        for id in [self.good, self.before, self.tried, self.next] {
            out.push(id.is_some().into());
            put(&mut out, id.unwrap_or(NOBODY));
        }
        self.failed.iter().for_each(|id| put(&mut out, *id));
        let sum = sha256(&out);
        out.extend(sum.0);
        out
    }

    /// `None` when the bytes are damaged or from a version that isn't known.
    pub fn decode(bytes: &[u8]) -> Option<State> {
        let (body, sum) = bytes.split_last_chunk::<32>()?;
        if sha256(body).0 != *sum {
            return None;
        }
        let (start, rest) = body.split_first_chunk::<4>()?;
        let (version, rest) = rest.split_first_chunk::<4>()?;
        if start != START || u32::from_le_bytes(*version) != VERSION {
            return None;
        }
        let (turn, rest) = rest.split_first_chunk::<4>()?;
        let (length, rest) = rest.split_first()?;
        if *length == 0 {
            return None;
        }
        let (public, rest) = rest.split_at_checked((*length).into())?;
        let (least, rest) = rest.split_first_chunk::<8>()?;
        let (seen, rest) = rest.split_first_chunk::<8>()?;
        let (tries, mut rest) = rest.split_first()?;
        let mut kept = [None; 4];
        for id in &mut kept {
            let (is_some, after) = rest.split_first()?;
            let (bytes, after) = after.split_first_chunk::<40>()?;
            *id = match *is_some {
                0 => None,
                1 => Some(get(bytes)),
                _ => return None,
            };
            rest = after;
        }
        let (failed, rest) = rest.as_chunks::<40>();
        if !rest.is_empty() {
            return None;
        }
        let [good, before, tried, next] = kept;
        Some(State {
            key: Key {
                turn: u32::from_le_bytes(*turn),
                public: public.into(),
            },
            good,
            before,
            tried,
            tries: *tries,
            next,
            least: u64::from_le_bytes(*least),
            seen: u64::from_le_bytes(*seen),
            failed: failed.iter().map(get).collect(),
        })
    }
}

const NOBODY: Id = Id {
    number: 0,
    name: Name([0; 32]),
};

fn put(out: &mut Vec<u8>, id: Id) {
    out.extend(id.number.to_le_bytes());
    out.extend(id.name.0);
}

fn get(bytes: &[u8; 40]) -> Id {
    let (number, name) = bytes.split_at(8);
    Id {
        number: u64::from_le_bytes(number.try_into().expect("8 bytes")),
        name: Name(name.try_into().expect("32 bytes")),
    }
}
