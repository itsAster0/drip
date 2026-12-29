use drip_code::{Checked, Module, OPS, Op, Type, check, decode, encode};
use drip_fuzz::{Seen, Simple, damage, moved, random_module, random_tasks};
use drip_vm::{Failure, Limits, Vm};

/// The normal test run is slow code, and only makes sure that nothing broke.
const fn many(release: u64) -> u64 {
    if cfg!(debug_assertions) {
        release / 10
    } else {
        release
    }
}

#[test]
fn random_modules_pass_the_check_and_reach_every_op() {
    let mut seen = [0_u64; Op::COUNT as usize];
    let (mut nested, mut functions, mut records) = (0, 0, 0);
    let seeds = many(100_000);
    for seed in 0..seeds {
        let tasks = seed % 2 == 1;
        let m = if tasks {
            moved(random_tasks(seed, seed))
        } else {
            random_module(seed)
        };
        assert!(tasks || m.funcs[0].inputs == 0);
        for ins in m.funcs.iter().flat_map(|f| &f.code) {
            seen[ins.op as usize] += 1;
        }
        let holds_more = |t: u16| matches!(m.types[usize::from(t)], Type::List(_) | Type::Map(..));
        nested += u64::from(m.types.iter().any(|t| match *t {
            Type::List(inner) | Type::Map(_, inner) => holds_more(inner),
            _ => false,
        }));
        functions += u64::from(m.funcs.len() > 1);
        records += u64::from(m.records.len() > 1);
        if let Err(refused) = check(m) {
            panic!("seed {seed}: {refused:?}");
        }
    }
    let never: Vec<Op> = OPS
        .into_iter()
        .filter(|&op| seen[op as usize] == 0)
        .collect();
    let least = OPS.into_iter().min_by_key(|&op| seen[op as usize]).unwrap();
    println!(
        "{seeds} modules never have {never:?}; least often {least:?}, {}",
        seen[least as usize]
    );
    println!(
        "lists or maps inside each other {nested}, more functions {functions}, more records {records}"
    );
    assert_eq!(never, []);
    assert!(nested > seeds / 4 && functions > seeds / 2 && records > seeds / 2);
}

#[test]
fn a_seed_always_gives_the_same_and_bytes_give_it_back() {
    for seed in 0..many(50_000) {
        let bytes = encode(&random_module(seed));
        assert_eq!(bytes, encode(&random_module(seed)));
        // Compared as bytes, because not-a-number isn't equal to itself.
        assert_eq!(bytes, encode(&decode(&bytes).unwrap()), "seed {seed}");
        assert_eq!(damage(&bytes, seed), damage(&bytes, seed));
    }
}

/// What function 0 gives, with this much room for an event. With `work` it cleans up all the time, in pieces of this much. With `least` a
/// loop takes many rows at a time from so many on. It rests after each `piece` steps.
fn run(
    module: &Checked,
    event: usize,
    work: Option<usize>,
    least: Option<usize>,
    piece: u64,
) -> Result<Vec<String>, Failure> {
    let limits = Limits {
        steps: 10_000,
        depth: 200,
        copies: u64::MAX,
        bytes: 64 << 20,
        event,
    };
    let mut vm = Vm::new(module.clone(), limits);
    vm.always_clean(work);
    vm.many_from(least);
    vm.in_pieces(piece);
    let results = vm.run(0, &[])?;
    let shown = results.iter().zip(&module.funcs[0].results);
    Ok(shown.map(|(&value, &ty)| vm.show(value, ty)).collect())
}

/// Runs it in four ways: in pieces, with room for all, one row or many at a time, and with room for 18 texts, 4 lists and 1 map, and cleanup at every chance.
fn same(module: &Checked, seed: u64) -> Result<Vec<String>, Failure> {
    let roomy = run(module, 1 << 16, None, None, u64::MAX);
    let many = run(module, 1 << 16, None, Some(1), u64::MAX);
    assert_eq!(roomy, many, "seed {seed}, many rows at a time");
    let work = if seed.is_multiple_of(2) {
        1
    } else {
        usize::MAX
    };
    let tiny = run(module, 9 << 10, Some(work), None, u64::MAX);
    assert_eq!(roomy, tiny, "seed {seed}");
    let least = seed.is_multiple_of(3).then_some(1);
    let pieces = run(module, 1 << 16, None, least, 1 + seed % 60);
    assert_eq!(roomy, pieces, "seed {seed}, in pieces");
    roomy
}

#[test]
fn cleanup_never_changes_what_a_module_gives() {
    let mut ended = 0;
    let modules = many(100_000);
    for seed in 0..modules {
        let module = check(random_module(seed)).expect("a good module");
        ended += u64::from(same(&module, seed).is_ok());
    }
    println!("{ended} of {modules} ended without a bug");
    assert!(ended * 2 > modules);
}

