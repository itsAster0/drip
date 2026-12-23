use crate::states::{Flow, State, give_away};
use crate::{Func, Ins, Module, Op, Type};

/// A module that `check` accepted. Only `check` makes one, so the interpreter can rely on it. Nobody can change it:
///
/// ```compile_fail,E0596
/// let mut checked = drip_code::check(drip_code::Module::default()).unwrap();
/// checked.funcs.clear();
/// ```
#[derive(Clone, Debug)]
pub struct Checked(Module);

impl std::ops::Deref for Checked {
    type Target = Module;
    fn deref(&self) -> &Module {
        &self.0
    }
}

/// Both of these go through the whole function again, so whoever asks keeps the answer.
impl Checked {
    /// The state of each register before the instruction `at` of function `func`. `Unset` for all when no way leads there.
    pub fn states(&self, func: usize, at: usize) -> Vec<State> {
        let flow = Flow::new(&self.0, &self.0.funcs[func]);
        flow.expect("the function was accepted").before(at)
    }

    /// The states while function `func` waits for its `Call` at `at`. Only of the registers before `a`: the rest belong to
    /// the called function, and what was lent from them is `Unset`.
    pub fn waiting(&self, func: usize, at: usize) -> Vec<State> {
        let ins = self.0.funcs[func].code[at];
        assert_eq!(ins.op, Op::Call, "only a call waits");
        let mut regs = self.states(func, at);
        give_away(&mut regs, ins.a);
        regs.truncate(ins.a.into());
        regs
    }
}

/// Where a module breaks a rule, and which one. `at` is the instruction in `func`. For a mistake in the tables, `func`
/// is 0 and `at` is the place in the table. For one in the bytes, `func` is 0 and `at` is the byte.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    pub func: usize,
    pub at: usize,
    pub why: &'static str,
}

pub(crate) type Rule<T = ()> = Result<T, &'static str>;

/// Accepts a module when it keeps every rule in the documentation of this crate.
///
/// Two types are the same when their entries in the table are equal. So two equal entries are one type, but a list of
/// the first and a list of the second are not.
pub fn check(module: Module) -> Result<Checked, Refused> {
    let refused = |func, at| move |why| Refused { func, at, why };
    for at in 0..module.types.len() {
        type_entry(&module, at).map_err(refused(0, at))?;
    }
    for (at, fields) in module.records.iter().enumerate() {
        record(&module, fields).map_err(refused(0, at))?;
    }
    // All of these come before any code, because a call relies on the inputs and results of another function.
    for (func, f) in module.funcs.iter().enumerate() {
        shape(&module, f).map_err(refused(func, 0))?;
    }
    for (func, f) in module.funcs.iter().enumerate() {
        for (at, ins) in f.code.iter().enumerate() {
            let place = Place { m: &module, f, at };
            place.ins(*ins).map_err(refused(func, at))?;
        }
        Flow::new(&module, f).map_err(|(at, why)| refused(func, at)(why))?;
    }
    Ok(Checked(module))
}

pub(crate) fn need(ok: bool, why: &'static str) -> Rule {
    if ok { Ok(()) } else { Err(why) }
}

fn type_entry(m: &Module, at: usize) -> Rule {
    let before = |t: u16| {
        let known = m.types[..at].get(usize::from(t)).copied();
        known.ok_or("a type names one that isn't before it")
    };
    match m.types[at] {
        Type::Int | Type::Num | Type::Bool | Type::Text => Ok(()),
        Type::List(item) => before(item).map(drop),
        Type::Map(key, value) => {
            before(value)?;
            let ok = matches!(before(key)?, Type::Int | Type::Bool | Type::Text);
            need(ok, "a map's key isn't Int, Bool or Text")
        }
        Type::Record(r) => need(
            usize::from(r) < m.records.len(),
            "a type names an unknown record",
        ),
        Type::Opt(t) => {
            let ok = matches!(
                before(t)?,
                Type::Text | Type::List(_) | Type::Map(..) | Type::Record(_)
            );
            need(ok, "an Opt isn't of Text, List, Map or Record")
        }
    }
}

fn record(m: &Module, fields: &[u16]) -> Rule {
    need(fields.len() <= 256, "a record has more than 256 fields")?;
    let known = fields.iter().all(|&t| usize::from(t) < m.types.len());
    need(known, "a field has an unknown type")
}

fn shape(m: &Module, f: &Func) -> Rule {
    let known = |t: &u16| usize::from(*t) < m.types.len();
    need(f.regs.len() <= 256, "more than 256 registers")?;
    need(f.regs.iter().all(known), "a register has an unknown type")?;
    need(f.results.len() <= 8, "more than 8 results")?;
    need(f.results.iter().all(known), "a result has an unknown type")?;
    need(
        usize::from(f.inputs) <= f.regs.len(),
        "more inputs than registers",
    )?;
    need(
        f.lent.len() == usize::from(f.inputs),
        "lent isn't as long as the inputs",
    )?;
    let lendable = |(lent, t): (&bool, &u16)| !lent || m.can_lend(m.types[usize::from(*t)]);
    need(f.lent.iter().zip(&f.regs).all(lendable), CANT_LEND)?;
    let last = f.code.last().map(|ins| ins.op);
    let ends = matches!(last, Some(Op::Ret | Op::Stop | Op::Back | Op::Jump));
    need(ends, "the code can run past its end")
}

