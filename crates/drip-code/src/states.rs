//! Follows the states of registers through a function. The rules are in the documentation of this crate.

use std::mem::take;

use crate::check::{Rule, need};
use crate::host::Now;
use crate::{Func, Ins, Module, Op, Type};

/// What is known about a register at an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Nothing may read it. Its bits mean nothing.
    Unset,
    /// The same list or map as in this register, without the mark.
    Lent(u16),
    /// The same list or map as an input that the caller may still hold, without the mark.
    LentInput,
    /// Nobody else has it without the mark.
    Owned,
}

pub const NOT_OWNED: &str = "a lent list or map is changed, taken or given away";

/// The states where ways meet, for one function whose types, constants and jumps are right.
///
/// Two states that differ give `Unset`, which then stays. So a place is gone through again only after one of its registers
/// became `Unset`: at most once more than it has registers. Each round goes from the first place to the last, and what a loop's end leaves waits for
/// the next round. So normal code takes about two rounds, and one more for each loop around another.
pub(crate) struct Flow<'a> {
    m: &'a Module,
    f: &'a Func,
    room: &'a mut Room,
}

/// What a flow keeps. The next function uses the same memory, because an app has thousands of them.
#[derive(Default)]
pub(crate) struct Room {
    /// For each instruction, where its states are in `starts`, counted in functions full of registers. Or one of the next two.
    places: Vec<u32>,
    starts: Vec<State>,
    /// Whether the states of a place changed since a round went through it.
    todo: Vec<bool>,
    /// The states on the way that the flow follows, and those of a jump where they differ.
    regs: Vec<State>,
    there: Vec<State>,
}

/// Nothing jumps there.
const NO_PLACE: u32 = u32::MAX;
/// Something jumps there, but no way has led there yet.
const NOT_YET: u32 = u32::MAX - 1;

