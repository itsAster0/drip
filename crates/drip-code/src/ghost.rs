//! Runs random modules that `check` accepted, on frames that lie on each other as in the real interpreter. Each list is a
//! number here, and every rule that keeps memory safe is looked at while it runs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::{Checked, Func, Ins, Module, Op, State, Type, check};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }
}

/// A slot of the stack: the list or map it holds, and the type it was written as. `None` was never written, or is the way
/// back.
type Slot = Option<(usize, Type)>;

/// How often something happened that the rules are about.
#[derive(Default, Debug)]
struct Seen {
    changed_in_place: usize,
    lent_input: usize,
    waiting_unset: usize,
    returned: usize,
    accepted: usize,
}

/// The answers for one module, kept as the interpreter does. The last part is whether the function waits.
type Known = RefCell<HashMap<(usize, usize, bool), Rc<Vec<State>>>>;

struct Ghost<'a> {
    m: &'a Checked,
    known: &'a Known,
    stack: Vec<Slot>,
    /// The function, its instruction and its first slot. All but the last wait for a call.
    frames: Vec<(usize, usize, usize)>,
    /// For each list or map, whether it has the mark.
    marked: Vec<bool>,
    seen: &'a mut Seen,
}

impl Ghost<'_> {
    fn ask(&self, func: usize, at: usize, waits: bool) -> Rc<Vec<State>> {
        let answer = || {
            Rc::new(if waits {
                self.m.waiting(func, at)
            } else {
                self.m.states(func, at)
            })
        };
        let mut known = self.known.borrow_mut();
        known
            .entry((func, at, waits))
            .or_insert_with(answer)
            .clone()
    }

    fn states(&self, frame: usize) -> Rc<Vec<State>> {
        let (func, at, _) = self.frames[frame];
        self.ask(func, at, frame + 1 < self.frames.len())
    }

    /// What cleanup sees: every register that is set holds a value of its type, and one without the mark has one owner.
    fn look(&self) {
        let mut owned = vec![false; self.marked.len()];
        for frame in 0..self.frames.len() {
            let (func, _, base) = self.frames[frame];
            let states = self.states(frame);
            for (r, state) in states.iter().enumerate() {
                if *state == State::Unset {
                    continue;
                }
                let (list, written) =
                    self.stack[base + r].expect("a set register was never written");
                let ty = self.m.types[self.m.funcs[func].regs[r] as usize];
                assert_eq!(written, ty, "a register holds another type");
                if *state == State::Owned && !self.marked[list] {
                    assert!(!owned[list], "one unshared list has two owners");
                    owned[list] = true;
                }
                if let State::Lent(s) = state {
                    assert_eq!(states[*s as usize], State::Owned);
                    assert_eq!(self.stack[base + *s as usize].unwrap().0, list);
                }
            }
        }
    }

    /// Nobody else may still see the list that changes in place, once the instruction is done.
    fn nobody_else(&self, list: usize, r: u8) {
        for frame in 0..self.frames.len() {
            let base = self.frames[frame].2;
            for (other, state) in self.states(frame).iter().enumerate() {
                let same_place = frame + 1 == self.frames.len() && other == r as usize;
                if *state != State::Unset && !same_place {
                    let held = self.stack[base + other].unwrap().0;
                    assert_ne!(held, list, "a change shows in another register");
                }
            }
        }
    }

    fn new_list(&mut self) -> usize {
        self.marked.push(false);
        self.marked.len() - 1
    }

    fn run(&mut self, random: &mut Random) {
        for _ in 0..150 {
            self.look();
            let (func, at, base) = *self.frames.last().unwrap();
            let f = &self.m.funcs[func];
            let Ins { op, a, b, k, .. } = f.code[at];
            let slot = |r: u8| base + r as usize;
            let ty = |r: u8| self.m.types[f.regs[r as usize] as usize];
            let mut next = at + 1;
            let mut changed = None;
            match op {
                Op::NewL | Op::Bool => {
                    let t = ty(a);
                    self.stack[slot(a)] = Some((self.new_list(), t));
                }
                Op::Move | Op::Take | Op::Lend | Op::Some => {
                    let (list, _) = self.stack[slot(b)].expect("an unset register is read");
                    if op == Op::Move || op == Op::Some {
                        self.marked[list] = true;
                    }
                    self.stack[slot(a)] = Some((list, ty(a)));
                }
                Op::JumpNil => {
                    if random.below(2) == 0 {
                        next = k as usize;
                    } else {
                        let (list, _) = self.stack[slot(b)].unwrap();
                        self.marked[list] = true;
                        self.stack[slot(a)] = Some((list, ty(a)));
                    }
                }
                Op::Append => {
                    let (list, t) = self.stack[slot(a)].unwrap();
                    let (from, _) = self.stack[slot(b)].unwrap();
                    if self.marked[list] {
                        self.stack[slot(a)] = Some((self.new_list(), t));
                    } else {
                        assert_ne!(list, from, "a list is read while it changes");
                        changed = Some((list, a));
                    }
                }
                Op::Jump | Op::Back => next = k as usize,
                Op::JumpIf => {
                    if random.below(2) == 0 {
                        next = k as usize;
                    }
                }
                Op::Call => {
                    if self.frames.len() == 5 {
                        return;
                    }
                    let called = &self.m.funcs[k as usize];
                    let first = slot(a) + called.before_inputs();
                    self.stack[slot(a)..first].fill(None);
                    self.stack.resize((first + 40).max(self.stack.len()), None);
                    let before = self.ask(func, at, false);
                    let kept = self.ask(func, at, true);
                    self.seen.waiting_unset += usize::from(before[..kept.len()] != kept[..]);
                    self.frames.push((k as usize, 0, first));
                    continue;
                }
                Op::Ret => {
                    let results = f.results.len();
                    self.frames.pop();
                    let Some(caller) = self.frames.last_mut() else {
                        return;
                    };
                    caller.1 += 1;
                    let to = base - f.before_inputs();
                    for i in 0..results {
                        self.stack[to + i] = self.stack[slot(a) + i];
                    }
                    self.seen.returned += 1;
                    continue;
                }
                _ => return,
            }
            self.frames.last_mut().unwrap().1 = next;
            if let Some((list, r)) = changed {
                self.nobody_else(list, r);
                self.seen.changed_in_place += 1;
                let lent = |state: &State| *state == State::LentInput;
                self.seen.lent_input +=
                    usize::from(self.states(self.frames.len() - 1).iter().any(lent));
            }
        }
    }
}

