//! `drip replay`: an app runs with the engine of a phone, which writes down what happens, and then the command goes through that file.

use drip_android::app::{App, LIMITS, Now, load};
use drip_android::engine::Phone;
use drip_android::replay::{Recorder, Replays, To};
use drip_android::values::{News, Say};
use drip_code::border::Value;
use drip_engine::layout::Measure;
use drip_engine::release::sha256;
use drip_engine::saved::{Pretend, Saved, ToyVault};
use drip_engine::window::{Letters, Window};
use drip_vm::workers::{Config, Done, Workers};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const APP: &str = r#"use campus

saved name = "Ada"
saved pin: private text = ""
state courses: [campus.Course] = []
state shown = ""

on Campus.news { it => shown = it }

screen Home() {
  text("Hello {name}")
  text(shown)
  input(value: name, hint: "Your name") { new => name = new }
  input(value: pin, hint: "PIN") { new => pin = new }
  button("Load") { load() }
  list(courses) { course => button(course.name) { go(Detail(course)) } }
}

screen Detail(course: campus.Course) {
  text("About {course.name}")
  button("Last mark") { shown = "{course.marks[course.marks.len - 1]}" }
  button("Later") {
    wait(2s)
    shown = "{Random.int(0, 1000)}"
  }
}

fn load() {
  courses = Campus.courses(pin) else err {
    shown = err.message
    return
  }
}

fn main() { open(Home()) }
"#;

const CAMPUS: &str = r#"pub type Course { key id: int, name: text, marks: [int], token: private text }
pub effect Campus {
  courses(pin: private text) -> [Course]!
  on news: text
}
answer Campus
"#;

struct Screen {
    window: Window,
    calls: Vec<u64>,
    told: Vec<(String, Vec<Value>)>,
}

impl Measure for Screen {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        Letters.measure(questions)
    }
}

impl Phone for Screen {
    fn present(&mut self, block: &[u8]) -> Result<(), String> {
        let applied = self.window.apply(block);
        applied.map_err(|wrong| format!("{wrong:?}"))
    }

    fn say(&mut self, say: &Say) {
        match say {
            Say::Call { call, .. } => self.calls.push(*call),
            Say::Tell { effect, inputs } => self.told.push(((*effect).into(), inputs.to_vec())),
            _ => {}
        }
    }
}

/// An app in a folder of its own, which runs as on a phone.
struct Runs {
    folder: PathBuf,
    app: App,
    screen: Screen,
    now: Now,
}

impl Runs {
    fn new(test: &str) -> Runs {
        Runs::of(test, APP, CAMPUS)
    }

    fn of(test: &str, app: &str, plugin: &str) -> Runs {
        Runs::with_files(test, app, plugin, &[])
    }

    fn with_files(test: &str, app: &str, plugin: &str, files: &[(&str, &str)]) -> Runs {
        Runs::with(test, app, plugin, files, To::Replay { lately: false })
    }

    fn with(test: &str, app: &str, plugin: &str, files: &[(&str, &str)], to: To) -> Runs {
        Self::record(test, app, plugin, files, to, None)
    }

    fn record(
        test: &str,
        app: &str,
        plugin: &str,
        files: &[(&str, &str)],
        to: To,
        rust: Option<drip_android::app::Rust>,
    ) -> Runs {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("replay");
        let folder = folder.join(test);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("plugins")).unwrap();
        for (name, text) in files {
            fs::write(folder.join(name), text).unwrap();
        }
        fs::write(folder.join("app.drip"), app).unwrap();
        fs::write(folder.join("plugins/campus.drip"), plugin).unwrap();
        let (code, said) = drip(&folder, &["build", "app.drip", "out/app"]);
        assert_eq!(code, 0, "{said}");
        let bytes = fs::read(folder.join("out/app")).unwrap();
        let module = load(&bytes).unwrap();
        let now = Now {
            clock: 1_780_000_000_000,
            run: Duration::from_millis(1234),
        };
        let sha = sha256(&bytes).to_string();
        let recorder = Recorder::new(&module, &sha, "3-1f0c", now, 7, to, false);
        let replays = Replays {
            files: None,
            recorder: Some(recorder),
        };
        let saved = Saved::in_memory(&Pretend::new(0), ToyVault::new(1)).ok();
        let mut screen = Screen {
            window: Window::default(),
            calls: vec![],
            told: vec![],
        };
        let app = App::new(
            module,
            saved,
            now,
            rust,
            "3-1f0c".into(),
            replays,
            &mut screen,
        );
        let mut runs = Runs {
            folder,
            app,
            screen,
            now,
        };
        // As a phone says it, with 2.5 pixels for each unit.
        let mut window = Window::sized(980);
        window[5..9].copy_from_slice(&2000i32.to_le_bytes());
        window[9..13].copy_from_slice(&2.5f32.to_le_bytes());
        runs.deliver(&[window]);
        runs
    }

    fn round(&mut self, then: impl FnOnce(&mut App, &mut Screen)) {
        self.app.at(self.now, &mut self.screen);
        then(&mut self.app, &mut self.screen);
        self.app.work(&mut self.screen);
        self.app.present(&mut self.screen).unwrap();
    }

    fn deliver(&mut self, events: &[Vec<u8>]) {
        self.round(|app, screen| {
            for event in events {
                app.deliver(event, screen).unwrap();
            }
        });
    }

    fn wait(&mut self, ms: u64) {
        self.now.clock += ms as i64;
        self.now.run += Duration::from_millis(ms);
        self.round(|_, _| {});
    }

    fn press(&mut self, what: &str) {
        let parent = |node| self.app.views().parent(node);
        let tap = self.screen.window.press(what, "", parent).expect(what);
        self.deliver(&[tap]);
    }

    /// Letter by letter, as a keyboard does it.
    fn write(&mut self, what: &str, by: &str) {
        for end in 1..=what.len() {
            let parent = |node| self.app.views().parent(node);
            // It shows what is typed and not its hint from then on.
            let by = if end > 1 { &what[..end - 1] } else { by };
            let events = self.screen.window.write(&what[..end], by, parent);
            self.deliver(&events.expect(by));
            self.wait(90);
        }
    }

    /// The next worker is done.
    fn works(&mut self, hears: &Receiver<Done>) {
        let done = hears.recv_timeout(Duration::from_secs(30)).unwrap();
        self.now.clock += 5;
        self.now.run += Duration::from_millis(5);
        self.round(|app, screen| app.worked(done, screen));
    }

    fn answers(&mut self, results: Vec<Value>) {
        let call = self.screen.calls.remove(0);
        self.round(|app, screen| app.hear(News::Answer { call, results }, screen));
    }

    fn news(&mut self, text: &str) {
        let event = "campus.Campus.news".into();
        let inputs = vec![Value::Text(text.into())];
        self.round(|app, screen| app.hear(News::Happened { event, inputs }, screen));
    }

    /// Writes the recording next to the app, and gives its text.
    fn ends(&mut self) -> String {
        let text = self.app.recorded(0).to_string();
        fs::write(self.folder.join("report.txt"), &text).unwrap();
        text
    }

    fn replay(&self, more: &[&str]) -> String {
        let args = [&["replay", "report.txt", "app.drip"], more].concat();
        let (code, said) = drip(&self.folder, &args);
        assert_eq!(code, 0, "{said}");
        said
    }

    /// Another version of the app.
    fn change(&self, from: &str, to: &str) {
        assert!(APP.contains(from));
        fs::write(self.folder.join("app.drip"), APP.replace(from, to)).unwrap();
    }
}