impl<'a> Flow<'a> {
    /// Or the instruction that breaks a rule, and which one.
    pub fn new(
        m: &'a Module,
        f: &'a Func,
        room: &'a mut Room,
    ) -> Result<Flow<'a>, (usize, &'static str)> {
        room.places.clear();
        room.places.resize(f.code.len(), NO_PLACE);
        room.starts.clear();
        room.todo.clear();
        for ins in &f.code {
            if let Some(k) = jump(ins) {
                room.places[k] = NOT_YET;
            }
        }
        let (mut regs, mut there) = (take(&mut room.regs), take(&mut room.there));
        regs.clear();
        regs.resize(f.regs.len(), State::Unset);
        for (state, lent) in regs.iter_mut().zip(&f.lent) {
            *state = if *lent {
                State::LentInput
            } else {
                State::Owned
            };
        }
        let mut flow = Flow { m, f, room };
        flow.meet(0, &regs);
        while flow.room.todo.contains(&true) {
            let mut at = 0;
            while at < f.code.len() {
                if !flow.begins(at, &mut regs) {
                    at += 1;
                    continue;
                }
                loop {
                    let next = flow.step(at, &mut regs).map_err(|why| (at, why))?;
                    if let Some(k) = next.jump {
                        if next.sets == Some(Way::Jumps) {
                            there.clone_from(&regs);
                            let a = f.code[at].a;
                            (flow.set(&mut there, a, State::Owned)).map_err(|why| (at, why))?;
                            flow.meet(k, &there);
                        } else {
                            flow.meet(k, &regs);
                        }
                    }
                    if !flow
                        .goes_on(at, &next, &mut regs)
                        .map_err(|why| (at, why))?
                    {
                        at += 1;
                        break;
                    }
                    at += 1;
                    if flow.room.places[at] != NO_PLACE {
                        flow.meet(at, &regs);
                        break;
                    }
                }
            }
        }
        (flow.room.regs, flow.room.there) = (regs, there);
        Ok(flow)
    }

    /// Whether a round has to go through what begins here. Then `regs` are its states.
    fn begins(&mut self, at: usize, regs: &mut Vec<State>) -> bool {
        let Some(place) = self.place(at) else {
            return false;
        };
        let changed = take(&mut self.room.todo[place]);
        if changed {
            regs.clear();
            regs.extend_from_slice(self.states(place));
        }
        changed
    }

    /// The place of an instruction that a jump leads to, once a way did.
    fn place(&self, at: usize) -> Option<usize> {
        let place = self.room.places[at];
        (place < NOT_YET).then_some(place as usize)
    }

    fn states(&self, place: usize) -> &[State] {
        let len = self.f.regs.len();
        &self.room.starts[place * len..][..len]
    }

    /// One more way leads to `at`, with these states.
    fn meet(&mut self, at: usize, regs: &[State]) {
        let Some(place) = self.place(at) else {
            self.room.places[at] = fits!(self.room.todo.len(), u32);
            self.room.starts.extend_from_slice(regs);
            self.room.todo.push(true);
            return;
        };
        let mut changed = false;
        let old = &mut self.room.starts[place * regs.len()..][..regs.len()];
        for (old, new) in old.iter_mut().zip(regs) {
            if *old != *new && *old != State::Unset {
                *old = State::Unset;
                changed = true;
            }
        }
        self.room.todo[place] |= changed;
    }

    /// The states before the instruction `at`. All are `Unset` when no way leads there.
    pub fn before(&self, at: usize) -> Vec<State> {
        let nothing = || vec![State::Unset; self.f.regs.len()];
        // Without a place in between, only going on leads from there to `at`.
        let Some((from, place)) = (0..=at).rev().find_map(|i| Some((i, self.place(i)?))) else {
            return nothing();
        };
        let mut regs = self.states(place).to_vec();
        for i in from..at {
            let next = self.step(i, &mut regs);
            let goes_on = next.and_then(|next| self.goes_on(i, &next, &mut regs));
            if !goes_on.expect("the function was accepted") {
                return nothing();
            }
        }
        regs
    }

    /// Whether the instruction after `at` comes next. `regs` get what `at` only sets on that way.
    fn goes_on(&self, at: usize, next: &Next, regs: &mut [State]) -> Rule<bool> {
        if next.sets == Some(Way::GoesOn) {
            self.set(regs, self.f.code[at].a, State::Owned)?;
        }
        Ok(next.goes_on)
    }

    /// Checks what the instruction needs, and changes `regs` to what it leaves on every way after it.
    fn step(&self, at: usize, regs: &mut [State]) -> Rule<Next> {
        let ins = self.f.code[at];
        let Ins { op, a, b, c, k } = ins;
        let mut sets = None;
        // Where its row starts, and what goes where when it only moves something.
        let row = ins.row().unwrap_or(0);
        let (to, from) = ins.moves().unwrap_or((0, 0));
        match op {
            Op::Jump | Op::Back | Op::Stop | Op::Undo | Op::Quit => {}
            Op::JumpIf | Op::JumpNot | Op::JumpLtIK | Op::Close => read(regs, &[a])?,
            // `Loop` also sets a, but an Int that is set stays `Owned`.
            Op::JumpLtI | Op::JumpLeI | Op::Loop | Op::SetF | Op::AddF => read(regs, &[a, b])?,

            Op::Int
            | Op::IntK
            | Op::Num
            | Op::Bool
            | Op::Text
            | Op::Nil
            | Op::NoRow
            | Op::NewL
            | Op::NewM => self.set(regs, a, State::Owned)?,
            Op::Move | Op::MoveW => {
                read_row(regs, from, 1)?;
                self.set_at(regs, to, State::Owned)?;
            }
            Op::AddIK
            | Op::MulIK
            | Op::RemIK
            | Op::ToNum
            | Op::Floor
            | Op::Not
            | Op::Some
            | Op::GetF
            | Op::LenL
            | Op::SumF
            | Op::SortL
            | Op::LenM
            | Op::LenT
            | Op::IntT
            | Op::NumT
            | Op::CharT
            | Op::CodesT
            | Op::ReadN
            | Op::KeyS
            | Op::Outer => {
                read(regs, &[b])?;
                self.set(regs, a, State::Owned)?;
            }
            Op::Now => {
                if Now::of(k) == Some(Now::Int) {
                    read(regs, &[b, c])?;
                }
                self.set(regs, a, State::Owned)?;
            }
            Op::AddI
            | Op::SubI
            | Op::MulI
            | Op::DivI
            | Op::RemI
            | Op::AddN
            | Op::SubN
            | Op::MulN
            | Op::DivN
            | Op::RemN
            | Op::ScaleN
            | Op::EqI
            | Op::LtI
            | Op::LeI
            | Op::EqN
            | Op::LtN
            | Op::LeN
            | Op::EqT
            | Op::LtT
            | Op::EqR
            | Op::GetL
            | Op::GetLF
            | Op::KeyM
            | Op::Join
            | Op::JoinL
            | Op::FindT
            | Op::SplitT => {
                read(regs, &[b, c])?;
                self.set(regs, a, State::Owned)?;
            }
            Op::MulAddN => read(regs, &[a, b, c])?,
            Op::CutT => {
                read(regs, &[b, c, c + 1])?;
                self.set(regs, a, State::Owned)?;
            }

            // These set a only on one of the two ways.
            Op::JumpNil | Op::TryL | Op::TryM => {
                read(regs, &[b])?;
                if op != Op::JumpNil {
                    read(regs, &[c])?;
                }
                sets = Some(Way::GoesOn);
            }
            Op::Each => {
                read(regs, &[b, c])?;
                sets = Some(Way::Jumps);
            }

            Op::Push | Op::RemoveL | Op::RemoveM => {
                read(regs, &[b])?;
                self.change(regs, a)?;
            }
            Op::SetL | Op::SetM | Op::Insert => {
                read(regs, &[b, c])?;
                self.change(regs, a)?;
            }
            Op::Append => {
                read(regs, &[b])?;
                let apart = a != b && regs[usize::from(b)] != State::Lent(a.into());
                need(apart, "a list is put at the end of itself")?;
                self.change(regs, a)?;
            }

            Op::Take | Op::TakeW => {
                need(to != from, "a register is taken into itself")?;
                own(regs, from)?;
                self.set_at(regs, from, State::Unset)?;
                self.set_at(regs, to, State::Owned)?;
            }
            Op::Lend | Op::LendW => {
                read_row(regs, from, 1)?;
                let state = match regs[from] {
                    State::Owned => State::Lent(fits!(from, u16)),
                    lent => lent,
                };
                need(
                    state != State::Lent(fits!(to, u16)),
                    "a register is lent from itself",
                )?;
                self.set_at(regs, to, state)?;
            }

            Op::New => {
                let Type::Record(r) = self.ty(a.into()) else {
                    unreachable!("the types are right")
                };
                let fields = self.m.records[usize::from(r)].fields.len();
                read_row(regs, row, fields)?;
                self.set(regs, a, State::Owned)?;
            }
            Op::NewF => {
                let Type::Func(of) = self.ty(a.into()) else {
                    unreachable!("the types are right")
                };
                let case = self.m.values[usize::from(of)].case(k).expect("k is right");
                let takes = |record: u16| self.m.records[usize::from(record)].fields.len();
                read_row(regs, row, case.takes.map_or(0, takes))?;
                self.set(regs, a, State::Owned)?;
            }
            Op::GetS | Op::SetS | Op::AddS => {
                let state = &self.m.states[k as usize];
                if state.scope != 0 {
                    read(regs, &[b])?;
                }
                let values = self.m.holds(state).len();
                if op != Op::GetS {
                    read_row(regs, a.into(), values)?;
                } else {
                    for i in 0..fits!(values, u8) {
                        self.set(regs, a + i, State::Owned)?;
                    }
                }
            }
            Op::Current => {
                if self.m.scopes[k as usize - 1].parent != 0 {
                    read(regs, &[b])?;
                }
                self.set(regs, a, State::Owned)?;
                self.set(regs, a + 1, State::Owned)?;
            }
            Op::Call => {
                let f = &self.m.funcs[k as usize];
                give_inputs(regs, row, f.before_inputs(), &f.lent)?;
                self.after_row(regs, row, f.results.len())?;
            }
            Op::CallF => {
                let of = &self.m.values[k as usize];
                read_row(regs, row + of.before_inputs(), 1)?;
                give_inputs(regs, row, of.before_inputs() + 1, &of.lent)?;
                self.after_row(regs, row, of.results.len())?;
            }
            Op::Ask | Op::Tell | Op::Single | Op::Together | Op::Open | Op::Forget => {
                let of = self.m.row(ins).expect("k is right");
                read_row(regs, row + of.before_inputs(), of.inputs.len())?;
                self.after_row(regs, row, of.results.len())?;
            }
            Op::Ret => {
                for i in 0..self.f.results.len() {
                    own(regs, usize::from(a) + i)?;
                }
            }
        }
        Ok(Next {
            jump: jump(&ins),
            sets,
            goes_on: !matches!(op, Op::Jump | Op::Back | Op::Ret | Op::Stop | Op::Quit),
        })
    }

    fn ty(&self, r: usize) -> Type {
        self.m.types[usize::from(self.f.regs[r])]
    }

    /// The row of a call goes, and its results are there.
    fn after_row(&self, regs: &mut [State], row: usize, results: usize) -> Rule {
        self.not_its_scope(row)?;
        give_away(regs, row);
        regs[row..][..results].fill(State::Owned);
        Ok(())
    }

    fn not_its_scope(&self, r: usize) -> Rule {
        need(!self.f.inside || r != 0, OWN_SCOPE)
    }

    fn set(&self, regs: &mut [State], r: u8, new: State) -> Rule {
        self.set_at(regs, r.into(), new)
    }

    fn set_at(&self, regs: &mut [State], r: usize, new: State) -> Rule {
        self.not_its_scope(r)?;
        // Nothing is ever lent from a register of another type.
        if self.m.can_lend(self.ty(r)) {
            let lent = State::Lent(fits!(r, u16));
            for state in regs.iter_mut().filter(|state| **state == lent) {
                *state = State::Unset;
            }
        }
        regs[r] = new;
        Ok(())
    }

    fn change(&self, regs: &mut [State], r: u8) -> Rule {
        own(regs, r.into())?;
        self.set(regs, r, State::Owned)
    }
}

