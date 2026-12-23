//! Runs one function of a module on this computer, with the engine around it and only the clock from outside.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_code::needs::without_hosts;
use drip_compiler::{GAVE, TIME};
use drip_engine::live::{End, Live, Out, Outside};
use drip_vm::{Failure, Limits, Vm};
use std::time::{Duration, SystemTime};

/// How a run ended.
pub enum Outcome {
    /// Its results.
    Gave(Vec<Value>),
    Bug(Failure),
    /// `else undo`, or its scope closed.
    Stopped,
    /// `sleep` said to stop.
    TooLong,
    /// It needs this effect, which only a phone has.
    Needs(String),
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// `start` is the name of a start that tells what it gave. `clock` is what time it is, in milliseconds since 1970, or nothing for a
/// test, which says so itself. `sleep` lets time go by, and says whether to go on after it.
pub fn run(
    module: Checked,
    start: &str,
    limits: Limits,
    clock: Option<i64>,
    mut sleep: impl FnMut(Duration) -> bool,
) -> Outcome {
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(limits), module, None, &mut said);
    let start = live.vm.name(start);
    if let Some(time) = time(clock, Duration::ZERO) {
        live.tick(&mut said, time);
    }
    if said.0.is_empty() {
        live.event(&mut said, APP, start, vec![]);
    }
    let mut own = None;
    // Time only goes on while everything sleeps, so the order never depends on how fast this computer is.
    let mut now = Duration::ZERO;
    let mut sleeping: Vec<(Duration, u64)> = vec![];
    loop {
        let out = std::mem::take(&mut said.0);
        // Also one in something else that ran because of it, such as an `on change`.
        let bug = |out: &Out| matches!(out, Out::BadFirst | Out::Ended { end: End::Bug, .. });
        if out.iter().any(bug) {
            let failure = live
                .vm
                .failure()
                .expect("the interpreter keeps the last bug");
            return Outcome::Bug(failure.1.clone());
        }
        let mut answers = vec![];
        let mut told = None;
        for out in out {
            match out {
                Out::Began { task, .. } => own = own.or(Some(task)),
                Out::Ended { task, .. } if own == Some(task) => return Outcome::Stopped,
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => match (live.vm.text(effect), &*inputs) {
                    (GAVE, _) => return Outcome::Gave(inputs),
                    ("wait", [Value::Int(time)]) => {
                        let time = Duration::from_millis(u64::try_from(*time).unwrap_or(0));
                        sleeping.push((now + time, call));
                    }
                    (TIME, [Value::Int(time)]) => {
                        told = Some(*time);
                        answers.push((call, vec![]));
                    }
                    ("Clock.now", _) => {
                        answers.push((call, vec![Value::Int(self::clock())]));
                    }
                    (name, _) => return Outcome::Needs(without_hosts(name).0.into()),
                },
                _ => {}
            }
        }
        if answers.is_empty() {
            let Some(next) = (0..sleeping.len()).min_by_key(|&at| sleeping[at]) else {
                return Outcome::Stopped;
            };
            let (time, call) = sleeping.remove(next);
            if !sleep(time - now) {
                return Outcome::TooLong;
            }
            now = time;
            told = self::time(clock, now);
            answers.push((call, vec![]));
        }
        if let Some(time) = told {
            live.tick(&mut said, time);
        }
        for (call, results) in answers {
            live.answer(&mut said, call, results);
        }
    }
}

/// `now` counts from the start.
fn time(clock: Option<i64>, now: Duration) -> Option<i64> {
    clock.map(|clock| clock + now.as_millis() as i64)
}

/// What time it is, in milliseconds since 1970.
pub fn clock() -> i64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as i64)
}
