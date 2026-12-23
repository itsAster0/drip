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

/// Where a module breaks a rule, and which one. `at` is the instruction in `func`. For a mistake in the tables, `func`
/// is 0 and `at` is the place in the table. For one in the bytes, `func` is 0 and `at` is the byte.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    pub func: usize,
    pub at: usize,
    pub why: &'static str,
}

type Rule<T = ()> = Result<T, &'static str>;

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
    // All of these come before any code, because a call relies on the inputs and result of another function.
    for (func, f) in module.funcs.iter().enumerate() {
        shape(&module, f).map_err(refused(func, 0))?;
    }
    for (func, f) in module.funcs.iter().enumerate() {
        for (at, ins) in f.code.iter().enumerate() {
            let place = Place { m: &module, f, at };
            place.ins(*ins).map_err(refused(func, at))?;
        }
    }
    Ok(Checked(module))
}

fn need(ok: bool, why: &'static str) -> Rule {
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
    need(f.result.iter().all(known), "the result has an unknown type")?;
    need(
        usize::from(f.inputs) <= f.regs.len(),
        "more inputs than registers",
    )?;
    let last = f.code.last().map(|ins| ins.op);
    let ends = matches!(
        last,
        Some(Op::Ret | Op::RetNone | Op::Stop | Op::Back | Op::Jump)
    );
    need(ends, "the code can run past its end")
}

