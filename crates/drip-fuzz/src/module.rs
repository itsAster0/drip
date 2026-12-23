use drip_code::{Func, Ins, Module, Op, Record, State, Type};

use crate::Rng;

// The first four entries of each table of types.
const INT: u16 = 0;
const NUM: u16 = 1;
const BOOL: u16 = 2;
const TEXT: u16 = 3;

/// The first of `Module::ints` that are so large that most sums with them overflow.
const LARGE: usize = 3;
/// The first of `Module::nums` that are too large for an Int, or not a number.
const ODD: usize = 5;
/// The registers for calls have these numbers until all the others are known. Then they come right after those.
const CALLS: u8 = 160;

/// A module that `check` accepts. Function 0 has no inputs, and most of them end with a value: places in lists are
/// looked at first, numbers are kept small, and loops are short. Now and then one of these is left out, so each `Bug`
/// except `Memory` also happens. Lists, maps and texts stay short.
pub fn random_module(seed: u64) -> Module {
    let mut rng = Rng::new(seed);
    let mut m = Module {
        ints: vec![0, -7, 1 << 40, i64::MAX, i64::MIN, 1 << 62],
        nums: vec![
            1.5,
            -0.0,
            0.1,
            -1234.75,
            1e6,
            1e300,
            f64::INFINITY,
            f64::NAN,
            -1e19,
        ],
        texts: ["", "a", "key", "é", "🙂 smile", "name"]
            .map(String::from)
            .to_vec(),
        ..Module::default()
    };
    tables(&mut rng, &mut m);

    // A body needs the inputs and results of the others, so these come first.
    let any = m.types.len();
    let mut sigs: Vec<Sig> = (0..1 + rng.below(5))
        .map(|_| {
            let inputs: Vec<u16> = (0..rng.below(5)).map(|_| rng.below(any) as u16).collect();
            let lent = inputs
                .iter()
                .map(|&t| can_lend(&m, t) && rng.percent(60))
                .collect();
            let results = match rng.below(100) {
                0..15 => 0,
                15..65 => 1,
                65..95 => 2 + rng.below(2),
                _ => 8,
            };
            Sig {
                lent,
                inputs,
                results: (0..results).map(|_| rng.below(any) as u16).collect(),
            }
        })
        .collect();
    // A list, map or record shows more of what happened than a number does.
    let shown = if rng.percent(80) { 4 } else { 0 };
    let results = if rng.percent(3) { 0 } else { 1 + rng.below(3) };
    sigs[0] = Sig {
        inputs: vec![],
        lent: vec![],
        results: (0..results)
            .map(|_| (shown + rng.below(any - shown)) as u16)
            .collect(),
    };
    for me in 0..sigs.len() {
        let func = Body::new(&mut rng, &m, &sigs, me).build();
        m.funcs.push(func);
    }
    m
}

struct Sig {
    inputs: Vec<u16>,
    lent: Vec<bool>,
    results: Vec<u16>,
}

impl Sig {
    fn before_inputs(&self) -> usize {
        self.results.len().max(1)
    }
}

fn can_lend(m: &Module, t: u16) -> bool {
    let inner = match m.types[usize::from(t)] {
        Type::Opt(t) => m.types[usize::from(t)],
        t => t,
    };
    matches!(inner, Type::List(_) | Type::Map(..))
}

/// At least one of each kind of type, a list of texts and one of records, and no entry twice.
fn tables(rng: &mut Rng, m: &mut Module) {
    let records = 1 + rng.below(3);
    m.types = vec![Type::Int, Type::Num, Type::Bool, Type::Text];
    m.types.extend((0..records).map(|r| Type::Record(r as u16)));
    // How many lists and maps are inside each other, which decides how long a value can get.
    let mut depth = vec![0; m.types.len()];
    m.types.extend([Type::List(TEXT), Type::List(4)]);
    depth.extend([1, 1]);
    for at in 0..3 + rng.below(6) {
        let inner = rng.below(m.types.len());
        let kind = if at < 3 { at } else { rng.below(3) };
        let (t, deep) = match kind {
            0 => (Type::List(inner as u16), depth[inner] + 1),
            1 => {
                let key = rng.pick(&[INT, BOOL, TEXT, TEXT]);
                (Type::Map(key, inner as u16), depth[inner] + 1)
            }
            _ => match m.types[inner] {
                Type::Int | Type::Num | Type::Bool | Type::Opt(_) => (Type::Opt(TEXT), 0),
                _ => (Type::Opt(inner as u16), depth[inner]),
            },
        };
        if deep <= 3 && !m.types.contains(&t) {
            m.types.push(t);
            depth.push(deep);
        } else if at < 2 {
            // The first two are always there, also when the type inside is too deep.
            let usual = [Type::List(INT), Type::Map(TEXT, INT)][at];
            if !m.types.contains(&usual) {
                m.types.push(usual);
                depth.push(1);
            }
        }
    }
    // Fields can be of any type, so records can hold themselves.
    let any = m.types.len();
    m.records = (0..records)
        .map(|_| {
            let len = if rng.percent(4) { 0 } else { 1 + rng.below(4) };
            Record {
                name: String::new(),
                fields: (0..len).map(|_| rng.below(any) as u16).collect(),
            }
        })
        .collect();
}