fn drip(folder: &PathBuf, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_drip"));
    let out = command.args(args).current_dir(folder).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), said)
}

const SECRET: &str = "s3cr3t";

fn courses(all: &[(&str, &[i64])]) -> Vec<Value> {
    let course = |(id, (name, marks)): (i64, &(&str, &[i64]))| {
        let marks = marks.iter().map(|it| Value::Int(*it)).collect();
        let fields = [
            Value::Int(id),
            Value::Text(name.to_string()),
            Value::List(marks),
            Value::Text(SECRET.into()),
        ];
        Value::Record(fields.into())
    };
    vec![
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        Value::Text(String::new()),
        Value::List((0..).zip(all).map(course).collect()),
    ]
}

/// Someone types a name and a PIN, loads the courses, opens one without marks and gets a bug.
fn a_bug(test: &str) -> Runs {
    a_bug_in(Runs::new(test))
}

fn a_bug_in(mut runs: Runs) -> Runs {
    runs.wait(800);
    runs.write("Bo", "Ada");
    runs.write("12", "PIN");
    runs.press("Load");
    runs.wait(410);
    runs.answers(courses(&[("Physics", &[7, 9]), ("Art", &[])]));
    runs.news("Rain");
    runs.wait(1500);
    runs.press("Art");
    runs.press("Later");
    runs.wait(2000);
    runs.press("Last mark");
    runs
}

#[test]
fn an_old_recording_follows_a_file_that_moved() {
    let app = "use detail\nfn main() { open(detail.Detail()) }\n";
    let detail = "pub screen Detail() { button(\"Last\") { let a = [1]  log(\"{a[2]}\") } }\n";
    let mut runs = Runs::with_files("moved", app, CAMPUS, &[("detail.drip", detail)]);
    runs.press("Last");
    runs.ends();
    let before = runs.replay(&[]);
    assert!(before.contains("detail.drip:1:"), "{before}");
    fs::create_dir(runs.folder.join("screens")).unwrap();
    fs::rename(
        runs.folder.join("detail.drip"),
        runs.folder.join("screens/detail.drip"),
    )
    .unwrap();
    assert_eq!(
        runs.replay(&[]),
        before.replace("detail.drip", "screens/detail.drip")
    );
}

#[test]
fn a_bug_comes_again() {
    let mut runs = a_bug("bug");
    let text = runs.ends();
    assert!(!text.contains(SECRET) && !text.contains("12\""), "{text}");
    let said = runs.replay(&[]);
    let (steps, end) = said.split_once("\n\n").unwrap();
    let steps: Vec<&str> = steps.lines().map(|it| it[13..].trim_end()).collect();
    let want = [
        "the app starts",
        "the window is 392x800, less motion",
        "the focus goes to app.drip:13",
        "write(\"B\")",
        "write(\"Bo\")",
        "the focus leaves app.drip:13",
        "the focus goes to app.drip:14",
        "write(\"hidden\", by: \"PIN\")          hidden on the phone",
        "press(\"Load\")                       asks Campus.courses",
        "Campus.courses answers              hidden on the phone",
        "Campus.news comes",
        "press(\"Art\")",
        "press(\"Later\")",
        "time goes by",
        "press(\"Last mark\")                  has the bug",
    ];
    assert_eq!(steps.len(), want.len(), "{said}");
    for (step, want) in steps.iter().zip(want) {
        assert!(step.starts_with(want), "{step}\n{want}");
    }
    let bug = "The bug at step 15:\napp.drip:21:35: There is no item at this place of a list\n";
    assert!(end.starts_with(bug), "{end}");
    // It's the same as on the phone, so there is nothing else to say.
    assert!(end.trim_end().ends_with("in `Detail`"), "{end}");
}

#[test]
fn a_bug_that_nobody_expected_comes_again() {
    let mut runs = a_bug_in(Runs::with("lately", APP, CAMPUS, &[], To::Memory));
    let text = runs.ends();
    assert!(
        text.contains("\nlately\n") && !text.contains("\"Bo\""),
        "{text}"
    );
    let said = runs.replay(&[]);
    assert!(said.contains("write(\"hidden\")"), "{said}");
    assert!(said.contains("app.drip:21:35: There is no item"), "{said}");
    assert!(!said.contains("isn't the same"), "{said}");
    // It got too large, and these lines are for a person.
    let newest = "full\n9000 answer campus.Campus.courses 9 (\"half a li ..\n> bug Range 1:2\n";
    fs::write(runs.folder.join("report.txt"), text + newest).unwrap();
    let said = runs.replay(&[]);
    let (_, last) = said.split_once("can't go through:\n\n").unwrap();
    assert_eq!(last, &newest[5..]);
}

#[test]
fn the_screen_after_a_step() {
    let mut runs = a_bug("screen");
    runs.ends();
    let said = runs.replay(&["10"]);
    let want = "\
app.drip:11  0,0 392x20     \"Hello Bo\"
app.drip:12  0,20 392x20
app.drip:13  0,40 392x44    field \"Bo\"
app.drip:14  0,84 392x44    field a private text
app.drip:15  0,128 392x44   button \"Load\"
app.drip:16  0,172 392x628  scroll
app.drip:16  0,172 392x44     button \"Physics\"
app.drip:16  0,216 392x44     button \"Art\"";
    let screen = said.split_once("\n\n").unwrap().1.lines();
    let screen: Vec<&str> = screen.map(str::trim_end).collect();
    assert_eq!(screen.join("\n"), want);
    let said = runs.replay(&["9"]);
    assert!(said.contains("Still waits for an answer") && said.contains("  Campus.courses\n"));
    let args = ["replay", "report.txt", "app.drip", "16"];
    let (code, said) = drip(&runs.folder, &args);
    assert_eq!(
        (code, &*said),
        (1, "report.txt: It has the steps 1 to 15\n")
    );
}