/// `k` as a place in a table of `len` things.
fn index(k: i32, len: usize) -> Rule<usize> {
    let k = usize::try_from(k).ok().filter(|&k| k < len);
    k.ok_or("k is outside its table")
}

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
        need(self.ty(r.into())? == want, "a register has the wrong type")
    }

    fn all(&self, regs: &[u8], want: Type) -> Rule {
        regs.iter().try_for_each(|&r| self.is(r, want))
    }

    /// `r` has the type with this number.
    fn holds(&self, r: u8, t: u16) -> Rule {
        self.is(r, self.m.types[usize::from(t)])
    }

    /// `first`, `first + 1`, .. have these types.
    fn row(&self, first: u8, types: &[u16]) -> Rule {
        types.iter().enumerate().try_for_each(|(i, &t)| {
            let same = self.ty(usize::from(first) + i)? == self.m.types[usize::from(t)];
            need(same, "a register has the wrong type")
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

    /// The caller still holds the list or map of an input, and it isn't marked as shared.
    fn own(&self, r: u8) -> Rule {
        need(
            r >= self.f.inputs,
            "a list or map in an input is changed or given back",
        )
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
            Op::Move => self.is(a, self.ty(b.into())?),

            Op::AddI | Op::SubI | Op::MulI | Op::DivI | Op::RemI => self.all(&[a, b, c], Int),
            Op::AddIK | Op::MulIK => self.all(&[a, b], Int),
            Op::RemIK => {
                need(k > 0, "k of RemIK isn't above 0")?;
                self.all(&[a, b], Int)
            }

            Op::AddN | Op::SubN | Op::MulN | Op::DivN | Op::MulAddN => self.all(&[a, b, c], Num),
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
            Op::EqT => {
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
                self.row(b, &f.regs[..usize::from(f.inputs)])?;
                match f.result {
                    Some(t) => self.holds(a, t),
                    None => need(a == 0, "a isn't 0 in a call without a result"),
                }
            }
            Op::Ret => {
                let t = self.f.result.ok_or("the function has no result")?;
                self.holds(a, t)?;
                match self.ty(a.into())? {
                    Type::List(_) | Type::Map(..) => self.own(a),
                    _ => Ok(()),
                }
            }
            Op::RetNone => need(self.f.result.is_none(), "the function has a result"),
            Op::Stop => Ok(()),

            Op::New => self.row(b, self.fields(a)?),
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
            Op::SetL => {
                self.holds(c, self.list(a)?)?;
                self.is(b, Int)?;
                self.own(a)
            }
            Op::Push => {
                self.holds(b, self.list(a)?)?;
                self.own(a)
            }
            Op::RemoveL => {
                self.list(a)?;
                self.is(b, Int)?;
                self.own(a)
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
                self.holds(c, value)?;
                self.own(a)
            }
            Op::RemoveM => {
                self.holds(b, self.map(a)?.0)?;
                self.own(a)
            }
            Op::KeyM => {
                self.holds(a, self.map(b)?.0)?;
                self.is(c, Int)
            }

            Op::Join => self.all(&[a, b, c], Text),
            Op::LenT => {
                self.is(a, Int)?;
                self.is(b, Text)
            }
            Op::IntT => {
                self.is(a, Text)?;
                self.is(b, Int)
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

    const JUMP: &str = "a jump doesn't go forward to an instruction";
    const LOOP: &str = "a loop doesn't go back to an instruction";
    const TABLE: &str = "k is outside its table";
    const INPUT: &str = "a list or map in an input is changed or given back";
    const WRONG: &str = "a register has the wrong type";

    /// The instruction is number 1 of 3 in function 0.
    fn with(one: Ins) -> Module {
        let stop = ins(Op::Stop, 0, 0, 0, 0);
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
            ],
            records: vec![vec![0, 3], vec![3, 0]],
            ints: vec![1 << 40],
            nums: vec![0.5],
            texts: vec!["a".into()],
            funcs: vec![
                Func {
                    inputs: 2,
                    result: Some(3),
                    regs: vec![4, 5, 0, 3, 1, 2, 4, 5, 6, 7, 8, 0],
                    code: vec![stop, one, stop],
                },
                Func {
                    inputs: 2,
                    result: Some(1),
                    regs: vec![0, 3, 1],
                    code: vec![ins(Op::Ret, 2, 0, 0, 0)],
                },
                Func {
                    inputs: 0,
                    result: None,
                    regs: vec![],
                    code: vec![ins(Op::RetNone, 0, 0, 0, 0)],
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
            (ins(Op::EqR, BOOL, REC, REC, 0), "abc"),
            (ins(Op::Not, BOOL, BOOL, 0, 0), "ab"),
            (ins(Op::Jump, 0, 0, 0, 2), ""),
            (ins(Op::Back, 0, 0, 0, 1), ""),
            (ins(Op::JumpIf, BOOL, 0, 0, 2), "a"),
            (ins(Op::JumpNot, BOOL, 0, 0, 2), "a"),
            (ins(Op::JumpLtI, INT, INT2, 0, 2), "ab"),
            (ins(Op::JumpLeI, INT, INT2, 0, 2), "ab"),
            // 255 is the number itself here, not a register.
            (ins(Op::JumpLtIK, INT, 0, 255, 2), "a"),
            (ins(Op::Loop, INT, INT2, 0, 0), "ab"),
            (ins(Op::Some, OPT, TEXT, 0, 0), "ab"),
            (ins(Op::Nil, OPT, 0, 0, 0), "a"),
            (ins(Op::JumpNil, TEXT, OPT, 0, 2), "ab"),
            (ins(Op::Call, NUM, INT, 0, 1), "ab"),
            (ins(Op::Ret, TEXT, 0, 0, 0), "a"),
            (ins(Op::Stop, 0, 0, 0, -7), ""),
            (ins(Op::New, REC, INT, 0, 0), "ab"),
            (ins(Op::GetF, TEXT, REC, 0, 1), "ab"),
            (ins(Op::SetF, REC, INT, 0, 0), "ab"),
            (ins(Op::NewL, LIST_IN, 0, 0, 0), "a"),
            (ins(Op::LenL, INT, LIST_IN, 0, 0), "ab"),
            (ins(Op::GetL, TEXT, LIST_IN, INT, 0), "abc"),
            (ins(Op::TryL, TEXT, LIST_IN, INT, 2), "abc"),
            (ins(Op::SetL, LIST, INT, TEXT, 0), "abc"),
            (ins(Op::Push, LIST, TEXT, 0, 0), "ab"),
            (ins(Op::RemoveL, LIST, INT, 0, 0), "ab"),
            (ins(Op::NewM, MAP_IN, 0, 0, 0), "a"),
            (ins(Op::LenM, INT, MAP_IN, 0, 0), "ab"),
            (ins(Op::TryM, NUM, MAP_IN, TEXT, 2), "abc"),
            (ins(Op::SetM, MAP, TEXT, NUM, 0), "abc"),
            (ins(Op::RemoveM, MAP, TEXT, 0, 0), "ab"),
            (ins(Op::KeyM, TEXT, MAP_IN, INT, 0), "abc"),
            (ins(Op::Join, TEXT, TEXT, TEXT, 0), "abc"),
            (ins(Op::LenT, INT, TEXT, 0, 0), "ab"),
            (ins(Op::IntT, TEXT, INT, 0, 0), "ab"),
        ]
    }

    #[test]
    fn accepts_every_op() {
        let good = good();
        for (one, _) in &good {
            assert!(check(with(*one)).is_ok(), "{one:?}");
        }
        // `RetNone` is in function 2 of the module.
        let missing: Vec<_> = OPS
            .iter()
            .filter(|op| good.iter().all(|(one, _)| one.op != **op))
            .collect();
        assert_eq!(missing, [&Op::RetNone]);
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
                let others = (0..=255).filter(|r| regs.get(usize::from(*r)) != Some(&was));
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
                | Op::TryM => &[i32::MIN, -1, 0, 1, 3, i32::MAX],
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
        for one in [ins(Op::Back, 0, 0, 0, 0), ins(Op::Loop, INT, INT2, 0, 0)] {
            for k in [0, 1] {
                assert!(check(with(Ins { k, ..one })).is_ok());
            }
            for k in [i32::MIN, -1, 2, 3] {
                assert_eq!(why(with(Ins { k, ..one })), LOOP);
            }
        }
    }

    #[test]
    fn an_input_list_or_map_stays_as_it_is() {
        for one in [
            ins(Op::SetL, LIST_IN, INT, TEXT, 0),
            ins(Op::Push, LIST_IN, TEXT, 0, 0),
            ins(Op::RemoveL, LIST_IN, INT, 0, 0),
            ins(Op::SetM, MAP_IN, TEXT, NUM, 0),
            ins(Op::RemoveM, MAP_IN, TEXT, 0, 0),
        ] {
            assert_eq!(why(with(one)), INPUT);
        }
        for (t, input, own) in [(4, LIST_IN, LIST), (5, MAP_IN, MAP)] {
            let give = |r| {
                let mut m = with(ins(Op::Ret, r, 0, 0, 0));
                m.funcs[0].result = Some(t);
                m
            };
            assert!(check(give(own)).is_ok());
            assert_eq!(why(give(input)), INPUT);
        }
        // Any other input can be given back.
        let mut m = with(ins(Op::Stop, 0, 0, 0, 0));
        m.funcs[1].result = Some(3);
        m.funcs[1].code[0].a = 1;
        assert!(check(m).is_ok());
    }

    #[test]
    fn results_fit_the_function() {
        assert_eq!(
            why(with(ins(Op::RetNone, 0, 0, 0, 0))),
            "the function has a result"
        );
        let mut m = with(ins(Op::Ret, TEXT, 0, 0, 0));
        m.funcs[0].result = None;
        assert_eq!(why(m), "the function has no result");

        assert!(check(with(ins(Op::Call, 0, 0, 0, 2))).is_ok());
        assert_eq!(
            why(with(ins(Op::Call, 1, 0, 0, 2))),
            "a isn't 0 in a call without a result"
        );
    }

    #[test]
    fn rows_of_inputs_and_fields_stay_inside_the_registers() {
        // The last register is an Int, the first field and input. The second would be register 12.
        for op in [
            ins(Op::New, REC, INT2, 0, 0),
            ins(Op::Call, NUM, INT2, 0, 1),
        ] {
            assert_eq!(why(with(op)), "there is no such register");
        }
        // With 256 registers, the one after 255 isn't register 0.
        let mut m = with(ins(Op::New, REC, 255, 0, 0));
        m.funcs[0].regs.resize(256, 0);
        m.records[0] = vec![0, 4];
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
        let func = |inputs, result, regs, code: &[Op]| Module {
            types: vec![Type::Int],
            funcs: vec![Func {
                inputs,
                result,
                regs,
                code: code.iter().map(|&op| ins(op, 0, 0, 0, 0)).collect(),
            }],
            ..Module::default()
        };
        assert!(check(func(255, None, vec![0; 256], &[Op::RetNone])).is_ok());
        assert_eq!(
            why(func(0, None, vec![0; 257], &[Op::RetNone])),
            "more than 256 registers"
        );
        assert_eq!(
            why(func(0, None, vec![1], &[Op::RetNone])),
            "a register has an unknown type"
        );
        assert_eq!(
            why(func(0, Some(1), vec![0], &[Op::Ret])),
            "the result has an unknown type"
        );
        assert_eq!(
            why(func(2, None, vec![0], &[Op::RetNone])),
            "more inputs than registers"
        );

        let end = "the code can run past its end";
        assert!(check(func(0, Some(0), vec![0], &[Op::Ret])).is_ok());
        assert!(check(func(0, None, vec![0], &[Op::Stop])).is_ok());
        assert!(check(func(0, None, vec![0], &[Op::Back])).is_ok());
        assert_eq!(why(func(0, None, vec![0], &[])), end);
        assert_eq!(why(func(0, None, vec![0], &[Op::Int])), end);
        assert_eq!(why(func(0, None, vec![0], &[Op::Stop, Op::Loop])), end);
        // A `Jump` may be last by its name, but it has nowhere to go.
        assert_eq!(why(func(0, None, vec![0], &[Op::Jump])), JUMP);
    }

    #[test]
    fn equal_entries_are_one_type() {
        let twice = |a, b| Module {
            types: vec![Type::Int, Type::Int, Type::List(0), Type::List(1)],
            funcs: vec![Func {
                inputs: 0,
                result: None,
                regs: vec![a, b],
                code: vec![ins(Op::Move, 0, 1, 0, 0), ins(Op::RetNone, 0, 0, 0, 0)],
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
                at: 1,
                why: WRONG
            }
        );
    }
}
