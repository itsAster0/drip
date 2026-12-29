//! All that lasts between runs besides the memory itself: versions, scopes with their states, and tasks. Cleanup starts from here.

use crate::heap::{Heap, Kind, Roots};
use crate::load::{CaseAt, Func, Step};
use crate::many::Many;
use crate::task::{Task, Wait};
use crate::{Place, Slot};
use drip_code::border::{Cell, Engine};
use drip_code::fits;
use drip_code::{Bug, Checked, State, Type};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Which registers cleanup starts from, for each place where it did so before. The place is one in `Version::code`, times 2,
/// plus 1 when the function waits for its `Call` there.
pub type Known = HashMap<u64, Box<[(u16, Kind)]>, BuildHasherDefault<NumberHasher>>;

/// For places and the numbers of scopes. A script can't choose these to make this slow.
#[derive(Default)]
pub struct NumberHasher(u64);

impl Hasher for NumberHasher {
    fn write(&mut self, _: &[u8]) {
        unreachable!("only numbers are hashed");
    }
    fn write_u64(&mut self, number: u64) {
        // The map takes the last bits and the first 7, and this mixes both.
        self.0 = number.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

/// How many bytes a `Call` is after the start of the code, and how many it moves the registers. Both in one slot, so
/// that going back waits for only one read.
pub fn way_back(at: usize, size: usize) -> u64 {
    (size as u64) << 32 | at as u64
}

pub fn caller(way_back: u64) -> (usize, usize) {
    (
        fits!(way_back & u64::from(u32::MAX), usize),
        fits!(way_back >> 32, usize),
    )
}

/// Where a state is, for the instructions that name it.
#[derive(Clone, Copy)]
pub struct StateAt {
    /// The kind of its scope.
    pub kind: u16,
    /// Its first value among those of the scope, and how many there are.
    pub slot: u32,
    pub count: u8,
    /// The number of its first value, by `border::State::first`.
    pub first: u32,
    /// The function for its first values.
    pub func: u32,
}

/// A module that is loaded, with the numbers that its tables have in every version.
pub struct Version {
    pub number: u64,
    pub module: Checked,
    /// The code of all functions, one after the other, as `ready` rewrote it. That happens while others run, so it's in cells.
    pub code: Vec<std::cell::Cell<Step>>,
    pub funcs: Vec<Func>,
    /// The loops of all functions that can take many rows at a time.
    pub many: Vec<Many>,
    /// Holds `limits.depth` of the largest function.
    pub stack: usize,
    /// By their numbers in the module.
    pub types: Vec<u16>,
    pub type_kinds: Vec<Kind>,
    pub records: Vec<u16>,
    pub values: Vec<u16>,
    /// By the numbers of all cases. This version makes no other than the ones of its own types, so nothing asks for the rest.
    pub cases: Vec<CaseAt>,
    pub scopes: Vec<u16>,
    pub states: Vec<StateAt>,
    pub effects: Vec<u32>,
    /// What each `Tell` tells.
    pub tells: Vec<TellAt>,
    /// The inputs of all of them, one after the other.
    pub told: Vec<ToldAt>,
    pub starts: Vec<u32>,
    /// The places of its texts.
    pub texts: Vec<u64>,
    pub text_bytes: usize,
    pub known: Known,
}

/// One of `Module::tells`.
#[derive(Clone, Copy)]
pub struct TellAt {
    /// The name of the effect or the start that it's for.
    pub to: u32,
    /// Its inputs in `Version::told`, up to those of the next one.
    pub first: u32,
    pub count: u16,
    /// How many of them are in registers.
    pub regs: u16,
    /// It's for a start.
    pub starts: bool,
    /// Only a plugin hears it.
    pub outside: bool,
}

/// An input of a `Tell`.
#[derive(Clone, Copy)]
pub struct ToldAt {
    pub at: u16,
    /// Its type in every version.
    pub ty: u16,
    pub from: Comes,
    /// It's a list whose numbers the engine reads right away.
    pub nums: bool,
}

/// Where an input is.
#[derive(Clone, Copy)]
pub enum Comes {
    /// In the next register.
    Row,
    /// It's this each time.
    Given(u64),
    /// The name of a start.
    Start(u32),
}

impl Version {
    /// The function and instruction at this place in `code`.
    pub fn place(&self, at: usize) -> Place {
        let after = self.funcs.partition_point(|func| func.start as usize <= at);
        Place {
            func: after - 1,
            at: at - self.funcs[after - 1].start as usize,
        }
    }

    /// The types of the results of a function, by their numbers here.
    pub fn results(&self, func: usize) -> impl ExactSizeIterator<Item = u16> {
        let results = self.module.funcs[func].results.iter();
        results.map(|&ty| self.types[usize::from(ty)])
    }

    /// Asks the check about these places, unless it did so before.
    fn learn(&mut self, places: impl Iterator<Item = (usize, bool)>) {
        for (at, waits) in places {
            let key = key(at, waits);
            if self.known.contains_key(&key) {
                continue;
            }
            let place = self.place(at);
            let states = if waits {
                self.module.waiting(place.func, place.at)
            } else {
                self.module.states(place.func, place.at)
            };
            let regs = self.module.funcs[place.func].regs.iter();
            let kinds = regs.map(|&ty| self.type_kinds[usize::from(ty)]);
            let refs = (0..).zip(states).zip(kinds);
            let set = refs
                .filter(|((_, state), kind)| *state != State::Unset && *kind != Kind::Plain)
                .map(|((reg, _), kind)| (reg, kind));
            self.known.insert(key, set.collect());
        }
    }
}

fn key(at: usize, waits: bool) -> u64 {
    at as u64 * 2 + u64::from(waits)
}

/// Where a task is: the place in `code`, and where the registers of the last function start in its stack.
#[derive(Clone, Copy)]
pub struct Spot {
    /// The version, by its place in `World::versions`.
    pub version: usize,
    pub at: usize,
    pub base: usize,
}

/// A running function: where its registers start, the place in `code`, and whether it waits for its `Call` there.
type Frame = (usize, usize, bool);

/// The function that called the one whose registers start here. `Call` wrote its place into the register before them, which the
/// contract leaves to the interpreter (see "Frames").
fn before(stack: &[u64], base: usize) -> Option<Frame> {
    let (at, size) = caller(stack[base - 1]);
    // The first function has no caller, and place 0 is in `END`.
    (at != 0).then(|| (base - size / size_of::<u64>(), at / size_of::<Step>(), true))
}

/// All running functions from the last one on.
pub fn frames(stack: &[u64], spot: Spot) -> impl Iterator<Item = Frame> {
    let last = Some((spot.base, spot.at, false));
    std::iter::successors(last, |&(base, ..)| before(stack, base))
}

/// The registers of all running functions that are set and point to memory. `World::learn` has to know this place.
pub struct Registers<'a> {
    known: &'a Known,
    stack: &'a mut [u64],
    spot: Spot,
}

impl Roots for Registers<'_> {
    fn each(&mut self, mut root: impl FnMut(Kind, &mut u64) -> Result<(), Bug>) -> Result<(), Bug> {
        let mut frame = Some((self.spot.base, self.spot.at, false));
        while let Some((base, at, waits)) = frame {
            for &(reg, kind) in &self.known[&key(at, waits)] {
                root(kind, &mut self.stack[base + usize::from(reg)])?;
            }
            frame = before(self.stack, base);
        }
        Ok(())
    }
}