#[test]
fn it_becomes_a_test() {
    let mut runs = a_bug("test");
    runs.ends();
    let test = runs.replay(&["--test"]);
    for part in [
        "write(\"Bo\")",
        "write(\"hidden\", by: \"PIN\")",
        "campus.Course { id: 1, name: \"Art\", marks: [], token: \"hidden\" }",
        "after: 410ms",
        "happen(Campus.news, \"Rain\")",
        "answer(Random.int, 389)\n  Clock.move(2s)\n",
    ] {
        assert!(test.contains(part), "{part}\n{test}");
    }
    let app = runs.folder.join("app.drip");
    let runs_it = |app_text: &str| {
        fs::write(&app, format!("{app_text}\n{test}")).unwrap();
        drip(&runs.folder, &["test", "app.drip"])
    };
    let (code, said) = runs_it(APP);
    assert_eq!(code, 1);
    assert!(
        said.contains("There is no item at this place of a list"),
        "{said}"
    );
    // The repaired app passes it.
    let last = "course.marks[course.marks.len - 1]";
    let (code, said) = runs_it(&APP.replace(last, "course.marks.get(course.marks.len - 1) ?? 0"));
    assert_eq!(code, 0, "{said}");
}

#[test]
fn another_version_says_from_where_it_differs() {
    let mut runs = a_bug("version");
    runs.ends();
    let another = "Another version of the app wrote this down, of release 3-1f0c";
    // Something new on the screen moves all lines and places.
    runs.change(
        "  text(\"Hello {name}\")",
        "  text(\"New\")\n  text(\"Hello {name}\")",
    );
    let said = runs.replay(&[]);
    assert!(said.starts_with(another), "{said}");
    assert!(!said.contains("isn't the same"), "{said}");
    runs.change(
        "course.marks[course.marks.len - 1]",
        "course.marks.get(course.marks.len - 1) ?? 0",
    );
    let said = runs.replay(&[]);
    let why = "From step 15 on it isn't the same as on the phone: there the app has the bug Range";
    assert!(said.contains(why), "{said}");
    assert!(said.contains("and here it did nothing more"), "{said}");
    runs.change(
        "button(\"Load\") { load() }",
        "button(\"Load\") { shown = \"later\" }",
    );
    let said = runs.replay(&[]);
    let why = "From step 9 on it isn't the same as on the phone: there the app asks Campus.courses, and here it did nothing more";
    assert!(said.contains(why), "{said}");
    assert!(
        said.contains("the app doesn't wait for `Campus.courses` here"),
        "{said}"
    );
    // The button is still in the source, but nobody sees it.
    runs.change(
        "  button(\"Last mark\") {",
        "  if shown == \"\" { button(\"Last mark\") {",
    );
    let app = fs::read_to_string(runs.folder.join("app.drip")).unwrap();
    let app = app.replace("len - 1]}\" }", "len - 1]}\" } }");
    fs::write(runs.folder.join("app.drip"), app).unwrap();
    let said = runs.replay(&[]);
    let why = "From step 15 on it isn't the same as on the phone: it isn't on the screen here (line 23 of the file)";
    assert!(said.contains(why), "{said}");
}

/// One that comes while `main` runs waits for it, but not longer than Android gives it.
#[test]
fn an_event_that_woke_the_app() {
    let app = r#"use campus
state shown = ""
on Campus.news { it =>
  shown = "{shown}{it.title}{it.day} "
  Campus.heard()
}
screen Home() { text("Shown {shown}") }
fn main() {
  open(Home())
  wait(2s)
}
"#;
    let plugin = r#"pub type News { title: text, day: int }
pub effect Campus {
  heard()
  on news: News
}
answer Campus
"#;
    let mut runs = Runs::of("wakes", app, plugin);
    let wakes = |runs: &mut Runs, title: &str, most| {
        let news = News::Wakes {
            number: 1,
            most: Duration::from_millis(most),
            event: "campus.Campus.news".into(),
            inputs: vec![Value::Record(vec![
                Value::Text(title.into()),
                Value::Int(4),
            ])],
        };
        runs.round(|app, screen| app.hear(news, screen));
    };
    wakes(&mut runs, "late", 1000);
    wakes(&mut runs, "Rain", 9000);
    runs.wait(1000);
    runs.wait(1000);
    wakes(&mut runs, "Sun", 1000);
    let text = runs.ends();
    let shown = runs.screen.window.texts();
    assert!(
        runs.screen.window.shows("Shown Rain4 Sun4 "),
        "{shown:?}\n{text}"
    );
    assert!(
        text.contains(" wakes campus.Campus.news 1000 (\"late\", 4)\n"),
        "{text}"
    );
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
    let said = runs.replay(&["7"]);
    assert!(said.contains("\"Shown Rain4 Sun4 \""), "{said}");
}

#[test]
fn what_the_phone_had_kept() {
    let mut runs = Runs::new("kept");
    runs.press("Load");
    let text = runs.ends();
    // As from a phone where it isn't the first start, and where nobody answered.
    let text = text.replace("saved app.name", "saved app.name \"Eve\"");
    let text = text.replace("saved app.pin", "saved app.pin hidden");
    fs::write(runs.folder.join("report.txt"), text).unwrap();
    let said = runs.replay(&["2"]);
    assert!(said.contains("\"Hello Eve\""), "{said}");
    let test = runs.replay(&["--test"]);
    let earlier = "  earlier {\n    name = \"Eve\"\n    // Some of it was hidden on the phone\n    pin = \"hidden\"\n  }\n";
    assert!(test.contains(earlier), "{test}");
    assert!(
        test.contains("Campus.courses never answered on the phone"),
        "{test}"
    );
    fs::write(runs.folder.join("app.drip"), format!("{APP}\n{test}")).unwrap();
    let (code, said) = drip(&runs.folder, &["test", "app.drip"]);
    assert_eq!(code, 0, "{said}");
}

