//! Runs one function of a module on this computer, with the engine around it and only the clock from outside.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_code::needs::TELL;
use drip_code::needs::without_hosts;
use drip_compiler::{ANSWERED, EVENT, GAVE, OLDER};
use drip_engine::live::{End, Live, Out, Outside, take_older};
use drip_engine::saved::{Memory, Saved, ToyVault};
use drip_engine::timers::Timers;
use drip_engine::window::{Asked as Told, Came, Letters, Missed, Part, Seen, Text, Want, Window};
use drip_vm::{Failure, Limits, Vm};
use std::collections::HashMap;
use std::time::{Duration, Instant};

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
    /// How much of this time in the run went by without waiting for it.
    fn made_up(&self, run: Duration) -> Duration;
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

    fn made_up(&self, run: Duration) -> Duration {
        run
    }
}

/// A `span` that is still open.
struct Span {
    task: u64,
    name: String,
    began: Instant,
    made_up: Duration,
}

#[derive(Default)]
struct Said {
    outs: Vec<Out>,
    spans: Vec<Span>,
    /// How much time that nothing waited for went by so far.
    made_up: Duration,
}

impl Outside for Said {
    /// Shows at once what is only for the one at the console. That is for errors, so a value that `drip run` prints stays alone.
    fn say(&mut self, out: Out) {
        match out {
            Out::Log { text } => eprintln!("log: {text}"),
            Out::SpanBegan { task, name } => self.spans.push(Span {
                task,
                name,
                began: Instant::now(),
                made_up: self.made_up,
            }),
            Out::SpanEnded { task } => {
                if let Some(at) = self.spans.iter().rposition(|it| it.task == task) {
                    let span = self.spans.remove(at);
                    let time = span.began.elapsed() + (self.made_up - span.made_up);
                    eprintln!("span: {} took {}", span.name, shown(time));
                }
            }
            out => {
                if let Out::Ended { task, .. } = out {
                    self.spans.retain(|it| it.task != task);
                }
                self.outs.push(out);
            }
        }
    }
}

fn shown(time: Duration) -> String {
    let seconds = time.as_secs_f64();
    if seconds < 1.0 {
        format!("{:.1} ms", seconds * 1000.0)
    } else {
        format!("{seconds:.1} s")
    }
}

