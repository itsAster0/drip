//! How sources get old: each line of `docs/spec.md#getting-old`, with a clock and a network that the test moves.

use drip_code::Checked;
use drip_code::border::{APP, Interpreter, Value};
use drip_compiler::{GAVE, Source, build_to_run, check};
use drip_engine::live::{Live, Out, Outside};
use drip_engine::saved::Saved;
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

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
/// Some day in 2026
const BEGIN: i64 = 1_780_000_000_000;

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// The module, and the start of each function without inputs.
fn module(text: &str) -> (Checked, HashMap<String, String>) {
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
    let starts = starts.map(|run| (built.name(run.decl).to_string(), run.start.clone()));
    (built.module.clone(), starts.collect())
}

struct App {
    live: Live<Vm>,
    starts: HashMap<String, String>,
    now: i64,
    /// What it asked the network and has no answer for.
    asked: Vec<(u64, String)>,
    /// Everything it ever asked, how often it was cancelled, and what the last function gave.
    count: usize,
    cancelled: usize,
    gave: Option<Vec<Value>>,
}

impl App {
    fn new() -> Self {
        Self::with(None, BEGIN)
    }

    fn with(saved: Option<Saved>, now: i64) -> Self {
        let mut said = Said::default();
        let (module, starts) = module(include_str!("old.drip"));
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

    fn does(&mut self, what: impl FnOnce(&mut Live<Vm>, &mut Said)) {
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
    fn moves(&mut self, by: i64) {
        let to = self.now + by;
        while let Some(next) = self.live.next_tick().filter(|&next| next <= to) {
            self.now = self.now.max(next);
            let now = self.now;
            self.does(|live, out| live.tick(out, now));
        }
        self.now = to;
        self.does(|live, out| live.tick(out, to));
    }

    fn call(&mut self, name: &str) {
        let start = (self.live.vm).name(&self.starts[name]);
        self.gave = None;
        self.does(|live, out| live.event(out, APP, start, vec![]));
    }

    fn see(&mut self, name: &str) -> String {
        self.call(&format!("see_{name}"));
        match self.gave.take().as_deref() {
            Some([Value::Text(text)]) => text.clone(),
            other => panic!("{name}: {other:?}"),
        }
    }

    fn look(&mut self, scope: u64, name: &str, shown: bool) {
        let fetch = self.live.vm.name(&format!("fetch main.{name}"));
        self.does(|live, out| live.look(out, scope, fetch, shown));
    }

    fn show(&mut self, name: &str) {
        self.look(APP, name, true);
    }

    fn hide(&mut self, name: &str) {
        self.look(APP, name, false);
    }

    fn online(&mut self) {
        self.does(|live, out| live.online(out));
    }

    /// The answer of the network. An empty one is a failure.
    fn answers(&mut self, path: &str, body: &str) {
        let at = self.asked.iter().position(|it| it.1 == path);
        let (call, _) = self
            .asked
            .remove(at.unwrap_or_else(|| panic!("nobody asked for {path}")));
        self.does(|live, out| live.answer(out, call, vec![Value::Text(body.into())]));
    }

    /// The scope of the inputs that were opened last.
    fn last_place(&self) -> u64 {
        self.live.scopes().last().unwrap().0
    }
}

/// `fresh for 10m`: older than that, and it's fetched again by itself. The old value stays until the new one is there.
#[test]
fn what_is_shown_is_fetched_again_when_it_gets_old() {
    let mut app = App::new();
    assert_eq!(app.count, 0, "it isn't fetched before a screen shows it");
    app.show("news");
    assert_eq!(app.see("news"), "nothing, loading");
    app.answers("news", "one");
    assert_eq!(app.see("news"), "one");
    app.moves(10 * MINUTE - 1);
    assert_eq!((app.see("news").as_str(), app.count), ("one", 1));
    app.moves(1);
    assert_eq!(app.see("news"), "one, old, loading");
    app.answers("news", "two");
    assert_eq!((app.see("news").as_str(), app.count), ("two", 2));
}

/// What no screen shows isn't fetched. It's old all the same, and fetched when it's shown.
#[test]
fn what_no_screen_shows_is_not_fetched() {
    let mut app = App::new();
    app.show("news");
    app.answers("news", "one");
    app.hide("news");
    app.moves(HOUR);
    assert_eq!((app.see("news").as_str(), app.count), ("one, old", 1));
    app.online();
    assert_eq!(app.count, 1);
    app.show("news");
    assert_eq!(app.see("news"), "one, old, loading");
}

/// The app was away, so nobody asked for the time meanwhile.
#[test]
fn it_is_fetched_when_the_app_comes_back() {
    let mut app = App::new();
    app.show("news");
    app.answers("news", "one");
    app.now += 3 * HOUR;
    app.does(|live, out| live.tick(out, BEGIN + 3 * HOUR));
    assert_eq!(app.see("news"), "one, old, loading");
}

/// Without `fresh for`, it's fetched once each time the app opens.
#[test]
fn without_fresh_for_it_is_fetched_once() {
    let folder = Folder::new("opened");
    let mut app = App::with(Some(folder.open()), BEGIN);
    app.show("opened");
    app.answers("opened", "one");
    app.moves(1000 * HOUR);
    app.hide("opened");
    app.show("opened");
    assert_eq!((app.see("opened").as_str(), app.count), ("one", 1));
    drop(app);
    let mut app = App::with(Some(folder.open()), BEGIN + MINUTE);
    assert_eq!(app.see("opened"), "one, old");
    app.show("opened");
    assert_eq!(app.see("opened"), "one, old, loading");
    app.answers("opened", "two");
    app.show("opened");
    assert_eq!((app.see("opened").as_str(), app.count), ("two", 1));
}

/// `keep for 1d`: older than that, and it isn't shown at all. It's gone from the phone too.
#[test]
fn what_is_too_old_to_keep_goes() {
    let folder = Folder::new("kept");
    let mut app = App::with(Some(folder.open()), BEGIN);
    app.show("kept");
    app.answers("kept", "one");
    app.hide("kept");
    drop(app);

    // It's as old as it is, also after the app was closed.
    let mut app = App::with(Some(folder.open()), BEGIN + 4 * MINUTE);
    assert_eq!(app.see("kept"), "one");
    app.moves(MINUTE);
    assert_eq!(app.see("kept"), "one, old");
    app.moves(24 * HOUR - 5 * MINUTE - 1);
    assert_eq!(app.see("kept"), "one, old");
    app.moves(1);
    assert_eq!(app.see("kept"), "nothing");
    drop(app);
    let mut app = App::with(Some(folder.open()), BEGIN);
    assert_eq!(app.see("kept"), "nothing");
    assert_eq!(app.count, 0);
}

/// The value goes before the app shows anything, also when it wasn't open at that time. What is on the screen is fetched again.
#[test]
fn what_got_too_old_while_the_app_was_closed_goes() {
    let folder = Folder::new("closed");
    let mut app = App::with(Some(folder.open()), BEGIN);
    app.show("kept");
    app.answers("kept", "one");
    drop(app);
    let mut app = App::with(Some(folder.open()), BEGIN + 25 * HOUR);
    assert_eq!(app.see("kept"), "nothing");
    app.show("kept");
    app.answers("kept", "");
    assert_eq!(app.see("kept"), "nothing, No signal");
}

/// Both take a duration that is worked out from state.
#[test]
fn how_long_it_is_fresh_follows_state() {
    let mut app = App::new();
    app.show("moving");
    app.answers("moving", "one");
    app.moves(MINUTE);
    assert_eq!((app.see("moving").as_str(), app.count), ("one", 1));
    app.call("board");
    assert_eq!(app.see("moving"), "one, old, loading");
    app.answers("moving", "two");
    app.moves(10 * SECOND);
    assert_eq!(
        (app.see("moving").as_str(), app.count),
        ("two, old, loading", 3)
    );
}

/// After a failure it waits longer each time.
#[test]
fn after_a_failure_it_waits_longer_each_time() {
    let mut app = App::new();
    app.show("news");
    for wait in [2, 4, 8, 16, 32, 64, 128, 256, 300, 300] {
        app.answers("news", "");
        assert_eq!(app.see("news"), "nothing, No signal");
        app.moves(wait * SECOND - 1);
        assert!(app.asked.is_empty(), "too early after {wait} seconds");
        app.moves(1);
        assert_eq!(app.asked.len(), 1, "too late after {wait} seconds");
    }
    // A good one starts over.
    app.answers("news", "one");
    assert_eq!(app.see("news"), "one");
    app.moves(10 * MINUTE);
    app.answers("news", "");
    assert_eq!(app.see("news"), "one, old, No signal");
    app.moves(2 * SECOND);
    assert_eq!(app.asked.len(), 1);
}

/// It tries again when the network is back, and `refresh()` never waits.
#[test]
fn the_network_and_refresh_end_the_wait() {
    let mut app = App::new();
    app.show("news");
    for _ in 0..5 {
        app.answers("news", "");
        app.online();
        assert_eq!(app.asked.len(), 1);
    }
    app.answers("news", "");
    app.call("refresh_news");
    assert_eq!(app.asked.len(), 1);
    app.answers("news", "");
    app.hide("news");
    app.show("news");
    assert_eq!(app.asked.len(), 1);
}

/// When the phone's clock was set back, an answer from the future counts as old.
#[test]
fn an_answer_from_the_future_is_old() {
    let mut app = App::new();
    app.show("news");
    app.answers("news", "one");
    app.now -= HOUR;
    let now = app.now;
    app.does(|live, out| live.tick(out, now));
    assert_eq!(app.see("news"), "one, old, loading");
    app.answers("news", "two");
    assert_eq!(app.see("news"), "two");
    app.moves(9 * MINUTE);
    assert_eq!(app.count, 2);
}

/// Each set of inputs has its own age, and a late answer never gets into another one.
#[test]
fn a_late_answer_stays_with_its_inputs() {
    let mut app = App::new();
    assert_eq!(app.see("app"), "nothing");
    let first = app.last_place();
    app.look(first, "found", true);
    app.look(first, "found", false);
    assert_eq!(app.cancelled, 1, "nobody waits for it any more");
    app.look(first, "found", true);
    assert_eq!(app.see("apple"), "nothing");
    let second = app.last_place();
    assert_ne!(first, second);
    app.look(second, "found", true);
    app.answers("apple", "apple pie");
    app.answers("app", "app pie");
    assert_eq!(app.see("apple"), "apple pie");
    assert_eq!(app.see("app"), "app pie");
}

/// The 32 that were left last stay, and what a screen shows does too.
#[test]
fn places_for_inputs_go() {
    let mut app = App::new();
    assert_eq!(app.see("app"), "nothing");
    let shown = app.last_place();
    app.look(shown, "found", true);
    app.answers("app", "app pie");
    app.call("many");
    assert_eq!(app.live.scopes().count(), 1 + 1 + 32);
    assert_eq!(app.see("app"), "app pie");
}

/// `expire()` fetches what is shown. While a fetch runs, its answer may be from before the change, so another one follows.
#[test]
fn expire_fetches_what_is_shown() {
    let mut app = App::new();
    app.show("news");
    app.answers("news", "one");
    app.call("expire_news");
    assert_eq!(app.see("news"), "one, old, loading");
    app.call("expire_news");
    assert_eq!(app.asked.len(), 1);
    app.answers("news", "two");
    assert_eq!(app.see("news"), "two, old, loading");
    app.answers("news", "three");
    assert_eq!((app.see("news").as_str(), app.count), ("three", 3));
}

/// Leaving cancels the fetch, unless code waits for it.
#[test]
fn leaving_cancels_the_fetch() {
    let mut app = App::new();
    app.show("news");
    app.hide("news");
    assert_eq!((app.see("news").as_str(), app.cancelled), ("nothing", 1));
    app.show("news");
    app.call("get_news");
    assert_eq!(app.asked.len(), 1, "it joins");
    app.hide("news");
    assert_eq!(
        (app.see("news").as_str(), app.cancelled),
        ("nothing, loading", 1)
    );
    app.gave = None;
    app.answers("news", "one");
    assert_eq!(app.gave, Some(vec![Value::Text("one".into())]));
    assert_eq!(app.see("news"), "one");
}

/// `loading` is true exactly when a fetch runs, also when the tap that asked for it is taken back.
#[test]
fn loading_is_the_truth() {
    let mut app = App::new();
    app.call("refresh_or_undo");
    assert_eq!(app.see("news"), "nothing, loading");
    app.answers("tap", "");
    assert_eq!(app.see("news"), "nothing, loading");
    app.answers("news", "one");
    assert_eq!(app.see("news"), "one");
}

/// A tap that fails later doesn't take back what the server said, also when it said the same.
#[test]
fn undo_keeps_what_the_server_said() {
    let mut app = App::new();
    app.show("likes");
    app.answers("likes", "xx");
    assert_eq!(app.see("likes"), "2");
    app.call("like");
    assert_eq!(app.see("likes"), "3");
    app.look(APP, "likes", true);
    app.answers("tap", "");
    assert_eq!(app.see("likes"), "2");

    app.call("like");
    app.call("refresh_likes");
    app.answers("likes", "xxx");
    app.answers("tap", "");
    assert_eq!(app.see("likes"), "3");
}

/// The fetch begins again in the new code. A value of another type starts over, and its time too.
#[test]
fn a_new_version_fetches_again() {
    let mut app = App::new();
    app.show("news");
    app.show("plain");
    app.answers("plain", "one");
    let text = include_str!("old.drip");
    app.does(|live, out| live.load(out, module(text).0, true));
    assert_eq!((app.asked.len(), app.cancelled), (1, 1));
    app.answers("news", "two");
    assert_eq!(
        (app.see("news"), app.see("plain")),
        ("two".into(), "one".into())
    );

    let other = text.replace(
        "source plain: text = load(\"plain\")",
        "source plain: [text] = [load(\"plain\") else fail]",
    );
    let other = other.replace("see(plain.value,", "see(plain.value.get(0),");
    let other = other.replace("= [load(\"plain\") else fail]", "= load_all()\nfn load_all() -> [text]! {\n  let one = load(\"plain\") else fail\n  return [one]\n}");
    app.does(|live, out| live.load(out, module(&other).0, true));
    assert_eq!(app.see("plain"), "nothing, loading");
    app.answers("plain", "three");
    assert_eq!(app.see("plain"), "three");
    assert_eq!(app.see("news"), "two");
}

/// Goes with its files when the test is over.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("drip-old-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn open(&self) -> Saved {
        Saved::open(&self.0).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