pub struct Scope {
    pub kind: u16,
    /// Its states are there.
    pub open: bool,
    pub parent: u64,
    /// The number of its key in `World::keys`. 0 for the app.
    pub key: u64,
    /// Of all states of its kind that any version has or had.
    pub values: Vec<Slot>,
    /// Whether the state that starts at this value got its first values.
    pub there: Vec<bool>,
}

/// What a scope was opened with.
pub struct Key {
    pub number: u64,
    pub kind: u16,
    pub parts: Vec<Slot>,
}

/// A kind of scope, with the zeros of all its states.
#[derive(Default)]
pub struct ScopeKind {
    pub parent: u16,
    pub key: Vec<u16>,
    /// See `drip_code::Scope::many`.
    pub many: bool,
    pub values: Vec<Slot>,
}

/// A value of a state.
#[derive(Clone, Copy)]
pub struct ValueAt {
    pub kind: u16,
    pub slot: u32,
    /// The number of the first value of the same state.
    pub first: u32,
}

#[derive(Default)]
pub struct World {
    /// The newest one is the last.
    pub versions: Vec<Version>,
    /// All but the one that runs.
    pub tasks: Vec<Task>,
    /// `Task::began` of the one that runs, because it may no longer have its inputs in registers.
    pub began: Vec<Slot>,
    /// Also those that are closed, because the outside may still have their numbers.
    pub scopes: HashMap<u64, Scope, BuildHasherDefault<NumberHasher>>,
    /// Those of open scopes, and what a task waits to open.
    pub keys: Vec<Key>,
    pub last_key: u64,
    /// The first one is the app.
    pub kinds: Vec<ScopeKind>,
    /// By their numbers in `Cell::State`.
    pub values: Vec<ValueAt>,
    /// The kinds of the records and of the values, by the numbers in `Cell::Field`.
    pub columns: Vec<(Kind, Kind)>,
    /// The same as `Heap::kinds`, which cleanup can't read while it runs.
    pub type_kinds: Vec<Kind>,
    /// What `Vm::add_slot` made.
    pub slots: Vec<Slot>,
}

