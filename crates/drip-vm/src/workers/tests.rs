use super::*;
use drip_code::border::Value;
use drip_code::pack::{ListSpan, Packed, PackedType};
use drip_code::{Effect, Func, Ins, Module, Op, Start, Type, check};
use std::sync::mpsc::{Receiver, channel};

const LIMITS: Limits = Limits {
    steps: 200_000,
    depth: 20,
    copies: 1 << 20,
    bytes: 1 << 20,
    event: 9 << 10,
};

/// So many threads mean that the phone gives none.
pub const NO_THREAD: usize = usize::MAX;
/// The start whose call panics.
pub const PANICS: &str = "panics";

const TEXT: u16 = 0;
const TEXTS: u16 = 1;
const INT: u16 = 2;
const INTS: u16 = 3;

/// Starts that take a list of texts and give it back: `same` at once, `makes` with 300 more, and `loop`, `bug` and `sorts` never. `sorts` sorts
/// it before it goes round and round, which is one instruction with many steps.
fn works() -> Arc<Checked> {
    let i = |op, a, b, k| Ins { op, a, b, c: 0, k };
    // Its input comes after a place for the way back.
    let gives = [
        i(Op::Take, 6, 0, 0),
        i(Op::Ask, 5, 0, 0),
        i(Op::Ret, 0, 0, 0),
    ];
    let func = |code: &[Ins]| Func {
        inputs: 1,
        lent: vec![false],
        results: vec![],
        regs: vec![TEXTS, INT, INT, INTS, TEXT, INT, TEXTS],
        code: [code, &gives].concat(),
        pauses: true,
        sets: false,
        inside: false,
    };
    // Counts to 1000, and then from the start again. `at` is where this stands.
    let forever = |at| {
        [
            i(Op::Int, 1, 0, 0),
            i(Op::Int, 2, 0, 1000),
            i(Op::Loop, 1, 2, at + 2),
            i(Op::Back, 0, 0, at),
        ]
    };
    let makes = [
        i(Op::Int, 1, 0, 0),
        i(Op::Int, 2, 0, 300),
        i(Op::IntT, 4, 1, 0),
        i(Op::Push, 0, 4, 0),
        i(Op::Loop, 1, 2, 2),
    ];
    let sorts = [&[i(Op::SortL, 3, 0, 0)], &forever(1)[..]].concat();
    let start = |(name, func): (&str, u32)| Start {
        name: format!("{WORKER}{name}"),
        func,
        after: false,
        every: false,
    };
    let module = Module {
        types: vec![Type::Text, Type::List(TEXT), Type::Int, Type::List(INT)],
        effects: vec![Effect {
            name: WORKER_GAVE.into(),
            tells: false,
            inputs: vec![TEXTS],
            results: vec![],
        }],
        starts: [
            ("same", 0),
            ("loop", 1),
            ("bug", 2),
            ("sorts", 3),
            ("makes", 4),
        ]
        .map(start)
        .into(),
        funcs: vec![
            func(&[]),
            func(&forever(0)),
            func(&[i(Op::Stop, 0, 0, 7)]),
            func(&sorts),
            func(&makes),
        ],
        ..Module::default()
    };
    Arc::new(check(module).unwrap())
}

fn pack_texts(inputs: &[&str]) -> Packed {
    let mut texts = Vec::new();
    let mut text_ends = vec![0u32];
    let mut words = vec![0u64];
    let mut lists = Vec::new();
    if !inputs.is_empty() {
        words[0] = 1;
        lists.push(ListSpan {
            start: 1,
            len: inputs.len() as u32,
        });
        for &s in inputs {
            if s.is_empty() {
                words.push(0);
            } else {
                texts.extend_from_slice(s.as_bytes());
                text_ends.push(texts.len() as u32);
                words.push((text_ends.len() - 1) as u64);
            }
        }
    }
    Packed {
        words,
        texts,
        text_ends,
        lists,
        maps: Vec::new(),
        tables: Vec::new(),
        types: vec![PackedType::List(1), PackedType::Text],
        field_types: Vec::new(),
        roots: vec![0],
    }
}

