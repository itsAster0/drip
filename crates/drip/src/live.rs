//! Runs one function of a module on this computer, with the engine around it and only the clock from outside.

use drip_code::border::{APP, Cell, Engine, Interpreter, Kept, Rest, Row, Value};
use drip_code::needs::{TELL, WORKER, WORKER_GAVE, heard, without_hosts};
use drip_code::views::{Hears, Told as EngineTold};
use drip_code::{Bug, Checked};
use drip_compiler::{ANSWERED, EVENT, GAVE, HAPPEN, OLDER, duration, quoted};
use drip_engine::live::{End, Live, Out, Outside, Views, Watch, Why, WhyFetched, Word, take_older};
use drip_engine::saved::{Pretend, Saved, ToyVault};
use drip_engine::timers::{Spans, Timers};
use drip_engine::window::{
    Asked as Told, Came, Cost, Letters, Missed, Part, Seen, Text, Want, Window,
};
use drip_vm::{Failure, Limits, SharedBudget, Slice, Vm, profile};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// What the stand-in of a plugin tells the test about a moment.
const WAKE: &str = "tell Clock.wake";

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

#[derive(Default)]
struct Said {
    outs: Vec<Out>,
    /// With the time and `made_up` when each began.
    spans: Spans<(Instant, Duration)>,
    /// How much time that nothing waited for went by so far.
    made_up: Duration,
}

