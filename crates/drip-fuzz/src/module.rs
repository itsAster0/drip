use drip_code::{Func, Ins, Module, Op, Type};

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
        .map(|_| Sig {
            inputs: (0..rng.below(5)).map(|_| rng.below(any) as u16).collect(),
            result: (!rng.percent(15)).then(|| rng.below(any) as u16),
        })
        .collect();
    // A list, map or record shows more of what happened than a number does.
    let shown = if rng.percent(80) { 4 } else { 0 };
    sigs[0] = Sig {
        inputs: vec![],
        result: (!rng.percent(3)).then(|| (shown + rng.below(any - shown)) as u16),
    };
    for me in 0..sigs.len() {
        let func = Body::new(&mut rng, &m, &sigs, me).build();
        m.funcs.push(func);
    }
    m
}

struct Sig {
    inputs: Vec<u16>,
    result: Option<u16>,
}

/// At least one of each kind of type, and no entry twice.
fn tables(rng: &mut Rng, m: &mut Module) {
    let records = 1 + rng.below(3);
    m.types = vec![Type::Int, Type::Num, Type::Bool, Type::Text];
    m.types.extend((0..records).map(|r| Type::Record(r as u16)));
    // How many lists and maps are inside each other, which decides how long a value can get.
    let mut depth = vec![0; m.types.len()];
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
            m.types.push([Type::List(INT), Type::Map(TEXT, INT)][at]);
            depth.push(1);
        }
    }
    // Fields can be of any type, so records can hold themselves.
    let any = m.types.len();
    m.records = (0..records)
        .map(|_| {
            let len = if rng.percent(4) { 0 } else { 1 + rng.below(4) };
            (0..len).map(|_| rng.below(any) as u16).collect()
        })
        .collect();
}

/// Writes one function.
struct Body<'a> {
    rng: &'a mut Rng,
    m: &'a Module,
    sigs: &'a [Sig],
    me: usize,
    regs: Vec<u16>,
    /// Only the generator itself writes these: counters and what the guards use.
    kept: Vec<bool>,
    code: Vec<Ins>,
    /// The first of the registers in a row for each list of types that `Call` and `New` needed.
    rows: Vec<(Vec<u16>, u8)>,
    place: u8,
    len: u8,
    flag: u8,
    bound: u8,
    /// How many blocks and loops are around this place.
    blocks: u32,
    loops: u32,
    left: usize,
}

impl<'a> Body<'a> {
    fn new(rng: &'a mut Rng, m: &'a Module, sigs: &'a [Sig], me: usize) -> Self {
        let regs = sigs[me].inputs.clone();
        let left = 6 + rng.below(25);
        let mut body = Body {
            rng,
            m,
            sigs,
            me,
            kept: vec![false; regs.len()],
            regs,
            code: vec![],
            rows: vec![],
            place: 0,
            len: 0,
            flag: 0,
            bound: 0,
            blocks: 0,
            loops: 0,
            left,
        };
        body.place = body.reg(INT, true);
        body.len = body.reg(INT, true);
        body.flag = body.reg(BOOL, true);
        body.bound = body.reg(NUM, true);
        body
    }

    fn build(mut self) -> Func {
        // At least one register of each type that isn't an input, so there is always one to pick.
        let first = self.regs.len() as u8;
        for t in 0..self.m.types.len() as u16 {
            for _ in 0..1 + self.rng.below(2) {
                self.reg(t, false);
            }
        }
        for r in first..self.regs.len() as u8 {
            // The rest stay zero, which is a value too.
            if self.rng.percent(85) {
                self.fill(r, 0);
            }
        }
        while self.left > 0 {
            self.statement();
        }
        if self.rng.percent(5) {
            // The end is a `Back` to the return.
            let over = self.emit(Op::Jump, 0, 0, 0, 0);
            let ret = self.code.len();
            self.ret();
            self.land(over);
            self.emit(Op::Back, 0, 0, 0, ret as i32);
        } else {
            self.ret();
        }
        let sig = &self.sigs[self.me];
        Func {
            inputs: sig.inputs.len() as u8,
            result: sig.result,
            regs: self.regs,
            code: self.code,
        }
    }

