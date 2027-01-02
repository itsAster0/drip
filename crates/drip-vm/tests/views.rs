//! What a run tells an engine with screens, what it reads, and the values that the engine keeps.

use drip_code::border::{self, Cell, Engine, Interpreter, More, Rest};
use drip_code::views::{Draws, Hears, Held, Told};
use drip_code::{
    Effect, Func, FuncCase, Input, Ins, Module, Op, Place, Record, ScopeState, Start, Tell, To,
    Type, Values, check,
};
use drip_vm::{Limits, Vm};

const INT: u16 = 0;
const TEXT: u16 = 1;
const COURSE: u16 = 2;
const FUNCTION: u16 = 3;
const COURSES: u16 = 4;
const NAMES: u16 = 5;

fn i(op: Op, a: u8, b: u8, c: u8, k: i32) -> Ins {
    Ins { op, a, b, c, k }
}

fn func(inputs: u8, results: &[u16], regs: &[u16], code: &[Ins]) -> Func {
    Func {
        inputs,
        lent: vec![false; inputs.into()],
        results: results.into(),
        regs: regs.into(),
        code: code.into(),
        pauses: false,
        sets: false,
        inside: false,
    }
}

/// All of the inputs are in registers.
fn tell(effect: u32, types: &[u16]) -> Tell {
    let input = |(&ty, at)| Input {
        at,
        ty,
        given: None,
    };
    Tell {
        to: To::Effect(effect),
        inputs: types.iter().zip(0..).map(input).collect(),
    }
}

/// A list with one row: it tells its name, and a function that took the course along.
fn module() -> Module {
    let effect = |name: &str| Effect {
        name: name.into(),
        tells: true,
        inputs: vec![],
        results: vec![],
    };
    let start = |name: &str, func| Start {
        name: name.into(),
        func,
        after: false,
        every: false,
    };
    let record = |name: &str, fields: &[u16]| Record {
        name: name.into(),
        fields: fields.into(),
    };
    Module {
        types: vec![
            Type::Int,
            Type::Text,
            Type::Record(0),
            Type::Func(0),
            Type::List(COURSE),
            Type::List(TEXT),
        ],
        records: vec![
            record("Course { name: text, total: int }", &[TEXT, INT]),
            record("", &[INT, COURSE]),
        ],
        values: vec![Values {
            name: "() -> nil".into(),
            inputs: vec![],
            lent: vec![],
            results: vec![],
            cases: vec![
                FuncCase {
                    func: 4,
                    takes: Some(1),
                },
                FuncCase {
                    func: 5,
                    takes: None,
                },
                FuncCase {
                    func: 4,
                    takes: Some(1),
                },
            ],
        }],
        states: vec![ScopeState {
            scope: 0,
            name: "courses".into(),
            means: String::new(),
            saved: None,
            private: false,
            place: Place::Files,
            first: 0,
        }],
        effects: vec![
            effect("draw.text"),
            effect("draw.button"),
            effect("list"),
            effect("names"),
        ],
        tells: vec![
            tell(0, &[INT, TEXT]),
            tell(1, &[FUNCTION]),
            tell(2, &[COURSES]),
            tell(3, &[NAMES]),
        ],
        starts: vec![
            start("list", 1),
            start("row", 2),
            start("words", 3),
            start("others", 6),
        ],
        texts: vec!["Physics".into(), "Maths".into(), "!".into()],
        funcs: vec![
            // Two courses
            func(
                0,
                &[COURSES],
                &[COURSES, TEXT, INT, COURSE],
                &[
                    i(Op::NewL, 0, 0, 0, 0),
                    i(Op::Text, 1, 0, 0, 0),
                    i(Op::Int, 2, 0, 0, 3),
                    i(Op::New, 3, 1, 0, 0),
                    i(Op::Push, 0, 3, 0, 0),
                    i(Op::Text, 1, 0, 0, 1),
                    i(Op::New, 3, 1, 0, 0),
                    i(Op::Push, 0, 3, 0, 0),
                    i(Op::Ret, 0, 0, 0, 0),
                ],
            ),
            // Tells all of them
            func(
                0,
                &[],
                &[INT, COURSES],
                &[
                    i(Op::GetS, 1, 0, 0, 0),
                    i(Op::Tell, 0, 0, 0, 2),
                    i(Op::Ret, 0, 0, 0, 0),
                ],
            ),
            // One course: `text(5, course.name + "!")`, and a button
            func(
                1,
                &[],
                &[COURSE, INT, INT, TEXT, TEXT, INT, FUNCTION, INT, COURSE],
                &[
                    i(Op::Int, 2, 0, 0, 5),
                    i(Op::GetF, 3, 0, 0, 0),
                    i(Op::Text, 4, 0, 0, 2),
                    i(Op::Join, 3, 3, 4, 0),
                    i(Op::Tell, 1, 0, 0, 0),
                    i(Op::Int, 7, 0, 0, 9),
                    i(Op::Move, 8, 0, 0, 0),
                    i(Op::NewF, 6, 7, 0, 0),
                    i(Op::Tell, 5, 0, 0, 1),
                    i(Op::Ret, 0, 0, 0, 0),
                ],
            ),
            // A new list of texts each time
            func(
                0,
                &[],
                &[INT, NAMES, TEXT, TEXT],
                &[
                    i(Op::NewL, 1, 0, 0, 0),
                    i(Op::Text, 2, 0, 0, 0),
                    i(Op::Text, 3, 0, 0, 2),
                    i(Op::Join, 2, 2, 3, 0),
                    i(Op::Push, 1, 2, 0, 0),
                    i(Op::Tell, 0, 0, 0, 3),
                    i(Op::Ret, 0, 0, 0, 0),
                ],
            ),
            func(2, &[], &[INT, COURSE], &[i(Op::Ret, 0, 0, 0, 0)]),
            func(0, &[], &[], &[i(Op::Ret, 0, 0, 0, 0)]),
            // The same course for another function, and then one that takes nothing
            func(
                1,
                &[],
                &[COURSE, INT, FUNCTION, INT, COURSE],
                &[
                    i(Op::Int, 3, 0, 0, 9),
                    i(Op::Move, 4, 0, 0, 0),
                    i(Op::NewF, 2, 3, 0, 2),
                    i(Op::Tell, 1, 0, 0, 1),
                    i(Op::NewF, 2, 0, 0, 1),
                    i(Op::Tell, 1, 0, 0, 1),
                    i(Op::Ret, 0, 0, 0, 0),
                ],
            ),
        ],
        ..Module::default()
    }
}

