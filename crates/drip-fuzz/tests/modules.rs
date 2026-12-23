use drip_code::{Checked, OPS, Op, Type, check, decode, encode};
use drip_fuzz::{damage, random_module};
use drip_vm::{Failure, Limits, Vm};

/// The normal test run is slow code, and only makes sure that nothing broke.
const fn many(release: u64) -> u64 {
    if cfg!(debug_assertions) {
        release / 50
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
        let m = random_module(seed);
        assert_eq!(m.funcs[0].inputs, 0);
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

/// What function 0 gives, with this much room for an event. With `work` it cleans up all the time, in pieces of this much.
fn run(module: &Checked, event: usize, work: Option<usize>) -> Result<Vec<String>, Failure> {
    let limits = Limits {
        steps: 10_000,
        depth: 200,
        copies: u64::MAX,
        bytes: 64 << 20,
        event,
    };
    let mut vm = Vm::new(module.clone(), limits);
    vm.always_clean(work);
    let results = vm.run(0, &[])?;
    let shown = results.iter().zip(&module.funcs[0].results);
    Ok(shown.map(|(&value, &ty)| vm.show(value, ty)).collect())
}

/// Runs it in both ways: with room for all, and with room for 18 texts, 4 lists and 1 map, and cleanup at every chance.
fn same(module: &Checked, seed: u64) -> Result<Vec<String>, Failure> {
    let roomy = run(module, 1 << 16, None);
    let work = if seed.is_multiple_of(2) {
        1
    } else {
        usize::MAX
    };
    let tiny = run(module, 9 << 10, Some(work));
    assert_eq!(roomy, tiny, "seed {seed}");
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
                if checked.funcs.first().is_some_and(|f| f.inputs == 0) {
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
