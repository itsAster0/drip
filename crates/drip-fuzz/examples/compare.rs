//! One side of the comparison in docs/module.md. `compare make <count> <seed>` writes a stream of modules, one in four of
//! them damaged. `compare run <bytes of an event> [work]` reads such a stream and writes a line for each. With `work` it
//! cleans up all the time, in pieces of this much. `model/compare` runs both sides.

use drip_code::{Bug, Module, Op, check, decode, encode};
use drip_vm::{Limits, Vm};
use std::io::{self, BufWriter, Read, Write};

fn line(bytes: &[u8], event: usize, work: Option<usize>) -> String {
    let Some(module) = decode(bytes).and_then(check).ok() else {
        return "refused".into();
    };
    // Only an engine can run it. `apps.rs` does that.
    let mut all = module.funcs.iter().flat_map(|f| &f.code);
    if all.any(|ins| {
        matches!(ins.op, Op::AddS | Op::Tell)
            || (Op::GetS as u8..=Op::Forget as u8).contains(&(ins.op as u8))
    }) {
        return "asks".into();
    }
    let Some(func) = module.funcs.first().filter(|f| f.inputs == 0) else {
        return "refused".into();
    };
    let types = func.results.clone();
    let limits = Limits {
        steps: 10_000,
        depth: 200,
        // The model doesn't know about copies.
        copies: u64::MAX,
        bytes: 256 << 20,
        event,
    };
    let mut vm = Vm::new(module, limits);
    vm.always_clean(work);
    let results = match vm.run(0, &[]).map_err(|failure| failure.bug) {
        Err(Bug::Stop(k)) => return format!("bug Stop {k}"),
        Err(bug) => return format!("bug {bug:?}"),
        Ok(results) => results,
    };
    if results.is_empty() {
        return "none".into();
    }
    let shown = results
        .iter()
        .zip(&types)
        .map(|(&value, &ty)| vm.show(value, ty));
    shown.collect::<Vec<_>>().join(" ")
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = BufWriter::new(io::stdout().lock());
    match args[0].as_str() {
        "make" => {
            let (count, seed): (u64, u64) = (args[1].parse().unwrap(), args[2].parse().unwrap());
            for seed in seed..seed + count {
                // A quarter has tasks and states, and a quarter of these is damaged too.
                let tasks = seed / 4 % 4 == 0;
                let module = if tasks {
                    drip_fuzz::random_tasks(seed, seed)
                } else {
                    drip_fuzz::random_module(seed)
                };
                let mut bytes = encode(&module);
                if seed.is_multiple_of(4) {
                    // Most of the bytes are code, so half of these only have mistakes in what comes before it.
                    let code = if tasks && seed / 16 % 2 == 0 {
                        let funcs = vec![];
                        let tables = Module { funcs, ..module };
                        bytes.split_off(encode(&tables).len() - 4)
                    } else {
                        vec![]
                    };
                    bytes = drip_fuzz::damage(&bytes, seed);
                    bytes.extend(code);
                }
                out.write_all(&(bytes.len() as u32).to_le_bytes())?;
                out.write_all(&bytes)?;
            }
        }
        "run" => {
            let event = args[1].parse().unwrap();
            let work = args.get(2).map(|work| work.parse().unwrap());
            let mut input = Vec::new();
            io::stdin().lock().read_to_end(&mut input)?;
            let mut rest = &input[..];
            while let Some((length, after)) = rest.split_first_chunk() {
                let (bytes, after) = after.split_at(u32::from_le_bytes(*length) as usize);
                writeln!(out, "{}", line(bytes, event, work))?;
                rest = after;
            }
        }
        _ => panic!("compare make <count> <seed>, or compare run <bytes of an event> [work]"),
    }
    out.flush()
}
