//! What saving costs the engine's thread, with a list of records and the real interpreter.
//! `cargo run --release -p drip-engine --example saved`

use drip_code::border::{APP, Interpreter, Value};
use drip_code::{
    Checked, Field, Func, Ins, Is, Module, Op, Record, ScopeState, Shape, Start, Type, check,
};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::Saved;
use drip_vm::{Limits, Vm};
use std::path::Path;
use std::time::Instant;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 200,
    copies: 10_000_000,
    bytes: 64 << 20,
    event: 1 << 20,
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
fn module() -> Checked {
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

struct Phone;

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        let good = matches!(
            out,
            Out::Began { .. }
                | Out::Ended {
                    end: drip_engine::live::End::Done,
                    ..
                }
        );
        assert!(good, "{out:?}");
    }
}

fn open(folder: &Path) -> Live<Vm> {
    let saved = Saved::open(folder).expect("it opens");
    Live::new(Vm::empty(LIMITS), module(), Some(saved), &mut Phone)
}

/// The middle one of many times, in microseconds.
fn time(times: usize, mut what: impl FnMut(usize)) -> f64 {
    let mut all: Vec<f64> = (0..times)
        .map(|n| {
            let start = Instant::now();
            what(n);
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    all.sort_by(f64::total_cmp);
    all[times / 2]
}

fn main() {
    println!("microseconds   tap    add  remove  start");
    for count in [10, 1_000, 10_000] {
        let folder = std::env::temp_dir().join(format!("drip-saved-{}", std::process::id()));
        std::fs::create_dir(&folder).expect("a new folder");
        let mut live = open(&folder);
        let mut event = |name: &str, n: usize| {
            let start = live.vm.name(name);
            live.event(&mut Phone, APP, start, vec![Value::Int(n as i64)]);
        };
        event("fill", count);
        let tap = time(501, |n| event("tap", n * 7919 % count));
        let add = time(101, |_| event("fill", 1));
        let remove = time(101, |n| event("remove", n * 7919 % count));
        live.saved()
            .expect("it's there")
            .flush()
            .expect("it's written");
        drop(live);
        // Ending the app isn't part of it.
        let mut ended = Vec::new();
        let start = time(21, |_| ended.push(open(&folder)));
        drop(ended);
        println!("{count:12} {tap:5.1} {add:6.1} {remove:7.1} {start:6.0}");
        std::fs::remove_dir_all(&folder).expect("it's there");
    }
}