    // Registers. There are at most 4 inputs, 4 kept, 32 of each type, 32 in rows and 60 for loops.

    fn reg(&mut self, t: u16, kept: bool) -> u8 {
        self.regs.push(t);
        self.kept.push(kept);
        u8::try_from(self.regs.len() - 1).expect("a generated function has few registers")
    }

    fn some(&mut self, t: u16, ok: impl Fn(&Self, usize) -> bool) -> u8 {
        let all: Vec<u8> = (0..self.regs.len())
            .filter(|&r| self.regs[r] == t && ok(self, r))
            .map(|r| r as u8)
            .collect();
        self.rng.pick(&all)
    }

    /// One to read.
    fn src(&mut self, t: u16) -> u8 {
        self.some(t, |_, _| true)
    }

    /// One to write.
    fn dst(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| !me.kept[r])
    }

    /// One whose list or map can be changed.
    fn own(&mut self, t: u16) -> u8 {
        self.some(t, |me, r| !me.kept[r] && r >= me.sigs[me.me].inputs.len())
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
            Type::Record(r) => (t, &self.m.records[usize::from(r)]),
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

    fn emit(&mut self, op: Op, a: u8, b: u8, c: u8, k: i32) -> usize {
        self.code.push(Ins { op, a, b, c, k });
        self.code.len() - 1
    }

    /// The jump at `from` goes to the next instruction. There is always one, because a function ends with more code.
    fn land(&mut self, from: usize) {
        self.code[from].k = self.code.len() as i32;
    }

    fn small(&mut self, most: usize) -> i32 {
        self.rng.below(2 * most + 1) as i32 - most as i32
    }

    /// Makes a new value in `r`, which isn't an input.
    fn fill(&mut self, r: u8, depth: u32) {
        let t = self.regs[usize::from(r)];
        match self.m.types[usize::from(t)] {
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
                let b = self.row(&self.m.records[usize::from(at)], depth);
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

    /// Registers in a row with values of these types.
    fn row(&mut self, types: &[u16], depth: u32) -> u8 {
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
            // A list from a `Move` is shared, and a new one isn't. A record in a record in a record would never end.
            if depth < 2 && self.rng.percent(50) {
                self.fill(r, depth + 1);
            } else {
                let b = self.src(t);
                self.emit(Op::Move, r, b, 0, 0);
            }
        }
        first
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
        match self.rng.below(40) {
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
                let r = self.own(t);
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
            _ => self.int(),
        }
    }

    fn ret(&mut self) {
        match self.sigs[self.me].result {
            Some(t) => {
                let a = self.own(t);
                self.emit(Op::Ret, a, 0, 0, 0);
            }
            None => {
                self.emit(Op::RetNone, 0, 0, 0, 0);
            }
        }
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
        let (a, b, c) = (self.dst(NUM), self.src(NUM), self.src(NUM));
        let whole = self.src(INT);
        if self.rng.percent(20) {
            return self.floor(b);
        }
        match self.rng.below(7) {
            0 => self.emit(Op::AddN, a, b, c, 0),
            1 => self.emit(Op::SubN, a, b, c, 0),
            2 => self.emit(Op::MulN, a, b, c, 0),
            3 => self.emit(Op::DivN, a, b, c, 0),
            4 => self.emit(Op::MulAddN, a, b, c, 0),
            5 => self.emit(Op::ScaleN, a, whole, c, 0),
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
                skips.push(self.emit(Op::JumpNot, self.flag, 0, 0, 0));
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
        match self.rng.below(4) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenT, a, b, 0, 0);
            }
            1 => {
                let (a, b) = (self.dst(TEXT), self.src(INT));
                self.emit(Op::IntT, a, b, 0, 0);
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
    fn short(&mut self, len: Op, r: u8, most: u8) -> usize {
        self.emit(len, self.len, r, 0, 0);
        let on = self.emit(Op::JumpLtIK, self.len, 0, most, 0);
        let skip = self.emit(Op::Jump, 0, 0, 0, 0);
        self.land(on);
        skip
    }

    /// Puts a place into `self.place`. The jump that it gives back skips what comes next when `r` is too short for it.
    fn inside(&mut self, len: Op, r: u8) -> Option<usize> {
        let b = self.src(INT);
        self.emit(Op::RemIK, self.place, b, 0, 4);
        if self.rng.percent(2) {
            return None;
        }
        self.emit(len, self.len, r, 0, 0);
        Some(self.emit(Op::JumpLeI, self.len, self.place, 0, 0))
    }

    fn list(&mut self) {
        let (t, item) = self.a_list();
        let (list, own) = (self.src(t), self.own(t));
        let (from, to) = (self.src(item), self.dst(item));
        match self.rng.below(8) {
            0 => {
                let a = self.dst(INT);
                self.emit(Op::LenL, a, list, 0, 0);
            }
            1 => {
                let c = self.src(INT);
                let miss = self.emit(Op::TryL, to, list, c, 0);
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
            _ => {
                let skip = self.inside(Op::LenL, own);
                self.emit(Op::RemoveL, own, self.place, 0, 0);
                skip.into_iter().for_each(|skip| self.land(skip));
            }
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
                let miss = self.emit(Op::TryM, to, map, at, 0);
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
            let a = self.own(t);
            // A zero record can't be written, so most of the time there is a new one first.
            if self.rng.percent(85) {
                self.fill(a, 0);
            }
            let b = self.src(fields[k]);
            self.emit(Op::SetF, a, b, 0, k as i32);
        }
    }

    fn opt(&mut self) {
        let (t, inner) = self.an_opt();
        if self.rng.percent(30) {
            let r = self.own(t);
            self.fill(r, 0);
        } else {
            let (a, b) = (self.dst(inner), self.src(t));
            let nil = self.emit(Op::JumpNil, a, b, 0, 0);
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
        let sig = &self.sigs[k];
        let b = self.row(&sig.inputs, 0);
        let a = sig.result.map_or(0, |t| self.dst(t));
        self.emit(Op::Call, a, b, 0, k as i32);
    }

    fn choice(&mut self) {
        let (flag, x, y) = (self.src(BOOL), self.src(INT), self.src(INT));
        let c = self.rng.below(256) as u8;
        let other = match self.rng.below(5) {
            0 => self.emit(Op::JumpIf, flag, 0, 0, 0),
            1 => self.emit(Op::JumpNot, flag, 0, 0, 0),
            2 => self.emit(Op::JumpLtI, x, y, 0, 0),
            3 => self.emit(Op::JumpLeI, x, y, 0, 0),
            _ => self.emit(Op::JumpLtIK, x, 0, c, 0),
        };
        self.block();
        if self.rng.percent(50) {
            let end = self.emit(Op::Jump, 0, 0, 0, 0);
            self.land(other);
            self.block();
            self.land(end);
        } else {
            self.land(other);
        }
    }

    fn repeat(&mut self) {
        // Two registers for each, so many loops would use them up.
        if self.loops > 1 || self.regs.len() > 200 {
            return;
        }
        self.loops += 1;
        let (i, end) = (self.reg(INT, true), self.reg(INT, true));
        self.emit(Op::Int, i, 0, 0, 0);
        match self.rng.below(4) {
            // Runs the block at least once.
            0..=1 => {
                // Some never end in time.
                let times = if self.rng.percent(1) {
                    1_000_000
                } else {
                    1 + self.rng.below(5) as i32
                };
                self.emit(Op::Int, end, 0, 0, times);
                let top = self.code.len();
                self.block();
                self.emit(Op::Loop, i, end, 0, top as i32);
            }
            // Over a list, which the block may change. It stays short, so this ends.
            2 => {
                let (t, item) = self.a_list();
                let (list, a) = (self.src(t), self.dst(item));
                let top = self.code.len();
                let out = self.emit(Op::TryL, a, list, i, 0);
                self.block();
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
            _ => {
                let (t, key, _) = self.a_map();
                let (map, a) = (self.src(t), self.dst(key));
                let top = self.code.len();
                self.emit(Op::LenM, end, map, 0, 0);
                let out = self.emit(Op::JumpLeI, end, i, 0, 0);
                self.emit(Op::KeyM, a, map, i, 0);
                self.block();
                self.emit(Op::AddIK, i, i, 0, 1);
                self.emit(Op::Back, 0, 0, 0, top as i32);
                self.land(out);
            }
        }
        self.loops -= 1;
    }
}
