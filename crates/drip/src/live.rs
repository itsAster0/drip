//! Runs one function of a module on this computer, with the engine around it and only the clock from outside.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_code::needs::without_hosts;
use drip_compiler::{EVENT, GAVE};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::timers::Timers;
use drip_engine::window::{Letters, Window};
use drip_vm::{Failure, Limits, Vm};
use std::collections::HashMap;
use std::time::Duration;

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

/// Where the time of a run comes from.
pub trait Time {
    /// Lets this much time go by, and says whether to go on after it.
    fn sleep(&mut self, time: Duration) -> bool;
    /// What `Clock.now()` gives, in milliseconds, after this much time went by in the run.
    fn now(&self, run: Duration) -> i64;
}

/// The time of a test. It's made up, starts at 0, and nothing has to wait for it.
pub struct MadeUp {
    /// How often it may still go on.
    pub left: usize,
}

impl Time for MadeUp {
    fn sleep(&mut self, _: Duration) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left > 0
    }

    fn now(&self, run: Duration) -> i64 {
        run.as_millis() as i64
    }
}

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// Starts an event of the app, and gives its task.
fn event(live: &mut Live<Vm>, said: &mut Said, start: u32) -> Option<u64> {
    let before = said.0.len();
    live.event(said, APP, start, vec![]);
    match said.0.get(before) {
        Some(Out::Began { task, .. }) => Some(*task),
        _ => None,
    }
}

/// What a phone does before each frame. The renderer for tests refuses what the one on the phone refuses.
fn draw(live: &mut Live<Vm>, said: &mut Said, window: &mut Window) {
    let drawn = live.present(said, &mut Letters);
    let good = drawn.and_then(|bytes| window.apply(&bytes));
    good.expect("the engine and the renderer know the same bytes");
}

/// What a test asked of its screen, which gets its answer when nothing else is due now.
enum Asked {
    Shows(String),
    /// Whether there was something to press or to write into.
    Found(bool),
    Drawn,
}

/// `start` is the name of a start that tells what it gave.
pub fn run(module: Checked, start: &str, limits: Limits, time: &mut impl Time) -> Outcome {
    let mut said = Said::default();
    let mut live = Live::new(Vm::empty(limits), module, None, &mut said);
    let start = live.vm.name(start);
    let mut own = None;
    if !said.0.contains(&Out::BadFirst) {
        live.tick(&mut said, time.now(Duration::ZERO));
        own = event(&mut live, &mut said, start);
    }
    // Time only goes on while everything waits, so the order never depends on how fast this computer is.
    let mut now = Duration::ZERO;
    let mut timers = Timers::default();
    // The calls of `event { }` with the task of each, and whether that came to its end.
    let mut events: HashMap<u64, (u64, bool)> = HashMap::new();
    let mut asked: HashMap<u64, Asked> = HashMap::new();
    let mut window = Window::default();
    live.deliver(&mut said, &Window::begins())
        .expect("a window has a size");
    loop {
        let out = std::mem::take(&mut said.0);
        // Also one in something else that ran because of it, such as an `on change`.
        let bug = |out: &Out| matches!(out, Out::BadFirst | Out::Ended { end: End::Bug, .. });
        if out.iter().any(bug) {
            // The first one may have led to the others. There is none when a closed scope is used.
            let mut failures = live.vm.failures().into_iter();
            return failures
                .next()
                .map_or(Outcome::Stopped, |it| Outcome::Bug(it.1));
        }
        for out in out {
            if timers.hear(&live.vm, &out, now) {
                continue;
            }
            match out {
                Out::Ended { task, .. } if own == Some(task) => return Outcome::Stopped,
                Out::Ended { task, end } => {
                    let event = events.values_mut().find(|it| it.0 == task);
                    if let Some(event) = event {
                        event.1 = end == End::Done;
                    }
                }
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => match (live.vm.text(effect), &*inputs) {
                    (GAVE, _) => return Outcome::Gave(inputs),
                    ("Clock.now", _) => {
                        let now = Value::Int(time.now(now));
                        live.answer(&mut said, call, vec![now]);
                    }
                    // This computer has no language to say.
                    ("Phone.language" | "Phone.zone", _) => {
                        live.answer(&mut said, call, vec![Value::List(vec![])]);
                    }
                    ("screen.drawn", _) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, now);
                    }
                    ("screen.resize", [Value::Int(width)]) => {
                        let width = i32::try_from(*width).unwrap_or(0).clamp(1, 10_000);
                        live.deliver(&mut said, &Window::sized(width))
                            .expect("a window has a size");
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, now);
                    }
                    ("screen.shows", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Shows(what.clone()));
                        timers.quiet(call, now);
                    }
                    (
                        does @ ("screen.press" | "screen.write"),
                        [Value::Text(what), Value::Text(by)],
                    ) => {
                        let types = does == "screen.write";
                        draw(&mut live, &mut said, &mut window);
                        let parent = |node| live.views.parent(node);
                        let event = if types {
                            window.write(what, by, parent)
                        } else {
                            window.press(what, by, parent)
                        };
                        if let Some(event) = &event {
                            live.deliver(&mut said, event).expect("it's there");
                        }
                        asked.insert(call, Asked::Found(event.is_some()));
                        timers.quiet(call, now);
                    }
                    (EVENT, _) => {
                        let start = live.vm.name(EVENT);
                        if let Some(task) = event(&mut live, &mut said, start) {
                            events.insert(call, (task, false));
                        }
                        timers.quiet(call, now);
                    }
                    (name, _) => return Outcome::Needs(without_hosts(name).0.into()),
                },
                _ => {}
            }
        }
        if !said.0.is_empty() {
            continue;
        }
        let Some(next) = timers.next() else {
            return Outcome::Stopped;
        };
        if !time.sleep(next.saturating_sub(now)) {
            return Outcome::TooLong;
        }
        now = now.max(next);
        live.tick(&mut said, time.now(now));
        let call = timers.over(now).expect("it was due next");
        if asked.contains_key(&call) {
            draw(&mut live, &mut said, &mut window);
            // What it shows now may have begun something, such as a fetch.
            if !said.0.is_empty() {
                timers.quiet(call, now);
                continue;
            }
        }
        let results = match (events.remove(&call), asked.remove(&call)) {
            (Some((_, done)), _) => vec![Value::Bool(done)],
            (_, Some(Asked::Shows(what))) => vec![Value::Bool(window.shows(&what))],
            (_, Some(Asked::Found(good))) => vec![Value::Bool(good)],
            _ => vec![],
        };
        live.answer(&mut said, call, results);
    }
}