const CANT_LEND: &str = "something else than a list, a map or an Opt of one is lent";

/// `k` as a place in a table of `len` things.
fn index(k: i32, len: usize) -> Rule<usize> {
    let k = usize::try_from(k).ok().filter(|&k| k < len);
    k.ok_or("k is outside its table")
}

const WRONG: &str = "a register has the wrong type";

struct Place<'a> {
    m: &'a Module,
    f: &'a Func,
    at: usize,
}

impl Place<'_> {
    /// `r` is wider than a register number, so that `b + 1` can't start again at 0.
    fn ty(&self, r: usize) -> Rule<Type> {
        let t = self.f.regs.get(r).ok_or("there is no such register")?;
        Ok(self.m.types[usize::from(*t)])
    }

    fn is(&self, r: u8, want: Type) -> Rule {
        need(self.ty(r.into())? == want, WRONG)
    }

    fn all(&self, regs: &[u8], want: Type) -> Rule {
        regs.iter().try_for_each(|&r| self.is(r, want))
    }

    /// `r` has the type with this number.
    fn holds(&self, r: u8, t: u16) -> Rule {
        self.is(r, self.m.types[usize::from(t)])
    }

    /// `first`, `first + 1`, .. have these types.
    fn row(&self, first: usize, types: &[u16]) -> Rule {
        types.iter().enumerate().try_for_each(|(i, &t)| {
            let same = self.ty(first + i)? == self.m.types[usize::from(t)];
            need(same, WRONG)
        })
    }

    fn list(&self, r: u8) -> Rule<u16> {
        match self.ty(r.into())? {
            Type::List(item) => Ok(item),
            _ => Err("a register isn't a list"),
        }
    }

    fn map(&self, r: u8) -> Rule<(u16, u16)> {
        match self.ty(r.into())? {
            Type::Map(key, value) => Ok((key, value)),
            _ => Err("a register isn't a map"),
        }
    }

    fn opt(&self, r: u8) -> Rule<u16> {
        match self.ty(r.into())? {
            Type::Opt(t) => Ok(t),
            _ => Err("a register isn't an Opt"),
        }
    }

    fn fields(&self, r: u8) -> Rule<&[u16]> {
        match self.ty(r.into())? {
            Type::Record(at) => Ok(&self.m.records[usize::from(at)]),
            _ => Err("a register isn't a record"),
        }
    }

    /// The type of field `k` of the records in the list `r`.
    fn item_field(&self, r: u8, k: i32) -> Rule<u16> {
        match self.m.types[usize::from(self.list(r)?)] {
            Type::Record(at) => {
                let fields = &self.m.records[usize::from(at)];
                Ok(fields[index(k, fields.len())?])
            }
            _ => Err("a list isn't of records"),
        }
    }

    fn holds_texts(&self, r: u8) -> Rule {
        let item = self.m.types[usize::from(self.list(r)?)];
        need(item == Type::Text, "a list isn't of texts")
    }

    fn forward(&self, k: i32) -> Rule {
        let ok = index(k, self.f.code.len()).is_ok_and(|k| k > self.at);
        need(ok, "a jump doesn't go forward to an instruction")
    }

    fn back(&self, k: i32) -> Rule {
        let ok = usize::try_from(k).is_ok_and(|k| k <= self.at);
        need(ok, "a loop doesn't go back to an instruction")
    }

    fn ins(&self, Ins { op, a, b, c, k }: Ins) -> Rule {
        use Type::{Bool, Int, Num, Text};
        let m = self.m;
        match op {
            Op::Int => self.is(a, Int),
            Op::IntK => {
                index(k, m.ints.len())?;
                self.is(a, Int)
            }
            Op::Num => {
                index(k, m.nums.len())?;
                self.is(a, Num)
            }
            Op::Bool => {
                need(k == 0 || k == 1, "a Bool isn't 0 or 1")?;
                self.is(a, Bool)
            }
            Op::Text => {
                index(k, m.texts.len())?;
                self.is(a, Text)
            }
            Op::Move | Op::Take => self.is(a, self.ty(b.into())?),
            Op::Lend => {
                let t = self.ty(b.into())?;
                need(m.can_lend(t), CANT_LEND)?;
                self.is(a, t)
            }

            Op::AddI | Op::SubI | Op::MulI | Op::DivI | Op::RemI => self.all(&[a, b, c], Int),
            Op::AddIK | Op::MulIK => self.all(&[a, b], Int),
            Op::RemIK => {
                need(k > 0, "k of RemIK isn't above 0")?;
                self.all(&[a, b], Int)
            }

            Op::AddN | Op::SubN | Op::MulN | Op::DivN | Op::RemN | Op::MulAddN => {
                self.all(&[a, b, c], Num)
            }
            Op::ToNum => {
                self.is(a, Num)?;
                self.is(b, Int)
            }
            Op::Floor => {
                self.is(a, Int)?;
                self.is(b, Num)
            }
            Op::ScaleN => {
                self.all(&[a, c], Num)?;
                self.is(b, Int)
            }

            Op::EqI => {
                let t = self.ty(b.into())?;
                need(matches!(t, Int | Bool), "EqI isn't of Int or Bool")?;
                self.is(c, t)?;
                self.is(a, Bool)
            }
            Op::LtI | Op::LeI => {
                self.is(a, Bool)?;
                self.all(&[b, c], Int)
            }
            Op::EqN | Op::LtN | Op::LeN => {
                self.is(a, Bool)?;
                self.all(&[b, c], Num)
            }
            Op::EqT | Op::LtT => {
                self.is(a, Bool)?;
                self.all(&[b, c], Text)
            }
            Op::EqR => {
                self.fields(b)?;
                self.is(c, self.ty(b.into())?)?;
                self.is(a, Bool)
            }
            Op::Not => self.all(&[a, b], Bool),

            Op::Jump => self.forward(k),
            Op::Back => self.back(k),
            Op::JumpIf | Op::JumpNot => {
                self.forward(k)?;
                self.is(a, Bool)
            }
            Op::JumpLtI | Op::JumpLeI => {
                self.forward(k)?;
                self.all(&[a, b], Int)
            }
            Op::JumpLtIK => {
                self.forward(k)?;
                self.is(a, Int)
            }
            Op::Loop => {
                self.back(k)?;
                self.all(&[a, b], Int)
            }

            Op::Some => self.holds(b, self.opt(a)?),
            Op::Nil => self.opt(a).map(drop),
            Op::JumpNil => {
                self.forward(k)?;
                self.holds(a, self.opt(b)?)
            }

            Op::Call => {
                let f = &m.funcs[index(k, m.funcs.len())?];
                let a = usize::from(a);
                self.ty(a)?;
                self.row(a, &f.results)?;
                self.row(a + f.before_inputs(), &f.regs[..usize::from(f.inputs)])
            }
            Op::Ret => self.row(a.into(), &self.f.results),
            Op::Stop => Ok(()),

            Op::New => self.row(b.into(), self.fields(a)?),
            Op::NoRow => self.fields(a).map(drop),
            Op::GetF => {
                let fields = self.fields(b)?;
                self.holds(a, fields[index(k, fields.len())?])
            }
            Op::SetF => {
                let fields = self.fields(a)?;
                self.holds(b, fields[index(k, fields.len())?])
            }

            Op::NewL => self.list(a).map(drop),
            Op::LenL => {
                self.list(b)?;
                self.is(a, Int)
            }
            Op::GetL => {
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::TryL => {
                self.forward(k)?;
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::GetLF => {
                self.holds(a, self.item_field(b, k)?)?;
                self.is(c, Int)
            }
            Op::Each => {
                self.back(k)?;
                self.holds(a, self.list(b)?)?;
                self.is(c, Int)
            }
            Op::SumF => {
                self.holds(a, self.item_field(b, k)?)?;
                let number = matches!(self.ty(a.into())?, Int | Num);
                need(number, "SumF isn't of Int or Num")
            }
            Op::SetL | Op::Insert => {
                self.holds(c, self.list(a)?)?;
                self.is(b, Int)
            }
            Op::Push => self.holds(b, self.list(a)?),
            Op::RemoveL => {
                self.list(a)?;
                self.is(b, Int)
            }

            Op::Append => {
                self.list(a)?;
                self.is(b, self.ty(a.into())?)
            }

            Op::NewM => self.map(a).map(drop),
            Op::LenM => {
                self.map(b)?;
                self.is(a, Int)
            }
            Op::TryM => {
                self.forward(k)?;
                let (key, value) = self.map(b)?;
                self.holds(a, value)?;
                self.holds(c, key)
            }
            Op::SetM => {
                let (key, value) = self.map(a)?;
                self.holds(b, key)?;
                self.holds(c, value)
            }
            Op::RemoveM => self.holds(b, self.map(a)?.0),
            Op::KeyM => {
                self.holds(a, self.map(b)?.0)?;
                self.is(c, Int)
            }

            Op::Join => self.all(&[a, b, c], Text),
            Op::JoinL => {
                self.holds_texts(b)?;
                self.all(&[a, c], Text)
            }
            Op::LenT => {
                self.is(a, Int)?;
                self.is(b, Text)
            }
            Op::IntT => {
                self.is(a, Text)?;
                self.is(b, Int)
            }
            Op::NumT => {
                self.is(a, Text)?;
                self.is(b, Num)
            }
            Op::FindT => {
                self.is(a, Int)?;
                self.all(&[b, c], Text)
            }
            Op::CutT => {
                self.all(&[a, b], Text)?;
                self.is(c, Int)?;
                need(self.ty(usize::from(c) + 1)? == Int, WRONG)
            }
            Op::SplitT => {
                self.holds_texts(a)?;
                self.all(&[b, c], Text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OPS;

    fn ins(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
        Ins { op, a, b, c, k }
    }

    // The registers of function 0 below.
    const LIST_IN: u8 = 0;
    const MAP_IN: u8 = 1;
    const INT: u8 = 2;
    const TEXT: u8 = 3;
    const NUM: u8 = 4;
    const BOOL: u8 = 5;
    const LIST: u8 = 6;
    const MAP: u8 = 7;
    const REC: u8 = 8;
    const REC2: u8 = 9;
    const OPT: u8 = 10;
    const INT2: u8 = 11;
    const RECS: u8 = 12;
    const OPT_LIST: u8 = 13;
    /// The result of a call of function 1. Its inputs, an Int and a Text, are the next two.
    const CALL: u8 = 14;
    const LIST2: u8 = 17;
    const FROM: u8 = 18;
    /// The last one, an Int like `FROM`.
    const TO: u8 = 19;

    const JUMP: &str = "a jump doesn't go forward to an instruction";
    const LOOP: &str = "a loop doesn't go back to an instruction";
    const TABLE: &str = "k is outside its table";
    /// Sets every register that isn't an input.
    fn setup() -> Vec<Ins> {
        vec![
            ins(Op::Int, INT, 0, 0, 0),
            ins(Op::Text, TEXT, 0, 0, 0),
            ins(Op::Num, NUM, 0, 0, 0),
            ins(Op::Bool, BOOL, 0, 0, 0),
            ins(Op::NewL, LIST, 0, 0, 0),
            ins(Op::NewM, MAP, 0, 0, 0),
            ins(Op::NoRow, REC, 0, 0, 0),
            ins(Op::NoRow, REC2, 0, 0, 0),
            ins(Op::Nil, OPT, 0, 0, 0),
            ins(Op::Int, INT2, 0, 0, 0),
            ins(Op::NewL, RECS, 0, 0, 0),
            ins(Op::Nil, OPT_LIST, 0, 0, 0),
            ins(Op::Num, CALL, 0, 0, 0),
            ins(Op::Int, CALL + 1, 0, 0, 0),
            ins(Op::Text, CALL + 2, 0, 0, 0),
            ins(Op::NewL, LIST2, 0, 0, 0),
            ins(Op::Int, FROM, 0, 0, 0),
            ins(Op::Int, TO, 0, 0, 0),
        ]
    }

    /// The place of the instruction in `with`, and the one after it, which is the last.
    const AT: usize = 18;
    const HERE: i32 = AT as i32;
    const NEXT: i32 = HERE + 1;

    /// The instruction comes after `setup` in function 0.
    fn with(one: Ins) -> Module {
        let mut code = setup();
        code.extend([one, ins(Op::Stop, 0, 0, 0, 0)]);
        Module {
            types: vec![
                Type::Int,
                Type::Num,
                Type::Bool,
                Type::Text,
                Type::List(3),
                Type::Map(3, 1),
                Type::Record(0),
                Type::Record(1),
                Type::Opt(3),
                Type::List(6),
                Type::Opt(4),
            ],
            records: vec![vec![0, 3], vec![3, 0]],
            ints: vec![1 << 40],
            nums: vec![0.5],
            texts: vec!["a".into()],
            funcs: vec![
                Func {
                    inputs: 2,
                    lent: vec![true, true],
                    results: vec![3],
                    regs: vec![4, 5, 0, 3, 1, 2, 4, 5, 6, 7, 8, 0, 9, 10, 1, 0, 3, 4, 0, 0],
                    code,
                },
                Func {
                    inputs: 2,
                    lent: vec![false, false],
                    results: vec![1],
                    regs: vec![0, 3, 1],
                    code: vec![ins(Op::Num, 2, 0, 0, 0), ins(Op::Ret, 2, 0, 0, 0)],
                },
                Func {
                    inputs: 0,
                    lent: vec![],
                    results: vec![],
                    regs: vec![],
                    code: vec![ins(Op::Ret, 0, 0, 0, 0)],
                },
            ],
        }
    }

    fn why(m: Module) -> &'static str {
        check(m).expect_err("it was accepted").why
    }

    /// One good instruction for each `Op`, and which of `a`, `b` and `c` are registers.
    fn good() -> Vec<(Ins, &'static str)> {
        vec![
            (ins(Op::Int, INT, 0, 0, -5), "a"),
            (ins(Op::IntK, INT, 0, 0, 0), "a"),
            (ins(Op::Num, NUM, 0, 0, 0), "a"),
            (ins(Op::Bool, BOOL, 0, 0, 1), "a"),
            (ins(Op::Text, TEXT, 0, 0, 0), "a"),
            (ins(Op::Move, LIST, LIST_IN, 0, 0), "ab"),
            (ins(Op::Take, LIST, LIST2, 0, 0), "ab"),
            (ins(Op::Lend, LIST, LIST_IN, 0, 0), "ab"),
            (ins(Op::AddI, INT, INT, INT2, 0), "abc"),
            (ins(Op::SubI, INT, INT, INT2, 0), "abc"),
            (ins(Op::MulI, INT, INT, INT2, 0), "abc"),
            (ins(Op::DivI, INT, INT, INT2, 0), "abc"),
            (ins(Op::RemI, INT, INT, INT2, 0), "abc"),
            (ins(Op::AddIK, INT, INT2, 0, -1), "ab"),
            (ins(Op::MulIK, INT, INT2, 0, -1), "ab"),
            (ins(Op::RemIK, INT, INT2, 0, 1), "ab"),
            (ins(Op::AddN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::SubN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::MulN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::DivN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::RemN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::ToNum, NUM, INT, 0, 0), "ab"),
            (ins(Op::Floor, INT, NUM, 0, 0), "ab"),
            (ins(Op::ScaleN, NUM, INT, NUM, 0), "abc"),
            (ins(Op::MulAddN, NUM, NUM, NUM, 0), "abc"),
            (ins(Op::EqI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::LtI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::LeI, BOOL, INT, INT2, 0), "abc"),
            (ins(Op::EqN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::LtN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::LeN, BOOL, NUM, NUM, 0), "abc"),
            (ins(Op::EqT, BOOL, TEXT, TEXT, 0), "abc"),
            (ins(Op::LtT, BOOL, TEXT, TEXT, 0), "abc"),
            (ins(Op::EqR, BOOL, REC, REC, 0), "abc"),
            (ins(Op::Not, BOOL, BOOL, 0, 0), "ab"),
            (ins(Op::Jump, 0, 0, 0, NEXT), ""),
            (ins(Op::Back, 0, 0, 0, HERE), ""),
            (ins(Op::JumpIf, BOOL, 0, 0, NEXT), "a"),
            (ins(Op::JumpNot, BOOL, 0, 0, NEXT), "a"),
            (ins(Op::JumpLtI, INT, INT2, 0, NEXT), "ab"),
            (ins(Op::JumpLeI, INT, INT2, 0, NEXT), "ab"),
            // 255 is the number itself here, not a register.
            (ins(Op::JumpLtIK, INT, 0, 255, NEXT), "a"),
            (ins(Op::Loop, INT, INT2, 0, 0), "ab"),
            (ins(Op::Some, OPT, TEXT, 0, 0), "ab"),
            (ins(Op::Nil, OPT, 0, 0, 0), "a"),
            (ins(Op::JumpNil, TEXT, OPT, 0, NEXT), "ab"),
            (ins(Op::Call, CALL, 0, 0, 1), "a"),
            (ins(Op::Ret, TEXT, 0, 0, 0), "a"),
            (ins(Op::Stop, 0, 0, 0, -7), ""),
            (ins(Op::New, REC, INT, 0, 0), "ab"),
            (ins(Op::NoRow, REC, 0, 0, 0), "a"),
            (ins(Op::GetF, TEXT, REC, 0, 1), "ab"),
            (ins(Op::SetF, REC, INT, 0, 0), "ab"),
            (ins(Op::NewL, LIST_IN, 0, 0, 0), "a"),
            (ins(Op::LenL, INT, LIST_IN, 0, 0), "ab"),
            (ins(Op::GetL, TEXT, LIST_IN, INT, 0), "abc"),
            (ins(Op::TryL, TEXT, LIST_IN, INT, NEXT), "abc"),
            (ins(Op::GetLF, TEXT, RECS, INT, 1), "abc"),
            (ins(Op::Each, TEXT, LIST_IN, INT, HERE), "abc"),
            (ins(Op::SumF, INT, RECS, 0, 0), "ab"),
            (ins(Op::SetL, LIST, INT, TEXT, 0), "abc"),
            (ins(Op::Push, LIST, TEXT, 0, 0), "ab"),
            (ins(Op::Insert, LIST, INT, TEXT, 0), "abc"),
            (ins(Op::Append, LIST, LIST_IN, 0, 0), "ab"),
            (ins(Op::RemoveL, LIST, INT, 0, 0), "ab"),
            (ins(Op::NewM, MAP_IN, 0, 0, 0), "a"),
            (ins(Op::LenM, INT, MAP_IN, 0, 0), "ab"),
            (ins(Op::TryM, NUM, MAP_IN, TEXT, NEXT), "abc"),
            (ins(Op::SetM, MAP, TEXT, NUM, 0), "abc"),
            (ins(Op::RemoveM, MAP, TEXT, 0, 0), "ab"),
            (ins(Op::KeyM, TEXT, MAP_IN, INT, 0), "abc"),
            (ins(Op::Join, TEXT, TEXT, TEXT, 0), "abc"),
            (ins(Op::JoinL, TEXT, LIST_IN, TEXT, 0), "abc"),
            (ins(Op::LenT, INT, TEXT, 0, 0), "ab"),
            (ins(Op::IntT, TEXT, INT, 0, 0), "ab"),
            (ins(Op::NumT, TEXT, NUM, 0, 0), "ab"),
            (ins(Op::FindT, INT, TEXT, TEXT, 0), "abc"),
            (ins(Op::CutT, TEXT, TEXT, FROM, 0), "abc"),
            (ins(Op::SplitT, LIST, TEXT, TEXT, 0), "abc"),
        ]
    }

    #[test]
    fn accepts_every_op() {
        let good = good();
        for (one, _) in &good {
            assert!(check(with(*one)).is_ok(), "{one:?}");
        }
        let mut found: Vec<_> = good.iter().map(|(one, _)| one.op as u8).collect();
        found.sort();
        assert_eq!(found, Vec::from_iter(0..OPS.len() as u8));
    }

    /// Puts each register of another type, and one that doesn't exist, in the place of each operand.
    #[test]
    fn refuses_every_wrong_register() {
        for (one, operands) in good() {
            for operand in operands.chars() {
                let mut bad = one;
                let place = match operand {
                    'a' => &mut bad.a,
                    'b' => &mut bad.b,
                    _ => &mut bad.c,
                };
                let regs = &with(one).funcs[0].regs;
                let was = regs[usize::from(*place)];
                let types = with(one).types;
                let kind = |t: u16| std::mem::discriminant(&types[usize::from(t)]);
                let any = matches!(
                    one.op,
                    Op::Nil | Op::NoRow | Op::NewL | Op::LenL | Op::RemoveL | Op::NewM | Op::LenM
                );
                let others = (0..=255).filter(|r| match regs.get(usize::from(*r)) {
                    // These take every type of the same kind.
                    Some(&t) if any => kind(t) != kind(was),
                    t => t != Some(&was),
                });
                for r in others {
                    match operand {
                        'a' => bad.a = r,
                        'b' => bad.b = r,
                        _ => bad.c = r,
                    }
                    assert!(check(with(bad)).is_err(), "{bad:?}");
                }
            }
        }
    }

    #[test]
    fn refuses_wrong_constants() {
        for (op, a, bad, reason) in [
            (Op::IntK, INT, [-1, 1], TABLE),
            (Op::Num, NUM, [-1, 1], TABLE),
            (Op::Text, TEXT, [-1, 1], TABLE),
            (Op::Bool, BOOL, [-1, 2], "a Bool isn't 0 or 1"),
        ] {
            for k in bad {
                assert_eq!(why(with(ins(op, a, 0, 0, k))), reason);
            }
        }
        for k in [0, -1] {
            let rem = ins(Op::RemIK, INT, INT, 0, k);
            assert_eq!(why(with(rem)), "k of RemIK isn't above 0");
        }
        for k in [-1, 2] {
            assert_eq!(why(with(ins(Op::GetF, TEXT, REC, 0, k))), TABLE);
            assert_eq!(why(with(ins(Op::SetF, REC, TEXT, 0, k))), TABLE);
        }
        for k in [-1, 2] {
            assert_eq!(why(with(ins(Op::GetLF, TEXT, RECS, INT, k))), TABLE);
            assert_eq!(why(with(ins(Op::SumF, INT, RECS, 0, k))), TABLE);
        }
        for k in [-1, 3] {
            assert_eq!(why(with(ins(Op::Call, 0, 0, 0, k))), TABLE);
        }
    }

    #[test]
    fn jumps_only_go_forward_to_an_instruction() {
        let mut seen = 0;
        for (one, _) in good() {
            let bad: &[i32] = match one.op {
                Op::Jump
                | Op::JumpIf
                | Op::JumpNot
                | Op::JumpLtI
                | Op::JumpLeI
                | Op::JumpLtIK
                | Op::JumpNil
                | Op::TryL
                | Op::TryM => &[i32::MIN, -1, 0, HERE, NEXT + 1, i32::MAX],
                _ => continue,
            };
            seen += 1;
            for &k in bad {
                assert_eq!(why(with(Ins { k, ..one })), JUMP, "{one:?}");
            }
        }
        assert_eq!(seen, 9);
    }

    #[test]
    fn loops_only_go_back() {
        for one in [
            ins(Op::Back, 0, 0, 0, 0),
            ins(Op::Loop, INT, INT2, 0, 0),
            ins(Op::Each, TEXT, LIST, INT, 0),
        ] {
            for k in [0, HERE] {
                assert!(check(with(Ins { k, ..one })).is_ok());
            }
            for k in [i32::MIN, -1, NEXT, NEXT + 1] {
                assert_eq!(why(with(Ins { k, ..one })), LOOP);
            }
        }
    }

    #[test]
    fn some_ops_need_a_kind_of_item() {
        assert_eq!(
            why(with(ins(Op::GetLF, TEXT, LIST, INT, 0))),
            "a list isn't of records"
        );
        assert_eq!(
            why(with(ins(Op::SumF, INT, LIST, 0, 0))),
            "a list isn't of records"
        );
        assert_eq!(
            why(with(ins(Op::SumF, TEXT, RECS, 0, 1))),
            "SumF isn't of Int or Num"
        );
        assert_eq!(
            why(with(ins(Op::JoinL, TEXT, RECS, TEXT, 0))),
            "a list isn't of texts"
        );
        assert_eq!(
            why(with(ins(Op::SplitT, RECS, TEXT, TEXT, 0))),
            "a list isn't of texts"
        );
        // The end of a cut is in the register after c.
        assert_eq!(why(with(ins(Op::CutT, TEXT, TEXT, INT, 0))), WRONG);
        assert_eq!(
            why(with(ins(Op::CutT, TEXT, TEXT, TO, 0))),
            "there is no such register"
        );
    }

    #[test]
    fn only_lists_maps_and_opts_of_them_are_lent() {
        assert!(check(with(ins(Op::Lend, MAP, MAP_IN, 0, 0))).is_ok());
        let mut m = with(ins(Op::Lend, OPT_LIST, OPT_LIST + 7, 0, 0));
        m.funcs[0].regs.push(10);
        m.funcs[0]
            .code
            .insert(0, ins(Op::Nil, OPT_LIST + 7, 0, 0, 0));
        assert!(check(m).is_ok());
        for r in [INT, TEXT, NUM, BOOL, REC, OPT] {
            assert_eq!(why(with(ins(Op::Lend, r, r, 0, 0))), CANT_LEND);
        }
        for (t, good) in [
            (0, false),
            (3, false),
            (6, false),
            (8, false),
            (4, true),
            (5, true),
            (10, true),
        ] {
            let mut m = with(ins(Op::Stop, 0, 0, 0, 0));
            m.funcs[2] = Func {
                inputs: 1,
                lent: vec![true],
                results: vec![],
                regs: vec![t],
                code: vec![ins(Op::Stop, 0, 0, 0, 0)],
            };
            assert_eq!(check(m).err().map(|r| r.why), (!good).then_some(CANT_LEND));
        }
    }

    #[test]
    fn results_fit_the_function() {
        assert_eq!(
            why(with(ins(Op::Ret, TO + 1, 0, 0, 0))),
            "there is no such register"
        );
        // Without results a says nothing.
        let mut m = with(ins(Op::Ret, 255, 0, 0, 0));
        m.funcs[0].results.clear();
        assert!(check(m).is_ok());
        // Two results: an Int and a Text.
        let mut m = with(ins(Op::Ret, INT, 0, 0, 0));
        m.funcs[0].results = vec![0, 3];
        assert!(check(m.clone()).is_ok());
        m.funcs[0].results = vec![0, 0];
        assert_eq!(why(m), WRONG);

        // A call without inputs and results can have its a in the last register, but not after it.
        assert!(check(with(ins(Op::Call, TO, 0, 0, 2))).is_ok());
        assert_eq!(
            why(with(ins(Op::Call, TO + 1, 0, 0, 2))),
            "there is no such register"
        );
    }

    #[test]
    fn inputs_come_after_the_results() {
        // INT to NUM are an Int, a Text and a Num. So two results leave the Num as the first input.
        let mut m = with(ins(Op::Call, INT, 0, 0, 1));
        m.funcs[1] = Func {
            inputs: 1,
            lent: vec![false],
            results: vec![0, 3],
            regs: vec![1],
            code: vec![ins(Op::Stop, 0, 0, 0, 0)],
        };
        assert!(check(m.clone()).is_ok());
        m.funcs[1].regs = vec![3];
        assert_eq!(why(m), WRONG);
    }

    #[test]
    fn rows_of_inputs_and_fields_stay_inside_the_registers() {
        // The last register is an Int, like the first field. The second one would be after it.
        for op in [ins(Op::New, REC, TO, 0, 0), ins(Op::New, REC, TO + 1, 0, 0)] {
            assert_eq!(why(with(op)), "there is no such register");
        }
        // With 256 registers, the one after 255 isn't register 0.
        let mut m = with(ins(Op::New, REC, 255, 0, 0));
        m.funcs[0].regs.resize(256, 0);
        m.records[0] = vec![0, 4];
        let last = m.funcs[0].code.len() - 2;
        m.funcs[0].code.insert(last, ins(Op::Int, 255, 0, 0, 0));
        assert_eq!(why(m), "there is no such register");
        // The second one has another type.
        let mut m = with(ins(Op::New, REC, INT, 0, 0));
        m.records[0][1] = 1;
        assert_eq!(why(m), WRONG);
    }

    #[test]
    fn comparing_needs_two_of_one_type() {
        assert!(check(with(ins(Op::EqI, BOOL, BOOL, BOOL, 0))).is_ok());
        assert!(check(with(ins(Op::EqI, BOOL, BOOL, INT, 0))).is_err());
        assert!(check(with(ins(Op::EqI, BOOL, NUM, NUM, 0))).is_err());
        assert!(check(with(ins(Op::EqR, BOOL, REC2, REC2, 0))).is_ok());
        assert!(check(with(ins(Op::EqR, BOOL, REC, REC2, 0))).is_err());
        assert!(check(with(ins(Op::EqR, BOOL, INT, INT, 0))).is_err());
    }

    #[test]
    fn types_only_name_ones_before_them() {
        let table = |types: &[Type]| Module {
            types: types.to_vec(),
            records: vec![vec![0]],
            ..Module::default()
        };
        for good in [
            &[Type::Int, Type::List(0), Type::List(1)][..],
            &[Type::Int, Type::Map(0, 0)],
            &[Type::Bool, Type::Map(0, 0)],
            &[Type::Text, Type::Map(0, 0), Type::Map(0, 1)],
            &[Type::Text, Type::Opt(0)],
            &[Type::Int, Type::List(0), Type::Opt(1)],
            &[Type::Int, Type::Map(0, 0), Type::Opt(1)],
            &[Type::Record(0), Type::Opt(0)],
        ] {
            assert!(check(table(good)).is_ok(), "{good:?}");
        }
        // A record can hold itself, and types after it.
        let mut own = table(&[Type::Record(0), Type::List(0)]);
        own.records[0] = vec![0, 1];
        assert!(check(own).is_ok());

        let before = "a type names one that isn't before it";
        let key = "a map's key isn't Int, Bool or Text";
        let opt = "an Opt isn't of Text, List, Map or Record";
        for (bad, reason) in [
            (&[Type::List(0)][..], before),
            (&[Type::List(1), Type::Int], before),
            (&[Type::Int, Type::Map(0, 1)], before),
            (&[Type::Int, Type::Map(1, 0)], before),
            (&[Type::Text, Type::Opt(2)], before),
            (&[Type::Num, Type::Map(0, 0)], key),
            (&[Type::Int, Type::List(0), Type::Map(1, 0)], key),
            (&[Type::Record(0), Type::Map(0, 0)], key),
            (&[Type::Int, Type::Opt(0)], opt),
            (&[Type::Num, Type::Opt(0)], opt),
            (&[Type::Bool, Type::Opt(0)], opt),
            (&[Type::Text, Type::Opt(0), Type::Opt(1)], opt),
            (&[Type::Record(1)], "a type names an unknown record"),
        ] {
            assert_eq!(why(table(bad)), reason, "{bad:?}");
        }
    }

    #[test]
    fn records_have_known_fields_and_at_most_256() {
        let record = |fields| Module {
            types: vec![Type::Int],
            records: vec![fields],
            ..Module::default()
        };
        assert!(check(record(vec![0; 256])).is_ok());
        assert_eq!(
            why(record(vec![0; 257])),
            "a record has more than 256 fields"
        );
        assert_eq!(why(record(vec![0, 1])), "a field has an unknown type");
    }

    #[test]
    fn functions_have_a_good_shape() {
        let func = |inputs: u8, results, regs, code: &[Op]| Module {
            types: vec![Type::Int],
            funcs: vec![Func {
                inputs,
                lent: vec![false; inputs.into()],
                results,
                regs,
                code: code.iter().map(|&op| ins(op, 0, 0, 0, 0)).collect(),
            }],
            ..Module::default()
        };
        assert!(check(func(255, vec![], vec![0; 256], &[Op::Ret])).is_ok());
        assert_eq!(
            why(func(0, vec![], vec![0; 257], &[Op::Ret])),
            "more than 256 registers"
        );
        assert_eq!(
            why(func(0, vec![], vec![1], &[Op::Ret])),
            "a register has an unknown type"
        );
        assert_eq!(
            why(func(0, vec![1], vec![0], &[Op::Ret])),
            "a result has an unknown type"
        );
        assert_eq!(
            why(func(2, vec![], vec![0], &[Op::Ret])),
            "more inputs than registers"
        );
        assert!(check(func(8, vec![0; 8], vec![0; 8], &[Op::Ret])).is_ok());
        assert_eq!(
            why(func(9, vec![0; 9], vec![0; 9], &[Op::Ret])),
            "more than 8 results"
        );
        for lent in [vec![], vec![false; 2]] {
            let mut m = func(1, vec![], vec![0], &[Op::Ret]);
            m.funcs[0].lent = lent;
            assert_eq!(why(m), "lent isn't as long as the inputs");
        }

        let end = "the code can run past its end";
        assert!(check(func(1, vec![0], vec![0], &[Op::Ret])).is_ok());
        assert!(check(func(0, vec![], vec![0], &[Op::Stop])).is_ok());
        assert!(check(func(0, vec![], vec![0], &[Op::Back])).is_ok());
        assert_eq!(why(func(0, vec![], vec![0], &[])), end);
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Int])), end);
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Stop, Op::Loop])), end);
        // A `Jump` may be last by its name, but it has nowhere to go.
        assert_eq!(why(func(0, vec![], vec![0], &[Op::Jump])), JUMP);
    }

    #[test]
    fn equal_entries_are_one_type() {
        let twice = |a, b| Module {
            types: vec![Type::Int, Type::Int, Type::List(0), Type::List(1)],
            funcs: vec![Func {
                inputs: 2,
                lent: vec![false; 2],
                results: vec![],
                regs: vec![a, b],
                code: vec![ins(Op::Move, 0, 1, 0, 0), ins(Op::Ret, 0, 0, 0, 0)],
            }],
            ..Module::default()
        };
        assert!(check(twice(0, 1)).is_ok());
        assert_eq!(why(twice(2, 3)), WRONG);
    }

    #[test]
    fn says_where() {
        let refused = check(with(ins(Op::Move, INT, NUM, 0, 0))).unwrap_err();
        assert_eq!(
            refused,
            Refused {
                func: 0,
                at: AT,
                why: WRONG
            }
        );
    }
}