/// Where an instruction leads.
struct Next {
    jump: Option<usize>,
    goes_on: bool,
    /// `a` is set on this way only.
    sets: Option<Way>,
}

#[derive(PartialEq, Eq)]
enum Way {
    Jumps,
    GoesOn,
}

pub const NOT_SET: &str = "a register isn't set on every way here";
const OWN_SCOPE: &str = "a function loses the scope that it's inside of";

/// Without any `len`, `first` can be outside of the registers.
fn read_row(regs: &[State], first: usize, len: usize) -> Rule {
    let mut row = regs.iter().skip(first).take(len);
    need(row.all(|state| *state != State::Unset), NOT_SET)
}

/// The inputs of a call, `before` registers after the start of its row, where the function lends some of them.
fn give_inputs(regs: &[State], row: usize, before: usize, lent: &[bool]) -> Rule {
    let inputs = regs.iter().skip(row + before);
    for (state, lent) in inputs.zip(lent) {
        match state {
            State::Unset => return Err(NOT_SET),
            State::Owned => {}
            State::Lent(s) if *lent => {
                need(
                    usize::from(*s) < row,
                    "an input is lent from a register of the call",
                )?;
            }
            State::LentInput if *lent => {}
            State::Lent(_) | State::LentInput => return Err(NOT_OWNED),
        }
    }
    Ok(())
}

fn read(regs: &[State], which: &[u8]) -> Rule {
    let set = |r: &u8| regs[usize::from(*r)] != State::Unset;
    need(which.iter().all(set), NOT_SET)
}

fn own(regs: &[State], r: usize) -> Rule {
    read_row(regs, r, 1)?;
    need(regs[r] == State::Owned, NOT_OWNED)
}

/// The register `row` and all after it belong to a called function now, which may change what others were lent from them.
pub(crate) fn give_away(regs: &mut [State], row: usize) {
    regs[row..].fill(State::Unset);
    for state in &mut regs[..row] {
        if matches!(state, State::Lent(s) if usize::from(*s) >= row) {
            *state = State::Unset;
        }
    }
}