/// A jump that doesn't know yet where it goes, and the states of the registers there.
struct Way {
    from: usize,
    states: Vec<State>,
}

/// Writes one function.
struct Body<'a> {
    rng: &'a mut Rng,
    m: &'a Module,
    sigs: &'a [Sig],
    me: usize,
    regs: Vec<u16>,
    /// The registers for calls, from `CALLS`. A call unsets all registers after its first one, so they are the last.
    calls: Vec<u16>,
    /// Only the generator itself writes these: counters and what the guards use.
    kept: Vec<bool>,
    /// The states of all registers here, or `Unset` where the check may know more.
    states: Vec<State>,
    /// Nothing goes on from the last instruction to the next one.
    over: bool,
    code: Vec<Ins>,
    /// The first of the registers in a row for each list of types that `New` and `Ret` needed.
    rows: Vec<(Vec<u16>, u8)>,
    /// The same for each function that is called.
    frames: Vec<(usize, u8)>,
    place: u8,
    /// Right after `place`, as `CutT` wants it.
    len: u8,
    most: u8,
    flag: u8,
    bound: u8,
    /// How many blocks and loops are around this place.
    blocks: u32,
    loops: u32,
    left: usize,
}

impl<'a> Body<'a> {
    fn new(rng: &'a mut Rng, m: &'a Module, sigs: &'a [Sig], me: usize) -> Self {
        let left = 6 + rng.below(25);
        let mut body = Body {
            rng,
            m,
            sigs,
            me,
            regs: vec![],
            calls: vec![],
            kept: vec![],
            states: vec![State::Unset; 256],
            over: false,
            code: vec![],
            rows: vec![],
            frames: vec![],
            place: 0,
            len: 0,
            most: 0,
            flag: 0,
            bound: 0,
            blocks: 0,
            loops: 0,
            left,
        };
        for (&t, lent) in sigs[me].inputs.iter().zip(&sigs[me].lent) {
            let r = body.reg(t, false);
            body.states[usize::from(r)] = if *lent {
                State::LentInput
            } else {
                State::Owned
            };
        }
        body.place = body.reg(INT, true);
        body.len = body.reg(INT, true);
        body.most = body.reg(INT, true);
        body.flag = body.reg(BOOL, true);
        body.bound = body.reg(NUM, true);
        body
    }

    fn build(mut self) -> Func {
        // At least one register of each type that isn't an input, so there is always one to write.
        let first = self.regs.len() as u8;
        for t in 0..self.m.types.len() as u16 {
            for _ in 0..1 + self.rng.below(2) {
                self.reg(t, false);
            }
        }
        for r in first..self.regs.len() as u8 {
            // The rest aren't set yet.
            if self.rng.percent(85) {
                self.fill(r, 0);
            }
        }
        while self.left > 0 {
            self.statement();
        }
        if self.rng.percent(5) {
            // The end is a `Back` to the return.
            let over = self.jump(Op::Jump, 0, 0, 0);
            let ret = self.code.len();
            self.ret();
            self.land(over);
            self.emit(Op::Back, 0, 0, 0, ret as i32);
        } else {
            self.ret();
        }
        let sig = &self.sigs[self.me];
        let shift = CALLS - self.regs.len() as u8;
        for ins in &mut self.code {
            // Here c is a number.
            let c = ins.op != Op::JumpLtIK;
            for r in [Some(&mut ins.a), Some(&mut ins.b), c.then_some(&mut ins.c)] {
                if let Some(r) = r.filter(|r| **r >= CALLS) {
                    *r -= shift;
                }
            }
        }
        self.regs.extend(self.calls);
        Func {
            inputs: sig.inputs.len() as u8,
            lent: sig.lent.clone(),
            results: sig.results.clone(),
            regs: self.regs,
            code: self.code,
            pauses: false,
            sets: true,
            inside: false,
        }
    }

    // Registers. There are at most 4 inputs, 5 kept, 34 of each type, 52 in rows, and those for loops. For calls at most 60.

    fn reg(&mut self, t: u16, kept: bool) -> u8 {
        self.regs.push(t);
        self.kept.push(kept);
        assert!(self.regs.len() < usize::from(CALLS), "too many registers");
        self.regs.len() as u8 - 1
    }

    fn ty(&self, r: u8) -> u16 {
        if r < CALLS {
            self.regs[usize::from(r)]
        } else {
            self.calls[usize::from(r - CALLS)]
        }
    }

    fn state(&self, r: u8) -> State {
        self.states[usize::from(r)]
    }