impl Outside for Said {
    /// Shows at once what is only for the one at the console. That is for errors, so a value that `drip run` prints stays alone.
    fn say(&mut self, out: Out) {
        match out {
            Out::Log { text } => eprintln!("log: {text}"),
            Out::SpanBegan { task, name } => {
                (self.spans).began(task, name, (Instant::now(), self.made_up));
            }
            Out::SpanEnded { task } => {
                if let Some((name, (began, made_up))) = self.spans.ended(task) {
                    let time = began.elapsed() + (self.made_up - made_up);
                    eprintln!("span: {name} took {}", shown(time));
                }
            }
            out => {
                if let Out::Ended { task, .. } = out {
                    self.spans.gone(task);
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
fn event(live: &mut Live<Vm>, said: &mut Said, scope: u64, start: u32) -> Option<u64> {
    let before = said.outs.len();
    live.event(said, scope, start, vec![]);
    match said.outs.get(before) {
        Some(Out::Began { task, .. }) => Some(*task),
        _ => None,
    }
}

/// What a phone does before each frame. The renderer for tests refuses what the one on the phone refuses.
fn draw(live: &mut Live<Vm>, said: &mut Said, window: &mut Window, meter: &mut Meter) {
    let (began, script) = (Instant::now(), profile::total().time);
    let drawn = live.present(said, &mut Letters);
    let good = drawn.and_then(|bytes| window.apply(&bytes));
    good.expect("the engine and the renderer know the same bytes");
    meter.layout += began
        .elapsed()
        .saturating_sub(profile::total().time - script);
}

/// A step of a test that isn't over yet.
struct Begun {
    call: u64,
    what: String,
    at: Instant,
    script: profile::Total,
    layout: Duration,
    /// How many views were drawn before, and how many sources fetched.
    drawn: usize,
    fetched: usize,
}

/// Measures the steps of a test, for `drip profile`.
#[derive(Default)]
struct Meter {
    on: bool,
    layout: Duration,
    begun: Vec<Begun>,
}

impl Meter {
    fn begin(&mut self, live: &Live<Vm>, call: u64, what: String) {
        if self.on {
            self.begun.push(Begun {
                call,
                what,
                script: profile::total(),
                layout: self.layout,
                drawn: live.views.watch.as_ref().map_or(0, |it| it.drawn.len()),
                fetched: live.views.watch.as_ref().map_or(0, |it| it.fetched.len()),
                at: Instant::now(),
            });
        }
    }

    fn end(&mut self, live: &Live<Vm>, call: u64, seen: &mut Seen) {
        let Some(at) = self.begun.iter().position(|it| it.call == call) else {
            return;
        };
        let begun = self.begun.remove(at);
        let (time, script) = (begun.at.elapsed(), profile::total());
        let drawn = live.views.watch.iter().flat_map(|it| &it.drawn);
        let drawn = drawn.skip(begun.drawn).map(|&(start, why)| {
            let why = match why {
                Why::New => "it's new".into(),
                Why::Read(cell) => match live.vm.cell_name(cell) {
                    Some(name) if matches!(cell, Cell::Field { .. }) => {
                        format!("a `{}` that it reads changed", in_file(&name))
                    }
                    Some(name) => format!("`{}` changed", in_file(&name)),
                    None => "something that it reads changed".into(),
                },
                Why::Inputs => "it gets other inputs".into(),
                Why::Again => "it can be seen again".into(),
            };
            // The block of a `list` has no name.
            let view = live.vm.text(start).strip_prefix("view ");
            (view.map_or("a row of a list", in_file).into(), why)
        });
        let drawn = drawn.collect();
        let fetched = live.views.watch.iter().flat_map(|it| &it.fetched);
        let fetched = fetched.skip(begun.fetched).map(|it| {
            let why = match it.why {
                WhyFetched::Empty => "it had no answer yet",
                WhyFetched::Failed => "the last fetch failed",
                WhyFetched::Late => "it's older than `fresh for`",
                WhyFetched::Expired => "`expire()` was called",
                WhyFetched::Refresh => "`refresh()` was called",
                WhyFetched::Get => "`get()` was called, and it had no answer that isn't old",
            };
            // The last view of the app itself, because a `page` of the language says nothing.
            let views = it.shown.iter().rev();
            let mut views = views.filter_map(|&it| live.vm.text(it).strip_prefix("view "));
            let by = views.find_map(|it| it.split_once('.'));
            let why = match (it.why, by) {
                (WhyFetched::Refresh | WhyFetched::Get, _) | (_, None) => why.into(),
                (_, Some((_, view))) => format!("`{view}` shows it, and {why}"),
            };
            let name = live.vm.text(it.fetch);
            (
                in_file(name.strip_prefix("fetch ").unwrap_or(name)).into(),
                why,
            )
        });
        let fetched = fetched.collect();
        seen.costs.get_or_insert_default().push(Cost {
            what: begun.what,
            time,
            script: script.time - begun.script.time,
            layout: self.layout - begun.layout,
            made: script.made - begun.script.made,
            drawn,
            fetched,
        });
    }
}

/// A name without its file, as it's written there.
fn in_file(name: &str) -> &str {
    name.split_once('.').map_or(name, |it| it.1)
}

/// The start of an app isn't a call.
const MAIN: u64 = u64::MAX;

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
    if seen.costs.is_some() {
        let spent = live.vm.spent().into_iter();
        seen.spent = spent
            .map(|it| (it.place.func, it.place.at, it.time, it.times))
            .collect();
    }
    show(&live.views, window, seen);
}

/// What a window shows now.
pub fn show(views: &Views, window: &Window, seen: &mut Seen) {
    let texts = |found: Vec<(u32, String)>| {
        let with_sites = |(node, text)| Text {
            text,
            sites: views.sites(node),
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
            let of_text = part.text.as_ref().map(|it| views.sites(it.0));
            let own = views.sites(part.node);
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
    let files = Pretend::new(0);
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
            costs: seen.costs.is_some().then(Vec::new),
            ..Seen::default()
        };
        take_older(&mut open(), OLDER).expect("it had room for the same values");
    }
    let saved = (!earlier.is_empty()).then(open);
    once(module.clone(), start, limits, time, &mut now, saved, seen)
}

/// A word of the app that has a time, such as `job Sync(every: 2h) { }` or `job Digest(at: 8h) { }`. The names of its fields say so, because
/// the record belongs to the plugin. On a phone the native half of that plugin reads the same fields.
struct Due {
    word: Word,
    start: u32,
    again: Option<Again>,
    at: Duration,
}

#[derive(Clone, Copy)]
enum Again {
    Every(Duration),
    /// A time of the day. The days of a test begin in London.
    Daily(Duration),
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a phone waits before it tries once more, and at most after many times.
const AGAIN: Duration = Duration::from_secs(30);
const AT_MOST: Duration = Duration::from_secs(5 * 60 * 60);

impl Again {
    fn after(self, clock: i64, now: Duration) -> Duration {
        match self {
            Again::Every(every) => now + every,
            Again::Daily(at) => {
                let day = DAY.as_millis() as i64;
                let gone = (clock - at.as_millis() as i64).rem_euclid(day);
                now + Duration::from_millis((day - gone) as u64)
            }
        }
    }
}

/// The jobs in a test, which `Clock.move` runs when they are due. One at a time, as on a phone.
#[derive(Default)]
struct Jobs {
    all: Vec<Due>,
    /// The moments from `Clock.wake`, each with the name of its word and how often it failed.
    moments: Vec<(String, Duration, u32)>,
    /// Those of the last moment, one for each open scope.
    waiting: Vec<(u64, u32)>,
    /// The last moment.
    last: Option<(String, u32)>,
    /// The task of the one that runs.
    runs: Option<u64>,
}

impl Jobs {
    /// Those in a scope are there as long as it's open. Each counts from when it came.
    fn look(&mut self, live: &mut Live<Vm>, said: &mut Said, clock: i64, now: Duration) {
        let words = live.words(said);
        self.all.retain(|due| words.contains(&due.word));
        for word in words {
            let field = |of: &str| {
                word.fields.iter().find_map(|field| match field {
                    (name, Value::Int(time)) if name == of => {
                        u64::try_from(*time).ok().map(Duration::from_millis)
                    }
                    _ => None,
                })
            };
            let every = field("every").filter(|it| !it.is_zero());
            let again = field("at").map(Again::Daily).or(every.map(Again::Every));
            if let Some(start) = word.start
                && !self.all.iter().any(|due| due.word == word)
            {
                self.all.push(Due {
                    at: again.map_or(now, |it| it.after(clock, now)),
                    word,
                    start,
                    again,
                });
            }
        }
    }

    /// What `Clock.wake` says.
    fn wake(&mut self, name: &str, at: Option<Duration>) {
        self.moments.retain(|it| it.0 != name);
        self.moments.extend(at.map(|at| (name.into(), at, 0)));
    }

    /// The moment of the one that is due first until then.
    fn next(&self, now: Duration, until: Duration) -> Option<Duration> {
        if self.runs.is_some() {
            return None;
        }
        if !self.waiting.is_empty() {
            return Some(now);
        }
        let there = |name: &str| self.all.iter().any(|due| due.word.name == name);
        let all = self.all.iter().filter(|due| due.again.is_some());
        let moments = self.moments.iter().filter(|it| there(&it.0));
        let all = all.map(|due| due.at).chain(moments.map(|it| it.1));
        all.min().map(|at| at.max(now)).filter(|at| *at <= until)
    }

    /// The scope and the start of the one that [`Jobs::next`] meant, now that it's time.
    fn take(&mut self, clock: i64, now: Duration) -> Option<(u64, u32)> {
        if self.waiting.is_empty() {
            self.last = None;
            let mut dues = self.all.iter_mut();
            if let Some(due) = dues.find(|due| due.again.is_some() && due.at <= now) {
                // On a phone that slept too, it runs once for all the times that it missed.
                due.at = due.again.map_or(now, |it| it.after(clock, now));
                let name = &due.word.name;
                // This is the next try too, if the last turn failed.
                self.moments.retain(|it| it.2 == 0 || it.0 != *name);
                self.last = Some((name.clone(), 0));
                return Some((due.word.scope, due.start));
            }
            let there = |name: &str| self.all.iter().any(|due| due.word.name == name);
            let mut moments = self.moments.iter();
            let at = moments.position(|it| it.1 <= now && there(&it.0))?;
            let (name, _, failed) = self.moments.remove(at);
            let all = self.all.iter().filter(|due| due.word.name == name);
            self.waiting = all.map(|due| (due.word.scope, due.start)).collect();
            self.last = Some((name, failed));
        }
        self.waiting.pop()
    }

    /// The one that runs says that it failed, so it's tried again.
    fn failed(&mut self, now: Duration) {
        if let Some((name, failed)) = self.last.take()
            && !self.moments.iter().any(|it| it.0 == name)
        {
            let wait = AGAIN * 2u32.pow(failed.min(16));
            self.moments
                .push((name, now + wait.min(AT_MOST), failed + 1));
        }
    }
}

/// A bug in what gives a state its first value, or in what makes a `saved` from one of another type.
fn is_bad_start(out: &Out) -> bool {
    matches!(out, Out::BadFirst | Out::BadTurn { .. })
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
    let module_arc = Arc::new(module.clone());
    let kinds = module.scopes.clone();
    let hears: Vec<String> = (module.starts.iter().map(|it| it.name.clone()))
        .filter(|name| heard(name).is_some())
        .collect();
    let mut live = Live::new(Vm::empty(limits), module, saved, &mut said);
    let mut workers = TestWorkers::new(module_arc, limits);
    let start = live.vm.name(start);
    let mut meter = Meter {
        on: seen.costs.is_some(),
        ..Meter::default()
    };
    if meter.on {
        live.views.watch = Some(Watch::default());
    }
    if seen.want == Want::Start {
        meter.begin(&live, MAIN, "main()".into());
    }
    let mut own = None;
    if !said.outs.iter().any(is_bad_start) {
        live.tick(&mut said, time.now(*now));
        own = event(&mut live, &mut said, APP, start);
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
    let mut jobs = Jobs::default();
    // `drip run` has no clock that moves.
    if seen.want != Want::Start {
        jobs.look(&mut live, &mut said, time.now(*now), *now);
    }
    live.deliver(&mut said, &Window::begins())
        .expect("a window has a size");
    loop {
        let out = std::mem::take(&mut said.outs);
        // Also one in something else that ran because of it, such as an `on change`.
        let bug = |out: &Out| is_bad_start(out) || matches!(out, Out::Ended { end: End::Bug, .. });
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
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => {
                    if let ("Clock.move", [Value::Int(time)]) = (live.vm.text(*effect), &**inputs) {
                        meter.begin(&live, *call, format!("Clock.move({})", duration(*time)));
                    }
                }
                Out::Cancel { call } => {
                    workers.cancel(*call);
                    if let Some(at) = answers.remove(call) {
                        let why = match &closed {
                            _ if undone => Some("an `else undo` ended its event".into()),
                            Some(scope) => Some(format!("`{}` closed", in_file(scope))),
                            None => None,
                        };
                        seen.asked[at].came = Came::Dropped(*now, why);
                    }
                }
                Out::Tell { effect, inputs } if live.vm.text(*effect) == WAKE => {
                    if let [Value::Text(name), Value::Bool(there), Value::Int(at)] = &**inputs {
                        let left = u64::try_from(at - time.now(*now)).unwrap_or(0);
                        let at = there.then(|| *now + Duration::from_millis(left));
                        jobs.wake(name, at);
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
                Out::Opened { .. } | Out::Closed { .. } if seen.want != Want::Start => {
                    jobs.look(&mut live, &mut said, time.now(*now), *now);
                }
                Out::Ended { task, .. } if jobs.runs == Some(task) => jobs.runs = None,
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
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Started(inputs));
                        timers.quiet(call, *now);
                    }
                    (GAVE, _) => {
                        // Its last lines may have changed something, and nobody looked since.
                        if seen.want == Want::Screen {
                            draw(&mut live, &mut said, &mut window, &mut meter);
                        }
                        see(&live, &window, seen);
                        // The app may be closed now, and what it did is saved.
                        live.answer(&mut said, call, vec![]);
                        if let Some(files) = live.saved() {
                            files.flush().expect("memory has no trouble");
                        }
                        return Outcome::Gave(inputs);
                    }
                    // A job is over.
                    (how @ ("word.done" | "word.failed"), _) => {
                        if how == "word.failed" {
                            jobs.failed(*now);
                        }
                        live.answer(&mut said, call, vec![]);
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
                        meter.begin(&live, call, "open".into());
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.resize", [Value::Int(width)]) => {
                        let width = i32::try_from(*width).unwrap_or(0).clamp(1, 10_000);
                        meter.begin(&live, call, format!("resize({width})"));
                        live.deliver(&mut said, &Window::sized(width))
                            .expect("a window has a size");
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Drawn);
                        timers.quiet(call, *now);
                    }
                    ("screen.shows", [Value::Text(what)]) => {
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        asked.insert(call, Asked::Shows(what.clone()));
                        timers.quiet(call, *now);
                    }
                    (
                        does @ ("screen.press" | "screen.write"),
                        [Value::Text(what), Value::Text(by)],
                    ) => {
                        let types = does == "screen.write";
                        draw(&mut live, &mut said, &mut window, &mut meter);
                        let name = if types { "write" } else { "press" };
                        let near = match &**by {
                            "" => String::new(),
                            by => format!(", by: {}", quoted(by)),
                        };
                        meter.begin(&live, call, format!("{name}({}{near})", quoted(what)));
                        let parent = |node| live.views.parent(node);
                        let events = if types {
                            window.write(what, by, parent)
                        } else {
                            window.press(what, by, parent).map(|event| vec![event])
                        };
                        for event in events.iter().flatten() {
                            live.deliver(&mut said, event).expect("it's there");
                        }
                        if events.is_none() {
                            seen.missed = Some(Missed {
                                types,
                                what: what.clone(),
                                by: by.clone(),
                                among: vec![],
                            });
                        }
                        asked.insert(call, Asked::Found(events.is_some()));
                        timers.quiet(call, *now);
                    }
                    (EVENT, _) => {
                        meter.begin(&live, call, "event { }".into());
                        let start = live.vm.name(EVENT);
                        if let Some(task) = event(&mut live, &mut said, APP, start) {
                            events.insert(call, (task, false));
                        }
                        timers.quiet(call, *now);
                    }
                    (name, _) if name.starts_with(HAPPEN) => {
                        let event = name[HAPPEN.len()..].to_string();
                        meter.begin(&live, call, format!("happen({})", in_file(&event)));
                        let starts = hears.iter().filter(|it| heard(it) == Some(&event));
                        let starts: Vec<u32> = starts.map(|it| live.vm.name(it)).collect();
                        live.happened(&mut said, &event, &starts, inputs);
                        timers.quiet(call, *now);
                    }
                    (name, _) if name.starts_with(WORKER) => {
                        let start = without_hosts(name).0.to_string();
                        if let Err(bug) = workers.start(call, start, inputs) {
                            if let Some(task) = live.task_of(call) {
                                live.vm.fail_task(task, bug);
                            } else {
                                live.vm.record_failure(
                                    0,
                                    Failure {
                                        bug,
                                        places: Vec::new(),
                                    },
                                );
                            }
                            live.fail_call(&mut said, call);
                        }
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
        if workers.deliver(&mut live, &mut said) {
            continue;
        }
        let Some(next) = timers.next() else {
            see(&live, &window, seen);
            return Outcome::Stopped;
        };
        let due = jobs.next(*now, next.max(*now));
        let next = due.unwrap_or(next);
        if !time.sleep(next.saturating_sub(*now)) {
            return Outcome::TooLong;
        }
        *now = next.max(*now);
        said.made_up = time.made_up(*now);
        live.tick(&mut said, time.now(*now));
        if due.is_some() {
            if let Some((scope, start)) = jobs.take(time.now(*now), *now) {
                jobs.runs = event(&mut live, &mut said, scope, start);
            }
            continue;
        }
        let call = timers.over(*now).expect("it was due next");
        if asked.contains_key(&call) {
            draw(&mut live, &mut said, &mut window, &mut meter);
            // What it shows now may have begun something, such as a fetch.
            if !said.outs.is_empty() {
                timers.quiet(call, *now);
                continue;
            }
        }
        meter.end(&live, call, seen);
        if let Some(at) = answers.remove(&call) {
            seen.asked[at].came = Came::Answered(*now, answered);
            answered += 1;
        }
        let results = match (events.remove(&call), asked.remove(&call)) {
            (Some((_, done)), _) => vec![Value::Bool(done)],
            (_, Some(Asked::Shows(what))) => vec![Value::Bool(window.shows(&what))],
            (_, Some(Asked::Found(good))) => vec![Value::Bool(good)],
            (_, Some(Asked::Started(results))) => {
                meter.end(&live, MAIN, seen);
                see(&live, &window, seen);
                return Outcome::Gave(results);
            }
            _ => vec![],
        };
        live.answer(&mut said, call, results);
    }
}

/// Runs `worker fn` calls in `drip test` and `drip run` on background threads without needing `drip-android`.
struct TestWorkers {
    module: Arc<Checked>,
    limits: Limits,
    budget: Arc<SharedBudget>,
    tx: mpsc::Sender<TestWorkerDone>,
    rx: mpsc::Receiver<TestWorkerDone>,
    running: HashMap<u64, Arc<AtomicBool>>,
    handles: Vec<JoinHandle<()>>,
}

enum TestWorkerLine {
    Log(String),
    Took(String, Duration),
}

struct TestWorkerDone {
    call: u64,
    outcome: Result<Vec<Value>, Failure>,
    lines: Vec<TestWorkerLine>,
}

impl TestWorkers {
    fn new(module: Arc<Checked>, limits: Limits) -> Self {
        let (tx, rx) = mpsc::channel();
        let cap = limits.bytes.min(64 << 20);
        Self {
            module,
            limits: Limits {
                bytes: cap,
                ..limits
            },
            budget: SharedBudget::new(cap),
            tx,
            rx,
            running: HashMap::new(),
            handles: Vec::new(),
        }
    }

    fn start(&mut self, call: u64, start: String, inputs: Vec<Value>) -> Result<(), Bug> {
        if self.running.len() >= 64 {
            return Err(Bug::Time);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.running.insert(call, cancelled.clone());
        let module = self.module.clone();
        let limits = self.limits;
        let budget = self.budget.clone();
        let tx = self.tx.clone();
        let handle = thread::Builder::new()
            .name("drip-test-worker".into())
            .spawn(move || {
                let mut vm = Vm::with_budget(limits, Some(budget));
                vm.load(0, (*module).clone());
                let mut quiet = QuietWorkerEngine;
                if !vm.open(APP, 0, 0, 0, &mut quiet) {
                    let _ = vm.fill(&mut quiet);
                }
                let _ = vm.failures();
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                let start_id = vm.name(&start);
                if !vm.begin(1, 0, start_id, APP, inputs) {
                    let _ = tx.send(TestWorkerDone {
                        call,
                        outcome: Err(Failure {
                            bug: Bug::Stop(0),
                            places: Vec::new(),
                        }),
                        lines: Vec::new(),
                    });
                    return;
                }
                let mut log = TestWorkerLog {
                    log: vm.name("log"),
                    begins: vm.name("span.begins"),
                    ends: vm.name("span.ends"),
                    spans: Spans::default(),
                    lines: Vec::new(),
                };
                let mut used = 0u64;
                let rest = loop {
                    if cancelled.load(Ordering::Relaxed) {
                        vm.cancel_slice(1);
                        return;
                    }
                    match vm.run_slice(1, 2_000_000, &mut used, &mut log) {
                        Slice::More => continue,
                        Slice::Rest(rest) => break rest,
                    }
                };
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                let outcome = match rest {
                    Rest::Ask { effect } if vm.text(effect) == WORKER_GAVE => {
                        let results = vm.asked(1);
                        vm.free(1);
                        Ok(results)
                    }
                    _ => {
                        let failure = vm.failures().pop().map(|it| it.1).unwrap_or(Failure {
                            bug: Bug::Stop(0),
                            places: Vec::new(),
                        });
                        vm.free(1);
                        Err(failure)
                    }
                };
                let _ = tx.send(TestWorkerDone {
                    call,
                    outcome,
                    lines: log.lines,
                });
            })
            .expect("worker thread");
        self.handles.push(handle);
        Ok(())
    }

    fn cancel(&mut self, call: u64) {
        if let Some(flag) = self.running.remove(&call) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn deliver(&mut self, live: &mut Live<Vm>, said: &mut Said) -> bool {
        let mut delivered = false;
        while let Ok(done) = self.rx.try_recv() {
            if self.apply(live, said, done) {
                delivered = true;
            }
        }
        if delivered || self.running.is_empty() {
            return delivered;
        }
        while !self.running.is_empty() {
            let Ok(done) = self.rx.recv() else {
                break;
            };
            if self.apply(live, said, done) {
                return true;
            }
        }
        false
    }

    fn apply(&mut self, live: &mut Live<Vm>, said: &mut Said, done: TestWorkerDone) -> bool {
        if self.running.remove(&done.call).is_none() {
            return false;
        }
        for line in done.lines {
            match line {
                TestWorkerLine::Log(text) => eprintln!("log: {text}"),
                TestWorkerLine::Took(name, time) => eprintln!("span: {name} took {}", shown(time)),
            }
        }
        match done.outcome {
            Ok(results) => live.answer(said, done.call, results),
            Err(mut failure) => {
                if let Some(task) = live.task_of(done.call)
                    && let Some((_, places)) = live.vm.task_places(task)
                {
                    let left = Failure::MOST.saturating_sub(failure.places.len());
                    failure.places.extend(places.into_iter().take(left));
                }
                live.vm.record_failure(0, failure);
                live.fail_call(said, done.call);
            }
        }
        true
    }
}

impl Drop for TestWorkers {
    fn drop(&mut self) {
        for flag in self.running.values() {
            flag.store(true, Ordering::Relaxed);
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

struct QuietWorkerEngine;

impl Hears for QuietWorkerEngine {}

impl Engine for QuietWorkerEngine {
    fn changes(&mut self, _: Cell, _: u64) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}

struct TestWorkerLog {
    log: u32,
    begins: u32,
    ends: u32,
    spans: Spans<Instant>,
    lines: Vec<TestWorkerLine>,
}

impl Hears for TestWorkerLog {
    fn tells(&mut self, effect: u32, inputs: &mut dyn Iterator<Item = EngineTold<'_>>) {
        let text = match inputs.next() {
            Some(EngineTold::Text(text)) => text.to_owned(),
            _ => String::new(),
        };
        if effect == self.log {
            self.lines.push(TestWorkerLine::Log(text));
        } else if effect == self.begins {
            self.spans.began(1, text, Instant::now());
        } else if effect == self.ends
            && let Some((name, began)) = self.spans.ended(1)
        {
            self.lines
                .push(TestWorkerLine::Took(name, began.elapsed()));
        }
    }
}

impl Engine for TestWorkerLog {
    fn changes(&mut self, _: Cell, _: u64) {}
    fn current(&self, _: u64, _: u32) -> Option<u64> {
        None
    }
    fn saved(&self, _: u64, _: u32) -> Option<&Kept> {
        None
    }
    fn rows(&self, _: &mut dyn FnMut(Row)) {}
    fn notes(&self, _: &mut dyn FnMut(Cell, u64)) {}
}
