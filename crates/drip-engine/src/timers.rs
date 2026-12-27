//! What scripts wait for: `wait`, `every`, and `Clock.move` in a test. Whoever runs the engine keeps one of these, lets it hear
//! all that the engine says, and gives an empty answer to each call that is due.
//!
//! Times count from any moment and never go back, so the clock of the phone is the wrong one.

use crate::live::Out;
use drip_code::border::{Interpreter, Value};
use std::time::Duration;

/// The least between two turns of `every`, or one that waits for nothing would keep the phone busy.
const LEAST: Duration = Duration::from_millis(1);

/// The `span`s that are open. Whoever runs the engine keeps with each what it needs to say how long it took.
pub struct Spans<B>(Vec<(u64, String, B)>);

impl<B> Default for Spans<B> {
    fn default() -> Self {
        Spans(Vec::new())
    }
}

impl<B> Spans<B> {
    pub fn began(&mut self, task: u64, name: String, at: B) {
        self.0.push((task, name, at));
    }

    /// The last one of this task.
    pub fn ended(&mut self, task: u64) -> Option<(String, B)> {
        let at = self.0.iter().rposition(|it| it.0 == task)?;
        let (_, name, began) = self.0.remove(at);
        Some((name, began))
    }

    /// The task is over, and so are its spans.
    pub fn gone(&mut self, task: u64) {
        self.0.retain(|it| it.0 != task);
    }
}

struct Wait {
    due: Duration,
    /// It ends after everything else that is due then.
    last: bool,
    call: u64,
    /// For an `every`, with the time between two turns
    turn: Option<(Turn, Duration)>,
}

/// One `on every` in one scope.
#[derive(Clone, PartialEq)]
struct Turn {
    name: String,
    scope: Option<u64>,
}

#[derive(Default)]
pub struct Timers {
    waits: Vec<Wait>,
    /// When each `every` had its last turn. The next one counts from there, so it doesn't matter how long the work took.
    turns: Vec<(Turn, Duration)>,
}

impl Timers {
    /// Says whether this was a call that waits for a time.
    pub fn hear(&mut self, names: &impl Interpreter, out: &Out, now: Duration) -> bool {
        match out {
            Out::Start {
                call,
                effect,
                inputs,
            } => {
                let after =
                    |time: &i64| now + Duration::from_millis((*time).try_into().unwrap_or(0));
                match (names.text(*effect), &**inputs) {
                    ("wait", [Value::Int(time)]) => self.add(*call, after(time), false, None),
                    ("Clock.move", [Value::Int(time)]) => self.add(*call, after(time), true, None),
                    ("every", [Value::Int(time), Value::Text(name), scope @ ..]) => {
                        let turn = Turn {
                            name: name.clone(),
                            scope: scope.iter().find_map(|value| match value {
                                Value::Scope(scope) => Some(*scope),
                                _ => None,
                            }),
                        };
                        let before = self.turns.iter().find(|it| it.0 == turn);
                        let since = before.map_or(now, |it| it.1);
                        let every = (after(time) - now).max(LEAST);
                        let due = (since + every).max(now);
                        self.add(*call, due, false, Some((turn, every)));
                    }
                    _ => return false,
                }
                true
            }
            Out::Cancel { call } => {
                let before = self.waits.len();
                self.waits.retain(|wait| wait.call != *call);
                self.waits.len() < before
            }
            Out::Closed { scope } => {
                self.turns.retain(|it| it.0.scope != Some(*scope));
                false
            }
            _ => false,
        }
    }

    /// A call that is over after so many milliseconds, as a `wait`.
    pub fn after(&mut self, call: u64, time: i64, now: Duration) {
        let time = Duration::from_millis(time.try_into().unwrap_or(0));
        self.add(call, now + time, false, None);
    }

    /// Something that ends when nothing else is due now.
    pub fn quiet(&mut self, call: u64, now: Duration) {
        self.add(call, now, true, None);
    }

    fn add(&mut self, call: u64, due: Duration, last: bool, turn: Option<(Turn, Duration)>) {
        self.waits.push(Wait {
            due,
            last,
            call,
            turn,
        });
    }

    /// The call that is over first, and when that is. Of those at the same time, it's the one that began first.
    fn first(&self) -> Option<usize> {
        // One that waits until all is quiet may be inside of another one that does.
        let order = |wait: &Wait| {
            let call = if wait.last { !wait.call } else { wait.call };
            (wait.due, wait.last, call)
        };
        (0..self.waits.len()).min_by_key(|&at| order(&self.waits[at]))
    }

    /// How long nothing is due.
    pub fn next(&self) -> Option<Duration> {
        self.first().map(|at| self.waits[at].due)
    }

    /// Whether an `on every` is waiting for its next turn.
    pub fn has_every(&self) -> bool {
        self.waits.iter().any(|wait| wait.turn.is_some())
    }

