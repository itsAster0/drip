//! The orders of docs/live.md on the real interpreter: 2,160 of a fetch and 2,880 of an event with two parts, with the same trace
//! as the made-up steps. Sources with inputs have tests in `drip-compiler/tests/old.rs`.

#![allow(dead_code, reason = "the example uses more of these")]

#[path = "../examples/live/orders.rs"]
mod orders;
#[path = "../examples/live/toy.rs"]
mod toy;

use drip_code::border::{Interpreter, Value};
use drip_code::{
    Checked, Effect, Field, Func, Ins, Is, Module, Op, Place, Record, Scope, ScopeState, Shape,
    Start, Type,
};
use drip_engine::live::{APP, End, Live, Out, Outside};
use drip_engine::saved::{Folders, Saved, ToyVault};
use drip_vm::{Limits, Vm};
use orders::{Runs, What, splits_and_fetches};

/// Little memory, so that things also move while a task runs.
const LIMITS: Limits = Limits {
    steps: 10_000,
    depth: 200,
    copies: 10_000,
    bytes: 1 << 20,
    event: 4096,
};

const INT: u16 = 0;
const BOOL: u16 = 1;
const RECORD: u16 = 2;
const ACCOUNT: u16 = 3;

fn ins(op: Op, a: u8, b: u8, k: i32) -> Ins {
    Ins { op, a, b, c: 0, k }
}

/// A function of the account, which is its only input.
fn within(results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs: 1,
        lent: vec![false],
        inside: true,
        ..func(results, regs, code)
    }
}

/// A function of the app, without inputs.
fn func(results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs: 0,
        lent: Vec::new(),
        results: results.to_vec(),
        regs: regs.to_vec(),
        code: code.to_vec(),
        pauses: code.iter().any(|i| matches!(i.op, Op::Ask | Op::Together)),
        sets: code.iter().any(|i| {
            use Op::{Close, Open, Quit, SetF, SetS, Undo};
            matches!(i.op, SetF | SetS | Open | Close | Undo | Quit)
        }),
        inside: false,
    }
}

/// An event ends well, without a value.
const END: [Ins; 1] = [Ins {
    op: Op::Ret,
    a: 0,
    b: 0,
    c: 0,
    k: 0,
}];

/// An int, and a page of two of them. Another `shape` is another type.
fn shapes(shape: u64) -> Vec<Shape> {
    let field = |name: &str| Field {
        name: name.into(),
        shape: 0,
        default: None,
    };
    let page = Is::Record {
        name: format!("Page{shape}"),
        fields: vec![field("a"), field("b")],
    };
    let shape = |slot, is| Shape {
        slots: vec![slot],
        is,
    };
    vec![shape(INT, Is::Plain("int".into())), shape(RECORD, page)]
}

/// State 0 is `12` of the app and state 1 is `10` of the account. Their functions are 0 and 1.
fn module(of: u16, shape: u64, funcs: Vec<(&str, Func)>, effects: &[&str]) -> Module {
    let zero = |r, op| [ins(op, r, 0, 0), ins(Op::Ret, r, 0, 0)];
    let op = if of == INT { Op::Int } else { Op::NoRow };
    let firsts = [
        func(&[of], &[of], &zero(0, op)),
        within(&[of], &[ACCOUNT, of], &zero(1, op)),
    ];
    let state = |scope: u16, name: &str, shape| ScopeState {
        scope,
        name: name.into(),
        means: format!("type {shape}"),
        saved: Some(if of == INT { 0 } else { 1 }),
        private: false,
        place: Place::Files,
        first: scope.into(),
    };
    let start = |(at, (name, _)): (usize, &(&str, _))| Start {
        name: (*name).into(),
        func: at as u32 + 2,
        after: false,
        every: false,
    };
    Module {
        types: vec![Type::Int, Type::Bool, Type::Record(0), Type::Scope(1)],
        records: vec![Record {
            name: "Page".into(),
            fields: vec![INT, INT],
        }],
        scopes: vec![Scope {
            name: "Account".into(),
            parent: 0,
            key: vec![INT],
            many: false,
        }],
        shapes: shapes(shape),
        states: vec![state(0, "12", 0), state(1, "10", shape)],
        effects: effects
            .iter()
            .map(|&name| Effect {
                name: name.into(),
                tells: false,
                inputs: vec![INT],
                results: vec![BOOL, INT],
            })
            .collect(),
        starts: funcs.iter().enumerate().map(start).collect(),
        sources: vec![],
        funcs: firsts
            .into_iter()
            .chain(funcs.into_iter().map(|f| f.1))
            .collect(),
        ..Module::default()
    }
}