/// As with `Os.run`: an app goes its way by what it got, and only one case of that is private.
#[test]
fn an_answer_with_a_private_case_leads_the_same_way() {
    let app = r#"use campus
state shown = ""
state signed = false
screen Home() {
  text("{shown} {signed}")
  button("Ask") {
    for it in campus.Campus.ask() {
      match it {
        .Words(all) => { shown = all }
        .Secret(_) => { signed = true }
        .Many(all) => { shown = "{shown} and {all.len}" }
        _ => { }
      }
    }
    if shown == "oak and 2" { campus.Campus.lock() }
  }
  button("Last") {
    let all = [1]
    if shown == "oak and 2" { log("{all[2]}") }
  }
}
fn main() { open(Home()) }
"#;
    let plugin = r#"pub enum Value { No, Words(text), Secret(private text), Many([Value]), Call(Do) }
pub type Do { on: Value, name: text }
pub effect Campus {
  ask() -> [Value]
  lock() -> private Value
}
answer Campus
"#;
    let mut runs = Runs::of("case", app, plugin);
    // The case, a text, a list and a call.
    let value = |case: i64, words: &str, all: Vec<Value>, call: Value| {
        Value::Record(vec![
            Value::Int(case),
            Value::Text(words.into()),
            Value::List(all),
            call,
        ])
    };
    let words = || value(1, "oak", vec![], Value::Nil);
    let secret = || value(2, SECRET, vec![], Value::Nil);
    let call = Value::Record(vec![secret(), Value::Text("open".into())]);
    let call = value(4, "", vec![], call);
    runs.press("Ask");
    let many = value(3, "", vec![secret(), call], Value::Nil);
    runs.answers(vec![Value::List(vec![words(), secret(), many])]);
    runs.answers(vec![words()]);
    runs.press("Last");
    let text = runs.ends();
    assert!(!text.contains(SECRET), "{text}");
    let secret = "(2, hidden, [], nil)";
    let call = format!("(4, \"\", [], ({secret}, \"open\"))");
    let many = format!("(3, \"\", [{secret}, {call}], nil)");
    let answer = format!("answer campus.Campus.ask 1 [(1, \"oak\", [], nil), {secret}, {many}]");
    assert!(text.contains(&answer), "{text}");
    assert!(
        text.contains("answer campus.Campus.lock 1 hidden"),
        "{text}"
    );
    let said = runs.replay(&[]);
    assert!(
        said.contains("asks Campus.lock, hidden on the phone"),
        "{said}"
    );
    assert!(said.contains("There is no item at this place"), "{said}");
    assert!(!said.contains("isn't the same as on the phone"), "{said}");
    let shown = runs.replay(&["4"]);
    assert!(shown.contains("\"oak and 2 true\""), "{shown}");
}

/// The phone shows other rows than this computer, because its letters have another size.
#[test]
fn a_row_far_down_in_a_list() {
    let app = r#"
state shown = ""
state all = 0..1000
screen Home() {
  text("Chosen {shown}")
  list(all) { at =>
    row {
      text("Row {at}")
      button("Pick") { shown = "{at}" }
      button("Open") { go(Page(at)) }
    }
  }
}
screen Page(at: int) { text("Page {at}")  button("Bug") { shown = "{all[at + 1000]}" } }
fn main() { open(Home()) }
"#;
    let mut runs = Runs::of("list", app, "pub fn nothing() { }\n");
    let nodes = &runs.screen.window.screen.nodes;
    let list = nodes
        .iter()
        .find(|(_, node)| node.scroll.is_some())
        .unwrap();
    let list = *list.0;
    for to in [3_000i32, 9_000, 30_000] {
        let mut event = vec![4];
        event.extend(list.to_le_bytes());
        event.extend(0i32.to_le_bytes());
        event.extend(to.to_le_bytes());
        runs.screen
            .window
            .screen
            .nodes
            .get_mut(&list)
            .unwrap()
            .scrolled = [0, to];
        runs.deliver(&[event]);
        runs.wait(16);
    }
    let texts = runs.screen.window.texts();
    let mut rows = texts.iter().filter_map(|it| it.1.strip_prefix("Row "));
    // Not the first one that is there, because that is above what can be seen.
    let row: usize = rows.nth(6).unwrap().parse().unwrap();
    assert!(row > 200, "{row}");
    let press = |runs: &mut Runs, what: &str| {
        let parent = |node| runs.app.views().parent(node);
        let by = format!("Row {row}");
        let tap = runs.screen.window.press(what, &by, parent);
        let tap = tap.unwrap_or_else(|| panic!("{what} {by} {}", runs.app.recorded(0)));
        runs.deliver(&[tap]);
    };
    press(&mut runs, "Pick");
    press(&mut runs, "Open");
    runs.deliver(&[vec![8]]);
    press(&mut runs, "Open");
    runs.press("Bug");
    let text = runs.ends();
    assert_eq!(text.matches(" scrolled ").count(), 1, "{text}");
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
    assert!(
        said.contains(&format!("press(\"Open\", by: \"Row {row}\")")),
        "{said}"
    );
    assert!(
        said.contains("back()") && said.contains("The bug at step"),
        "{said}"
    );
    let said = runs.replay(&["4"]);
    assert!(said.contains(&format!("\"Chosen {row}\"")), "{said}");
    // Also when the file doesn't say that the list was scrolled.
    let lines: Vec<&str> = text
        .lines()
        .filter(|it| !it.contains(" scrolled "))
        .collect();
    fs::write(runs.folder.join("report.txt"), lines.join("\n")).unwrap();
    let said = runs.replay(&["3"]);
    assert!(said.contains(&format!("\"Chosen {row}\"")), "{said}");
}

