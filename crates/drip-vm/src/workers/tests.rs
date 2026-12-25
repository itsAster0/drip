use super::*;
use drip_code::{Effect, Func, Ins, Module, Op, Start, Type, check};
use std::sync::mpsc::{Receiver, channel};

const LIMITS: Limits = Limits {
    steps: 200_000,
    depth: 20,
    copies: 10_000,
    bytes: 1 << 20,
    event: 9 << 10,
};

const TEXT: u16 = 0;
const TEXTS: u16 = 1;
const INT: u16 = 2;

/// Three starts that take a list of texts and give it back: `same` at once, `loop` never, and `bug` never too.
fn works() -> Arc<Checked> {
    let i = |op, a, b, k| Ins { op, a, b, c: 0, k };
    let gives = [i(Op::Ask, 0, 0, 0), i(Op::Ret, 0, 0, 0)];
    let func = |code: &[Ins]| Func {
        inputs: 1,
        lent: vec![false],
        results: vec![],
        regs: vec![TEXTS, INT, INT],
        code: [code, &gives].concat(),
        pauses: true,
        sets: false,
        inside: false,
    };
    // `a` counts up to `b`, and then from the start again.
    let forever = [
        i(Op::Int, 1, 0, 0),
        i(Op::Int, 2, 0, 1000),
        i(Op::Loop, 1, 2, 0),
        i(Op::Jump, 0, 0, -3),
    ];
    let start = |(name, func): (&str, u32)| Start {
        name: format!("{WORKER}{name}"),
        func,
        after: false,
        every: false,
    };
    let module = Module {
        types: vec![Type::Text, Type::List(TEXT), Type::Int],
        effects: vec![Effect {
            name: WORKER_GAVE.into(),
            tells: false,
            inputs: vec![TEXTS],
            results: vec![],
        }],
        starts: [("same", 0), ("loop", 1), ("bug", 2)].map(start).into(),
        funcs: vec![func(&[]), func(&forever), func(&[i(Op::Stop, 0, 0, 7)])],
        ..Module::default()
    };
    Arc::new(check(module).unwrap())
}

fn call(call: u64, start: &str, inputs: &[&str]) -> Call {
    let texts = inputs.iter().map(|&it| Value::Text(it.into()));
    Call {
        call,
        version: 0,
        module: works(),
        start: format!("{WORKER}{start}"),
        inputs: vec![Value::List(texts.collect())],
    }
}

fn workers(change: impl FnOnce(&mut Config)) -> (Workers, Receiver<Done>) {
    let mut config = Config {
        threads: 2,
        ..Config::new(LIMITS)
    };
    change(&mut config);
    let (tells, hears) = channel();
    let sink = Arc::new(move |done| _ = tells.send(done));
    (Workers::new(config, sink), hears)
}

/// Each thread has the sink until it ends, so this returns after the last one. Miri wants none left at the end.
fn end(workers: Workers, hears: Receiver<Done>) {
    let shared = workers.0.shared.clone();
    drop(workers);
    for done in hears {
        drop(done);
    }
    thread::sleep(Duration::from_millis(5));
    assert_eq!(shared.held(), 0, "all of it was given back");
}

fn bug(done: &Done) -> Bug {
    done.result.as_ref().expect_err("it has a bug").bug
}

#[test]
fn what_goes_there_comes_back_and_nothing_stays() {
    let (workers, hears) = workers(|_| ());
    assert_eq!((workers.threads(), workers.held()), (0, 0));
    for number in 0..6 {
        workers.start(call(number, "same", &["one", &"two ".repeat(700)]));
    }
    let mut came: Vec<u64> = Vec::new();
    for done in hears.iter().take(6) {
        came.push(done.call);
        let sent = call(0, "same", &["one", &"two ".repeat(700)]).inputs;
        assert_eq!(done.result.as_ref().unwrap(), &sent);
        assert!(
            workers.held() >= size(&sent),
            "the copy counts until the app has it"
        );
    }
    came.sort_unstable();
    assert_eq!(came, [0, 1, 2, 3, 4, 5]);
    assert!((1..=2).contains(&workers.threads()));
    end(workers, hears);
}

#[test]
fn a_bug_ends_only_its_own_call() {
    let (workers, hears) = workers(|it| it.threads = 1);
    workers.start(call(1, "bug", &[]));
    workers.start(call(2, "loop", &[]));
    workers.start(call(3, "unknown", &[]));
    workers.start(call(4, "same", &[]));
    let done: Vec<Done> = hears.iter().take(4).collect();
    assert_eq!((done[0].call, bug(&done[0])), (1, Bug::Stop(7)));
    assert_eq!(done[0].result.as_ref().unwrap_err().places[0].func, 2);
    assert_eq!((done[1].call, bug(&done[1])), (2, Bug::Time));
    assert_eq!((done[2].call, bug(&done[2])), (3, Bug::Stop(0)));
    assert!(done[3].result.is_ok());
    drop(done);
    end(workers, hears);
}

/// Without a limit on steps, only cancelling ends it.
fn endless(config: &mut Config) {
    config.limits.steps = u64::MAX >> 1;
}

#[test]
fn nobody_hears_of_a_call_that_was_cancelled() {
    let (workers, hears) = workers(|it| {
        endless(it);
        it.threads = 1;
        it.piece = 500;
    });
    workers.start(call(1, "loop", &["a"]));
    workers.start(call(2, "same", &["b"]));
    workers.start(call(3, "same", &["c"]));
    // One runs, or waits as the other does.
    workers.cancel(2);
    workers.cancel(1);
    assert_eq!(hears.recv().unwrap().call, 3);
    end(workers, hears);
}

#[test]
fn an_app_that_goes_leaves_no_thread_behind() {
    let (workers, hears) = workers(|it| {
        endless(it);
        it.piece = 500;
    });
    for number in 0..5 {
        workers.start(call(number, "loop", &["a"]));
    }
    while workers.0.lock().running.len() < 2 {
        thread::yield_now();
    }
    end(workers, hears);
}

#[test]
fn a_warm_thread_doesnt_keep_the_next_call_from_another_one() {
    let (workers, hears) = workers(|it| {
        endless(it);
        it.piece = 500;
    });
    workers.start(call(1, "same", &[]));
    assert_eq!(hears.recv().unwrap().call, 1);
    while workers.0.lock().idle == 0 {
        thread::yield_now();
    }
    // The first of these never ends, so the other one needs a thread of its own.
    workers.start(call(2, "loop", &[]));
    workers.start(call(3, "same", &[]));
    assert_eq!(hears.recv().unwrap().call, 3);
    end(workers, hears);
}

#[test]
fn too_many_and_too_much_are_bugs() {
    let (workers, hears) = workers(|it| {
        endless(it);
        (it.threads, it.waiting, it.piece) = (1, 1, 500);
    });
    workers.start(call(1, "loop", &[]));
    while workers.0.lock().running.is_empty() {
        thread::yield_now();
    }
    workers.start(call(2, "same", &[]));
    workers.start(call(3, "same", &[]));
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (3, Bug::Time));
    workers.cancel(2);
    workers.start(call(4, "same", &[&"x".repeat(LIMITS.bytes)]));
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (4, Bug::Memory));
    end(workers, hears);
}

#[test]
fn a_thread_without_work_ends_and_another_one_begins() {
    let (workers, hears) = workers(|it| it.idle = Duration::from_millis(1));
    for number in 0..2 {
        workers.start(call(number, "same", &["a"]));
        assert_eq!(hears.recv().unwrap().call, number);
        while workers.threads() > 0 {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(workers.held(), 0);
    }
    end(workers, hears);
}