fn open(key: i32) -> Func {
    let code = [ins(Op::Int, 1, 0, key), ins(Op::Open, 0, 0, 1), END[0]];
    func(&[], &[ACCOUNT, INT], &code)
}

fn fetches(version: i64, shape: u64) -> Module {
    use Op::{Ask, Int, New, Ret, SetF, SetS};
    let keep = [
        ins(Int, 1, 0, 0),
        ins(Int, 2, 0, 0),
        ins(New, 0, 1, 0),
        ins(Int, 1, 0, 9),
        ins(New, 3, 1, 0),
        ins(SetS, 3, 0, 0),
        ins(New, 0, 1, 0),
        END[0],
    ];
    let fetch = [
        ins(Int, 1, 0, version as i32),
        ins(Int, 2, 0, 0),
        ins(New, 3, 1, 0),
        ins(Int, 6, 0, 0),
        ins(Ask, 4, 0, 0),
        ins(SetF, 3, 5, 1),
        ins(SetS, 3, 0, 1),
        ins(Ret, 4, 0, 0),
    ];
    let of_fetch = [ACCOUNT, INT, INT, RECORD, BOOL, INT, INT];
    let funcs = vec![
        ("1", open(1)),
        ("2", open(2)),
        ("3", func(&[], &[RECORD, INT, INT, RECORD], &keep)),
        ("10", within(&[BOOL, INT], &of_fetch, &fetch)),
    ];
    module(RECORD, shape, funcs, &["7"])
}

fn splits(way: &str) -> Module {
    use Op::{Ask, Close, Current, Int, JumpIf, JumpNot, Move, Quit, Ret, SetS, Together, Undo};
    let close = [
        ins(Current, 0, 0, 1),
        ins(JumpNot, 0, 0, 3),
        ins(Close, 1, 0, 0),
        END[0],
    ];
    let other = [ins(Int, 0, 0, 9), ins(SetS, 0, 0, 0), END[0]];
    let mut event = vec![
        ins(Int, 1, 0, 1),
        ins(SetS, 1, 0, 0),
        ins(Move, 6, 0, 0),
        ins(Move, 7, 0, 0),
        ins(Together, 2, 0, 0),
    ];
    if way == "undone" {
        event.extend([
            ins(JumpIf, 2, 0, 7),
            ins(JumpNot, 4, 0, 9),
            ins(Undo, 0, 0, 0),
            ins(Quit, 0, 0, 0),
        ]);
    }
    event.extend([ins(Int, 1, 0, 4), ins(SetS, 1, 0, 1), END[0]]);
    let part = |number: i32, undo: bool| {
        let mut code = vec![
            ins(Int, 1, 0, number),
            ins(SetS, 1, 0, 0),
            ins(Int, 4, 0, 0),
            ins(Ask, 2, 0, number - 2),
        ];
        if undo {
            code.extend([
                ins(JumpNot, 2, 0, 7),
                ins(Undo, 0, 0, 0),
                ins(Quit, 0, 0, 0),
            ]);
        }
        code.push(ins(Ret, 2, 0, 0));
        within(&[BOOL, INT], &[ACCOUNT, INT, BOOL, INT, INT], &code)
    };
    let of_event = [ACCOUNT, INT, BOOL, INT, BOOL, INT, ACCOUNT, ACCOUNT];
    let funcs = vec![
        ("1", open(1)),
        ("2", func(&[], &[BOOL, ACCOUNT], &close)),
        ("3", func(&[], &[INT], &other)),
        ("4", within(&[], &of_event, &event)),
        ("5", part(2, false)),
        ("6", part(3, way == "inside")),
    ];
    let mut module = module(INT, 0, funcs, &["5", "6"]);
    module.groups = vec![vec![6, 7]];
    module
}

