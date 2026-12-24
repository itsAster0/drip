//! `saved items: [Item] = []` for `main.rs` and `tests/saved.rs`.

use drip_code::{
    Checked, Field, Func, Ins, Is, Module, Op, Place, Record, ScopeState, Shape, Start, Type, check,
};

const INT: u16 = 0;
const BOOL: u16 = 1;
const TEXT: u16 = 2;
const ITEM: u16 = 3;
const LIST: u16 = 4;

fn ins(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: vec![false; inputs.into()],
        results: results.to_vec(),
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: false,
        sets: results.is_empty(),
        inside: false,
    }
}

/// `saved items: [Item] = []`, and what taps do with it.
pub fn module() -> Checked {
    use Op::*;
    let empty = [ins(NewL, 0, 0, 0, 0), ins(Ret, 0, 0, 0, 0)];
    // Adds this many.
    let fill = [
        ins(GetS, 1, 0, 0, 0),
        ins(LenL, 2, 1, 0, 0),
        ins(AddI, 0, 0, 2, 0),
        ins(Move, 3, 2, 0, 0),
        ins(IntT, 4, 2, 0, 0),
        ins(Bool, 5, 0, 0, 0),
        ins(New, 6, 3, 0, 0),
        ins(Push, 1, 6, 0, 0),
        ins(Loop, 2, 0, 0, 3),
        ins(SetS, 1, 0, 0, 0),
        ins(Ret, 0, 0, 0, 0),
    ];
    // Changes one field of the one at this place.
    let tap = [
        ins(GetS, 1, 0, 0, 0),
        ins(GetL, 2, 1, 0, 0),
        ins(GetF, 3, 2, 0, 2),
        ins(Not, 3, 3, 0, 0),
        ins(SetF, 2, 3, 0, 2),
        ins(Ret, 0, 0, 0, 0),
    ];
    let remove = [
        ins(GetS, 1, 0, 0, 0),
        ins(RemoveL, 1, 0, 0, 0),
        ins(SetS, 1, 0, 0, 0),
        ins(Ret, 0, 0, 0, 0),
    ];
    let start = |name: &str, func| Start {
        name: name.into(),
        func,
        after: false,
        every: false,
    };
    let shape = |slot, is| Shape {
        slots: vec![slot],
        is,
    };
    let field = |name: &str, shape| Field {
        name: name.into(),
        shape,
        default: None,
    };
    let module = Module {
        types: vec![
            Type::Int,
            Type::Bool,
            Type::Text,
            Type::Record(0),
            Type::List(ITEM),
        ],
        records: vec![Record {
            name: "Item { id: int, name: text, done: bool }".into(),
            fields: vec![INT, TEXT, BOOL],
        }],
        states: vec![ScopeState {
            scope: 0,
            name: "items".into(),
            means: "[Item]".into(),
            saved: Option::Some(4),
            private: false,
            place: Place::Files,
            first: 0,
        }],
        shapes: vec![
            shape(INT, Is::Plain("int".into())),
            shape(TEXT, Is::Plain("text".into())),
            shape(BOOL, Is::Plain("bool".into())),
            shape(
                ITEM,
                Is::Record {
                    name: "Item".into(),
                    fields: vec![field("id", 0), field("name", 1), field("done", 2)],
                },
            ),
            shape(LIST, Is::List(3)),
        ],
        starts: vec![start("fill", 1), start("tap", 2), start("remove", 3)],
        funcs: vec![
            func(0, &[LIST], &[LIST], &empty),
            func(1, &[], &[INT, LIST, INT, INT, TEXT, BOOL, ITEM], &fill),
            func(1, &[], &[INT, LIST, ITEM, BOOL], &tap),
            func(1, &[], &[INT, LIST], &remove),
        ],
        ..Module::default()
    };
    check(module).expect("a good module")
}
