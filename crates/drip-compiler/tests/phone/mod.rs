//! A phone for tests: the test is its clock, its network and its screen.

#![allow(dead_code, reason = "no test uses all of it")]

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::{GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Folders, Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// What the next number by chance comes from.
static CHANCE: AtomicU64 = AtomicU64::new(0x0123_4567_89ab_cdef);

pub const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// Some day in 2026
pub const BEGIN: i64 = 1_780_000_000_000;

#[derive(Default)]
pub struct Said(pub Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// Real plugins that some of the tests use. Only the ones that a file names get into its module.
const PLUGINS: [(&str, &str); 3] = [
    (
        "background",
        include_str!("../../../../plugins/background.drip"),
    ),
    ("http", include_str!("../../../../plugins/http.drip")),
    ("outbox", include_str!("../../../../plugins/outbox.drip")),
];

/// The module, and the start of each function without inputs.
pub fn module(text: &str) -> (Checked, HashMap<String, String>) {
    let net = "pub effect Net { get(path: text) -> text }
pub type Wire { }
pub effect Wires {
  open<T>(path: text, run: (Wire) -> T!) -> T!
  next(wire: Wire) -> [text]!
}";
    let source = |name, text, plugin| Source { name, text, plugin };
    let mut files = vec![("main", text), ("net", net)];
    let used = |name: &str| text.lines().any(|it| it.strip_prefix("use ") == Some(name));
    files.extend(PLUGINS.iter().filter(|it| used(it.0)));
    let sources = files
        .iter()
        .map(|&(name, text)| source(name, text, name != "main"));
    let checked = check(&sources.collect::<Vec<_>>());
    let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
    let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
    let named = |name: &str| {
        app.decls
            .iter()
            .position(|it| it.name == name && it.file == 0)
    };
    let functions = text.lines().filter_map(|line| {
        let (name, inputs) = line.strip_prefix("fn ")?.split_once('(')?;
        inputs.starts_with(')').then(|| named(name).unwrap())
    });
    let wanted: Vec<usize> = functions.collect();
    let built = build_to_run(&app, &wanted).unwrap_or_else(|errors| panic!("{errors:?}"));
    for run in &built.runs {
        assert!(run.func.is_ok(), "{:?}", run.func);
    }
    let starts = built.runs.iter();
    let starts = starts.map(|run| (app.decls[run.decl].name.clone(), run.start.clone()));
    (built.module, starts.collect())
}

pub struct App {
    pub live: Live<Vm>,
    starts: HashMap<String, String>,
    pub now: i64,
    /// What it asked the network and has no answer for.
    pub asked: Vec<(u64, String)>,
    /// Everything it ever asked, how often it was cancelled, and what the last function gave.
    pub count: usize,
    pub cancelled: usize,
    /// How many events couldn't be saved.
    pub not_saved: usize,
    pub gave: Option<Vec<Value>>,
    /// The `id` and the `text` of each form that was sent.
    pub posted: Vec<(String, String)>,
    /// The moments of the jobs, as they were planned.
    pub planned: Vec<Option<i64>>,
    /// The calls of `wait(0ms)`.
    waits: Vec<u64>,
}

impl App {
    pub fn new(text: &str, saved: Option<Saved>, now: i64) -> Self {
        let mut said = Said::default();
        let (module, starts) = module(text);
        let mut app = App {
            live: Live::new(Vm::empty(LIMITS), module, saved, &mut said),
            starts,
            now,
            asked: vec![],
            count: 0,
            cancelled: 0,
            not_saved: 0,
            gave: None,
            posted: vec![],
            planned: vec![],
            waits: vec![],
        };
        app.heard(said);
        app.moves(0);
        app
    }

    pub fn does(&mut self, what: impl FnOnce(&mut Live<Vm>, &mut Said)) {
        let mut said = Said::default();
        what(&mut self.live, &mut said);
        self.heard(said);
    }

    fn heard(&mut self, said: Said) {
        for out in said.0 {
            match out {
                Out::Start {
                    call,
                    effect,
                    inputs,
                } => match (self.live.vm.text(effect), &*inputs) {
                    (GAVE, _) => {
                        self.gave = Some(inputs);
                        self.does(|live, out| live.answer(out, call, vec![]));
                    }
                    ("net.Net.get", [Value::Text(path)]) => {
                        self.asked.push((call, path.clone()));
                        self.count += 1;
                    }
                    (name, [Value::Text(path)]) if name.starts_with("net.Wires.open") => {
                        self.asked.push((call, format!("open {path}")));
                        self.count += 1;
                    }
                    ("net.Wires.next", [Value::Int(wire)]) => {
                        self.asked.push((call, format!("next {wire}")));
                    }
                    (
                        name,
                        [
                            Value::Text(path),
                            Value::Map(form),
                            _,
                            Value::Int(15_000),
                            Value::Int(30_000),
                            Value::Int(5),
                            Value::Int(8_388_608),
                            Value::Map(_),
                            // Sent as most forms are.
                            Value::Int(0),
                            Value::Map(query),
                        ],
                    ) if name.starts_with("http.Http.post") && query.is_empty() => {
                        let named = |name: &str| {
                            let name = Value::Text(name.into());
                            match form.iter().find(|it| it.0 == name) {
                                Some((_, Value::Text(text))) => text.clone(),
                                other => panic!("{other:?}"),
                            }
                        };
                        let what = format!("post {path} {}", named("text"));
                        self.asked.push((call, what));
                        self.posted.push((named("id"), named("text")));
                    }
                    ("Clock.now", []) => {
                        let now = Value::Int(self.now);
                        self.does(|live, out| live.answer(out, call, vec![now]));
                    }
                    ("Random.int", &[Value::Int(from), Value::Int(to)]) => {
                        // Another one each time, also after a new start of the app.
                        let next = CHANCE.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
                        let number = from + ((next >> 20) as i64) % (to - from + 1);
                        self.does(|live, out| live.answer(out, call, vec![Value::Int(number)]));
                    }
                    ("wait", [Value::Int(0)]) => self.waits.push(call),
                    (name, inputs) => panic!("{name} {inputs:?}"),
                },
                Out::Tell { effect, inputs } => match (self.live.vm.text(effect), &*inputs) {
                    ("tell background.Jobs.plan", &[_, Value::Bool(some), Value::Int(at)]) => {
                        self.planned.push(some.then_some(at));
                    }
                    (name, inputs) => panic!("{name} {inputs:?}"),
                },
                Out::Cancel { call } => {
                    self.waits.retain(|it| *it != call);
                    self.asked.retain(|it| it.0 != call);
                    self.cancelled += 1;
                }
                Out::NotSaved(_) => self.not_saved += 1,
                Out::BadFirst | Out::BadTurn { .. } | Out::Refused | Out::Later => {
                    panic!("{out:?}")
                }
                _ => {}
            }
        }
    }

    /// Time goes on, and the app calls whenever the engine asked for it.
    pub fn moves(&mut self, by: i64) {
        let to = self.now + by;
        while let Some(next) = self.live.next_tick().filter(|&next| next <= to) {
            self.now = self.now.max(next);
            let now = self.now;
            self.does(|live, out| live.tick(out, now));
        }
        self.now = to;
        self.does(|live, out| live.tick(out, to));
    }

    /// Every `wait(0ms)` is over.
    pub fn goes_on(&mut self) {
        for call in std::mem::take(&mut self.waits) {
            self.does(|live, out| live.answer(out, call, vec![]));
        }
    }

    pub fn call(&mut self, name: &str) {
        let start = (self.live.vm).name(&self.starts[name]);
        self.gave = None;
        self.does(|live, out| live.event(out, APP, start, vec![]));
    }

    pub fn see(&mut self, name: &str) -> String {
        self.call(&format!("see_{name}"));
        match self.gave.take().as_deref() {
            Some([Value::Text(text)]) => text.clone(),
            other => panic!("{name}: {other:?}"),
        }
    }

    pub fn look(&mut self, scope: u64, name: &str, shown: bool) {
        let fetch = self.live.vm.name(&format!("fetch main.{name}"));
        self.does(|live, out| live.look(out, scope, fetch, shown));
    }

    pub fn show(&mut self, name: &str) {
        self.look(APP, name, true);
    }

    pub fn hide(&mut self, name: &str) {
        self.look(APP, name, false);
    }

    pub fn online(&mut self) {
        self.does(|live, out| live.online(out));
    }

    /// The answer of the network. An empty one is a failure.
    pub fn answers(&mut self, path: &str, body: &str) {
        let at = self.asked.iter().position(|it| it.1 == path);
        let (call, _) = self
            .asked
            .remove(at.unwrap_or_else(|| panic!("nobody asked for {path}")));
        self.does(|live, out| live.answer(out, call, vec![Value::Text(body.into())]));
    }

    /// The answer to a call that can fail, and that went well.
    pub fn answers_with(&mut self, path: &str, value: Value) {
        let at = self.asked.iter().position(|it| it.1 == path);
        let (call, _) = self
            .asked
            .remove(at.unwrap_or_else(|| panic!("nobody asked for {path}")));
        self.does(|live, out| live.answer(out, call, went_well(Some(value))));
    }

    /// An answer that comes for a call from before, also for one that was cancelled.
    pub fn answers_late(&mut self, call: u64, body: &str) {
        self.does(|live, out| live.answer(out, call, vec![Value::Text(body.into())]));
    }

    /// The server takes the connection with this path. Gives its number.
    pub fn connects(&mut self, path: &str) -> u64 {
        let path = format!("open {path}");
        let at = self.asked.iter().position(|it| it.1 == path);
        let (call, _) = self
            .asked
            .remove(at.unwrap_or_else(|| panic!("nobody wants {path}")));
        self.does(|live, out| live.answer(out, call, went_well(None)));
        call
    }

    /// The call that waits for the next message of this connection.
    pub fn next_of(&self, wire: u64) -> Option<u64> {
        let next = format!("next {wire}");
        self.asked.iter().find(|it| it.1 == next).map(|it| it.0)
    }

    /// The server sends these, or breaks the connection when there are none.
    pub fn sends(&mut self, wire: u64, messages: &[&str]) {
        let call = self.next_of(wire).expect("it waits for a message");
        self.asked.retain(|it| it.0 != call);
        self.sends_late(call, messages);
    }

    /// The same for a call from before.
    pub fn sends_late(&mut self, call: u64, messages: &[&str]) {
        let all = messages.iter().map(|it| Value::Text((*it).into()));
        let mut results = went_well(Some(Value::List(all.collect())));
        if messages.is_empty() {
            // `.TimedOut`
            (results[0], results[1]) = (Value::Bool(true), Value::Int(1));
        }
        self.does(|live, out| live.answer(out, call, results));
    }

    /// The scope of the inputs that were opened last.
    pub fn last_place(&self) -> u64 {
        self.live.scopes().last().unwrap().0
    }
}

/// The results of a `T!`: whether it failed, why, and the value.
fn went_well(value: Option<Value>) -> Vec<Value> {
    let why = [Value::Int(0), Value::Nil, Value::Text(String::new())];
    let all = std::iter::once(Value::Bool(false)).chain(why);
    all.chain(value).collect()
}

/// The folder of each place
const PLACES: [&str; 3] = ["files", "device", "cache"];

/// Goes with its files when the test is over.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("drip-old-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    pub fn open(&self) -> Saved {
        let [files, device, cache] = PLACES.map(|name| self.0.join(name));
        let folders = Folders {
            files: &files,
            device: &device,
            cache: &cache,
        };
        Saved::open(&folders, ToyVault::default()).unwrap()
    }

    /// Whether some file has this text in it.
    pub fn has(&self, text: &str) -> bool {
        PLACES.iter().any(|place| self.has_in(place, text))
    }

    pub fn has_in(&self, place: &str, text: &str) -> bool {
        let files = std::fs::read_dir(self.0.join(place)).unwrap();
        let mut files = files.map(|file| std::fs::read(file.unwrap().path()).unwrap());
        files.any(|file| file.windows(text.len()).any(|it| it == text.as_bytes()))
    }

    pub fn files_in(&self, place: &str) -> Vec<String> {
        std::fs::read_dir(self.0.join(place))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// The phone is short of space.
    pub fn clear_cache(&self) {
        std::fs::remove_dir_all(self.0.join("cache")).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