fn checked(what: What) -> Checked {
    let module = match what {
        What::Fetch(version, shape) => fetches(version, shape),
        What::Split(way) => splits(way),
    };
    drip_code::check(module).expect("a good module")
}

struct Phone(Vec<Out>);

impl Outside for Phone {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct Real {
    live: Live<Vm>,
    phone: Phone,
    /// The first value of each state: kind and shape
    states: Vec<(u32, u64)>,
}

impl Real {
    fn new(what: What, saved: Option<Saved>) -> Self {
        let mut phone = Phone(Vec::new());
        let vm = Vm::empty(LIMITS);
        let live = Live::new(vm, checked(what), saved, &mut phone);
        Real {
            live,
            phone,
            states: vec![(0, 0), (1, shape(what))],
        }
    }

    /// 0 is what the made-up steps have before anything is set.
    fn state(&self, scope: u64, kind: u32) -> String {
        // A newer version comes later in the list.
        let first = self.states.iter().rposition(|s| s.0 == kind).unwrap();
        match &self.live.vm.state_values(scope, first as u32).unwrap()[..] {
            [Value::Int(n)] => n.to_string(),
            // The record that nobody may write
            [Value::Nil] => "0".into(),
            [Value::Row(row)] => match self.live.vm.row_values(*row).as_deref() {
                Some([Value::Int(a), Value::Int(b)]) => format!("({a} {b})"),
                _ => panic!("two numbers"),
            },
            other => panic!("what is {other:?}?"),
        }
    }
}

fn shape(what: What) -> u64 {
    match what {
        What::Fetch(_, shape) => shape,
        What::Split(_) => 0,
    }
}

fn or_dash(parts: &[String], between: &str) -> String {
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(between)
    }
}

impl Runs for Real {
    fn start(what: What) -> Self {
        Real::new(what, None)
    }
    fn event(&mut self, scope: u64, func: u32) {
        let start = self.live.vm.name(&func.to_string());
        self.live.event(&mut self.phone, scope, start, Vec::new());
    }
    fn answer(&mut self, call: u64, answer: Option<i64>) {
        let results = vec![
            Value::Bool(answer.is_none()),
            Value::Int(answer.unwrap_or(0)),
        ];
        self.live.answer(&mut self.phone, call, results);
    }
    fn refresh(&mut self, scope: u64, source: u32) {
        let start = self.live.vm.name(&source.to_string());
        self.live.refresh(&mut self.phone, scope, start);
    }
    fn load(&mut self, what: What, now: bool) {
        self.live.load(&mut self.phone, checked(what), now);
        let new = (1, shape(what));
        let stayed = self.phone.0.iter().any(|o| matches!(o, Out::Loaded { .. }));
        if stayed && !self.states.contains(&new) {
            self.states.push(new);
        }
    }
    fn cleanup(&mut self) {
        while self.live.clean(1000) {}
    }
    fn said(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.phone.0)
    }
    fn scopes(&self) -> Vec<(u64, u32)> {
        self.live.scopes().collect()
    }
    fn waits(&self) -> bool {
        self.live.tasks().count() > 0
    }
    fn line(&self, said: &[Out]) -> String {
        let text = |out: &Out| match out {
            Out::Began { task, version } => format!("began {task} {version}"),
            Out::Start {
                call,
                effect,
                inputs,
            } => {
                let effect = self.live.vm.text(*effect);
                assert_eq!(inputs[..], [Value::Int(0)]);
                format!("start {call} {effect} 0")
            }
            Out::Cancel { call } => format!("cancel {call}"),
            Out::Dropped { call } => format!("dropped {call}"),
            Out::Ended { task, end } => match end {
                End::Done => format!("ended {task} done"),
                End::Undone => format!("ended {task} undone"),
                End::Bug => format!("ended {task} bug {:?}", self.live.vm.failure()),
                End::Stopped => format!("ended {task} stopped"),
            },
            Out::Opened { scope } => format!("opened {scope}"),
            Out::Closed { scope } => format!("closed {scope}"),
            Out::Loaded { version } => format!("loaded {version}"),
            Out::Later => "later".into(),
            Out::Joined { task } => format!("joined {task}"),
            Out::Refused => "refused".into(),
            other => format!("{other:?}"),
        };
        let said: Vec<_> = said.iter().map(text).collect();
        let code: Vec<_> = self.live.versions().map(|v| v.to_string()).collect();
        let tasks: Vec<_> = self.live.tasks().map(|(t, v)| format!("{t}@{v}")).collect();
        let name = |kind| if kind == 0 { 12 } else { 10 };
        let state = |(scope, kind)| format!("{scope}.{}={}", name(kind), self.state(scope, kind));
        let state: Vec<_> = self.live.scopes().map(state).collect();
        format!(
            "{} | code {} | tasks {} | {}",
            or_dash(&said, ", "),
            or_dash(&code, " "),
            or_dash(&tasks, " "),
            state.join(" ")
        )
    }
}

