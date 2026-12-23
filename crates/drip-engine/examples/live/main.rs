//! The engine's side of the comparison with the model, which `model/compare-live` runs, and what tasks and notes cost.
//!
//! - `live orders` prints the traces of docs/live.md, as `drip-live orders` does.
//! - `live random <count> <seed> <apps> <lines>` writes random apps with their steps to one file, and what happened to
//!   another. `drip-live run` reads the first and has to print the second.
//! - `live speed` measures.
//! - `live taps <count>` only runs that many taps. A tool such as valgrind can count what they ask of the system.

mod orders;
mod random;
mod speed;
mod toy;

use std::fs::File;
use std::io::{self, BufWriter, Write};

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["orders"] => orders::print(&mut BufWriter::new(io::stdout().lock())),
        ["random", count, seed, apps, lines] => {
            let mut apps = BufWriter::new(File::create(apps)?);
            let mut lines = BufWriter::new(File::create(lines)?);
            let (count, seed): (u64, u64) = (count.parse().unwrap(), seed.parse().unwrap());
            for seed in seed..seed + count {
                random::run(seed, &mut apps, &mut lines)?;
            }
            apps.flush()?;
            lines.flush()
        }
        ["speed"] => {
            speed::print();
            Ok(())
        }
        ["taps", count] => {
            speed::taps(count.parse().unwrap());
            Ok(())
        }
        _ => panic!("live orders, random <count> <seed> <apps> <lines>, speed, or taps <count>"),
    }
}