    /// All of this type, and with these states.
    fn all(&self, t: u16, ok: impl Fn(&Self, u8) -> bool) -> Vec<u8> {
        let calls = CALLS..CALLS + self.calls.len() as u8;
        let all = (0..self.regs.len() as u8).chain(calls);
        all.filter(|&r| self.ty(r) == t && ok(self, r)).collect()
    }

    fn is_kept(&self, r: u8) -> bool {
        r < CALLS && self.kept[usize::from(r)]
    }

    /// Whether this may be written. At the end of a loop all has to be as it was at its start, and nothing gives a lent input
    /// back.
    fn writable(&self, r: u8) -> bool {
        let input = usize::from(r) < self.sigs[self.me].inputs.len();
        let lent = input && self.state(r) == State::LentInput;
        !self.is_kept(r) && (self.loops == 0 || !lent)
    }

    /// One to write.
    fn dst(&mut self, t: u16) -> u8 {
        let all = self.all(t, Self::writable);
        self.rng.pick(&all)
    }

    /// One with these states. When there is none, it makes a new value, which isn't lost in the next call.
    fn some(&mut self, t: u16, ok: impl Fn(&Self, u8) -> bool) -> u8 {
        let all = self.all(t, ok);
        if all.is_empty() {
            let all = self.all(t, |me, r| r < CALLS && me.writable(r));
            let r = self.rng.pick(&all);
            self.zero(r);
            return r;
        }
        self.rng.pick(&all)
    }