/// The interpreter tells nobody the results of an event or why a part failed. So those words are the same here.
fn without_results(text: &str) -> String {
    let mut words = Vec::new();
    for word in text.split(' ') {
        let done = words.last() == Some(&"done") || words.last() == Some(&"done,");
        match word {
            "failed" => words.push("done"),
            "failed," => words.push("done,"),
            _ if done && word.trim_end_matches(',').parse::<i64>().is_ok() => {
                if word.ends_with(',') {
                    *words.last_mut().unwrap() = "done,";
                }
            }
            "record" => {}
            "record," => *words.last_mut().unwrap() = "done,",
            word => words.push(word),
        }
    }
    words.join(" ")
}

#[test]
fn all_orders_are_the_same() {
    let (mut toy, mut real) = (Vec::new(), Vec::new());
    splits_and_fetches::<toy::App>(&mut toy).unwrap();
    splits_and_fetches::<Real>(&mut real).unwrap();
    let toy = String::from_utf8(toy).unwrap();
    let real = String::from_utf8(real).unwrap();
    let mut order = "";
    let mut orders = 0;
    for (left, right) in toy.lines().zip(real.lines()) {
        if left.starts_with("rest") {
            orders += 1;
        }
        if left == right {
            order = left;
        }
        assert_eq!(without_results(left), right, "in {order}");
    }
    assert_eq!(toy.lines().count(), real.lines().count());
    assert_eq!(orders, 2160 + 2880);
}

/// A record of the app and one of the account are there again after a new start. With another type they aren't, but they stay on the
/// phone.
#[test]
fn saved_comes_back() {
    let folder = std::env::temp_dir().join(format!("drip-real-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let start = |shape| {
        Real::new(
            What::Fetch(1, shape),
            Some(Saved::open(&Folders::one(&folder), ToyVault::default()).unwrap()),
        )
    };
    let mut app = start(0);
    for func in [3, 1] {
        app.event(APP, func);
    }
    let account = app.scopes()[1].0;
    app.refresh(account, 10);
    let call = app.said().iter().find_map(|out| match out {
        Out::Start { call, .. } => Some(*call),
        _ => None,
    });
    app.answer(call.unwrap(), Some(5));
    assert_eq!(app.state(account, 1), "(1 5)");
    drop(app);
    for (shape, of_app, wanted) in [(1, "0", "0"), (0, "(9 0)", "(1 5)")] {
        let mut app = start(shape);
        app.event(APP, 1);
        assert_eq!(app.state(APP, 0), of_app);
        assert_eq!(app.state(app.scopes()[1].0, 1), wanted);
    }
    std::fs::remove_dir_all(folder).unwrap();
}