impl World {
    /// The place of a version.
    pub fn version(&self, number: u64) -> usize {
        let at = self.versions.iter().position(|v| v.number == number);
        at.expect("no such version")
    }

    pub fn task(&self, number: u64) -> &Task {
        let task = self.tasks.iter().find(|task| task.number == number);
        task.expect("no such task")
    }

    pub fn task_mut(&mut self, number: u64) -> &mut Task {
        let task = self.tasks.iter_mut().find(|task| task.number == number);
        task.expect("no such task")
    }

    /// A scope whose states are there.
    #[inline]
    pub fn open(&self, scope: u64) -> Option<&Scope> {
        self.scopes.get(&scope).filter(|scope| scope.open)
    }

    #[inline]
    pub fn open_mut(&mut self, scope: u64) -> Option<&mut Scope> {
        self.scopes.get_mut(&scope).filter(|scope| scope.open)
    }

    pub fn key(&self, number: u64) -> &Key {
        let key = self.keys.iter().find(|key| key.number == number);
        key.expect("an open scope has its key")
    }

    pub fn is_open(&self, scope: u64) -> bool {
        self.open(scope).is_some()
    }

    /// Whether this is a number that a scope of this kind has or had.
    pub fn is_scope(&self, scope: u64, kind: u16) -> bool {
        self.scopes.get(&scope).is_some_and(|it| it.kind == kind)
    }

    /// Whether this is a value of the type, so that instructions can rely on it.
    pub fn has(&self, heap: &Heap, value: u64, ty: u16) -> bool {
        match heap.types[usize::from(ty)] {
            Type::Scope(kind) => value == 0 || self.is_scope(value, kind),
            _ => heap.has(value, ty),
        }
    }

    /// Where a task is that doesn't run.
    pub fn spot(&self, task: &Task) -> Spot {
        Spot {
            version: self.version(task.version),
            at: task.at,
            base: task.base,
        }
    }

    /// Finds out which registers of this task are set. Cleanup needs it.
    pub fn learn(&mut self, stack: &[u64], spot: Spot) {
        let places = frames(stack, spot).map(|(_, at, waits)| (at, waits));
        self.versions[spot.version].learn(places);
    }

    /// What cleanup starts from in a task that `learn` was called for.
    pub fn roots<'a>(&'a self, stack: &'a mut [u64], spot: Spot) -> Registers<'a> {
        let known = &self.versions[spot.version].known;
        Registers { known, stack, spot }
    }

    /// Gives the heap all that lasts longer than a run, and what tasks use that wait. Whatever else keeps values has to come in here.
    pub fn kept<'a>(&'a self, engine: &'a impl Engine) -> impl Fn(&mut dyn FnMut(Kind, u64)) + 'a {
        move |found| {
            let texts = self.versions.iter().flat_map(|version| &version.texts);
            texts.for_each(|&text| found(Kind::Text, text));
            let scopes = self.scopes.values().flat_map(|scope| &scope.values);
            let keys = self.keys.iter().flat_map(|key| &key.parts);
            let began = self.tasks.iter().flat_map(|task| &task.began);
            let began = began.chain(&self.began);
            for slot in self.slots.iter().chain(scopes).chain(keys).chain(began) {
                found(slot.kind, slot.value);
            }
            for task in &self.tasks {
                match task.wait {
                    Wait::Over => {}
                    Wait::Done => {
                        let version = &self.versions[self.version(task.version)];
                        let types = &version.module.funcs[task.func].results;
                        for (ty, &value) in types.iter().zip(task.results(types.len())) {
                            found(version.type_kinds[usize::from(*ty)], value);
                        }
                    }
                    // Its last run or `Vm::goes_on` called `learn` for it.
                    _ => {
                        let spot = self.spot(task);
                        let known = &self.versions[spot.version].known;
                        for (base, at, waits) in frames(&task.stack, spot) {
                            for &(reg, kind) in &known[&key(at, waits)] {
                                found(kind, task.stack[base + usize::from(reg)]);
                            }
                        }
                    }
                }
            }
            engine.held(&mut |it| {
                found(self.type_kinds[usize::from(it.ty)], it.value);
            });
            engine.notes(&mut |cell, old| match cell {
                Cell::State { value, .. } => {
                    let at = self.values[value as usize];
                    let zero = &self.kinds[usize::from(at.kind)].values[at.slot as usize];
                    found(zero.kind, old);
                }
                Cell::Field { column, row } => {
                    let (record, field) = self.columns[column as usize];
                    found(record, row.into());
                    found(field, old);
                }
            });
            engine.rows(&mut |row| found(Kind::Row(fits!(row.record, u16)), row.row.into()));
        }
    }
}