fn jump(ins: &Ins) -> Option<usize> {
    let jumps = matches!(
        ins.op,
        Op::Jump
            | Op::Back
            | Op::JumpIf
            | Op::JumpNot
            | Op::JumpLtI
            | Op::JumpLeI
            | Op::JumpLtIK
            | Op::Loop
            | Op::JumpNil
            | Op::TryL
            | Op::Each
            | Op::TryM
    );
    jumps.then_some(ins.k as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Effect, Place, Record, Scope, ScopeState, Start, check};

    const NOT_LENDABLE: &str = "an input is lent from a register of the call";

    fn ins(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
        Ins { op, a, b, c, k }
    }

    // Registers of function 0. 0 to 5 are lists of Int. 0 is lent to it, 1 it owns.
    const LENT: u8 = 0;
    const OWN: u8 = 1;
    const INT: u8 = 6;
    const BOOL: u8 = 7;
    const OPT: u8 = 8;
    const LISTS: u8 = 9;
    const MAP: u8 = 10;
    const REC: u8 = 11;
    /// A Text and an Int.
    const TEXT: u8 = 12;
    const NUM: u8 = 14;
    /// A Bool, a scope, an Int and a list
    const FOUND: u8 = 15;
    const SCOPE: u8 = 16;

    // Functions that take two lists.
    const READS: i32 = 1;
    const FIRST_LENT: i32 = 2;
    const SECOND_LENT: i32 = 3;
    const OWNS: i32 = 4;
    /// It takes nothing and gives two lists.
    const GIVES: i32 = 5;

    fn module(code: &[Ins]) -> Module {
        let two = |lent: [bool; 2]| Func {
            inputs: 2,
            lent: lent.to_vec(),
            results: vec![],
            regs: vec![1, 1],
            code: vec![ins(Op::Ret, 0, 0, 0, 0)],
            pauses: false,
            sets: false,
            inside: false,
        };
        let mut code = code.to_vec();
        code.push(ins(Op::Stop, 0, 0, 0, 0));
        Module {
            types: vec![
                Type::Int,
                Type::List(0),
                Type::Bool,
                Type::Opt(1),
                Type::List(1),
                Type::Map(0, 1),
                Type::Record(0),
                Type::Text,
                Type::Num,
                Type::Scope(1),
            ],
            scopes: vec![Scope {
                name: "Account".into(),
                parent: 0,
                key: vec![0],
                many: false,
            }],
            // Two lists, and a number
            states: [("seen", 6), ("count", 8)]
                .map(|(name, first)| ScopeState {
                    scope: 1,
                    name: name.into(),
                    means: "".into(),
                    saved: None,
                    private: false,
                    place: Place::Files,
                    first,
                })
                .to_vec(),
            effects: vec![Effect {
                name: "sort".into(),
                tells: false,
                inputs: vec![1, 1],
                results: vec![1],
            }],
            starts: vec![Start {
                name: "reads".into(),
                func: READS as u32,
                after: false,
                every: false,
            }],
            sources: vec![],
            groups: vec![vec![7]],
            records: vec![record(vec![1, 0])],
            nums: vec![0.5],
            texts: vec!["a".into()],
            funcs: vec![
                Func {
                    inputs: 2,
                    lent: vec![true, false],
                    results: vec![1],
                    regs: vec![1, 1, 1, 1, 1, 1, 0, 2, 3, 4, 5, 6, 7, 0, 8, 2, 9, 0, 1],
                    code,
                    pauses: true,
                    sets: true,
                    inside: false,
                },
                two([true, true]),
                two([true, false]),
                two([false, true]),
                two([false, false]),
                Func {
                    inputs: 0,
                    lent: vec![],
                    results: vec![1, 1],
                    regs: vec![],
                    code: vec![ins(Op::Stop, 0, 0, 0, 0)],
                    ..two([false, false])
                },
                Func {
                    inputs: 1,
                    lent: vec![false],
                    results: vec![1, 1],
                    regs: vec![9],
                    code: vec![ins(Op::Stop, 0, 0, 0, 0)],
                    ..two([false, false])
                },
                Func {
                    inputs: 0,
                    lent: vec![],
                    results: vec![2],
                    regs: vec![],
                    code: vec![ins(Op::Stop, 0, 0, 0, 0)],
                    ..two([false, false])
                },
                Func {
                    inputs: 1,
                    lent: vec![false],
                    results: vec![0],
                    regs: vec![9],
                    code: vec![ins(Op::Stop, 0, 0, 0, 0)],
                    ..two([false, false])
                },
            ],
            ..Module::default()
        }
    }

    fn record(fields: Vec<u16>) -> Record {
        let name = String::new();
        Record { name, fields }
    }

    fn accepts(code: &[Ins]) {
        assert_eq!(check(module(code)).err(), None, "{code:?}");
    }

    /// The last instruction of `code` is refused for this, and without it `code` is fine.
    fn refuses(code: &[Ins], why: &str) {
        accepts(&code[..code.len() - 1]);
        let refused = check(module(code)).expect_err("it was accepted");
        assert_eq!((refused.at, refused.why), (code.len() - 1, why), "{code:?}");
    }

    /// The states of function 0 after `code`.
    fn after(code: &[Ins]) -> Vec<State> {
        check(module(code)).unwrap().states(0, code.len())
    }

    #[test]
    fn inputs_start_as_they_were_given() {
        let mut want = vec![State::Unset; 19];
        want[0] = State::LentInput;
        want[1] = State::Owned;
        assert_eq!(after(&[]), want);
    }

    /// Every operand of every op that reads it, with all the others set.
    #[test]
    fn nothing_unset_is_read() {
        let set = [
            ins(Op::NewL, 2, 0, 0, 0),
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::Bool, BOOL, 0, 0, 0),
            ins(Op::Nil, OPT, 0, 0, 0),
            ins(Op::NewL, LISTS, 0, 0, 0),
            ins(Op::NewM, MAP, 0, 0, 0),
            ins(Op::NoRow, REC, 0, 0, 0),
            ins(Op::Text, TEXT, 0, 0, 0),
            ins(Op::Int, TEXT + 1, 0, 0, 0),
            ins(Op::Num, NUM, 0, 0, 0),
            ins(Op::NoRow, SCOPE, 0, 0, 0),
            ins(Op::Int, SCOPE + 1, 0, 0, 0),
        ];
        // `next` stands for the place after the instruction.
        let next = set.len() as i32;
        use Op::*;

        let cases: Vec<(Ins, &[u8])> = vec![
            (ins(Move, 3, 2, 0, 0), &[2]),
            (ins(Take, 3, 2, 0, 0), &[2]),
            (ins(Lend, 3, 2, 0, 0), &[2]),
            (ins(AddI, INT, INT, 13, 0), &[INT, 13]),
            (ins(AddIK, INT, INT, 0, 1), &[INT]),
            (ins(RemN, NUM, NUM, NUM, 0), &[NUM]),
            (ins(MulAddN, NUM, NUM, NUM, 0), &[NUM]),
            (ins(ScaleN, NUM, INT, NUM, 0), &[INT, NUM]),
            (ins(ToNum, NUM, INT, 0, 0), &[INT]),
            (ins(Floor, INT, NUM, 0, 0), &[NUM]),
            (ins(EqI, BOOL, INT, 13, 0), &[INT, 13]),
            (ins(LtT, BOOL, TEXT, TEXT, 0), &[TEXT]),
            (ins(EqR, BOOL, REC, REC, 0), &[REC]),
            (ins(Not, BOOL, BOOL, 0, 0), &[BOOL]),
            (ins(JumpIf, BOOL, 0, 0, next), &[BOOL]),
            (ins(JumpNot, BOOL, 0, 0, next), &[BOOL]),
            (ins(JumpLtI, INT, 13, 0, next), &[INT, 13]),
            (ins(JumpLeI, INT, 13, 0, next), &[INT, 13]),
            (ins(JumpLtIK, INT, 0, 9, next), &[INT]),
            (ins(Loop, INT, 13, 0, 0), &[INT, 13]),
            (ins(Some, OPT, 2, 0, 0), &[2]),
            (ins(JumpNil, 3, OPT, 0, next), &[OPT]),
            (ins(New, REC, 5, 0, 0), &[5, INT]),
            (ins(GetF, 3, REC, 0, 0), &[REC]),
            (ins(SetF, REC, 2, 0, 0), &[REC, 2]),
            (ins(AddF, REC, INT, 0, 1), &[REC, INT]),
            (ins(LenL, INT, 2, 0, 0), &[2]),
            (ins(GetL, 13, 2, INT, 0), &[2, INT]),
            (ins(TryL, 13, 2, INT, next), &[2, INT]),
            (ins(Each, 13, 2, INT, 0), &[2, INT]),
            (ins(SetL, 2, INT, 13, 0), &[2, INT, 13]),
            (ins(Push, 2, INT, 0, 0), &[2, INT]),
            (ins(Insert, 2, INT, 13, 0), &[2, INT, 13]),
            (ins(Append, 2, 3, 0, 0), &[2, 3]),
            (ins(RemoveL, 2, INT, 0, 0), &[2, INT]),
            (ins(LenM, INT, MAP, 0, 0), &[MAP]),
            (ins(TryM, 3, MAP, INT, next), &[MAP, INT]),
            (ins(SetM, MAP, INT, 2, 0), &[MAP, INT, 2]),
            (ins(RemoveM, MAP, INT, 0, 0), &[MAP, INT]),
            (ins(KeyM, 13, MAP, INT, 0), &[MAP, INT]),
            (ins(Join, TEXT, TEXT, TEXT, 0), &[TEXT]),
            (ins(LenT, INT, TEXT, 0, 0), &[TEXT]),
            (ins(IntT, TEXT, INT, 0, 0), &[INT]),
            (ins(NumT, TEXT, NUM, 0, 0), &[NUM]),
            (ins(CharT, TEXT, INT, 0, 0), &[INT]),
            (ins(CodesT, 2, TEXT, 0, 0), &[TEXT]),
            (ins(ReadN, NUM, TEXT, 0, 0), &[TEXT]),
            (ins(FindT, INT, TEXT, TEXT, 0), &[TEXT]),
            (ins(Call, 1, 0, 0, READS), &[2, 3]),
            (ins(Ret, 2, 0, 0, 0), &[2]),
            (ins(GetS, 2, SCOPE, 0, 0), &[SCOPE]),
            (ins(SetS, 2, SCOPE, 0, 0), &[SCOPE, 2, 3]),
            (ins(AddS, INT, SCOPE, 0, 1), &[SCOPE, INT]),
            (ins(KeyS, INT, SCOPE, 0, 0), &[SCOPE]),
            (ins(Now, INT, TEXT, TEXT, 0), &[]),
            (ins(Now, INT, INT, INT, 1), &[INT]),
            (ins(Now, NUM, TEXT, TEXT, 2), &[]),
            (ins(Close, SCOPE, 0, 0, 0), &[SCOPE]),
            (ins(Open, SCOPE, 0, 0, 1), &[SCOPE + 1]),
            (ins(Ask, 1, 0, 0, 0), &[2, 3]),
            (ins(Single, 1, 0, 0, 0), &[2, 3]),
        ];
        for (one, reads) in cases {
            let mut code = set.to_vec();
            code.push(ins(Op::NewL, 3, 0, 0, 0));
            code.push(ins(Op::NewL, 5, 0, 0, 0));
            let k = if one.k == next {
                code.len() as i32 + 1
            } else {
                one.k
            };
            code.push(Ins { k, ..one });
            accepts(&code);
            for &r in reads {
                let left: Vec<_> = code[..code.len() - 1]
                    .iter()
                    .filter(|set| set.a != r)
                    .copied()
                    .collect();
                let k = if one.k == next { k - 1 } else { k };
                let mut code = left;
                code.push(Ins { k, ..one });
                refuses(&code, NOT_SET);
            }
        }
    }

    /// The ones above don't have registers for these: a cut reads two places, and fields and texts need their lists.
    #[test]
    fn nothing_unset_is_read_from_other_lists() {
        let m = |code: &[Ins]| Module {
            types: vec![
                Type::Int,
                Type::Text,
                Type::Record(0),
                Type::List(2),
                Type::List(1),
                Type::List(0),
            ],
            records: vec![record(vec![0])],
            texts: vec!["a".into()],
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![],
                regs: vec![0, 0, 1, 3, 4, 5],
                code: code.to_vec(),
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        };
        let set = [
            ins(Op::Int, 0, 0, 0, 0),
            ins(Op::Int, 1, 0, 0, 0),
            ins(Op::Text, 2, 0, 0, 0),
            ins(Op::NewL, 3, 0, 0, 0),
            ins(Op::NewL, 4, 0, 0, 0),
        ];
        for (one, reads) in [
            (ins(Op::CutT, 2, 2, 0, 0), &[0, 1, 2][..]),
            (ins(Op::GetLF, 0, 3, 1, 0), &[1, 3]),
            (ins(Op::SumF, 0, 3, 0, 0), &[3]),
            (ins(Op::SortL, 5, 4, 0, 0), &[4]),
            (ins(Op::JoinL, 2, 4, 2, 0), &[2, 4]),
            (ins(Op::SplitT, 4, 2, 2, 0), &[2]),
        ] {
            let stop = ins(Op::Stop, 0, 0, 0, 0);
            let mut code = set.to_vec();
            code.extend([one, stop]);
            assert!(check(m(&code)).is_ok());
            for &r in reads {
                let mut code: Vec<_> = set.iter().filter(|set| set.a != r).copied().collect();
                code.extend([one, stop]);
                assert_eq!(check(m(&code)).unwrap_err().why, NOT_SET, "{one:?} {r}");
            }
        }
    }

    #[test]
    fn only_owned_ones_change_or_go_away() {
        let list = [
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::NewM, MAP, 0, 0, 0),
            ins(Op::Move, 2, OWN, 0, 0),
        ];
        for one in [
            ins(Op::SetL, 2, INT, INT, 0),
            ins(Op::Push, 2, INT, 0, 0),
            ins(Op::Insert, 2, INT, INT, 0),
            ins(Op::RemoveL, 2, INT, 0, 0),
            ins(Op::Append, 2, OWN, 0, 0),
            ins(Op::Take, 3, 2, 0, 0),
            ins(Op::Ret, 2, 0, 0, 0),
        ] {
            let mut code = list.to_vec();
            code.push(one);
            accepts(&code);
            for lent in [LENT, 4] {
                code[2] = ins(Op::NewL, 4, 0, 0, 0);
                code[3] = ins(Op::Lend, 2, lent, 0, 0);
                code.truncate(4);
                code.push(if one.op == Op::Append {
                    ins(Op::Append, 2, OWN, 0, 0)
                } else {
                    one
                });
                refuses(&code, NOT_OWNED);
            }
        }
        // A lent map, in a function of its own.
        for one in [ins(Op::SetM, 0, 1, 2, 0), ins(Op::RemoveM, 0, 1, 0, 0)] {
            for lent in [false, true] {
                let mut m = module(&[]);
                m.funcs[1] = Func {
                    inputs: 3,
                    lent: vec![lent, false, false],
                    results: vec![],
                    regs: vec![5, 0, 1],
                    code: vec![one, ins(Op::Stop, 0, 0, 0, 0)],
                    ..m.funcs[1].clone()
                };
                let why = check(m).err().map(|refused| refused.why);
                assert_eq!(why, lent.then_some(NOT_OWNED));
            }
        }
    }

    #[test]
    fn a_lent_one_can_be_read_stored_and_lent_on() {
        let code = [
            ins(Op::Lend, 2, OWN, 0, 0),
            ins(Op::Lend, 3, 2, 0, 0),
            ins(Op::Lend, 4, LENT, 0, 0),
            ins(Op::LenL, INT, 3, 0, 0),
            ins(Op::NewL, LISTS, 0, 0, 0),
            ins(Op::Push, LISTS, 3, 0, 0),
            ins(Op::Some, OPT, 4, 0, 0),
            ins(Op::Move, 5, 2, 0, 0),
        ];
        let regs = after(&code);
        assert_eq!(regs[OWN as usize], State::Owned);
        // Lent on: it comes from the one that owns it, not from the one between.
        assert_eq!(regs[2..4], [State::Lent(OWN.into()); 2]);
        assert_eq!(regs[4], State::LentInput);
        assert_eq!(regs[5], State::Owned);
    }

    #[test]
    fn taking_leaves_nothing_behind() {
        let take = ins(Op::Take, 2, OWN, 0, 0);
        let regs = after(&[take]);
        assert_eq!(regs[1..3], [State::Unset, State::Owned]);
        refuses(&[take, ins(Op::LenL, INT, OWN, 0, 0)], NOT_SET);
        let same = ins(Op::Take, OWN, OWN, 0, 0);
        refuses(&[same], "a register is taken into itself");
    }

    #[test]
    fn what_was_lent_ends_with_its_owner() {
        let start = [
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::NewL, LISTS, 0, 0, 0),
            ins(Op::NewL, 4, 0, 0, 0),
            ins(Op::Lend, 2, OWN, 0, 0),
            ins(Op::Lend, 3, 2, 0, 0),
        ];
        let read = ins(Op::LenL, INT, 3, 0, 0);
        for one in [
            ins(Op::NewL, OWN, 0, 0, 0),
            ins(Op::Push, OWN, INT, 0, 0),
            ins(Op::SetL, OWN, INT, INT, 0),
            ins(Op::Insert, OWN, INT, INT, 0),
            ins(Op::RemoveL, OWN, INT, 0, 0),
            ins(Op::Append, OWN, 4, 0, 0),
            ins(Op::Take, 5, OWN, 0, 0),
            ins(Op::Take, OWN, 4, 0, 0),
            ins(Op::Move, OWN, OWN, 0, 0),
            ins(Op::Move, OWN, 3, 0, 0),
            ins(Op::Lend, OWN, 4, 0, 0),
            ins(Op::GetL, OWN, LISTS, INT, 0),
        ] {
            let mut code = start.to_vec();
            code.push(one);
            assert_eq!(after(&code)[2..4], [State::Unset; 2], "{one:?}");
            code.push(read);
            refuses(&code, NOT_SET);
        }
        // Setting the one between changes nothing for the other.
        let mut code = start.to_vec();
        code.extend([ins(Op::NewL, 2, 0, 0, 0), read]);
        accepts(&code);
    }

    #[test]
    fn nothing_is_lent_from_itself() {
        let why = "a register is lent from itself";
        refuses(&[ins(Op::Lend, OWN, OWN, 0, 0)], why);
        let lend = ins(Op::Lend, 2, OWN, 0, 0);
        refuses(&[lend, ins(Op::Lend, OWN, 2, 0, 0)], why);
        // These change nothing.
        accepts(&[lend, ins(Op::Lend, 2, 2, 0, 0)]);
        accepts(&[ins(Op::Lend, LENT, LENT, 0, 0)]);
    }

    #[test]
    fn a_list_isnt_put_at_its_own_end() {
        let why = "a list is put at the end of itself";
        refuses(&[ins(Op::Append, OWN, OWN, 0, 0)], why);
        let lend = ins(Op::Lend, 2, OWN, 0, 0);
        refuses(&[lend, ins(Op::Append, OWN, 2, 0, 0)], why);
        accepts(&[ins(Op::Move, 2, OWN, 0, 0), ins(Op::Append, OWN, 2, 0, 0)]);
        accepts(&[ins(Op::Append, OWN, LENT, 0, 0)]);
    }

    /// The inputs of a call at 2 are 3 and 4.
    #[test]
    fn a_call_never_gets_one_list_twice() {
        let call = |k| ins(Op::Call, 2, 0, 0, k);
        let new = |a| ins(Op::NewL, a, 0, 0, 0);
        let lend = |a, b| ins(Op::Lend, a, b, 0, 0);
        accepts(&[new(3), new(4), call(OWNS)]);
        accepts(&[new(3), lend(4, OWN), call(SECOND_LENT)]);
        accepts(&[new(3), lend(4, LENT), call(SECOND_LENT)]);
        accepts(&[lend(3, OWN), lend(4, OWN), call(READS)]);
        accepts(&[new(3), new(4), call(READS)]);
        accepts(&[new(3), ins(Op::Move, 4, 3, 0, 0), call(OWNS)]);

        // One list both lent and owned.
        refuses(&[new(3), lend(4, 3), call(SECOND_LENT)], NOT_LENDABLE);
        refuses(&[new(4), lend(3, 4), call(FIRST_LENT)], NOT_LENDABLE);
        // The one in `a` belongs to the call too.
        refuses(
            &[new(2), new(3), lend(4, 2), call(SECOND_LENT)],
            NOT_LENDABLE,
        );

        refuses(&[lend(3, OWN), new(4), call(SECOND_LENT)], NOT_OWNED);
        refuses(&[lend(3, LENT), new(4), call(SECOND_LENT)], NOT_OWNED);
        refuses(&[new(3), call(READS)], NOT_SET);
    }

    #[test]
    fn a_call_leaves_only_its_results() {
        let new = |a| ins(Op::NewL, a, 0, 0, 0);
        let code = [
            new(2),
            new(3),
            new(4),
            ins(Op::Lend, OWN, 5, 0, 0),
            ins(Op::Call, 2, 0, 0, OWNS),
        ];
        let mut code = code.to_vec();
        code.insert(0, new(5));
        let checked = check(module(&code)).unwrap();
        // OWN was lent from 5, which the called function may write to.
        let kept = [State::LentInput, State::Unset];
        assert_eq!(checked.waiting(0, 5), kept);
        let mut want = vec![State::Unset; 19];
        want[0] = State::LentInput;
        assert_eq!(checked.states(0, 6), want);

        let gives = [new(2), new(4), ins(Op::Call, 2, 0, 0, GIVES)];
        let regs = after(&gives);
        assert_eq!(regs[2..5], [State::Owned, State::Owned, State::Unset]);
        // The results aren't there yet while it waits.
        let checked = check(module(&gives)).unwrap();
        assert_eq!(checked.waiting(0, 2), [State::LentInput, State::Owned]);
    }

    /// While it waits, the inputs are still in their row, so lent ones can go in.
    #[test]
    fn asking_takes_what_is_set_and_leaves_only_results() {
        let new = |a| ins(Op::NewL, a, 0, 0, 0);
        for (op, results) in [(Op::Ask, 1), (Op::Single, 0)] {
            let ask = ins(op, 2, 0, 0, 0);
            for lent in [LENT, OWN] {
                accepts(&[new(3), ins(Op::Lend, 4, lent, 0, 0), ask]);
            }
            let code = [new(3), new(4), new(5), ins(Op::Lend, OWN, 5, 0, 0), ask];
            let checked = check(module(&code)).unwrap();
            let waits = checked.states(0, 4);
            assert_eq!(waits[OWN as usize], State::Lent(5));
            assert_eq!(waits[3..6], [State::Owned; 3]);
            let mut want = vec![State::Unset; 19];
            want[0] = State::LentInput;
            want[2..2 + results].fill(State::Owned);
            assert_eq!(checked.states(0, 5), want, "{op:?}");
        }
        let regs = after(&[new(3), ins(Op::Together, BOOL, 0, 0, 0)]);
        assert_eq!(regs[3], State::Owned);
        assert_eq!(regs[BOOL as usize], State::Owned);
        let int = ins(Op::Int, SCOPE + 1, 0, 0, 0);
        let regs = after(&[int, ins(Op::Open, SCOPE, 0, 0, 1)]);
        assert_eq!(
            regs[SCOPE as usize..],
            [State::Owned, State::Unset, State::Unset]
        );
    }

    #[test]
    fn reading_a_state_sets_all_its_registers() {
        let scope = ins(Op::NoRow, SCOPE, 0, 0, 0);
        let get = ins(Op::GetS, 2, SCOPE, 0, 0);
        let lend = ins(Op::Lend, 5, 3, 0, 0);
        let regs = after(&[scope, ins(Op::NewL, 3, 0, 0, 0), lend, get]);
        assert_eq!(regs[2..4], [State::Owned; 2]);
        // It was lent from the second one.
        assert_eq!(regs[5], State::Unset);
        // A lent one can be stored, because that shares it.
        let (one, other) = (ins(Op::Lend, 2, OWN, 0, 0), ins(Op::Lend, 3, LENT, 0, 0));
        accepts(&[scope, one, other, ins(Op::SetS, 2, SCOPE, 0, 0)]);

        let regs = after(&[ins(Op::Current, FOUND, 0, 0, 1)]);
        assert_eq!(
            regs[FOUND as usize..][..3],
            [State::Owned, State::Owned, State::Unset]
        );
    }

    #[test]
    fn a_task_ends_at_quit_and_goes_on_after_undo() {
        let read = ins(Op::LenL, INT, 2, 0, 0);
        refuses(&[ins(Op::Undo, 0, 0, 0, 0), read], NOT_SET);
        accepts(&[ins(Op::Quit, 0, 0, 0, 0), read]);
        let new = ins(Op::NewL, 2, 0, 0, 0);
        accepts(&[new, ins(Op::Undo, 0, 0, 0, 0), read]);
    }

    /// Register 0 is an account, 1 and 2 are others, 3 is a list of them and 4 an Int.
    #[test]
    fn a_function_keeps_the_scope_that_it_is_inside_of() {
        let run = |one: Ins, inside| {
            let mut m = module(&[]);
            m.types
                .extend([Type::List(9), Type::Record(1), Type::Map(0, 9)]);
            m.records.push(record(vec![9]));
            m.groups[0] = vec![7];
            m.funcs[7].results = vec![2];
            m.effects.push(Effect {
                name: "none".into(),
                tells: false,
                inputs: vec![],
                results: vec![],
            });
            let start = [
                ins(Op::NoRow, 1, 0, 0, 0),
                ins(Op::NewL, 3, 0, 0, 0),
                ins(Op::Int, 4, 0, 0, 0),
                ins(Op::NoRow, 5, 0, 0, 0),
                ins(Op::NewM, 6, 0, 0, 0),
            ];
            let mut code = start.to_vec();
            code.extend([one, ins(Op::Stop, 0, 0, 0, 0)]);
            m.funcs.push(Func {
                inputs: 1,
                lent: vec![false],
                results: vec![9],
                regs: vec![9, 9, 9, 10, 0, 11, 12],
                code,
                pauses: true,
                sets: true,
                inside,
            });
            check(m).err().map(|refused| (refused.at, refused.why))
        };
        for one in [
            ins(Op::NoRow, 0, 0, 0, 0),
            ins(Op::Move, 0, 1, 0, 0),
            ins(Op::Take, 0, 1, 0, 0),
            ins(Op::Take, 1, 0, 0, 0),
            ins(Op::GetF, 0, 5, 0, 0),
            ins(Op::GetL, 0, 3, 4, 0),
            ins(Op::TryL, 0, 3, 4, 6),
            ins(Op::Each, 0, 3, 4, 5),
            ins(Op::TryM, 0, 6, 4, 6),
            ins(Op::Call, 0, 0, 0, 9),
            ins(Op::Ask, 0, 0, 0, 1),
        ] {
            // Function 9 takes a scope, which is in 1 for a call at 0.
            assert_eq!(run(one, false), None, "{one:?}");
            assert_eq!(run(one, true), Some((5, OWN_SCOPE)), "{one:?}");
        }
        for one in [
            ins(Op::Move, 1, 0, 0, 0),
            ins(Op::Ask, 1, 0, 0, 1),
            ins(Op::Close, 0, 0, 0, 0),
            ins(Op::Ret, 0, 0, 0, 0),
            ins(Op::Jump, 0, 0, 0, 6),
            ins(Op::Undo, 0, 0, 0, 0),
        ] {
            assert_eq!(run(one, true), None, "{one:?}");
        }
    }

    #[test]
    fn every_result_is_owned() {
        let ret = |code: &[Ins]| {
            let mut m = module(code);
            m.funcs[0].results = vec![1, 1];
            check(m).err().map(|refused| refused.why)
        };
        let new = |a| ins(Op::NewL, a, 0, 0, 0);
        let end = ins(Op::Ret, 2, 0, 0, 0);
        assert_eq!(ret(&[new(2), new(3), end]), None);
        assert_eq!(ret(&[new(2), end]), Some(NOT_SET));
        assert_eq!(
            ret(&[new(2), ins(Op::Lend, 3, 2, 0, 0), end]),
            Some(NOT_OWNED)
        );
    }

    #[test]
    fn ways_that_differ_leave_a_register_unset() {
        // One way sets 2 by `one`, the other by `other`.
        let meet = |one, other| {
            after(&[
                ins(Op::Bool, BOOL, 0, 0, 0),
                ins(Op::JumpIf, BOOL, 0, 0, 4),
                one,
                ins(Op::Jump, 0, 0, 0, 5),
                other,
            ])[2]
        };
        let new = ins(Op::NewL, 2, 0, 0, 0);
        let lend = |b| ins(Op::Lend, 2, b, 0, 0);
        let nothing = ins(Op::NewL, 5, 0, 0, 0);
        assert_eq!(meet(new, ins(Op::Move, 2, LENT, 0, 0)), State::Owned);
        assert_eq!(meet(lend(OWN), lend(OWN)), State::Lent(OWN.into()));
        assert_eq!(meet(lend(LENT), lend(LENT)), State::LentInput);
        for (one, other) in [
            (new, nothing),
            (new, lend(OWN)),
            (new, lend(LENT)),
            (lend(LENT), lend(OWN)),
        ] {
            assert_eq!(meet(one, other), State::Unset);
            assert_eq!(meet(other, one), State::Unset);
        }
    }

    #[test]
    fn some_ops_set_a_only_on_one_way() {
        for (one, start) in [
            (ins(Op::JumpNil, 2, OPT, 0, 4), ins(Op::Nil, OPT, 0, 0, 0)),
            (
                ins(Op::TryL, 2, LISTS, INT, 4),
                ins(Op::NewL, LISTS, 0, 0, 0),
            ),
            (ins(Op::TryM, 2, MAP, INT, 4), ins(Op::NewM, MAP, 0, 0, 0)),
        ] {
            let mut code = vec![ins(Op::Int, INT, 0, 0, 0), start, one];
            code.push(ins(Op::Stop, 0, 0, 0, 0));
            let checked = check(module(&code)).unwrap();
            assert_eq!(checked.states(0, 3)[2], State::Owned);
            assert_eq!(checked.states(0, 4)[2], State::Unset);
            // What was there before stays when it jumps.
            code[2].k = 5;
            code.insert(2, ins(Op::Lend, 2, OWN, 0, 0));
            let checked = check(module(&code)).unwrap();
            assert_eq!(checked.states(0, 5)[2], State::Lent(OWN.into()));
        }
        // 3 jumps to the body at 2, and only there the item is set.
        let checked = check(module(&[
            ins(Op::NewL, LISTS, 0, 0, 0),
            ins(Op::Int, INT, 0, 0, -1),
            ins(Op::Jump, 0, 0, 0, 5),
            ins(Op::LenL, TEXT + 1, 2, 0, 0),
            ins(Op::NewL, 3, 0, 0, 0),
            ins(Op::Each, 2, LISTS, INT, 3),
        ]))
        .unwrap();
        assert_eq!(checked.states(0, 3)[2], State::Owned);
        assert_eq!(checked.states(0, 6)[2], State::Unset);
    }

    #[test]
    fn the_end_of_a_loop_counts_at_its_start() {
        let start = [
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::NewL, 2, 0, 0, 0),
            // The loop starts here.
            ins(Op::LenL, TEXT + 1, 2, 0, 0),
        ];
        let again = ins(Op::Loop, INT, INT, 0, 2);
        let looped = |end: &[Ins]| {
            let mut code = start.to_vec();
            code.extend(end);
            code.push(again);
            check(module(&code)).err().map(|r| (r.at, r.why))
        };
        assert_eq!(looped(&[]), None);
        let take = ins(Op::Take, 3, 2, 0, 0);
        assert_eq!(looped(&[take]), Some((2, NOT_SET)));
        assert_eq!(looped(&[take, ins(Op::Take, 2, 3, 0, 0)]), None);
        assert_eq!(looped(&[ins(Op::Lend, 2, OWN, 0, 0)]), Some((2, NOT_SET)));
        // A call takes all after its a.
        let call = ins(Op::Call, 1, 0, 0, GIVES);
        let int = ins(Op::Int, INT, 0, 0, 0);
        assert_eq!(looped(&[call, int]), None);
        assert_eq!(
            looped(&[
                Ins {
                    a: 2,
                    k: OWNS,
                    ..call
                },
                int
            ]),
            Some((3, NOT_SET))
        );

        // What the inner loop takes shows at the start of the outer one, and from there before the inner one.
        let mut code = vec![
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::NewL, 2, 0, 0, 0),
            ins(Op::NewL, 3, 0, 0, 0),
            ins(Op::NewL, 4, 0, 0, 0),
            ins(Op::Take, 5, 4, 0, 0),
            ins(Op::Take, 4, 5, 0, 0),
            ins(Op::Loop, INT, INT, 0, 4),
            ins(Op::Loop, INT, INT, 0, 3),
        ];
        accepts(&code);
        code[7].k = 4;
        accepts(&code);
        code[5] = ins(Op::Take, 3, 5, 0, 0);
        code[6].k = 6;
        code[7].k = 3;
        accepts(&code);
        code[7].k = 4;
        let refused = check(module(&code)).unwrap_err();
        assert_eq!((refused.at, refused.why), (4, NOT_SET));
    }

    #[test]
    fn where_no_way_leads_only_types_count() {
        let mut code = [
            ins(Op::Stop, 0, 0, 0, 0),
            ins(Op::LenL, INT, 2, 0, 0),
            ins(Op::Loop, INT, INT, 0, 1),
        ];
        let checked = check(module(&code)).unwrap();
        for at in 1..4 {
            assert_eq!(checked.states(0, at), [State::Unset; 19]);
        }
        code[1].b = INT;
        assert!(check(module(&code)).is_err());
    }

    #[test]
    fn a_refused_function_leaves_nothing_for_the_next_one() {
        // The middle one is refused in a loop, with states in every list of the room.
        let fine = [
            ins(Op::JumpNot, BOOL, 0, 0, 2),
            ins(Op::NewL, 2, 0, 0, 0),
            ins(Op::Stop, 0, 0, 0, 0),
        ];
        let refused = [
            ins(Op::Bool, BOOL, 0, 0, 0),
            ins(Op::NewL, 2, 0, 0, 0),
            ins(Op::JumpNot, BOOL, 0, 0, 5),
            ins(Op::LenL, INT, 3, 0, 0),
            ins(Op::Back, 0, 0, 0, 1),
        ];
        let fine = [&[ins(Op::Bool, BOOL, 0, 0, 0)], &fine[..]].concat();
        let (fine, refused) = (module(&fine), module(&refused));
        let states = |room: &mut Room| {
            let flow = Flow::new(&fine, &fine.funcs[0], room).ok().unwrap();
            let all = 0..fine.funcs[0].code.len();
            all.map(|at| flow.before(at)).collect::<Vec<_>>()
        };
        let mut room = Room::default();
        let first = states(&mut room);
        let why = Flow::new(&refused, &refused.funcs[0], &mut room).err();
        assert_eq!(why.map(|(at, _)| at), Some(3));
        assert_eq!(states(&mut room), first);
        assert_eq!(states(&mut Room::default()), first);
    }

    /// Each step of the ladder at the end makes one more register `Unset`, and that comes one step closer to the start with
    /// each round. So the long part goes through about 250 rounds, which is close to the most there can be.
    #[test]
    fn the_worst_loops_come_to_an_end() {
        const LONG: i32 = 1_000;
        const STEPS: i32 = 250;
        let mut code = vec![ins(Op::Bool, 0, 0, 0, 0)];
        code.extend((1..=255).map(|a| ins(Op::NewL, a, 0, 0, 0)));
        let head = code.len() as i32;
        code.extend((0..LONG).map(|i| ins(Op::JumpIf, 0, 0, 0, head + i + 1)));
        let ladder = head + LONG;
        for step in 0..STEPS {
            let at = ladder + step * 3;
            let back = if step == 0 { head } else { at - 3 };
            code.push(ins(Op::JumpIf, 0, 0, 0, at + 3));
            code.push(ins(Op::Lend, 2 + step as u8, 1, 0, 0));
            code.push(ins(Op::Back, 0, 0, 0, back));
        }
        code.push(ins(Op::Stop, 0, 0, 0, 0));
        let mut regs = vec![1; 256];
        regs[0] = 2;
        let checked = check(Module {
            types: vec![Type::Int, Type::List(0), Type::Bool],
            funcs: vec![Func {
                inputs: 0,
                lent: vec![],
                results: vec![],
                regs,
                code,
                pauses: false,
                sets: false,
                inside: false,
            }],
            ..Module::default()
        })
        .unwrap();
        let states = checked.states(0, head as usize);
        assert_eq!(states[..2], [State::Owned; 2]);
        assert_eq!(states[2..252], [State::Unset; 250]);
        assert_eq!(states[252..], [State::Owned; 4]);
    }
}
