//! A phone for tests: the test is its clock, its network and its screen.

#![allow(dead_code, reason = "no test uses all of it")]

use drip_code::border::{APP, Interpreter, Value};
use drip_code::{Checked, Is, Module, Shape, Type};
use drip_compiler::{GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::{Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::collections::HashMap;
use std::path::PathBuf;

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

/// Some day in 2026
pub const BEGIN: i64 = 1_780_000_000_000;

#[derive(Default)]
pub struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// The module, and the start of each function without inputs.
pub fn module(text: &str) -> (Checked, HashMap<String, String>) {
    let net = "pub effect Net { get(path: text) -> text }";
    let source = |name, text, plugin| Source { name, text, plugin };
    let checked = check(&[source("main", text, false), source("net", net, true)]);
    let files = [("main", text), ("net", net)];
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
    (keeps(&built.module), starts.collect())
}

/// The compiler doesn't write the shapes of what is saved yet, so this does it for the two sources here, which are a `text`.
fn keeps(module: &Module) -> Checked {
    let mut module = module.clone();
    let ty = |ty| module.types.iter().position(|&it| it == ty).unwrap() as u16;
    let [bool, int, text] = [Type::Bool, Type::Int, Type::Text].map(ty);
    let shape = |slots: &[u16], is| Shape {
        slots: slots.to_vec(),
        is,
    };
    module.shapes = vec![
        shape(&[text], Is::Plain("text".into())),
        shape(&[ty(Type::Opt(text))], Is::Maybe(0)),
        shape(&[int], Is::Plain("time".into())),
        shape(&[bool, int], Is::Maybe(2)),
        shape(&[bool], Is::Plain("bool".into())),
    ];
    for state in &mut module.states {
        state.saved = match &*state.name {
            "main.kept" | "main.opened" => Some(1),
            "main.kept updated" | "main.opened updated" => Some(3),
            "main.kept old" | "main.opened old" => Some(4),
            _ => None,
        };
    }
    drip_code::check(module).unwrap()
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
    pub gave: Option<Vec<Value>>,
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
            gave: None,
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
                    (name, _) => panic!("{name}"),
                },
                Out::Cancel { call } => {
                    self.asked.retain(|it| it.0 != call);
                    self.cancelled += 1;
                }
                Out::BadFirst | Out::Refused | Out::Later => panic!("{out:?}"),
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

    /// An answer that comes for a call from before, also for one that was cancelled.
    pub fn answers_late(&mut self, call: u64, body: &str) {
        self.does(|live, out| live.answer(out, call, vec![Value::Text(body.into())]));
    }

    /// The scope of the inputs that were opened last.
    pub fn last_place(&self) -> u64 {
        self.live.scopes().last().unwrap().0
    }
}

/// Goes with its files when the test is over.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("drip-old-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    pub fn open(&self) -> Saved {
        Saved::open(&self.0, ToyVault::default()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