const REGS: [u16; 8] = [1, 1, 1, 1, 1, 1, 2, 3];
const LEN: usize = 14;

fn random_ins(random: &mut Random, at: usize) -> Ins {
    const OPS: [Op; 16] = [
        Op::NewL,
        Op::NewL,
        Op::Move,
        Op::Take,
        Op::Lend,
        Op::Lend,
        Op::Lend,
        Op::Append,
        Op::Append,
        Op::Call,
        Op::Call,
        Op::JumpIf,
        Op::JumpIf,
        Op::Append,
        Op::Call,
        Op::Back,
    ];
    let op = match random.below(16) {
        0 => Op::Some,
        1 => Op::JumpNil,
        2 => Op::Jump,
        _ => OPS[random.below(OPS.len())],
    };
    let mut r = || random.below(6) as u8;
    let (mut a, mut b) = (r(), r());
    match op {
        Op::Some => a = 6,
        Op::JumpNil => b = 6,
        Op::JumpIf => a = 7,
        Op::Call => a %= 4,
        _ => {}
    }
    let k = match op {
        Op::Call => 1 + random.below(3),
        Op::Back => at.saturating_sub(random.below(5)),
        _ => (at + 1 + random.below(3)).min(LEN - 1),
    };
    Ins {
        op,
        a,
        b,
        c: 0,
        k: k as i32,
    }
}

#[test]
fn accepted_modules_keep_memory_safe() {
    let nothing = |at: usize| Ins {
        op: Op::Jump,
        a: 0,
        b: 0,
        c: 0,
        k: at as i32 + 1,
    };
    let func = |lent: &[bool], results| {
        let mut code: Vec<_> = (0..LEN - 1).map(nothing).collect();
        code.push(Ins {
            op: Op::Stop,
            ..nothing(0)
        });
        Func {
            inputs: lent.len() as u8,
            lent: lent.to_vec(),
            results,
            regs: REGS.to_vec(),
            code,
            pauses: false,
            sets: false,
            inside: false,
        }
    };
    let mut seen = Seen::default();
    for seed in 1..=4000 {
        let mut random = Random(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        let mut m = Module {
            types: vec![Type::Int, Type::List(0), Type::Opt(1), Type::Bool],
            funcs: vec![
                func(&[], vec![]),
                func(&[false, true], vec![1, 1]),
                func(&[true, true], vec![1]),
                func(&[true, false, false], vec![]),
            ],
            ..Module::default()
        };
        for f in &mut m.funcs {
            f.code[0] = Ins {
                op: Op::Bool,
                a: 7,
                ..nothing(0)
            };
            f.code[0].k = 0;
            for a in 2..6 {
                f.code[a as usize] = Ins {
                    op: Op::NewL,
                    a,
                    ..nothing(0)
                };
            }
            f.code[LEN - 1].op = Op::Ret;
            f.code[LEN - 1].a = 4;
        }
        for tried in 0..80 {
            let mut changed = m.clone();
            for _ in 0..=random.below(3) {
                let f = random.below(4);
                let at = 1 + random.below(LEN - 2);
                let one = random_ins(&mut random, at);
                changed.funcs[f].code[at] = one;
                if one.op == Op::Call && random.below(4) == 0 {
                    // Lending one input to another is what a call has to be careful with.
                    let mut input = || one.a + 1 + random.below(3) as u8;
                    changed.funcs[f].code[at - 1] = Ins {
                        op: Op::Lend,
                        a: input(),
                        b: input(),
                        ..nothing(0)
                    };
                }
            }
            let Ok(checked) = check(changed.clone()) else {
                continue;
            };
            m = changed;
            if tried % 8 != 0 {
                continue;
            }
            seen.accepted += 1;
            let known = Known::default();
            for _ in 0..3 {
                Ghost {
                    m: &checked,
                    known: &known,
                    stack: vec![None; 40],
                    frames: vec![(0, 0, 0)],
                    marked: vec![],
                    seen: &mut seen,
                }
                .run(&mut random);
            }
        }
    }
    println!("{seen:?}");
    // Or else the search looked at nothing.
    for count in [
        seen.changed_in_place,
        seen.lent_input,
        seen.waiting_unset,
        seen.returned,
        seen.accepted,
    ] {
        assert!(count > 100, "{seen:?}");
    }
}