#[derive(Default)]
struct Screen {
    told: Vec<(u32, String)>,
    kept: Vec<Held>,
    read: Vec<Cell>,
}

impl Hears for Screen {
    const READS: bool = true;
    fn reads(&mut self, cell: Cell) {
        self.read.push(cell);
    }
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = (u16, Told<'_>)>) {
        for (at, input) in inputs {
            if let Told::Held(kept) = input {
                self.kept.push(kept);
            } else {
                self.told.push((effect, format!("{at}: {input:?}")));
            }
        }
    }
    fn held(&self, each: &mut dyn FnMut(Held)) {
        self.kept.iter().copied().for_each(each);
    }
}

impl Engine for Screen {
    fn noted(&self, _: Cell) -> bool {
        true
    }
    fn changes(&mut self, _: Cell, _: u64, _: Option<More>) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&border::Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(border::Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

fn vm() -> (Vm, Screen) {
    let limits = Limits {
        steps: 1000,
        depth: 10,
        copies: 1000,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let (mut vm, mut screen) = (Vm::empty(limits), Screen::default());
    vm.always_clean(Some(1));
    vm.load(1, check(module()).unwrap());
    assert!(vm.open(border::APP, 0, 0, 0, &mut screen));
    (vm, screen)
}

fn draw(vm: &mut Vm, screen: &mut Screen, start: &str, held: &[Held]) {
    let start = vm.name(start);
    assert!(vm.begin_held(7, 1, start, border::APP, held, vec![]));
    assert_eq!(Interpreter::run(vm, 7, &mut 0, screen), Rest::Done);
    vm.free(7);
}

#[test]
fn a_row_is_told_without_a_pause() {
    let (mut vm, mut screen) = vm();
    draw(&mut vm, &mut screen, "list", &[]);
    assert_eq!(screen.read, [Cell::State { scope: 1, value: 0 }]);
    let mut rows = vec![];
    vm.items(screen.kept[0], &mut |row, number| rows.push((row, number)));
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].1, rows[1].1);

    screen.read.clear();
    draw(&mut vm, &mut screen, "row", &[rows[1].0]);
    let name = vm.name("draw.text");
    let told = [
        (name, "0: Int(5)".into()),
        (name, "1: Text(\"Maths!\")".into()),
    ];
    assert_eq!(screen.told, told);
    let row = rows[1].0.value as u32;
    assert_eq!(screen.read, [Cell::Field { column: 0, row }]);
}

#[test]
fn what_took_the_same_along_is_alike() {
    let (mut vm, mut screen) = vm();
    draw(&mut vm, &mut screen, "list", &[]);
    let mut rows = vec![];
    vm.items(screen.kept[0], &mut |row, _| rows.push(row));
    for row in [0, 0, 1] {
        draw(&mut vm, &mut screen, "row", &[rows[row]]);
    }
    let [first, again, other] = screen.kept[1..] else {
        panic!("three buttons")
    };
    assert_ne!(first.value, again.value);
    assert!(vm.alike(first, again));
    assert!(!vm.alike(first, other));
    draw(&mut vm, &mut screen, "others", &[rows[0]]);
    draw(&mut vm, &mut screen, "others", &[rows[0]]);
    let [another, nothing, _, again] = screen.kept.split_off(4)[..] else {
        panic!("twice two buttons")
    };
    for (a, b) in [(first, another), (first, nothing), (nothing, first)] {
        assert!(!vm.alike(a, b));
    }
    // What takes nothing is the number of the function and nothing more.
    assert_eq!(nothing.value, again.value);
    assert!(vm.alike(nothing, again));
    // Both have fields that say the same or not, but these are records of the source.
    assert!(!vm.alike(rows[0], rows[1]));

    for _ in 0..2 {
        draw(&mut vm, &mut screen, "words", &[]);
    }
    assert_ne!(screen.kept[4].value, screen.kept[5].value);
    assert!(vm.alike(screen.kept[4], screen.kept[5]));
}

#[test]
fn cleanup_leaves_what_the_engine_keeps() {
    let (mut vm, mut screen) = vm();
    draw(&mut vm, &mut screen, "words", &[]);
    let words = screen.kept[0];
    for _ in 0..50 {
        let mut other = Screen {
            kept: vec![words],
            ..Screen::default()
        };
        draw(&mut vm, &mut other, "words", &[]);
        while Interpreter::clean(&mut vm, 100, &screen) {}
    }
    let mut numbers = vec![];
    vm.items(words, &mut |_, number| numbers.push(number));
    draw(&mut vm, &mut screen, "words", &[]);
    vm.items(screen.kept[1], &mut |_, number| {
        assert_eq!(number, numbers[0])
    });
}

#[test]
fn a_start_only_takes_kept_values_of_its_types() {
    let (mut vm, mut screen) = vm();
    draw(&mut vm, &mut screen, "list", &[]);
    let row = vm.name("row");
    assert!(!vm.begin_held(8, 1, row, border::APP, &[screen.kept[0]], vec![]));
    assert!(!vm.begin_held(8, 1, row, border::APP, &[], vec![]));
}

/// A record that the compiler made can hold itself. Its number has an end, and two such rows are apart when they differ
/// near the start.
#[test]
fn a_row_that_leads_to_itself_has_a_number() {
    const NODE: u16 = 1;
    const NODES: u16 = 2;
    let mut module = module();
    module.types = vec![Type::Int, Type::Record(0), Type::List(NODE)];
    module.records = vec![Record {
        name: String::new(),
        fields: vec![INT, NODE],
    }];
    (module.states, module.texts, module.values) = (vec![], vec![], vec![]);
    module.effects = vec![Effect {
        name: "list".into(),
        tells: true,
        inputs: vec![],
        results: vec![],
    }];
    module.tells = vec![tell(0, &[NODES])];
    module.starts.truncate(1);
    module.starts[0].func = 0;
    let node = |n| {
        [
            i(Op::Int, 2, 0, 0, n),
            i(Op::NoRow, 3, 0, 0, 0),
            i(Op::New, 4, 2, 0, 0),
            i(Op::SetF, 4, 4, 0, 1),
            i(Op::Push, 1, 4, 0, 0),
        ]
    };
    let ask = [i(Op::Tell, 0, 0, 0, 0), i(Op::Ret, 0, 0, 0, 0)];
    let code = [&[i(Op::NewL, 1, 0, 0, 0)][..], &node(1), &node(2), &ask].concat();
    let tells = func(0, &[], &[INT, NODES, INT, NODE, NODE], &code);
    module.funcs = vec![Func {
        sets: true,
        ..tells
    }];
    let limits = Limits {
        steps: 1000,
        depth: 10,
        copies: 1000,
        bytes: 1 << 20,
        event: 1 << 16,
    };
    let (mut vm, mut screen) = (Vm::empty(limits), Screen::default());
    vm.load(1, check(module).unwrap());
    assert!(vm.open(border::APP, 0, 0, 0, &mut screen));
    draw(&mut vm, &mut screen, "list", &[]);
    let mut numbers = vec![];
    for _ in 0..2 {
        vm.items(screen.kept[0], &mut |_, number| numbers.push(number));
    }
    assert_eq!(numbers[..2], numbers[2..]);
    assert_ne!(numbers[0], numbers[1]);
}