#[test]
fn a_shared_file_with_a_random_name_replays_as_its_text() {
    let mut runs = a_bug("shared-file");
    let text = runs.ends();
    // As `Share.send_file` keeps it in its cache: the name is random, and the text is whole.
    let shared = runs.folder.join("0f5c7a91b2e43d68a0c4f17b9e256d84");
    fs::write(&shared, &text).unwrap();
    let named = shared.to_str().unwrap();
    let (code, said) = drip(&runs.folder, &["replay", named, "app.drip"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        !said.contains("isn't the same") && said.contains("The bug at step"),
        "{said}"
    );
}

#[test]
fn a_file_that_someone_changed_never_ends_the_command() {
    let mut runs = a_bug("damaged");
    let text = runs.ends();
    let try_it = |text: &str| {
        fs::write(runs.folder.join("report.txt"), text).unwrap();
        let (code, said) = drip(&runs.folder, &["replay", "report.txt", "app.drip"]);
        assert!(
            code < 2 && !said.contains("panicked"),
            "{code} {said}\n{text}"
        );
        (code, said)
    };
    for (text, why) in [
        ("", "It isn't what `Replay` wrote down"),
        ("drip replay 9\n", "It has the format 9"),
        (
            "drip replay 1\nmodule x\n",
            "It ends before the app started",
        ),
        ("drip replay 1\nclock x\n", "Line 2 can't be read: clock x"),
        (
            "drip replay 1\n5 start\n3 wake\n",
            "Line 3 can't be read: 3 wake",
        ),
        ("drip replay 1\n5 wake\n", "Line 2 can't be read: 5 wake"),
        ("drip replay 1\n+ wake\n", "Line 2 can't be read: + wake"),
        (
            "drip replay 1\n5 start\nsaved app.name 5\n",
            "a value has another type",
        ),
    ] {
        let (code, said) = try_it(text);
        assert!(code == 1 && said.contains(why), "{said}");
    }
    // Each line without its end, and with something else at its end.
    let lines: Vec<&str> = text.lines().collect();
    for at in 0..lines.len() {
        for change in [
            &lines[at][..lines[at].len() / 2],
            &format!("{} (\"", lines[at]),
        ] {
            let mut lines = lines.clone();
            lines[at] = change;
            try_it(&lines.join("\n"));
        }
    }
}

#[test]
fn workers_replay_without_payload_and_log_once() {
    let app = r#"
state shown = ""
state secret: private text = "my-secret-pin-999"

worker fn compute(x: int) -> int {
  log("worker-log-once")
  return span("worker-span-once") { x * 3 + 1 }
}

worker fn keep_secret(s: private text) -> private text { s }

worker fn boom(xs: [int]) -> int { xs[99] }

screen Home() {
  text("shown:{shown}")
  button("Compute") {
    let v = compute(123456789)
    shown = "val-{v}"
  }
  button("Secret") {
    secret = keep_secret(secret)
    shown = "secret-ok"
  }
  button("Boom") {
    let v = boom([1, 2])
    shown = "bad-{v}"
  }
}

fn main() { open(Home()) }
"#;
    let mut runs = Runs::of("workers", app, "");
    let done = beside(&mut runs, Config::new(LIMITS));
    let deliver_worker = |runs: &mut Runs| runs.works(&done);

    runs.press("Compute");
    deliver_worker(&mut runs);
    assert!(runs.screen.window.shows("shown:val-370370368"));

    runs.press("Secret");
    deliver_worker(&mut runs);
    assert!(runs.screen.window.shows("shown:secret-ok"));

    runs.press("Boom");
    deliver_worker(&mut runs);

    // Log and span from the worker each came exactly once on the phone.
    let logs: Vec<_> = runs
        .screen
        .told
        .iter()
        .filter(|(n, _)| n == "Log.said")
        .collect();
    let spans: Vec<_> = runs
        .screen
        .told
        .iter()
        .filter(|(n, _)| n == "Log.took")
        .collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert_eq!(spans.len(), 1, "{spans:?}");

    // Recording holds only `worked <effect> <nth>` — no worker payload and no secret!
    let text = runs.ends();
    assert!(text.contains("worked worker:app.compute(int) 1"), "{text}");
    assert!(
        text.contains("worked worker:app.keep_secret(privatetext) 1"),
        "{text}"
    );
    assert!(text.contains("worked worker:app.boom([int]) 1"), "{text}");
    assert!(!text.contains("my-secret-pin-999"), "secret leaked: {text}");
    // So long that they can't be a part of the module's hash by chance.
    for number in ["123456789", "370370368"] {
        assert!(!text.contains(number), "{number} leaked: {text}");
    }

    // Replaying through `drip replay` runs pure workers synchronously without threads and matches exactly.
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
    assert!(said.contains("The bug at step"), "{said}");
}

/// Too little memory and too many calls depend on what else runs on the phone, so a replay is told of them.
#[test]
fn a_replay_has_the_same_bug_without_the_crowd() {
    let app = r#"
state shown = "nothing"
worker fn grow(rows: int) -> int {
  var all: [text] = []
  for i in 0..rows { all.push("{i} is a long line of a list that gets larger and larger") }
  return all.len
}
worker fn spin() -> int! {
  while true { }
  return 1
}
screen Home() {
  text(shown)
  button("Grow") { shown = "{grow(100000)} rows" }
  button("Crowd") {
    let a, b, c = together(spin(), spin(), spin()) else { return }
    shown = "{a + b + c}"
  }
}
fn main() { open(Home()) }
"#;
    let mut runs = Runs::of("crowd", app, "");
    let mut config = Config::new(LIMITS);
    (config.threads, config.waiting) = (1, 1);
    // More than a thread without work may keep, or that alone would leave no room for the next call.
    config.limits.bytes = 4 << 20;
    let done = beside(&mut runs, config);
    runs.press("Grow");
    runs.works(&done);
    runs.press("Crowd");
    runs.works(&done);
    let text = runs.ends();
    let worked = |name: &str| {
        let mut lines = text.lines().filter(|it| it.contains("worked worker:app."));
        lines.find(|it| it.contains(name)).expect(name).to_string()
    };
    // Its place in the worker is there, and the one that never ran has none.
    assert!(worked("grow").contains("1 Memory "), "{text}");
    assert!(worked("spin").ends_with(" Time"), "{text}");
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
    assert_eq!(said.matches("The bug at step").count(), 2, "{said}");
    // A repair of the app is another version, in which the places are others.
    let file = runs.folder.join("app.drip");
    fs::write(file, app.replace("rows\"", "lines\"")).unwrap();
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
}

fn beside(runs: &mut Runs, config: Config) -> Receiver<Done> {
    let (tells, hears) = channel();
    let sink = Arc::new(move |done| _ = tells.send(done));
    runs.app.work_beside(Workers::new(config, sink));
    hears
}

#[test]
fn updates_events_answers_and_restart_replay_cleanly() {
    let source = r#"
state seen = ""
screen Home() {
  column {
    text(seen)
    match Updates.state {
      .Ready(.Important, data) => {
        text("Ready: {data}")
        button("Update") { Updates.restart() }
      }
      _ => text("Idle")
    }
    button("Check") {
      seen = match Updates.check() {
        .Ready(_, data) => "got {data}"
        _ => "other"
      }
    }
  }
}
fn main() { open(Home()) }
"#;
    let mut runs = Runs::of("updates_replay", source, CAMPUS);
    runs.press("Check");
    let call = runs.screen.calls.pop().expect("Updates.check asked");
    let ready = vec![
        Value::Int(2),
        Value::Num(0.0),
        Value::Int(1),
        Value::Text("Fixes sign-in".into()),
        Value::Nil,
    ];
    runs.round(|app, screen| {
        app.hear(
            News::Happened {
                event: "Updates.changed".into(),
                inputs: ready.clone(),
            },
            screen,
        );
        app.hear(
            News::Answer {
                call,
                results: ready,
            },
            screen,
        );
    });
    runs.press("Update");
    assert!(runs.app.wants_restart());
    runs.app.record_restart();
    let text = runs.ends();
    assert!(text.contains("restart"), "{text}");
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
    assert!(said.contains("the app restarted for an update"), "{said}");
}

/// Whether a recording ends here as it did on the phone. `tools/android-replay` asks the same of new ones.
fn ends_the_same(folder: &PathBuf, text: &str, shown: &str) -> Result<(), String> {
    fs::write(folder.join("report.txt"), text).unwrap();
    let replay = |more: &[&str]| {
        let (code, said) = drip(
            folder,
            &[&["replay", "report.txt", "report.drip"], more].concat(),
        );
        assert_eq!(code, 0, "{said}");
        said
    };
    let said = replay(&[]);
    if said.contains("isn't the same") {
        return Err(said);
    }
    let mut steps = said.lines().filter_map(|it| it.trim().split(' ').next());
    let last = steps.rfind(|it| it.parse::<usize>().is_ok());
    let end = replay(&[last.unwrap()]);
    let missing = shown.lines().find(|it| !end.contains(&format!("\"{it}\"")));
    missing.map_or(Ok(()), |it| Err(format!("{it} is missing:\n{end}")))
}

#[test]
fn a_look_into_a_recording() {
    let mut runs = a_bug("look");
    runs.ends();
    let look = |args: &[&str]| {
        let args = [
            &["look", args[0], "app.drip", "--from", "report.txt"],
            &args[1..],
        ]
        .concat();
        let (_, said) = drip(&runs.folder, &args);
        assert!(!said.contains(SECRET), "{said}");
        // A theme has a 12 of its own.
        assert!(args[1] == "theme" || !said.contains("\"12\""), "{said}");
        said
    };
    // The time is that of the phone.
    let network = look(&["network"]);
    let course = |id, name, marks| {
        format!("Course {{ id: {id}, name: \"{name}\", marks: {marks}, token: private }}")
    };
    let all = [course(0, "Physics", "[7, 9]"), course(1, "Art", "[]")].join(", ");
    let want =
        format!("Campus.courses(private)\n     app.drip:29 in `load`\n     after 410ms: [{all}]\n");
    let network = network + &look(&["network", "--long", "999"]);
    assert!(network.contains(&want), "{network}");
    let screen = look(&["screen", "--step", "10"]);
    let part = "app.drip:14  0,84 392x44    field a private text\n";
    assert!(screen.contains(part), "{screen}");
    let again = "  Campus.courses answers\n    Home of app.drip:10: `courses` changed\n";
    assert!(screen.contains(again), "{screen}");
    // It's the same app, so nothing else is said. For another one it is.
    let note = |said: &str| said.contains("Another version of the app wrote this down");
    assert!(!note(&network) && !note(&screen), "{network}");
    runs.change("Hello", "Hi");
    let other = look(&["screen", "--step", "10"]);
    assert!(note(&other) && other.contains("\"Hi Bo\""), "{other}");
    let theme = look(&["theme", "--json"]);
    assert!(
        theme.contains("\"width\":392,\"height\":800,\"dark\":false"),
        "{theme}"
    );
}

/// These came from the emulator, with the app `android/demo/report.drip`. In `used` somebody signs in, scrolls, leaves and comes back, and in
/// `woken` Android wakes the app for a job and a button of a notice. Whoever changes the format has to be able to read them still. After a
/// change of the app, `tools/android-replay` makes new ones.
#[test]
fn what_a_phone_wrote_down_can_still_be_read() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("replay/phone");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("plugins")).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let picks = "answer Http with stand_in\n";
    fs::write(folder.join("app.drip"), picks).unwrap();
    fs::copy(
        root.join("android/demo/report.drip"),
        folder.join("report.drip"),
    )
    .unwrap();
    // As `tools/apk` puts them together. The native code of a plugin isn't needed, but what it asks the user for is.
    for plugin in [
        "plugins/background.drip",
        "plugins/background_android",
        "plugins/notices.drip",
        "plugins/notices_android",
        "plugins/os",
        "crates/drip-compiler/tests/plugins/http.drip",
        "crates/drip-compiler/tests/plugins/captcha.drip",
        "android/demo/plugins/stand_in",
    ] {
        let from = root.join(plugin);
        let to = folder.join("plugins").join(from.file_name().unwrap());
        if from.is_file() {
            fs::copy(from, to).unwrap();
            continue;
        }
        fs::create_dir(&to).unwrap();
        for file in fs::read_dir(from).unwrap().map(Result::unwrap) {
            if file.path().is_file() {
                fs::copy(file.path(), to.join(file.file_name())).unwrap();
            }
        }
    }
    let used = include_str!("replays/used.txt");
    let woken = include_str!("replays/woken.txt");
    let [used_shows, woken_shows] = [
        include_str!("replays/used.shows"),
        include_str!("replays/woken.shows"),
    ];
    ends_the_same(&folder, used, used_shows).unwrap();
    ends_the_same(&folder, woken, woken_shows).unwrap();
    assert!(!used.contains(SECRET) && !woken.contains(SECRET));
    // And it would say so when the end is another one, or the way to it.
    let points = woken_shows.split(' ').nth(3).unwrap();
    let other = woken.replace(&format!("Course 2|{points}\\n"), "Course 2|999\\n");
    assert_ne!(other, woken);
    let why = ends_the_same(&folder, &other, woken_shows).unwrap_err();
    assert!(why.contains("Course 2 has 999 points"), "{why}");
    let lines: Vec<&str> = woken.lines().collect();
    for gone in [" wakes ", " answer http.Http.get 1 ", " tap "] {
        let at = lines.iter().position(|it| it.contains(gone)).expect(gone);
        let left = [&lines[..at], &lines[at + 1..]].concat().join("\n");
        let same = ends_the_same(&folder, &left, woken_shows);
        assert!(same.is_err(), "without{gone}");
    }
}