/// Starts an event of the app, and gives its task.
fn event(live: &mut Live<Vm>, said: &mut Said, start: u32) -> Option<u64> {
    let before = said.outs.len();
    live.event(said, APP, start, vec![]);
    match said.outs.get(before) {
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
    /// `main` came to its end and gave this. What it opened may still begin something.
    Started(Vec<Value>),
}

/// What the last drawing left on the screen.
fn see(live: &Live<Vm>, window: &Window, seen: &mut Seen) {
    let texts = |found: Vec<(u32, String)>| {
        let with_sites = |(node, text)| Text {
            text,
            sites: live.views.sites(node),
        };
        found.into_iter().map(with_sites).collect()
    };
    // The window itself is always there.
    if window.screen.nodes.len() > 1 {
        seen.texts = Some(texts(window.texts()));
    }
    if let Some(missed) = &mut seen.missed {
        missed.among = texts(window.finds(missed.types));
    }
    if seen.want != Want::Texts {
        let sites = |part: Part| {
            let of_text = part.text.as_ref().map(|it| live.views.sites(it.0));
            let own = live.views.sites(part.node);
            (part, own, of_text.unwrap_or_default())
        };
        seen.parts = window.parts().into_iter().map(sites).collect();
    }
}

/// `start` is the name of a start that tells what it gave.
pub fn run(module: Checked, start: &str, limits: Limits, time: &mut impl Time) -> Outcome {
    run_test(&module, &[], start, limits, time, &mut Seen::default())
}

/// Runs a test, and says what the screen showed at its end. Each `earlier { }` comes first, with an app of its own that finds what the one
/// before saved. The time goes on through all of them.
pub fn run_test(
    module: &Checked,
    earlier: &[String],
    start: &str,
    limits: Limits,
    time: &mut impl Time,
    seen: &mut Seen,
) -> Outcome {
    let files = Memory::default();
    let open = || {
        Saved::in_memory(&files, ToyVault::new(1))
            .expect("memory has no trouble and the files are whole")
    };
    let mut now = Duration::ZERO;
    for start in earlier {
        let outcome = once(
            module.clone(),
            start,
            limits,
            time,
            &mut now,
            Some(open()),
            seen,
        );
        // It gives a report only when something was wrong.
        if !matches!(&outcome, Outcome::Gave(results) if matches!(**results, [Value::Nil])) {
            return outcome;
        }
        *seen = Seen {
            want: seen.want,
            ..Seen::default()
        };
        take_older(&mut open(), OLDER).expect("it had room for the same values");
    }
    let saved = (!earlier.is_empty()).then(open);
    once(module.clone(), start, limits, time, &mut now, saved, seen)
}

/// Runs one start of an app.
fn once(
    module: Checked,
    start: &str,
    limits: Limits,
    time: &mut impl Time,
    now: &mut Duration,
    saved: Option<Saved>,
    seen: &mut Seen,
) -> Outcome {
    let mut said = Said {
        made_up: time.made_up(*now),
        ..Said::default()
    };
    let kinds = module.scopes.clone();
    let mut live = Live::new(Vm::empty(limits), module, saved, &mut said);
    let start = live.vm.name(start);
    let mut own = None;
    if !said.outs.contains(&Out::BadFirst) {
        live.tick(&mut said, time.now(*now));
        own = event(&mut live, &mut said, start);
    }
    // Time only goes on while everything waits, so the order never depends on how fast this computer is.
    let mut timers = Timers::default();
    // The calls of `event { }` with the task of each, and whether that came to its end.
    let mut events: HashMap<u64, (u64, bool)> = HashMap::new();
    let mut asked: HashMap<u64, Asked> = HashMap::new();
    // What a test answers, with its place in `seen`, and how many answers came.
    let mut answers: HashMap<u64, usize> = HashMap::new();
    let mut answered = 0;
    let mut scopes: HashMap<u64, String> = HashMap::new();
    let mut window = Window::default();
    live.deliver(&mut said, &Window::begins())
        .expect("a window has a size");
    loop {
        let out = std::mem::take(&mut said.outs);
        // Also one in something else that ran because of it, such as an `on change`.
        let bug = |out: &Out| matches!(out, Out::BadFirst | Out::Ended { end: End::Bug, .. });
        if out.iter().any(bug) {
            see(&live, &window, seen);
            // The first one may have led to the others. There is none when a closed scope is used.
            let mut failures = live.vm.failures().into_iter();
            return failures
                .next()
                .map_or(Outcome::Stopped, |it| Outcome::Bug(it.1));
        }
        // An answer that can't be used any more. What came with it in the same moment says why.
        let undone = out.iter().any(|it| {
            matches!(
                it,
                Out::Ended {
                    end: End::Undone,
                    ..
                }
            )
        });
        let closed = out.iter().find_map(|it| match it {
            Out::Closed { scope } => scopes.remove(scope),
            _ => None,
        });
        // Views and the places of a source are scopes too, but not for whoever wrote the app.
        for (scope, kind) in live.scopes() {
            let kind = (kind as usize).checked_sub(1).map(|at| &kinds[at]);
            if let Some(kind) = kind.filter(|it| !it.many) {
                scopes.entry(scope).or_insert_with(|| kind.name.clone());
            }
        }
        for out in out {
            match &out {
                Out::Cancel { call } => {
                    if let Some(at) = answers.remove(call) {
                        let why = match &closed {
                            _ if undone => Some("an `else undo` ended its event".into()),
                            Some(scope) => {
                                let name = scope.split_once('.').map_or(&**scope, |it| it.1);
                                Some(format!("`{name}` closed"))
                            }
                            None => None,
                        };
                        seen.asked[at].came = Came::Dropped(*now, why);
                    }
                }
                Out::Tell { effect, inputs } => {
                    let name = live.vm.text(*effect).strip_prefix(TELL);
                    if let Some(name) = name.filter(|it| it.starts_with(ANSWERED)) {
                        seen.asked.push(Told {
                            name: name.into(),
                            inputs: inputs.clone(),
                            at: *now,
                            came: Came::Told,
                        });
                    }
                }
                _ => {}
            }
            if timers.hear(&live.vm, &out, *now) {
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
                    (GAVE, _) if seen.want == Want::Start => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Started(inputs));
                        timers.quiet(call, *now);
                    }
                    (GAVE, _) => {
                        // Its last lines may have changed something, and nobody looked since.
                        if seen.want == Want::Screen {
                            draw(&mut live, &mut said, &mut window);
                        }
                        see(&live, &window, seen);
                        // The app may be closed now, and what it did is saved.
                        live.answer(&mut said, call, vec![]);
                        if let Some(files) = live.saved() {
                            files.flush().expect("memory has no trouble");
                        }
                        return Outcome::Gave(inputs);
                    }
                    ("Clock.now", _) => {
                        let now = Value::Int(time.now(*now));
                        live.answer(&mut said, call, vec![now]);
                    }
                    // This computer has no language to say.
                    ("Phone.language" | "Phone.zone", _) => {
                        live.answer(&mut said, call, vec![Value::List(vec![])]);
                    }
                    (name, [Value::Int(time), inputs @ ..]) if name.starts_with(ANSWERED) => {
                        timers.after(call, *time, *now);
                        answers.insert(call, seen.asked.len());
                        seen.asked.push(Told {
                            name: name.into(),
                            inputs: inputs.to_vec(),
                            at: *now,
                            came: Came::Not,
                        });
                    }
                    ("screen.drawn", _) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.resize", [Value::Int(width)]) => {
                        let width = i32::try_from(*width).unwrap_or(0).clamp(1, 10_000);
                        live.deliver(&mut said, &Window::sized(width))
                            .expect("a window has a size");
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.shows", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window);
                        asked.insert(call, Asked::Shows(what.clone()));
                        timers.quiet(call, *now);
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
                        } else {
                            seen.missed = Some(Missed {
                                types,
                                what: what.clone(),
                                by: by.clone(),
                                among: vec![],
                            });
                        }
                        asked.insert(call, Asked::Found(event.is_some()));
                        timers.quiet(call, *now);
                    }
                    (EVENT, _) => {
                        let start = live.vm.name(EVENT);
                        if let Some(task) = event(&mut live, &mut said, start) {
                            events.insert(call, (task, false));
                        }
                        timers.quiet(call, *now);
                    }
                    (name, _) if seen.want == Want::Start => {
                        seen.waits.push(without_hosts(name).0.into());
                    }
                    (name, _) => return Outcome::Needs(without_hosts(name).0.into()),
                },
                _ => {}
            }
        }
        if !said.outs.is_empty() {
            continue;
        }
        let Some(next) = timers.next() else {
            see(&live, &window, seen);
            return Outcome::Stopped;
        };
        if !time.sleep(next.saturating_sub(*now)) {
            return Outcome::TooLong;
        }
        *now = next.max(*now);
        said.made_up = time.made_up(*now);
        live.tick(&mut said, time.now(*now));
        let call = timers.over(*now).expect("it was due next");
        if asked.contains_key(&call) {
            draw(&mut live, &mut said, &mut window);
            // What it shows now may have begun something, such as a fetch.
            if !said.outs.is_empty() {
                timers.quiet(call, *now);
                continue;
            }
        }
        if let Some(at) = answers.remove(&call) {
            seen.asked[at].came = Came::Answered(*now, answered);
            answered += 1;
        }
        let results = match (events.remove(&call), asked.remove(&call)) {
            (Some((_, done)), _) => vec![Value::Bool(done)],
            (_, Some(Asked::Shows(what))) => vec![Value::Bool(window.shows(&what))],
            (_, Some(Asked::Found(good))) => vec![Value::Bool(good)],
            (_, Some(Asked::Started(results))) => {
                see(&live, &window, seen);
                return Outcome::Gave(results);
            }
            _ => vec![],
        };
        live.answer(&mut said, call, results);
    }
}
