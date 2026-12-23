use std::hint::black_box;

use drip_code::{OPS, Op, Type, check, decode, encode};
use drip_fuzz::{damage, random_module};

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

#[test]
fn damaged_modules_never_panic() {
    let (mut bad_bytes, mut refused, mut accepted) = (0, 0, 0);
    let mut bytes = vec![];
    for seed in 0..many(1_000_000) {
        if seed % 20 == 0 {
            bytes = encode(&random_module(seed));
        }
        match decode(&damage(&bytes, seed)).map(check) {
            Err(_) => bad_bytes += 1,
            Ok(Err(_)) => refused += 1,
            Ok(Ok(checked)) => {
                black_box(checked);
                accepted += 1;
            }
        }
    }
    println!("bad bytes {bad_bytes}, refused by the check {refused}, still good {accepted}");
    // Else this would test only `decode`.
    assert!(refused > many(1_000_000) / 10);
}
