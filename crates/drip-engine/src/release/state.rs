//! The file `state`: which releases the phone keeps, and what became of them. `docs/release.md` has the bytes.

use super::{Key, Name, sha256};

const START: &[u8; 4] = b"DRST";
const VERSION: u32 = 4;
/// More releases than this that failed one after the other aren't kept apart.
const FAILED: usize = 64;

const RUN_START: &[u8; 4] = b"DRUN";
const RUN_VERSION: u8 = 2;
/// Exact byte length of `releases/run`.
pub const RUN_LEN: usize = 52;

/// Where a running release is in its startup lifecycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Phase {
    /// New release on trial; first screen (and `Updates.ready()`, if used) not confirmed yet.
    Trying = 0,
    /// Good release within its first 10 seconds before settling.
    Early = 1,
    /// Good release after 10 seconds or going to the background.
    Settled = 2,
}

impl Phase {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Phase::Trying),
            1 => Some(Phase::Early),
            2 => Some(Phase::Settled),
            _ => None,
        }
    }
}

/// The file `run`: which release this process started, when it began, and how far it got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Run {
    pub pid: u32,
    /// Milliseconds since Unix epoch when this start began, used to ignore reused PIDs.
    pub started_at: u64,
    pub release_name: Name,
    pub phase: Phase,
    pub engine_fatal: bool,
    pub clean_end: bool,
}

impl Run {
    pub fn encode(&self) -> [u8; RUN_LEN] {
        let mut out = [0u8; RUN_LEN];
        out[0..4].copy_from_slice(RUN_START);
        out[4] = RUN_VERSION;
        out[5..9].copy_from_slice(&self.pid.to_le_bytes());
        out[9..17].copy_from_slice(&self.started_at.to_le_bytes());
        out[17..49].copy_from_slice(&self.release_name.0);
        out[49] = self.phase as u8;
        out[50] = u8::from(self.engine_fatal);
        out[51] = u8::from(self.clean_end);
        out
    }

    /// `None` when the bytes are cut, damaged, or from another version.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; RUN_LEN] = bytes.try_into().ok()?;
        if &bytes[0..4] != RUN_START || bytes[4] != RUN_VERSION {
            return None;
        }
        let pid = u32::from_le_bytes(bytes[5..9].try_into().ok()?);
        let started_at = u64::from_le_bytes(bytes[9..17].try_into().ok()?);
        let release_name = Name(bytes[17..49].try_into().ok()?);
        let phase = Phase::from_byte(bytes[49])?;
        let engine_fatal = match bytes[50] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let clean_end = match bytes[51] {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Run {
            pid,
            started_at,
            release_name,
            phase,
            engine_fatal,
            clean_end,
        })
    }
}

/// One release: its number and the name of its list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Id {
    pub number: u64,
    pub name: Name,
    /// What runs, unchanged by a refresh. Also the name in `run`.
    pub code: Name,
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
    /// How often `tried` failed or ended without a known clean exit before its first screen.
    pub tries: u8,
    /// Total starts of `tried` without reaching its first screen, capping clean kills too.
    pub unconfirmed: u8,
    /// Consecutive crashes of `good` before settling (first 10 seconds).
    pub early_crashes: u8,
    /// Consecutive real crashes of `good` after settling.
    pub late_crashes: u8,
    /// All of it is here, for the next start.
    pub next: Option<Id>,
    /// The highest number that was ever good. Nothing below it is taken from the network.
    pub least: u64,
    /// The date of the newest list that this phone could take.
    pub seen: u64,
    /// Those that were undone, in order.
    pub failed: Vec<Id>,
    /// Those that their developer took back, in order. They are never tried again either, but nothing went wrong with them here.
    pub taken_back: Vec<Id>,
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
            unconfirmed: 0,
            early_crashes: 0,
            late_crashes: 0,
            next: None,
            least: 0,
            seen: 0,
            failed: Vec::new(),
            taken_back: Vec::new(),
        }
    }

    /// Never tries this one again.
    pub fn fail(&mut self, id: Id) {
        remember(&mut self.failed, &mut self.least, id);
    }

    /// As [`State::fail`], for a release that its developer took back.
    pub fn take_back(&mut self, id: Id) {
        remember(&mut self.taken_back, &mut self.least, id);
    }

    /// Whether this one was taken back, so that it may not even run once more.
    pub fn is_taken_back(&self, id: Id) -> bool {
        self.taken_back.contains(&id)
    }

    /// Whether a release has code that was undone or taken back here.
    pub fn is_bad(&self, id: Id) -> bool {
        let mut bad = self.failed.iter().chain(&self.taken_back);
        bad.any(|old| old.code == id.code || old.name == id.name)
    }

    pub fn shown(&mut self) {
        let Some(tried) = self.tried.take() else {
            return;
        };
        self.tries = 0;
        self.unconfirmed = 0;
        self.early_crashes = 0;
        self.late_crashes = 0;
        let before = self.good.replace(tried);
        self.before = before.filter(|id| !self.is_taken_back(*id));
        self.least = self.least.max(tried.number);
        // Even after a repair, a rollback can give failed code a higher number.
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
        out.push(self.unconfirmed);
        out.push(self.early_crashes);
        out.push(self.late_crashes);
        for id in [self.good, self.before, self.tried, self.next] {
            out.push(id.is_some().into());
            put(&mut out, id.unwrap_or(NOBODY));
        }
        out.push(self.failed.len() as u8);
        let bad = self.failed.iter().chain(&self.taken_back);
        bad.for_each(|id| put(&mut out, *id));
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
        let (counts, mut rest) = rest.split_first_chunk::<4>()?;
        let [tries, unconfirmed, early_crashes, late_crashes] = *counts;
        let mut kept = [None; 4];
        for id in &mut kept {
            let (is_some, after) = rest.split_first()?;
            let (bytes, after) = after.split_first_chunk::<72>()?;
            *id = match *is_some {
                0 => None,
                1 => Some(get(bytes)),
                _ => return None,
            };
            rest = after;
        }
        let (count, rest) = rest.split_first()?;
        let (bad, rest) = rest.as_chunks::<72>();
        let (failed, taken_back) = bad.split_at_checked((*count).into())?;
        if !rest.is_empty() || failed.len() > FAILED || taken_back.len() > FAILED {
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
            tries,
            unconfirmed,
            early_crashes,
            late_crashes,
            next,
            least: u64::from_le_bytes(*least),
            seen: u64::from_le_bytes(*seen),
            failed: failed.iter().map(get).collect(),
            taken_back: taken_back.iter().map(get).collect(),
        })
    }
}

fn remember(bad: &mut Vec<Id>, least: &mut u64, id: Id) {
    if bad.contains(&id) {
        return;
    }
    bad.push(id);
    bad.sort_unstable();
    if bad.len() > FAILED {
        // Nobody may try the forgotten one again either.
        *least = (*least).max(bad.remove(0).number.saturating_add(1));
    }
}

const NOBODY: Id = Id {
    number: 0,
    name: Name([0; 32]),
    code: Name([0; 32]),
};

fn put(out: &mut Vec<u8>, id: Id) {
    out.extend(id.number.to_le_bytes());
    out.extend(id.name.0);
    out.extend(id.code.0);
}

fn get(bytes: &[u8; 72]) -> Id {
    let (number, rest) = bytes.split_at(8);
    let (name, code) = rest.split_at(32);
    Id {
        number: u64::from_le_bytes(number.try_into().expect("8 bytes")),
        name: Name(name.try_into().expect("32 bytes")),
        code: Name(code.try_into().expect("32 bytes")),
    }
}