#[test]
fn spring_exit_replays_cleanly() {
    let source = r#"
look card.note { enter: .Fade  exit: .Grow  transition: spring(300, damping: 0.8) }
state shown = true
screen Home() {
  column {
    button("Hide") { shown = false }
    if shown { card(.note) { text("Leaving") } }
  }
}
fn main() { open(Home()) }
"#;
    let mut runs = Runs::of("spring_replay", source, CAMPUS);
    // Turn motion on, as on a real phone, so `exit` uses the spring and waits until rest.
    runs.deliver(&[Window::event(false, true)]);
    runs.press("Hide");
    assert!(runs.screen.window.shows("Leaving"));
    // Advance past the spring's settling time (506ms) so the wake drops the exiting node.
    runs.wait(600);
    assert!(!runs.screen.window.shows("Leaving"));
    let text = runs.ends();
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}\n{text}");
    let look = drip(
        &runs.folder,
        &["look", "screen", "app.drip", "--from", "report.txt"],
    );
    assert_eq!(look.0, 0, "{}", look.1);
    assert!(!look.1.contains("Leaving"), "{}", look.1);
}

#[test]
fn scroll_show_works_in_drip_test_and_replays_cleanly() {
    let source = r#"
type Class { key id: text, name: text }

fn day() -> [Class] {
  var out: [Class] = []
  for i in 0..60 { out.push(Class { id: "row-{i}", name: "Class {i}" }) }
  return out
}

state classes = day()
state folded = false
state target: private text = "row-40"

screen Day() {
  let where = scrolled()
  on open { where.show(target, at: .Center) }
  on where.past(120) { up => folded = up }

  column(width: .fill, height: .fill) {
    row {
      button("Top") { where.show("row-0", at: .Start) }
      button("Now") { where.show(target, at: .Center) }
      text(if folded { "folded" } else { "open" })
    }
    list(classes, width: .fill, height: .fill, scroll: where) { c =>
      box(width: .fill, height: 80) { text(c.name) }
    }
  }
}

screen Plain() {
  let where = scrolled()
  column(width: .fill, height: .fill) {
    button("Jump") { where.show("m30", at: .Center) }
    scroll(width: .fill, height: .fill, scroll: where) {
      column(width: .fill) {
        for i in 0..50 {
          box(width: .fill, height: 80, mark: "m{i}") { text("Line {i}") }
        }
      }
    }
  }
}

test "drip test sees scroll.show on list and plain scroll" {
  open(Day())
  check(shows("Class 40"))
  check(!shows("Class 0"))
  check(shows("folded"))
  press("Top")
  check(shows("Class 0"))
  check(!shows("Class 40"))
  check(shows("open"))
  open(Plain())
  check(visible("Line 0"))
  check(!visible("Line 30"))
  press("Jump")
  check(visible("Line 30"))
  check(!visible("Line 0"))
}

fn main() { open(Day()) }
"#;
    let mut runs = Runs::of("scroll_show_replay", source, CAMPUS);
    let (code, tested) = drip(&runs.folder, &["test", "app.drip"]);
    assert_eq!(code, 0, "{tested}");

    assert!(runs.screen.window.shows("Class 40"));
    assert!(!runs.screen.window.shows("Class 0"));
    runs.press("Top");
    assert!(runs.screen.window.shows("Class 0"));
    assert!(!runs.screen.window.shows("Class 40"));
    let text = runs.ends();
    assert!(
        // A key made only of hex digits can also occur in the module digest.
        !text.contains("row-40"),
        "private key leaked into recording:\n{text}"
    );
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}\n{text}");
    let screen_top = runs.replay(&["3"]);
    assert!(screen_top.contains("Class 0"), "{screen_top}");
}