fn call(call: u64, start: &str, inputs: &[&str]) -> Call {
    Call {
        call,
        version: 0,
        module: works(),
        start: format!("{WORKER}{start}"),
        inputs: Ok(Box::new(pack_texts(inputs))),
        limits: None,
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
        let sent = pack_texts(&["one", &"two ".repeat(700)]);
        assert_eq!(done.result.as_deref().unwrap(), &sent);
        assert!(
            workers.held() >= sent.bytes(),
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

/// The moment between a call and the thread that wakes for it is too short to meet with a real thread, so here the pool only believes in one.
#[test]
fn a_thread_that_wakes_counts_for_one_call() {
    let (workers, hears) = workers(endless);
    {
        let mut state = workers.0.lock();
        (state.threads, state.idle) = (1, 1);
    }
    workers.start(call(1, "loop", &[]));
    assert_eq!(workers.threads(), 1);
    workers.start(call(2, "loop", &[]));
    assert_eq!(workers.threads(), 2);
    {
        let mut state = workers.0.lock();
        state.threads -= 1;
        state.idle -= 1;
    }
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

/// What a task made stays good while it rests in the middle, also when another one needs the memory of the event.
#[test]
fn two_tasks_take_turns_in_pieces() {
    let (first, second) = (call(1, "makes", &["a"]), call(2, "makes", &["b"]));
    let mut vm = Vm::empty(LIMITS);
    vm.load(0, (*first.module).clone());
    assert!(vm.open(APP, 0, 0, 0, &mut Log::default()));
    let start = vm.name(&first.start);
    let mut waits = Vec::new();
    for call in [first, second] {
        let inputs = call.inputs.unwrap();
        vm.begin_packed(call.call, 0, start, &inputs).unwrap();
        waits.push((call.call, 0));
    }
    while !waits.is_empty() {
        waits.retain_mut(|(task, used)| {
            let rest = vm.run_some(*task, 40, used, &mut Log::default());
            rest.is_none()
        });
    }
    assert_eq!(vm.failures(), []);
    for (task, begins) in [(1, "a"), (2, "b")] {
        let made = (0..300).map(|it| Value::Text(it.to_string()));
        let all = [Value::Text(begins.into())].into_iter().chain(made);
        assert_eq!(vm.asked(task), [Value::List(all.collect())]);
    }
}

/// The pieces after a long instruction are as short as before it.
#[test]
fn a_long_instruction_doesnt_hold_up_a_cancel() {
    let config = Config {
        piece: 500,
        ..Config::new(LIMITS)
    };
    let mut asked = 0;
    let texts = vec!["x".repeat(1 << 10); 64];
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let call = call(1, "sorts", &texts);
    let mut ready = Ready::new(&call, config, Shared::new(LIMITS.bytes)).unwrap();
    let room = Room(ready.shared.clone(), 0);
    let done = ready.run(call, room, &mut || {
        asked += 1;
        asked < 20
    });
    // With all its steps in one piece it would have come to the limit and given a bug.
    assert!(done.is_none());
    assert_eq!(asked, 20);
}

#[test]
fn a_thread_without_work_holds_little() {
    let (workers, hears) = workers(|it| {
        it.threads = 1;
        it.limits.bytes = 16 << 20;
    });
    workers.start(call(1, "same", &["a"]));
    drop(hears.recv().unwrap());
    let fresh = workers.held();
    workers.start(call(2, "same", &[&"x".repeat(4 << 20)]));
    let done = hears.recv().unwrap();
    assert!(done.result.is_ok());
    drop(done);
    assert!(
        workers.held() <= fresh + SPARE,
        "{} after {fresh}",
        workers.held()
    );
    end(workers, hears);
}

/// It counts once while it goes over, and again only when it comes back.
#[test]
fn what_takes_more_than_half_of_the_room_still_goes_there() {
    let (workers, hears) = workers(|it| it.limits.bytes = 4 << 20);
    let text = "x".repeat(5 << 19);
    workers.start(call(1, "same", &[&text]));
    let done = hears.recv().unwrap();
    assert!(done.result.is_ok(), "{:?}", done.result.err());
    drop(done);
    end(workers, hears);
}

#[test]
fn a_panic_is_a_bug_of_its_call_and_the_thread_goes_on() {
    let (workers, hears) = workers(|it| it.threads = 1);
    workers.start(call(1, PANICS, &[]));
    workers.start(call(2, "same", &[]));
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (1, Bug::Stop(0)));
    drop(done);
    assert!(hears.recv().unwrap().result.is_ok());
    end(workers, hears);
}

#[test]
fn a_phone_without_a_thread_is_a_bug_and_no_crash() {
    let (workers, hears) = workers(|it| it.threads = NO_THREAD);
    workers.start(call(1, "same", &[]));
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (1, Bug::Memory));
    drop(done);
    assert_eq!(workers.threads(), 0);
    end(workers, hears);
}

#[test]
fn an_app_that_goes_waits_for_no_thread() {
    static OPEN: Mutex<bool> = Mutex::new(false);
    static OPENS: Condvar = Condvar::new();
    let (workers, hears) = workers(|it| {
        // The thread stands here until the app is gone. If that waited for the thread, neither would ever end.
        it.begins = || drop(OPENS.wait_while(OPEN.lock().unwrap(), |it| !*it).unwrap());
    });
    workers.start(call(1, "same", &["a"]));
    let shared = workers.0.shared.clone();
    drop(workers);
    *OPEN.lock().unwrap() = true;
    OPENS.notify_all();
    assert!(hears.recv().is_err(), "nobody hears of it");
    thread::sleep(Duration::from_millis(5));
    assert_eq!(shared.held(), 0);
}

#[test]
fn a_release_sets_the_worker_count_memory_and_waiting_calls() {
    let settings = drip_code::settings::Settings {
        pool: 20 << 20,
        workers: 1,
        waiting: 9,
        steps: 15_000_000,
        ..Default::default()
    };
    let config = Config::for_app(LIMITS, settings);
    assert_eq!(
        (
            config.limits.bytes,
            config.threads,
            config.waiting,
            config.limits.steps
        ),
        (20 << 20, 1, 9, 15_000_000)
    );
}

#[test]
fn per_call_limits_bound_steps_and_memory_and_keep_thread_healthy() {
    let (workers, hears) = workers(|it| {
        it.threads = 1;
        it.limits.steps = 200_000;
        it.limits.bytes = 4 << 20;
    });
    // `makes` loops 300 times; with a 50-step per-call limit it must fail with Bug::Time.
    let mut tight_steps = call(1, "makes", &[]);
    tight_steps.limits = Some(Limits {
        steps: 50,
        ..LIMITS
    });
    assert!(workers.try_start(tight_steps).is_ok());
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (1, Bug::Time));
    drop(done);

    // Same thread still runs normal calls with default limits afterwards.
    assert!(workers.try_start(call(2, "makes", &[])).is_ok());
    let done = hears.recv().unwrap();
    assert_eq!(done.call, 2);
    assert!(done.result.is_ok(), "{:?}", done.result.err());
    drop(done);

    // Per-call memory limit smaller than what `makes` allocates fails with Bug::Memory.
    let mut tight_mem = call(3, "makes", &[]);
    tight_mem.limits = Some(Limits {
        bytes: 4096,
        event: 4096,
        ..LIMITS
    });
    assert!(workers.try_start(tight_mem).is_ok());
    let done = hears.recv().unwrap();
    assert_eq!((done.call, bug(&done)), (3, Bug::Memory));
    drop(done);

    // Still healthy afterwards.
    assert!(workers.try_start(call(4, "same", &["ok"])).is_ok());
    assert!(hears.recv().unwrap().result.is_ok());
    end(workers, hears);
}

#[test]
fn try_start_reports_queue_full_and_memory_distinctly() {
    let (workers, hears) = workers(|it| {
        it.threads = 1;
        it.waiting = 1;
        endless(it);
        it.piece = 500;
        it.limits.bytes = 1 << 20;
    });
    // Inputs exceeding per-call memory limit fail immediately with StartError::Memory.
    let mut too_big = call(1, "same", &[&"x".repeat(4096)]);
    too_big.limits = Some(Limits {
        bytes: 1024,
        ..LIMITS
    });
    assert_eq!(workers.try_start(too_big), Err(StartError::Memory));

    // Fill thread + 1 waiting slot with `loop`, next call gets QueueFull.
    assert!(workers.try_start(call(2, "loop", &[])).is_ok());
    while workers.0.lock().running.is_empty() {
        thread::yield_now();
    }
    assert!(workers.try_start(call(3, "loop", &[])).is_ok());
    assert_eq!(
        workers.try_start(call(4, "same", &[])),
        Err(StartError::QueueFull)
    );
    workers.cancel(2);
    workers.cancel(3);
    end(workers, hears);
}

#[test]
fn bounded_inputs_and_logs_do_not_grow_past_the_call() {
    let (workers, hears) = workers(|it| it.threads = 1);
    let mut request = call(1, "same", &[&"x".repeat(2500)]);
    request.limits = Some(Limits {
        bytes: 4096,
        ..LIMITS
    });
    workers.try_start(request).unwrap();
    assert_eq!(bug(&hears.recv().unwrap()), Bug::Memory);
    workers.try_start(call(2, "same", &["ok"])).unwrap();
    assert!(hears.recv().unwrap().result.is_ok());
    end(workers, hears);

    let mut log = Log {
        names: [1, 2, 3],
        left: 256,
        ..Log::default()
    };
    log.tells(2, &mut [(0, Told::Text("outer"))].into_iter());
    log.tells(2, &mut [(0, Told::Text(&"x".repeat(512)))].into_iter());
    log.tells(3, &mut std::iter::empty());
    log.tells(3, &mut std::iter::empty());
    log.tells(1, &mut [(0, Told::Text(&"x".repeat(512)))].into_iter());
    assert!(matches!(&log.lines[..], [Line::Took(name, _)] if name == "outer"));
    assert_eq!(log.left_out, 2);
}
