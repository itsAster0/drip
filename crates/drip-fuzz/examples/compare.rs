//! One side of the comparison in docs/module.md. `compare make <count> <seed>` writes a stream of modules, one in four of
//! them damaged. `compare run <bytes of an event> [work]` reads such a stream and writes a line for each. With `work` it
//! cleans up all the time, in pieces of this much. `model/compare` runs both sides.

use drip_code::{check, decode, encode};
use drip_vm::{Limits, Vm};
use std::io::{self, BufWriter, Read, Write};

fn line(bytes: &[u8], event: usize, work: Option<usize>) -> String {
    let Some(module) = decode(bytes).and_then(check).ok() else {
        return "refused".into();
    };
    let Some(result) = module
        .funcs
        .first()
        .filter(|f| f.inputs == 0)
        .map(|f| f.result)
    else {
        return "refused".into();
    };
    let limits = Limits {
        steps: 10_000,
        depth: 200,
        bytes: 256 << 20,
        event,
    };
    let mut vm = Vm::new(module, limits);
    vm.always_clean(work);
    match (vm.run(0, &[]), result) {
        (Err(drip_code::Bug::Stop(k)), _) => format!("bug Stop {k}"),
        (Err(bug), _) => format!("bug {bug:?}"),
        (Ok(Some(value)), Some(ty)) => vm.show(value, ty),
        (Ok(_), _) => "none".into(),
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = BufWriter::new(io::stdout().lock());
    match args[0].as_str() {
        "make" => {
            let (count, seed): (u64, u64) = (args[1].parse().unwrap(), args[2].parse().unwrap());
            for seed in seed..seed + count {
                let mut bytes = encode(&drip_fuzz::random_module(seed));
                if seed.is_multiple_of(4) {
                    bytes = drip_fuzz::damage(&bytes, seed);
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