/// Damaged modules are refused, or they run like any other.
fn damaged(part: u64) {
    // Those that ask the engine have their own test.
    let asks = |m: &Module| {
        m.funcs.iter().flat_map(|f| &f.code).any(|ins| {
            matches!(ins.op, Op::AddS | Op::Tell)
                || (Op::GetS as u8..=Op::Forget as u8).contains(&(ins.op as u8))
        })
    };

    let (mut bad_bytes, mut refused, mut accepted) = (0, 0, 0);
    let mut bytes = vec![];
    let modules = many(250_000);
    for seed in part * modules..(part + 1) * modules {
        if seed % 20 == 0 {
            bytes = encode(&random_module(seed));
        }
        match decode(&damage(&bytes, seed)).map(check) {
            Err(_) => bad_bytes += 1,
            Ok(Err(_)) => refused += 1,
            Ok(Ok(checked)) => {
                if checked.funcs.first().is_some_and(|f| f.inputs == 0) && !asks(&checked) {
                    _ = same(&checked, seed);
                }
                accepted += 1;
            }
        }
    }
    println!("bad bytes {bad_bytes}, refused by the check {refused}, still good {accepted}");
    // Else this would test only `decode`.
    assert!(refused > modules / 10 && accepted > modules / 10);
}

#[test]
fn damaged_modules_1() {
    damaged(0);
}

#[test]
fn damaged_modules_2() {
    damaged(1);
}

#[test]
fn damaged_modules_3() {
    damaged(2);
}

#[test]
fn damaged_modules_4() {
    damaged(3);
}

/// Runs the same steps in tasks of two modules that are versions of one app, and gives all that the outside saw.
fn tasks(
    first: &Checked,
    second: &Checked,
    seed: u64,
    event: usize,
    work: Option<usize>,
) -> Simple<Vm> {
    let limits = Limits {
        steps: 10_000,
        depth: 50,
        copies: 100_000,
        bytes: 64 << 20,
        event,
    };
    let mut vm = Vm::empty(limits);
    vm.always_clean(work);
    let mut app = Simple::new(vm, first.clone(), seed);
    for step in 0..60 {
        match app.rng.below(20) {
            0..5 => app.begin(),
            5 if app.rng.percent(30) => app.close_one(),
            _ => {
                app.step();
            }
        }
        match step {
            20 => app.load(second.clone()),
            45 => app.load(first.clone()),
            _ => {}
        }
        if step % 4 == 0 {
            app.clean(work.unwrap_or(10));
        }
        let states = app.vm.show_states();
        app.trace.push(states);
    }
    app
}

/// Whatever room there is and however often cleanup runs, the outside sees the same.
fn same_tasks(first: &Checked, second: &Checked, seed: u64) -> Simple<Vm> {
    let roomy = tasks(first, second, seed, 1 << 16, None);
    let work = [1, 7, usize::MAX][seed as usize % 3];
    let tiny = tasks(first, second, seed, 9 << 10, Some(work));
    for (at, (a, b)) in roomy.trace.iter().zip(&tiny.trace).enumerate() {
        let before = &roomy.trace[at.saturating_sub(12)..at];
        assert_eq!(a, b, "seed {seed}, line {at} after {before:#?}");
    }
    assert_eq!(roomy.trace.len(), tiny.trace.len());
    roomy
}

/// The same for damaged modules that the check still accepts.
#[test]
fn damaged_apps() {
    let mut accepted = 0;
    let modules = many(150_000);
    let mut bytes = vec![];
    let mut first = None;
    for seed in 0..modules {
        if seed % 20 == 0 {
            let module = random_tasks(seed, seed);
            bytes = encode(&module);
            first = check(module).ok();
        }
        if let Ok(Ok(second)) = decode(&damage(&bytes, seed)).map(check) {
            same_tasks(first.as_ref().expect("a good module"), &second, seed);
            accepted += 1;
        }
    }
    println!("{accepted} of {modules} still good");
    assert!(accepted > modules / 20);
}

fn random_apps(part: u64) {
    let mut all = Seen::default();
    let apps = many(12_000);
    for seed in part * apps..(part + 1) * apps {
        let first = check(random_tasks(seed, seed)).expect("a good module");
        let mut second = moved(random_tasks(seed, seed + 1));
        if seed % 3 == 0 {
            // This one starts again, and its tasks stop.
            second.states[0].means = "other".into();
        } else if seed % 3 == 1 {
            second.states.pop();
            let names = second.states.len() as i32;
            for ins in second.funcs.iter_mut().flat_map(|f| &mut f.code) {
                if matches!(ins.op, Op::GetS | Op::SetS | Op::AddS) && ins.k == names {
                    // Without that state, its code ends there.
                    *ins = drip_code::Ins {
                        op: Op::Stop,
                        a: 0,
                        b: 0,
                        c: 0,
                        k: 0,
                    };
                }
            }
        }
        let Ok(second) = check(second) else {
            continue;
        };
        let app = same_tasks(&first, &second, seed);
        assert_eq!(app.refused, 0);
        all.add(app.seen);
    }
    println!("{apps} apps: {all:?}");
    // The rarest one is a call that joins a run, in about 2 of 100 apps.
    assert!(all.least() > apps as usize / 100, "{all:?}");
}

#[test]
fn random_apps_1() {
    random_apps(0);
}

#[test]
fn random_apps_2() {
    random_apps(1);
}

#[test]
fn random_apps_3() {
    random_apps(2);
}

#[test]
fn random_apps_4() {
    random_apps(3);
}
