//! Words from plugins, from the source to what the phone finds and runs. The plugin is `plugins/background.drip`.

use drip_code::border::{Interpreter, Value};
use drip_compiler::typed::DeclKind;
use drip_compiler::{Source, build_for, check};
use drip_engine::live::{Live, Out, Outside, Word};
use drip_vm::{Limits, Vm};

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

const APP: &str = r#"
use background
effect Net { get(path: text) -> text! }
type Settings { hours: int }
state seen = 0
state last = ""

job CheckForChanges(every: 2h) {
  last = Net.get("changes") else fail
  seen += 1
}
job Clean(every: 24h) { seen = 0 }
scope Account(key id: text) {
  job Sync(every: 15m) { last = "synced {id}" }
}

fn named() -> text { "{CheckForChanges.name} {seen} {last}" }
fn by_hand() -> nil! { CheckForChanges.run() else fail }
fn main() {
  Account.open("ada")
  let shown = named()
  last = shown
}
"#;

#[derive(Default)]
struct Said(Vec<Out>);

impl Outside for Said {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

struct Phone {
    live: Live<Vm>,
    said: Said,
}

impl Phone {
    fn new() -> Phone {
        let plugin = include_str!("plugins/background.drip");
        let source = |name, text, plugin| Source { name, text, plugin };
        let checked = check(&[
            source("main", APP, false),
            source("background", plugin, true),
        ]);
        let files = [("main", APP), ("background", plugin)];
        let shown: String = checked.errors.iter().map(|it| it.show_in(&files)).collect();
        let app = checked.app.unwrap_or_else(|| panic!("{shown}"));
        let named = |name: &str| {
            let is = |it: &drip_compiler::typed::Decl| {
                it.name == name && matches!(it.kind, DeclKind::Fn(_))
            };
            app.decls.iter().position(is).unwrap()
        };
        let wanted = [named("main"), named("by_hand")];
        let built = build_for(&app, &wanted, &|_, _| true).unwrap_or_else(|all| panic!("{all:?}"));
        for run in &built.runs {
            assert!(run.func.is_ok(), "{:?}", run.func);
        }
        let mut said = Said::default();
        let mut live = Live::new(Vm::empty(LIMITS), built.module.clone(), None, &mut said);
        let start = live.vm.name(&built.runs[0].start);
        live.event(&mut said, drip_engine::live::APP, start, vec![]);
        said.0.clear();
        Phone { live, said }
    }

    fn words(&mut self) -> Vec<Word> {
        self.live.words(&mut self.said)
    }

    /// What the app asks for now: the call, its name and what it gets.
    fn asks(&mut self) -> Vec<(u64, String, Vec<Value>)> {
        let mut asks = vec![];
        for out in std::mem::take(&mut self.said.0) {
            if let Out::Start {
                call,
                effect,
                inputs,
            } = out
            {
                asks.push((call, self.live.vm.text(effect).to_owned(), inputs));
            }
        }
        asks
    }

    /// Runs the block of the word with this name, as the native half of a plugin does.
    fn run(&mut self, name: &str) {
        let words = self.words();
        let word = words.iter().find(|it| it.name == name).expect(name);
        let start = word.start.expect("a job has a block");
        let scope = word.scope;
        self.live.event(&mut self.said, scope, start, vec![]);
    }
}

fn text(text: &str) -> Value {
    Value::Text(text.into())
}

#[test]
fn a_phone_finds_all_that_words_made() {
    let mut phone = Phone::new();
    let words = phone.words();
    let shown: Vec<(&str, &str)> = words.iter().map(|it| (&*it.word, &*it.name)).collect();
    let job = "background.job";
    let names = ["CheckForChanges", "Clean", "Sync"];
    let want = names.map(|name| (job, format!("main.{name}")));
    let want: Vec<(&str, &str)> = want.iter().map(|it| (it.0, &*it.1)).collect();
    assert_eq!(shown, want);
    // The name that the word got is the last part, and a time is in milliseconds.
    assert_eq!(
        words[0].fields,
        [
            ("name".to_owned(), text("CheckForChanges")),
            ("every".to_owned(), Value::Int(7_200_000))
        ]
    );
    assert_eq!(words[0].scope, drip_engine::live::APP);
    assert_ne!(words[2].scope, drip_engine::live::APP);
    // Looking for them runs no block and changes nothing.
    assert!(phone.asks().is_empty());
}

#[test]
fn a_phone_runs_the_block_of_a_word() {
    let mut phone = Phone::new();
    phone.run("main.CheckForChanges");
    let asks = phone.asks();
    let [(call, name, inputs)] = &*asks else {
        panic!("{asks:?}")
    };
    assert_eq!(
        (&**name, &**inputs),
        ("main.Net.get", &[text("changes")][..])
    );
    let answer = vec![
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        text(""),
        text("new"),
    ];
    phone.live.answer(&mut phone.said, *call, answer);
    let asks = phone.asks();
    assert_eq!(asks[0].1, "word.done", "{asks:?}");
    // One without effects is over at once, also in a scope.
    phone.run("main.Sync");
    assert_eq!(phone.asks()[0].1, "word.done");
}

#[test]
fn a_phone_hears_why_a_word_failed() {
    let mut phone = Phone::new();
    phone.run("main.CheckForChanges");
    let (call, ..) = phone.asks()[0];
    let answer = vec![
        Value::Bool(true),
        // `.Offline`, which brings its own words.
        Value::Int(0),
        Value::Nil,
        text(""),
        text(""),
    ];
    phone.live.answer(&mut phone.said, call, answer);
    let asks = phone.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        (&*asks[0].1, &*asks[0].2),
        ("word.failed", &[text("There is no connection")][..])
    );
}