    /// One to read.
    fn src(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| me.state(r) != State::Unset)
    }

    /// One that can be changed or taken.
    fn own(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| !me.is_kept(r) && me.state(r) == State::Owned)
    }

    fn a_lendable(&mut self) -> u16 {
        let m = self.m;
        let all: Vec<u16> = (0..m.types.len() as u16)
            .filter(|&t| can_lend(m, t))
            .collect();
        self.rng.pick(&all)
    }

    fn a_type(&mut self, ok: impl Fn(Type) -> bool) -> u16 {
        let all: Vec<u16> = (0..self.m.types.len())
            .filter(|&t| ok(self.m.types[t]))
            .map(|t| t as u16)
            .collect();
        self.rng.pick(&all)
    }

    fn a_list(&mut self) -> (u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::List(_)));
        match self.m.types[usize::from(t)] {
            Type::List(item) => (t, item),
            _ => unreachable!(),
        }
    }

    fn a_map(&mut self) -> (u16, u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::Map(..)));
        match self.m.types[usize::from(t)] {
            Type::Map(key, value) => (t, key, value),
            _ => unreachable!(),
        }
    }

    fn a_record(&mut self) -> (u16, &'a [u16]) {
        let t = self.a_type(|t| matches!(t, Type::Record(_)));
        match self.m.types[usize::from(t)] {
            Type::Record(r) => (t, &self.m.records[usize::from(r)].fields),
            _ => unreachable!(),
        }
    }

    fn an_opt(&mut self) -> (u16, u16) {
        let t = self.a_type(|t| matches!(t, Type::Opt(_)));
        match self.m.types[usize::from(t)] {
            Type::Opt(inner) => (t, inner),
            _ => unreachable!(),
        }
    }

    // Code

    fn emit(&mut self, op: Op, a: u8, b: u8, c: u8, k: i32) {
        self.code.push(Ins { op, a, b, c, k });
        match op {
            Op::Back | Op::Ret | Op::Stop => self.over = true,
            Op::Loop | Op::Each | Op::SetF | Op::MulAddN => {}
            Op::Take => {
                self.set(b, State::Unset);
                self.set(a, State::Owned);
            }
            Op::Lend => {
                let state = match self.state(b) {
                    State::Owned => State::Lent(b),
                    lent => lent,
                };
                self.set(a, state);
            }
            Op::Call => {
                for r in a..=255 {
                    self.set(r, State::Unset);
                }
                for r in 0..self.sigs[k as usize].results.len() as u8 {
                    self.set(a + r, State::Owned);
                }
            }
            // Also what changes a.
            _ => self.set(a, State::Owned),
        }
    }

    fn set(&mut self, r: u8, new: State) {
        for state in &mut self.states {
            if *state == State::Lent(r) {
                *state = State::Unset;
            }
        }
        self.states[usize::from(r)] = new;
    }

    /// A jump forward. `TryL`, `TryM` and `JumpNil` set a when they go on.
    fn jump(&mut self, op: Op, a: u8, b: u8, c: u8) -> Way {
        let way = Way {
            from: self.code.len(),
            states: self.states.clone(),
        };
        self.code.push(Ins { op, a, b, c, k: 0 });
        match op {
            Op::Jump => self.over = true,
            Op::TryL | Op::TryM | Op::JumpNil => self.set(a, State::Owned),
            _ => {}
        }
        way
    }

    /// The jump goes to the next instruction. There is always one, because a function ends with more code.
    fn land(&mut self, way: Way) {
        self.code[way.from].k = self.code.len() as i32;
        if std::mem::take(&mut self.over) {
            self.states = way.states;
            return;
        }
        for (state, other) in self.states.iter_mut().zip(way.states) {
            if *state != other {
                *state = State::Unset;
            }
        }
    }

    /// The start of a loop, which begins with these states each time. What is lent or in a register for calls counts as not
    /// set, so that `again` has less to do.
    fn top(&mut self) -> Vec<State> {
        for (r, state) in self.states.iter_mut().enumerate() {
            let input = r < self.sigs[self.me].inputs.len();
            let lent = matches!(state, State::Lent(_)) || *state == State::LentInput && !input;
            if lent || r >= usize::from(CALLS) {
                *state = State::Unset;
            }
        }
        self.states.clone()
    }

    /// Sets what was `Owned` at the start of a loop and isn't any more.
    fn again(&mut self, top: &[State]) {
        for r in 0..CALLS {
            match (top[usize::from(r)], self.state(r)) {
                (State::Owned, State::Owned) => {}
                (State::Owned, State::Lent(_) | State::LentInput) if self.rng.percent(50) => {
                    self.emit(Op::Move, r, r, 0, 0);
                }
                (State::Owned, _) => self.zero(r),
                _ => {}
            }
        }
    }

    /// Puts the zero of its type in `r`.
    fn zero(&mut self, r: u8) {
        let op = match self.m.types[usize::from(self.ty(r))] {
            Type::Int => Op::Int,
            // The first number isn't zero, which is as good.
            Type::Num => Op::Num,
            Type::Bool => Op::Bool,
            Type::Text => Op::Text,
            Type::List(_) => Op::NewL,
            Type::Map(..) => Op::NewM,
            Type::Record(_) => Op::NoRow,
            Type::Opt(_) => Op::Nil,
            Type::Scope(_) => todo!("docs/events.md"),
        };
        self.emit(op, r, 0, 0, 0);
    }

    fn small(&mut self, most: usize) -> i32 {
        self.rng.below(2 * most + 1) as i32 - most as i32
    }

    /// Makes a new value in `r`.
    fn fill(&mut self, r: u8, depth: u32) {
        let t = self.ty(r);
        match self.m.types[usize::from(t)] {
            Type::Scope(_) => todo!("docs/events.md"),
            Type::Int if self.rng.percent(20) => {
                let all = if self.rng.percent(4) {
                    self.m.ints.len()
                } else {
                    LARGE
                };
                let k = self.rng.below(all) as i32;
                self.emit(Op::IntK, r, 0, 0, k);
            }
            Type::Int => {
                let k = self.small(20);
                self.emit(Op::Int, r, 0, 0, k);
            }
            Type::Num => {
                let all = if self.rng.percent(10) {
                    self.m.nums.len()
                } else {
                    ODD
                };
                let k = self.rng.below(all) as i32;
                self.emit(Op::Num, r, 0, 0, k);
            }
            Type::Bool => {
                let k = self.rng.below(2) as i32;
                self.emit(Op::Bool, r, 0, 0, k);
            }
            Type::Text => {
                let k = self.rng.below(self.m.texts.len()) as i32;
                self.emit(Op::Text, r, 0, 0, k);
            }
            Type::List(item) => {
                self.emit(Op::NewL, r, 0, 0, 0);
                for _ in 0..self.rng.below(4) {
                    let b = self.src(item);
                    self.emit(Op::Push, r, b, 0, 0);
                }
            }
            Type::Map(key, value) => {
                self.emit(Op::NewM, r, 0, 0, 0);
                for _ in 0..self.rng.below(4) {
                    let (b, c) = (self.src(key), self.src(value));
                    self.emit(Op::SetM, r, b, c, 0);
                }
            }
            Type::Record(at) => {
                let b = self.row(&self.m.records[usize::from(at)].fields, depth, false);
                self.emit(Op::New, r, b, 0, 0);
            }
            Type::Opt(inner) => {
                if self.rng.percent(75) {
                    let b = self.src(inner);
                    self.emit(Op::Some, r, b, 0, 0);
                } else {
                    self.emit(Op::Nil, r, 0, 0, 0);
                }
            }
        }
    }

    /// Registers in a row with values of these types. All of them are `Owned` if they are for `Ret`.
    fn row(&mut self, types: &[u16], depth: u32, owned: bool) -> u8 {
        let known = self.rows.iter().find(|(row, _)| row == types);
        let first = match known {
            Some((_, first)) => *first,
            None => {
                let first = self.regs.len() as u8;
                for &t in types {
                    self.reg(t, false);
                }
                self.rows.push((types.to_vec(), first));
                first
            }
        };
        for (r, &t) in (first..).zip(types) {
            // A record in a record in a record would never end.
            if depth < 2 && self.rng.percent(40) {
                self.fill(r, depth + 1);
            } else {
                self.pass(r, t, !owned);
            }
        }
        self.complete(first, types.len(), |me, r| match me.state(r) {
            State::Unset => false,
            State::Owned => true,
            _ => !owned,
        });
        first
    }

    /// Puts a value that is in another register in `r`: a second place for it, or this one instead, or lent.
    fn pass(&mut self, r: u8, t: u16, may_lend: bool) {
        let how = self.rng.below(100);
        if how < 35 && may_lend && can_lend(self.m, t) {
            // Not from a register for calls, because the next call begins before those.
            let ok = |me: &Self, b: u8| {
                let from = match me.state(b) {
                    State::Unset => return false,
                    State::Lent(s) => s,
                    _ => b,
                };
                b != r && b < CALLS && from != r && from < CALLS
            };
            let all = self.all(t, ok);
            if !all.is_empty() {
                let b = self.rng.pick(&all);
                self.emit(Op::Lend, r, b, 0, 0);
                return;
            }
        } else if how < 65 {
            let ok = |me: &Self, b| b != r && !me.is_kept(b) && me.state(b) == State::Owned;
            let all = self.all(t, ok);
            if !all.is_empty() {
                let b = self.rng.pick(&all);
                self.emit(Op::Take, r, b, 0, 0);
                return;
            }
        }
        // A list from a `Move` is shared, and a new one isn't.
        let b = self.src(t);
        self.emit(Op::Move, r, b, 0, 0);
    }

    /// Sets those of a row that aren't ready: a value for a later one may have been taken out of an earlier one.
    fn complete(&mut self, first: u8, len: usize, ok: impl Fn(&Self, u8) -> bool) {
        while let Some(r) = (first..).take(len).find(|&r| !ok(self, r)) {
            self.zero(r);
        }
    }

    fn block(&mut self) {
        self.blocks += 1;
        for _ in 0..1 + self.rng.below(4) {
            self.statement();
        }
        self.blocks -= 1;
    }

    fn statement(&mut self) {
        self.left = self.left.saturating_sub(1);
        match self.rng.below(46) {
            0..=5 => self.int(),
            6..=8 => self.num(),
            9..=11 => self.compare(),
            12..=13 => self.text(),
            14..=18 => self.list(),
            19..=22 => self.map(),
            23..=25 => self.record(),
            26..=27 => self.opt(),
            28..=29 => {
                let t = self.a_type(|_| true);
                let (a, b) = (self.dst(t), self.src(t));
                self.emit(Op::Move, a, b, 0, 0);
            }
            30..=31 => {
                let t = self.a_type(|_| true);
                let r = self.dst(t);
                self.fill(r, 0);
            }
            32..=34 => self.call(),
            35..=36 if self.blocks < 3 => self.choice(),
            37..=38 if self.blocks < 3 => self.repeat(),
            39 if self.blocks > 0 && self.rng.percent(15) => {
                if self.rng.percent(30) {
                    let k = self.rng.below(10) as i32;
                    self.emit(Op::Stop, 0, 0, 0, k);
                } else {
                    self.ret();
                }
            }
            40..=43 => {
                let t = self.a_lendable();
                let a = self.dst(t);
                self.pass(a, t, true);
            }
            44 => {
                // One that is lent from a register for calls, until the next call.
                let t = self.a_lendable();
                let (a, b) = (self.dst(t), self.src(t));
                if a != b && self.state(b) != State::Lent(a) {
                    self.emit(Op::Lend, a, b, 0, 0);
                }
            }
            _ => self.int(),
        }
    }

    fn ret(&mut self) {
        let sigs = self.sigs;
        let a = match sigs[self.me].results[..] {
            [] => 0,
            [t] if self.rng.percent(70) => self.own(t),
            ref results => self.row(results, 1, true),
        };
        self.emit(Op::Ret, a, 0, 0, 0);
    }

    fn int(&mut self) {
        let (a, b, mut c) = (self.dst(INT), self.src(INT), self.src(INT));
        let op = self.rng.pick(&[
            Op::AddI,
            Op::SubI,
            Op::MulI,
            Op::DivI,
            Op::RemI,
            Op::AddIK,
            Op::MulIK,
            Op::RemIK,
        ]);
        let mut k = 0;
        match op {
            Op::DivI | Op::RemI if self.rng.percent(95) => {
                let by = self.rng.pick(&[-10, -3, -1, 1, 2, 7]);
                c = self.place;
                self.emit(Op::Int, c, 0, 0, by);
            }
            Op::AddIK => k = self.small(100),
            Op::MulIK => k = self.small(10),
            Op::RemIK => k = 1 + self.rng.below(100) as i32,
            _ => {}
        }
        if matches!(op, Op::AddIK | Op::MulIK | Op::RemIK) {
            c = 0;
        }
        self.emit(op, a, b, c, k);
        let grows = matches!(op, Op::MulI | Op::MulIK);
        if self.rng.percent(if grows { 98 } else { 60 }) {
            self.emit(Op::RemIK, a, a, 0, 1000);
        }
    }

    fn num(&mut self) {
        let (b, c) = (self.src(NUM), self.src(NUM));
        // `MulAddN` also reads a.
        let a = self.own(NUM);
        let whole = self.src(INT);
        if self.rng.percent(20) {
            return self.floor(b);
        }
        match self.rng.below(8) {
            0 => self.emit(Op::AddN, a, b, c, 0),
            1 => self.emit(Op::SubN, a, b, c, 0),
            2 => self.emit(Op::MulN, a, b, c, 0),
            3 => self.emit(Op::DivN, a, b, c, 0),
            4 => self.emit(Op::MulAddN, a, b, c, 0),
            5 => self.emit(Op::ScaleN, a, whole, c, 0),
            6 => self.emit(Op::RemN, a, b, c, 0),
            _ => self.emit(Op::ToNum, a, whole, 0, 0),
        };
    }

    fn floor(&mut self, b: u8) {
        let a = self.dst(INT);
        let mut skips = vec![];
        if self.rng.percent(95) {
            // Not a number is below nothing, so it skips too. Number 4 is 1e6, and number 3 is below 0.
            for (k, op) in [(4, Op::LtN), (3, Op::LeN)] {
                self.emit(Op::Num, self.bound, 0, 0, k);
                let (x, y) = if k == 4 {
                    (b, self.bound)
                } else {
                    (self.bound, b)
                };
                self.emit(op, self.flag, x, y, 0);
                skips.push(self.jump(Op::JumpNot, self.flag, 0, 0));
            }
        }
        self.emit(Op::Floor, a, b, 0, 0);
        for skip in skips {
            self.land(skip);
        }
    }

    fn compare(&mut self) {
        let a = self.dst(BOOL);
        let (op, t) = self.rng.pick(&[
            (Op::EqI, INT),
            (Op::EqI, BOOL),
            (Op::LtI, INT),
            (Op::LeI, INT),
            (Op::EqN, NUM),
            (Op::LtN, NUM),
            (Op::LeN, NUM),
            (Op::EqT, TEXT),
            (Op::LtT, TEXT),
            (Op::EqR, TEXT),
            (Op::Not, BOOL),
        ]);
        let t = if op == Op::EqR { self.a_record().0 } else { t };
        let b = self.src(t);
        let c = if op == Op::Not { 0 } else { self.src(t) };
        self.emit(op, a, b, c, 0);
    }

    fn text(&mut self) {
        let (b, c) = (self.src(TEXT), self.src(TEXT));
        match self.rng.below(12) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenT, a, b, 0, 0);
            }
            1 => {
                let (a, b) = (self.dst(TEXT), self.src(INT));
                self.emit(Op::IntT, a, b, 0, 0);
            }
            2 => {
                let (a, b) = (self.dst(TEXT), self.src(NUM));
                self.emit(Op::NumT, a, b, 0, 0);
            }
            3 => {
                let a = self.dst(INT);
                self.emit(Op::FindT, a, b, c, 0);
            }
            4..=5 => {
                let (from, more) = (self.src(INT), self.rng.below(5) as i32);
                self.emit(Op::RemIK, self.place, from, 0, 4);
                self.emit(Op::AddIK, self.len, self.place, 0, more);
                self.emit(Op::LenT, self.most, b, 0, 0);
                let skip = self.rng.percent(98);
                let skip = skip.then(|| self.jump(Op::JumpLtI, self.most, self.len, 0));
                let a = self.dst(TEXT);
                self.emit(Op::CutT, a, b, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            6..=7 => {
                let t = self.a_type(|t| t == Type::List(TEXT));
                let a = self.dst(t);
                self.emit(Op::SplitT, a, b, c, 0);
            }
            8 => {
                let t = self.a_type(|t| t == Type::List(TEXT));
                let (a, list) = (self.dst(TEXT), self.src(t));
                self.emit(Op::JoinL, a, list, c, 0);
                // A long one, which `SplitT` can make a long list of. But it doesn't get longer all the time.
                self.emit(Op::LenT, self.len, a, 0, 0);
                let fine = self.jump(Op::JumpLtIK, self.len, 0, 200);
                self.emit(Op::Text, a, 0, 0, 2);
                self.land(fine);
            }
            _ => {
                // Joining a text with itself in a loop would fill the memory.
                let skips = [b, c].map(|r| self.short(Op::LenT, r, 30));
                let a = self.dst(TEXT);
                self.emit(Op::Join, a, b, c, 0);
                for skip in skips {
                    self.land(skip);
                }
            }
        }
    }

    /// Goes on when the length of `r` is below `most`. Else the jump that it gives back skips what comes next.
    fn short(&mut self, len: Op, r: u8, most: u8) -> Way {
        self.emit(len, self.len, r, 0, 0);
        let on = self.jump(Op::JumpLtIK, self.len, 0, most);
        let skip = self.jump(Op::Jump, 0, 0, 0);
        self.land(on);
        skip
    }

    /// Puts a place into `self.place`. The jump that it gives back skips what comes next when `r` is too short for it.
    fn inside(&mut self, len: Op, r: u8) -> Option<Way> {
        let b = self.src(INT);
        self.emit(Op::RemIK, self.place, b, 0, 4);
        if self.rng.percent(2) {
            return None;
        }
        self.emit(len, self.len, r, 0, 0);
        Some(self.jump(Op::JumpLeI, self.len, self.place, 0))
    }

    fn list(&mut self) {
        let (t, item) = self.a_list();
        let (list, own) = (self.src(t), self.own(t));
        let (from, to) = (self.src(item), self.dst(item));
        match self.rng.below(14) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenL, a, list, 0, 0);
            }
            1 => {
                let c = self.src(INT);
                let miss = self.jump(Op::TryL, to, list, c);
                self.block();
                self.land(miss);
            }
            2..=3 => {
                let skip = self.short(Op::LenL, own, 5);
                self.emit(Op::Push, own, from, 0, 0);
                self.land(skip);
            }
            4..=5 => {
                let skip = self.inside(Op::LenL, list);
                self.emit(Op::GetL, to, list, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            6 => {
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::SetL, own, self.place, from, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            7 => {
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::RemoveL, own, self.place, 0, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
            8..=9 => {
                let short = self.short(Op::LenL, own, 100);
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::Insert, own, self.place, from, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
                self.land(short);
            }
            10..=11 => {
                let ok = |me: &Self, b| {
                    b != own && ![State::Unset, State::Lent(own)].contains(&me.state(b))
                };
                let all = self.all(t, ok);
                if !all.is_empty() {
                    let b = self.rng.pick(&all);
                    let skip = self.short(Op::LenL, own, 5);
                    self.emit(Op::Append, own, b, 0, 0);
                    self.land(skip);
                }
            }
            _ => self.column(),
        }
    }

    /// Reads a field of the records in a list.
    fn column(&mut self) {
        let m = self.m;
        let t = self.a_type(|t| match t {
            Type::List(item) => matches!(m.types[usize::from(item)], Type::Record(_)),
            _ => false,
        });
        let Type::List(item) = self.m.types[usize::from(t)] else {
            unreachable!()
        };
        let Type::Record(record) = self.m.types[usize::from(item)] else {
            unreachable!()
        };
        let fields = &self.m.records[usize::from(record)].fields;
        if fields.is_empty() {
            return;
        }
        let k = self.rng.below(fields.len());
        let (a, list) = (self.dst(fields[k]), self.src(t));
        if [INT, NUM].contains(&fields[k]) && self.rng.percent(60) {
            self.emit(Op::SumF, a, list, 0, k as i32);
        } else {
            let skip = self.inside(Op::LenL, list);
            self.emit(Op::GetLF, a, list, self.place, k as i32);
            skip.into_iter().for_each(|skip| self.land(skip));
        }
    }

    fn map(&mut self) {
        let (t, key, value) = self.a_map();
        let (map, own, at) = (self.src(t), self.own(t), self.src(key));
        match self.rng.below(7) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenM, a, map, 0, 0);
            }
            1..=2 => {
                let to = self.dst(value);
                let miss = self.jump(Op::TryM, to, map, at);
                self.block();
                self.land(miss);
            }
            3..=4 => {
                let from = self.src(value);
                let skip = self.short(Op::LenM, own, 5);
                self.emit(Op::SetM, own, at, from, 0);
                self.land(skip);
            }
            5 => {
                self.emit(Op::RemoveM, own, at, 0, 0);
            }
            _ => {
                let to = self.dst(key);
                let skip = self.inside(Op::LenM, map);
                self.emit(Op::KeyM, to, map, self.place, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
        }
    }

    fn record(&mut self) {
        let (t, fields) = self.a_record();
        if fields.is_empty() {
            return;
        }
        let k = self.rng.below(fields.len());
        if self.rng.percent(50) {
            let (a, b) = (self.dst(fields[k]), self.src(t));
            self.emit(Op::GetF, a, b, 0, k as i32);
        } else {
            let b = self.src(fields[k]);
            let a = self.own(t);
            // A zero record can't be written, so most of the time there is a new one first.
            if self.rng.percent(85) {
                self.fill(a, 0);
            }
            // Making the new one may have taken it.
            let b = if self.state(b) == State::Unset {
                self.src(fields[k])
            } else {
                b
            };
            self.emit(Op::SetF, a, b, 0, k as i32);
        }
    }

    fn opt(&mut self) {
        let (t, inner) = self.an_opt();
        if self.rng.percent(30) {
            let r = self.dst(t);
            self.fill(r, 0);
        } else {
            let (a, b) = (self.dst(inner), self.src(t));
            let nil = self.jump(Op::JumpNil, a, b, 0);
            self.block();
            self.land(nil);
        }
    }

    fn call(&mut self) {
        // Calls go to later functions, so they end. Sometimes one goes anywhere, which can be `Bug::Depth`.
        let first = if self.rng.percent(1) { 0 } else { self.me + 1 };
        if first == self.sigs.len() || (self.loops > 1 && self.rng.percent(80)) {
            return;
        }
        let k = first + self.rng.below(self.sigs.len() - first);
        let sigs = self.sigs;
        let sig = &sigs[k];
        let known = self.frames.iter().find(|(func, _)| *func == k);
        let a = known.map_or(CALLS + self.calls.len() as u8, |(_, a)| *a);
        if known.is_none() {
            self.frames.push((k, a));
            // Without results, there is still one register before the inputs.
            let before = if sig.results.is_empty() {
                &[INT][..]
            } else {
                &sig.results
            };
            self.calls.extend(before.iter().chain(&sig.inputs));
        }
        let inputs = a + sig.before_inputs() as u8;
        for ((r, &t), &lent) in (inputs..).zip(&sig.inputs).zip(&sig.lent) {
            if self.rng.percent(20) {
                self.fill(r, 1);
            } else {
                self.pass(r, t, lent);
            }
        }
        self.complete(inputs, sig.inputs.len(), |me, r| match me.state(r) {
            State::Unset => false,
            State::Owned => true,
            State::Lent(s) => sig.lent[usize::from(r - inputs)] && s < a,
            State::LentInput => sig.lent[usize::from(r - inputs)],
        });
        self.emit(Op::Call, a, 0, 0, k as i32);
        // The other results stay where they are, until the next call.
        for (r, &t) in (a..).zip(&sig.results) {
            if self.rng.percent(60) {
                let to = self.dst(t);
                if to != r && self.state(r) == State::Owned {
                    let op = self.rng.pick(&[Op::Take, Op::Move]);
                    self.emit(op, to, r, 0, 0);
                }
            }
        }
    }

    fn choice(&mut self) {
        let (flag, x, y) = (self.src(BOOL), self.src(INT), self.src(INT));
        let c = self.rng.below(256) as u8;
        let other = match self.rng.below(5) {
            0 => self.jump(Op::JumpIf, flag, 0, 0),
            1 => self.jump(Op::JumpNot, flag, 0, 0),
            2 => self.jump(Op::JumpLtI, x, y, 0),
            3 => self.jump(Op::JumpLeI, x, y, 0),
            _ => self.jump(Op::JumpLtIK, x, 0, c),
        };
        self.block();
        if self.rng.percent(50) {
            let end = self.jump(Op::Jump, 0, 0, 0);
            self.land(other);
            self.block();
            self.land(end);
        } else {
            self.land(other);
        }
    }

    fn repeat(&mut self) {
        // Two registers for each, so many loops would use them up.
        if self.loops > 1 || self.regs.len() > 130 {
            return;
        }
        self.loops += 1;
        let (i, end) = (self.reg(INT, true), self.reg(INT, true));
        self.emit(Op::Int, i, 0, 0, 0);
        match self.rng.below(6) {
            // Runs the block at least once.
            0..=1 => {
                // Some never end in time.
                let times = if self.rng.percent(1) {
                    1_000_000
                } else {
                    1 + self.rng.below(5) as i32
                };
                self.emit(Op::Int, end, 0, 0, times);
                let states = self.top();
                let top = self.code.len();
                self.block();
                self.again(&states);
                self.emit(Op::Loop, i, end, 0, top as i32);
            }
            // Over a list, which the block may change. It stays short, so this ends.
            2 => {
                let (t, item) = self.a_list();
                self.top();
                let (list, a) = (self.src(t), self.dst(item));
                let states = self.top();
                let top = self.code.len();
                let out = self.jump(Op::TryL, a, list, i);
                self.block();
                self.again(&states);
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
            3..=4 => {
                let (t, item) = self.a_list();
                self.top();
                let list = self.src(t);
                let a = if item == INT && self.rng.percent(3) {
                    i
                } else {
                    self.dst(item)
                };
                self.emit(Op::Int, i, 0, 0, -1);
                let states = self.top();
                let start = self.jump(Op::Jump, 0, 0, 0);
                let top = self.code.len();
                self.over = false;
                self.set(a, State::Owned);
                self.block();
                self.again(&states);
                self.land(start);
                self.states = states;
                // When it goes on, a stays as it is.
                self.emit(Op::Each, a, list, i, top as i32);
            }
            _ => {
                let (t, key, _) = self.a_map();
                self.top();
                let (map, a) = (self.src(t), self.dst(key));
                let states = self.top();
                let top = self.code.len();
                self.emit(Op::LenM, end, map, 0, 0);
                let out = self.jump(Op::JumpLeI, end, i, 0);
                self.emit(Op::KeyM, a, map, i, 0);
                self.block();
                self.again(&states);
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
        }
        self.loops -= 1;
    }
}