#[test]
fn private_query_stays_out_of_recordings_and_reports() {
    let app = r#"use http
needs Http("in.example")
state ticket: private text = "queryMarker77"
screen Home() {
  button("Ask") {
    Http.get("/file", query: ["ticket": ticket]) else { return }
  }
}
fn main() { open(Home()) }
test "ask" {
  answer(Http.get, fail(.Offline))
  open(Home())
  press("Ask")
}
"#;
    let http = include_str!("../../../plugins/http.drip").to_owned() + "\nanswer Http\n";
    let mut runs = Runs::with_files("query", app, "", &[("plugins/http.drip", &http)]);
    runs.press("Ask");
    assert_eq!(runs.screen.calls.len(), 1);
    assert!(!runs.ends().contains("queryMarker77"));
    let invalid = app.replace("button(\"Ask\") {", "button(\"Ask\") { log(ticket)");
    fs::write(runs.folder.join("app.drip"), invalid).unwrap();
    let (code, error) = drip(&runs.folder, &["check", "app.drip"]);
    assert_ne!(code, 0);
    assert!(error.contains("private") && !error.contains("queryMarker77"));
    fs::write(runs.folder.join("app.drip"), app).unwrap();
    for args in [
        &["look", "network", "app.drip", "ask"][..],
        &["test", "app.drip"],
    ] {
        let (code, said) = drip(&runs.folder, args);
        assert_eq!(code, 0, "{said}");
        assert!(!said.contains("queryMarker77"));
        if args[0] == "look" {
            assert!(
                said.contains("Http.get(") && said.contains("private"),
                "{said}"
            );
        }
    }
}

#[test]
fn plugin_prefix_recording_replays_with_a_new_optional_input() {
    let mut runs = a_bug("prefix");
    runs.ends();
    fs::write(
        runs.folder.join("plugins/campus.drip"),
        CAMPUS.replace(
            "pin: private text",
            "pin: private text, query: private [text: text] = [:]",
        ),
    )
    .unwrap();
    let said = runs.replay(&[]);
    assert!(said.contains("Campus.courses answers"), "{said}");
    assert!(said.contains("The bug at step 15:"), "{said}");
    assert!(!said.contains("isn't the same as on the phone"), "{said}");
}

#[test]
fn a_long_press_replays_and_becomes_a_test() {
    let source = r#"
state picked: [text] = []

view Song(name: text) {
  box {
    text(name)
    tap { picked = [] }
    hold { picked.push(name) }
  }
}

screen Songs() {
  Song("Blue")
  Song("Red")
  button("Bug") { picked = [picked[7]] }
}

fn main() { open(Songs()) }
"#;
    let mut runs = Runs::of("long_press", source, CAMPUS);
    let parent = |node| runs.app.views().parent(node);
    let long = runs.screen.window.press_long("Red", "", parent).unwrap();
    runs.deliver(&[long]);
    runs.press("Bug");
    runs.ends();
    let said = runs.replay(&[]);
    assert!(said.contains("press_long(\"Red\")"), "{said}");
    let said = runs.replay(&["--test"]);
    assert!(said.contains("  press_long(\"Red\")\n"), "{said}");
}