    /// A call that is over by now.
    pub fn over(&mut self, now: Duration) -> Option<u64> {
        let at = self.first().filter(|&at| self.waits[at].due <= now)?;
        let wait = self.waits.remove(at);
        if let Some((turn, every)) = wait.turn {
            // The phone slept, and all the turns that it missed are this one.
            let late = now >= wait.due + every;
            let time = if late { now } else { wait.due };
            self.turns.retain(|it| it.0 != turn);
            self.turns.push((turn, time));
        }
        Some(wait.call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_vm::{Limits, Vm};

    const LIMITS: Limits = Limits {
        steps: 1,
        depth: 1,
        copies: 1,
        bytes: 1 << 16,
        event: 1 << 10,
    };

    fn ms(time: u64) -> Duration {
        Duration::from_millis(time)
    }

    struct Phone {
        vm: Vm,
        timers: Timers,
    }

    impl Phone {
        fn new() -> Self {
            Phone {
                vm: Vm::empty(LIMITS),
                timers: Timers::default(),
            }
        }

        fn ask(&mut self, call: u64, effect: &str, inputs: &[Value], now: u64) -> bool {
            let out = Out::Start {
                call,
                effect: self.vm.name(effect),
                inputs: inputs.to_vec(),
            };
            self.timers.hear(&self.vm, &out, ms(now))
        }

        fn every(&mut self, call: u64, time: i64, scope: &[Value], now: u64) {
            let mut inputs = vec![Value::Int(time), Value::Text("tick".into())];
            inputs.extend_from_slice(scope);
            assert!(self.ask(call, "every", &inputs, now));
        }

        fn over(&mut self, now: u64) -> Vec<u64> {
            std::iter::from_fn(|| self.timers.over(ms(now))).collect()
        }
    }

    #[test]
    fn what_is_due_first_ends_first() {
        let mut phone = Phone::new();
        let time = |time| [Value::Int(time)];
        assert!(phone.ask(1, "Clock.move", &time(50), 0));
        assert!(phone.ask(2, "wait", &time(50), 0));
        assert!(phone.ask(3, "wait", &time(20), 0));
        assert!(phone.ask(4, "wait", &time(20), 0));
        assert!(phone.ask(5, "wait", &time(30), 0));
        assert!(phone.ask(6, "wait", &time(-5), 0));
        assert!(!phone.ask(7, "Http.get", &time(1), 0));
        let cancel = Out::Cancel { call: 5 };
        assert!(phone.timers.hear(&phone.vm, &cancel, ms(0)));
        assert!(!phone.timers.hear(&phone.vm, &cancel, ms(0)));
        assert_eq!(phone.timers.next(), Some(ms(0)));
        assert_eq!(phone.over(0), [6]);
        assert_eq!(phone.timers.next(), Some(ms(20)));
        assert_eq!(phone.over(19), []);
        // What waits for quiet comes after the rest, and an inner one before the one around it.
        phone.timers.quiet(8, ms(20));
        phone.timers.quiet(9, ms(20));
        assert_eq!(phone.over(50), [3, 4, 9, 8, 2, 1]);
        assert_eq!(phone.timers.next(), None);
    }

    /// The due times of an `every` that is asked for again as soon as it's over.
    #[test]
    fn every_keeps_its_rhythm() {
        let mut phone = Phone::new();
        phone.every(1, 1000, &[], 0);
        assert_eq!(phone.over(999), []);
        // It's a little late each time, and that doesn't add up.
        assert_eq!(phone.over(1003), [1]);
        phone.every(2, 1000, &[], 1010);
        assert_eq!(phone.timers.next(), Some(ms(2000)));
        assert_eq!(phone.over(2007), [2]);
        // The work took more than two turns. One of them comes right away, and then the usual time goes by.
        phone.every(3, 1000, &[], 4500);
        assert_eq!(phone.over(4500), [3]);
        phone.every(4, 1000, &[], 4501);
        assert_eq!(phone.timers.next(), Some(ms(5500)));
        // The phone slept for a long time.
        assert_eq!(phone.over(90_000), [4]);
        phone.every(5, 1000, &[], 90_000);
        assert_eq!(phone.timers.next(), Some(ms(91_000)));
        assert_eq!(phone.over(91_000), [5]);
        // Another time counts from the last turn too, and none is no time at all.
        phone.every(6, 300, &[], 91_000);
        assert_eq!(phone.over(91_300), [6]);
        phone.every(7, 0, &[], 91_300);
        assert_eq!(phone.timers.next(), Some(ms(91_301)));
    }

    #[test]
    fn every_scope_has_turns_of_its_own() {
        let mut phone = Phone::new();
        let scopes = [[Value::Scope(5)], [Value::Scope(6)]];
        phone.every(1, 100, &scopes[0], 0);
        phone.every(2, 100, &scopes[1], 50);
        assert_eq!(phone.over(100), [1]);
        assert_eq!(phone.over(150), [2]);
        phone.every(3, 100, &scopes[0], 160);
        phone.every(4, 100, &scopes[1], 160);
        assert_eq!(phone.timers.next(), Some(ms(200)));
        assert_eq!(phone.over(250), [3, 4]);
        let closed = Out::Closed { scope: 5 };
        assert!(!phone.timers.hear(&phone.vm, &closed, ms(250)));
        assert_eq!(phone.timers.turns.len(), 1);
    }
}
