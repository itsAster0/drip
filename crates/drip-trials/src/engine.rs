//! The only place that calls the interpreter.

use drip_code::{Module, check};
use drip_vm::{Limits, Vm};

/// Gives a function that runs the module once. A trial never fails, so a refusal or a bug ends the program.
pub fn load(module: Module) -> impl FnMut(i64) -> u64 {
    let module = check(module).expect("the check refused a trial");
    let limits = Limits {
        steps: 100_000_000,
        depth: 200,
        bytes: 64 << 20,
        event: 1 << 20,
    };
    let mut vm = Vm::new(module, limits);
    move |n| {
        let answer = vm.run(0, &[n as u64]).expect("a trial had a bug");
        answer.expect("a trial has a result")
    }
}