#[test]
fn the_phone_answers_before_main_and_before_the_app_becomes_active() {
    use drip_android::engine::{Came, Inbox};
    struct Answers(Arc<Inbox>, bool);
    impl drip_plugin::Plugins for Answers {
        fn asked(&mut self, call: u64, effect: &str, _: &[Value]) -> bool {
            let reply = match effect {
                "Phone.zone" => Value::List(vec![Value::Int(19_800_000)]),
                "Phone.language" => {
                    let mut table: Vec<_> =
                        "en|0123456789|.|,|331|-|0%|h:mm a|d MMM y|d MMMM y|am|pm|1"
                            .split('|')
                            .map(|s| Value::Text(s.into()))
                            .collect();
                    if self.1 {
                        table[10] = Value::Text("AM".into());
                    }
                    self.1 = true;
                    table.resize(59, Value::Text(String::new()));
                    Value::List(table)
                }
                _ => return false,
            };
            let mut bytes = vec![1];
            bytes.extend(call.to_le_bytes());
            drip_engine::values::put_all(&mut bytes, &[reply]);
            self.0.send(Came::News(bytes))
        }
    }
    let inbox = Arc::new(Inbox::default());
    let rust = drip_android::app::Rust {
        plugins: Box::new(Answers(inbox.clone(), false)),
        inbox,
        app: drip_plugin::App::new(|_| {}),
    };
    let app = r#"use campus
        state first = ""
        state active = ""
        screen Home() { text("{first} then {active}") }
        fn main() { first = Clock.epoch().show()  open(Home())  load() }
        on App.active { active = Clock.epoch().show()  load() }
        fn load() { let courses = Campus.courses("") else { return } }
    "#;
    let mut runs = Runs::record("language", app, CAMPUS, &[], To::Memory, Some(rust));
    assert!(runs.screen.window.shows("5:30 am then "));
    runs.round(|app, screen| app.hear(News::Active, screen));
    let text = runs.ends();
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}\n{text}");
    assert!(runs.screen.window.shows("5:30 am then 5:30 AM"));
    assert_eq!(said.lines().count(), 3, "{said}");
    assert_eq!(
        text.matches("> ask campus.Campus.courses ").count(),
        2,
        "{text}"
    );
    assert_eq!(
        said.lines()
            .filter(|line| line.contains("asks Campus.courses"))
            .count(),
        2,
        "{said}"
    );
    let screen = runs.replay(&["3"]);
    assert!(screen.contains("5:30 am then 5:30 AM"), "{screen}");

    // A late answer is a step of its own. Neither handler waits for the phone.
    let mut late = Runs::of("late-language", app, CAMPUS);
    late.round(|app, screen| app.hear(News::Active, screen));
    assert!(late.screen.window.shows("00:00 then 00:00"));
    let call = late.app.call_of("Phone.zone", 1).unwrap();
    let results = vec![Value::List(vec![Value::Int(19_800_000)])];
    late.round(|app, screen| app.hear(News::Answer { call, results }, screen));
    assert!(late.ends().contains("1234 answer Phone.zone 1 [19800000]"));
    let said = late.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}");
}

#[test]
fn an_active_handler_in_a_file_named_language_runs_only_on_activation() {
    let app = r#"use language
        screen Home() { text("{language.count()}") }
        fn main() { open(Home()) }
    "#;
    let language = r#"
        state times = 0
        on App.active { times = times + 1 }
        pub fn count() -> int { return times }
    "#;
    let mut runs = Runs::with_files("own-language", app, CAMPUS, &[("language.drip", language)]);
    runs.round(|app, screen| app.hear(News::Active, screen));
    runs.ends();
    let screen = runs.replay(&["3"]);
    assert!(screen.contains("\"1\""), "{screen}");
}

#[test]
fn http_request_keeps_private_body_and_secrets_out_of_replay() {
    let http = include_str!("../../../plugins/http.drip");
    let app = r#"use http
needs Http("api.example.com")

state shown = ""
state token: private text = ""
state mail: private text = ""

screen Home() {
  text("Shown {shown}")
  button("OAuth") {
    let res = Http.request(
      "/oauth",
      method: "POST",
      body: "\{\"code\":\"123\"}",
      content_type: "application/json",
      extract_private: ["access_token", "nested.key"]
    ) else { return }
    shown = "{res.status}:{res.body}"
    token = res.secrets["access_token"] ?? ""
  }
  button("Mail") {
    let res = Http.request("/mail/1", private_body: true) else { return }
    shown = "mail:{res.status}:{res.body}"
    mail = res.secret_body
  }
  button("PostJson") {
    let p = Http.post_json("/sync", token) else { return }
    shown = "json:{p.status}:{p.body}"
  }
}

fn main() { open(Home()) }
"#;
    let mut runs = Runs::with_files(
        "http-private",
        app,
        CAMPUS,
        &[
            ("plugins/http.drip", http),
            ("plugins/http_impl.drip", "use http\nanswer Http\n"),
        ],
    );
    runs.press("OAuth");
    // PrivatePage fields: status, body, secret_body (private), secrets (private), cookies (private), url
    let oauth_page = Value::Record(vec![
        Value::Int(200),
        Value::Text(r#"{"user":"ada"}"#.into()),
        Value::Text(String::new()),
        Value::Map(vec![
            (
                Value::Text("access_token".into()),
                Value::Text("tok-xyz-secret".into()),
            ),
            (
                Value::Text("nested.key".into()),
                Value::Text("nested-key-secret".into()),
            ),
        ]),
        Value::Text("cookie-secret-42".into()),
        Value::Text("https://api.example.com/oauth".into()),
    ]);
    runs.answers(vec![
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        Value::Text(String::new()),
        oauth_page,
    ]);
    runs.press("Mail");
    let mail_page = Value::Record(vec![
        Value::Int(200),
        Value::Text(String::new()),
        Value::Text("oauth-secret-body-999".into()),
        Value::Map(vec![]),
        Value::Text("mail-cookie-secret".into()),
        Value::Text("https://api.example.com/mail/1".into()),
    ]);
    runs.answers(vec![
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        Value::Text(String::new()),
        mail_page,
    ]);
    runs.press("PostJson");
    let json_page = Value::Record(vec![
        Value::Text("synced".into()),
        Value::Int(200),
        Value::Text("post-cookie-secret".into()),
        Value::Text("https://api.example.com/sync".into()),
    ]);
    runs.answers(vec![
        Value::Bool(false),
        Value::Int(0),
        Value::Nil,
        Value::Text(String::new()),
        json_page,
    ]);

    let recorded = runs.ends();
    for leak in [
        "tok-xyz-secret",
        "nested-key-secret",
        "cookie-secret-42",
        "oauth-secret-body-999",
        "mail-cookie-secret",
        "post-cookie-secret",
    ] {
        assert!(
            !recorded.contains(leak),
            "leaked `{leak}` into replay:\n{recorded}"
        );
    }
    // Public redacted body and status are recorded while private fields are `hidden`.
    assert!(
        recorded.contains(
            "answer http.Http.request 1 false 0 nil \"\" (200, \"{\\\"user\\\":\\\"ada\\\"}\", hidden, hidden, hidden, \"https://api.example.com/oauth\")"
        ),
        "{recorded}"
    );
    assert!(
        recorded.contains(
            "answer http.Http.request 2 false 0 nil \"\" (200, \"\", hidden, hidden, hidden, \"https://api.example.com/mail/1\")"
        ),
        "{recorded}"
    );
    let said = runs.replay(&[]);
    assert!(!said.contains("isn't the same"), "{said}\n{recorded}");
}
