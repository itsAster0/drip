//! `saved` in a screen and in a view, from the source to the files and back.

mod phone;

use drip_engine::window::{Letters, Window};
use phone::{App, BEGIN, Folder};

const TEXT: &str = include_str!("in_views.drip");

/// An app with its screen.
struct Phone {
    app: App,
    window: Window,
}

impl Phone {
    fn start(text: &str, folder: &Folder, screen: &str) -> Phone {
        let mut app = App::new(text, Some(folder.open()), BEGIN);
        app.does(|live, out| live.deliver(out, &Window::begins()).unwrap());
        app.call(screen);
        let window = Window::default();
        let mut phone = Phone { app, window };
        phone.draw();
        phone
    }

    fn draw(&mut self) {
        let mut block = vec![];
        self.app
            .does(|live, out| block = live.present(out, &mut Letters).unwrap());
        self.window.apply(&block).unwrap();
        while self.app.live.clean(1000) {}
    }

    fn does(&mut self, function: &str) {
        self.app.call(function);
        self.draw();
    }

    fn press(&mut self, what: &str) {
        let live = &self.app.live;
        let event = self.window.press(what, "", |node| live.views.parent(node));
        let event = event.unwrap_or_else(|| panic!("no {what}: {}", self.sees()));
        self.app
            .does(|live, out| live.deliver(out, &event).unwrap());
        self.draw();
    }

    fn sees(&self) -> String {
        let texts = self.window.texts().into_iter().map(|it| it.1);
        texts.collect::<Vec<_>>().join("|")
    }

    #[track_caller]
    fn shows(&self, all: &[&str]) {
        let texts: Vec<String> = self.window.texts().into_iter().map(|it| it.1).collect();
        for what in all {
            assert!(texts.iter().any(|it| it == what), "{what}: {texts:?}");
        }
    }
}

#[test]
fn a_row_keeps_its_values_by_the_key_of_its_item() {
    let folder = Folder::new("in-rows");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.shows(&["none of Ada - 2false", "none of Bay - 2false"]);
    phone.press("Note Bay");
    phone.shows(&["none of Ada - 2false", "about Bay set 2true"]);
    drop(phone);
    // `state` is gone, and `saved` is there before the first frame, also on another screen.
    let mut phone = Phone::start(TEXT, &folder, "by_day");
    phone.shows(&["none of Ada - 2false", "about Bay set 2false"]);
    // Another input changes nothing about whose value it is.
    phone.does("turn");
    phone.does("only_ada");
    phone.shows(&["none of Ada - 1false"]);
    phone.does("both");
    phone.shows(&["about Bay set 2false"]);
}

#[test]
fn what_nobody_set_is_not_in_the_files() {
    let folder = Folder::new("in-views-first");
    let phone = Phone::start(TEXT, &folder, "by_name");
    drop(phone);
    for name in ["none of", "Row", "Fold", "Editor"] {
        assert!(!folder.has(name), "{name}");
    }
    // So a later release begins with something else.
    let other = TEXT.replace("none of {stop.name}", "nothing yet");
    let mut phone = Phone::start(&other, &folder, "by_name");
    phone.shows(&["nothing yet - 2false"]);
    phone.press("Note Ada");
    drop(phone);
    let phone = Phone::start(TEXT, &folder, "by_name");
    phone.shows(&["about Ada set 2false", "none of Bay - 2false"]);
}

#[test]
fn a_screen_keeps_its_values_by_its_inputs_and_a_view_by_what_is_marked() {
    let folder = Folder::new("in-screens");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.press("all by name");
    phone.press("Two true");
    phone.shows(&["few by name", "One true", "Two false", "first"]);
    assert!(!phone.sees().contains("second"));
    drop(phone);
    let mut phone = Phone::start(TEXT, &folder, "by_day");
    phone.shows(&["all by day", "One true", "Two false"]);
    phone.does("by_name");
    phone.shows(&["few by name"]);
}

#[test]
fn a_record_is_kept_with_what_changes_in_it() {
    let folder = Folder::new("in-views-record");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.shows(&["empty 0"]);
    phone.press("Edit");
    phone.shows(&["empty 1"]);
    drop(phone);
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.shows(&["empty 1"]);
    phone.press("Edit");
    phone.press("Edit");
    drop(phone);
    Phone::start(TEXT, &folder, "by_name").shows(&["second 6"]);
}

/// The view is gone when the answer comes, and there were far more rows than the engine keeps values for that nobody shows.
#[test]
fn a_block_that_ends_late_still_finds_its_value() {
    let folder = Folder::new("in-views-late");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.press("Slow Bay");
    phone.does("more");
    phone.does("only_ada");
    for _ in 0..3 {
        phone.does("both");
        phone.does("more");
        phone.does("only_ada");
    }
    phone.app.answers("slow", "yes");
    phone.does("both");
    phone.shows(&["slow Bay - 2false"]);
    drop(phone);
    Phone::start(TEXT, &folder, "by_name").shows(&["slow Bay - 2false"]);
}

#[test]
fn a_new_version_keeps_them_while_the_app_runs() {
    let folder = Folder::new("in-views-version");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.press("Note Ada");
    // Another line above it, and the parts in another order.
    let other = TEXT.replace(
        "  saved note =",
        "  text(\"new\")\n  state more = 1\n  saved note =",
    );
    let module = phone::module(&other).0;
    phone.app.does(|live, out| live.load(out, module, true));
    phone.draw();
    phone.shows(&["new", "about Ada set 2true"]);
    phone.press("Note Bay");
    phone.shows(&["about Bay set 2true"]);
}

#[test]
fn a_new_name_takes_the_value_along() {
    let folder = Folder::new("in-views-was");
    let mut phone = Phone::start(TEXT, &folder, "by_name");
    phone.press("Note Ada");
    drop(phone);
    let other = TEXT.replace("note", "memo").replace(
        "saved memo = \"none of {stop.name}\"",
        "saved memo = \"none of {stop.name}\" was note",
    );
    Phone::start(&other, &folder, "by_name").shows(&["about Ada set 2false"]);
}

/// 40 rows are more than the engine keeps values for that nobody shows, so those that are shown don't count.
#[test]
fn every_row_that_is_there_keeps_its_value() {
    let folder = Folder::new("in-many-rows");
    // Without a `list`, all of them are drawn.
    let text = TEXT.replace(
        "list(stops) { stop => Row(stop, stops.len) }",
        "for stop in stops { Row(stop, stops.len) }",
    );
    let mut phone = Phone::start(&text, &folder, "by_name");
    phone.does("some");
    phone.press("Note stop 3");
    phone.press("Note stop 39");
    phone.does("some");
    phone.press("Note stop 3");
    phone.shows(&["about stop 3 set 40true", "about stop 39 set 40true"]);
    drop(phone);
    let mut phone = Phone::start(TEXT, &folder, "by_day");
    phone.does("some");
    phone.shows(&["about stop 3 set 40false", "none of stop 4 - 40false"]);
}

/// Two rows for one record are one value.
#[test]
fn two_views_with_the_same_key_share_it() {
    let folder = Folder::new("in-views-shared");
    let text = TEXT.replace("  Editor()\n", "  Editor()\n  Editor()\n");
    let mut phone = Phone::start(&text, &folder, "by_name");
    phone.press("Edit");
    assert_eq!(
        phone.sees().matches("empty 1").count(),
        2,
        "{}",
        phone.sees()
    );
}

/// A view for any type has its own state for each of them.
#[test]
fn a_view_for_any_type_keeps_its_state() {
    let folder = Folder::new("in-views-any");
    let mut phone = Phone::start(TEXT, &folder, "any");
    phone.shows(&["1 of 3 changed 0", "one of two changed 0"]);
    phone.press("Next of 3");
    phone.press("Next of two");
    phone.press("Next of 3");
    phone.shows(&["3 of 3 changed 2", "two of two changed 1"]);
    phone.does("fewer");
    phone.shows(&["1 of 2 changed 2", "two of two changed 1"]);
    let module = phone::module(&TEXT.replace("changed {", "changes {")).0;
    phone.app.does(|live, out| live.load(out, module, true));
    phone.draw();
    phone.shows(&["1 of 2 changes 2", "two of two changes 1"]);
}

const GENERIC_AND_FOR: &str = r#"
type Stop { key id: text, name: text }
type Draft { text: text, stars: int = 0 }

scope Account(key id: text) { }

view Pick<T: Save>(key name: text, all: [T], show: (T) -> text) in Account {
  saved chosen: T? = nil
  let label = if let it = chosen { show(it) } else { "none" }
  text("{name}={label}")
  button("Pick {name}") { chosen = all.get(1) }
}

view Row<T>(item: T, show: (T) -> text) in Account {
  saved open = false
  text("{show(item)}:{open}")
  button("Open {show(item)}") { open = !open }
}

view Boxed<T: Save>(key name: text, ver: int, first: T, next: T, show: (T) -> text) in Account {
  saved val = first for ver
  text("box-{name}={show(val)}")
  button("Box {name}") { val = next }
}

saved box_ver = 1

screen Board(stops: [Stop], today: date) in Account {
  Pick("num", [10, 20], it => "{it}")
  Pick("word", ["one", "two"], it => it)
  Pick("day", [today, today], it => "{it}")
  Boxed("n", box_ver, 1, 9, it => "{it}")
  button("Next box") { box_ver += 1 }
  list(stops) { stop => Row(stop, s => s.name) }
}

state stops = [Stop { id: "a", name: "Ada" }, Stop { id: "b", name: "Bay" }]

fn show_board(day: date) in Account {
  go(Board(stops, day))
}

fn open_board(id: text) {
  let acc = Account.open(id)
  let day = "2026-12-25".date() else { return }
  acc.show_board(day)
}
fn open_a() { open_board("a") }
fn forget_a() { Account.forget("a") }
"#;

#[test]
fn saved_in_a_generic_view_persists_per_type_renames_and_forgets() {
    let folder = Folder::new("in-views-generic");
    let mut phone = Phone::start(GENERIC_AND_FOR, &folder, "open_a");
    phone.shows(&[
        "num=none",
        "word=none",
        "day=none",
        "box-n=1",
        "Ada:false",
        "Bay:false",
    ]);
    phone.press("Pick num");
    phone.press("Pick word");
    phone.press("Pick day");
    phone.press("Box n");
    phone.press("Open Bay");
    phone.shows(&[
        "num=20",
        "word=two",
        "day=2026-12-25",
        "box-n=9",
        "Ada:false",
        "Bay:true",
    ]);
    drop(phone);

    // Persists across restart, and adding a field with a default to `Stop` keeps `Row<Stop>`'s key!
    let with_field = GENERIC_AND_FOR.replace(
        "type Stop { key id: text, name: text }",
        "type Stop { key id: text, name: text, note: text = \"\" }",
    );
    let mut phone = Phone::start(&with_field, &folder, "open_a");
    phone.shows(&[
        "num=20",
        "word=two",
        "day=2026-12-25",
        "box-n=9",
        "Ada:false",
        "Bay:true",
    ]);
    // `saved .. for` inside a generic view resets when `box_ver` changes.
    phone.press("Next box");
    phone.shows(&["box-n=1"]);
    drop(phone);

    // `was` renames `chosen` across every concrete type of `Pick<T>`.
    let renamed = with_field.replace("chosen", "picked").replace(
        "saved picked: T? = nil",
        "saved picked: T? = nil was chosen",
    );
    let mut phone = Phone::start(&renamed, &folder, "open_a");
    phone.shows(&[
        "num=20",
        "word=two",
        "day=2026-12-25",
        "box-n=1",
        "Ada:false",
        "Bay:true",
    ]);
    // `Account.forget` removes all saved values of generic views inside it.
    phone.does("forget_a");
    drop(phone);
    let phone = Phone::start(&renamed, &folder, "open_a");
    phone.shows(&[
        "num=none",
        "word=none",
        "day=none",
        "box-n=1",
        "Ada:false",
        "Bay:false",
    ]);
}

#[test]
fn saved_in_a_generic_view_without_key_is_refused_in_list() {
    let bad = r#"
view Item<T>(value: T) {
  saved open = false
  text("{open}")
}
screen Home() { list([1, 2]) { n => Item(n) } }
"#;
    let checked = drip_compiler::check(&[drip_compiler::Source {
        name: "main",
        text: bad,
        plugin: false,
    }]);
    assert!(
        checked.errors.iter().any(|e| e.code == "E073"),
        "{:?}",
        checked.errors
    );
}

const SAVED_FOR: &str = r#"
type Stop { key id: text, name: text }
type Draft { text: text, stars: int = 0 }

saved version = 1
saved tag: text? = nil
saved current = Stop { id: "s1", name: "First" }

view Row(stop: Stop, ver: int, maybe: text?) {
  saved note = "init-{ver}-{stop.name}" for ver
  saved tagged = "empty" for maybe
  saved by_stop = "fresh" for current
  saved draft = Draft { text: "start" } for ver

  text("{stop.name}: {note} | {tagged} | {by_stop} | {draft.text} {draft.stars}")
  button("Set {stop.name}") {
    note = "kept"
    tagged = "yes"
    by_stop = "mine"
    draft.stars += 1
  }
}

saved top_ver = 1
saved top_note = "top-{top_ver}" for top_ver

screen Home() {
  text("top={top_note}")
  button("Set top") { top_note = "saved-top" }
  button("Bump top") { top_ver += 1 }
  button("Bump ver") { version += 1 }
  button("Back ver") { version = 1 }
  button("Set tag") { tag = "t1" }
  button("Next stop") { current = Stop { id: "s2", name: "Second" } }
  Row(Stop { id: "a", name: "Ada" }, version, tag)
  Row(Stop { id: "b", name: "Bay" }, version, tag)
}

fn start() { go(Home()) }
fn bump_ver() { version += 1 }
fn bump_top() { top_ver += 1 }
"#;

#[test]
fn saved_for_persists_resets_and_upgrades() {
    let folder = Folder::new("in-views-for");
    let phone = Phone::start(SAVED_FOR, &folder, "start");
    phone.shows(&[
        "top=top-1",
        "Ada: init-1-Ada | empty | fresh | start 0",
        "Bay: init-1-Bay | empty | fresh | start 0",
    ]);
    drop(phone);
    // Untouched rows write nothing to disk.
    assert!(!folder.has("init-1-Ada"));
    assert!(!folder.has("init-1-Bay"));

    // Set Ada and top_note, then restart with same `for` values: everything persists (including `by_stop` by key!).
    let mut phone = Phone::start(SAVED_FOR, &folder, "start");
    phone.press("Set Ada");
    phone.press("Set top");
    phone.shows(&[
        "top=saved-top",
        "Ada: kept | yes | mine | start 1",
        "Bay: init-1-Bay | empty | fresh | start 0",
    ]);
    drop(phone);

    let mut phone = Phone::start(SAVED_FOR, &folder, "start");
    phone.shows(&[
        "top=saved-top",
        "Ada: kept | yes | mine | start 1",
        "Bay: init-1-Bay | empty | fresh | start 0",
    ]);

    // Changing `ver`, `tag` (`T?`), `current` (keyed record), and `top_ver` resets their saved values live.
    phone.press("Bump ver");
    phone.shows(&[
        "Ada: init-2-Ada | yes | mine | start 0",
        "Bay: init-2-Bay | empty | fresh | start 0",
    ]);
    phone.press("Set tag");
    phone.press("Next stop");
    phone.press("Bump top");
    phone.shows(&["top=top-2", "Ada: init-2-Ada | empty | fresh | start 0"]);
    drop(phone);

    // Even if `version` goes back to 1 after a restart, the reset persisted so old "kept" does not return!
    let mut phone = Phone::start(SAVED_FOR, &folder, "start");
    phone.shows(&["top=top-2", "Ada: init-2-Ada | empty | fresh | start 0"]);
    phone.press("Back ver");
    phone.shows(&["Ada: init-1-Ada | empty | fresh | start 0"]);

    // Adding `for` in a new release keeps a previously saved value; removing `for` also keeps it!
    let folder2 = Folder::new("in-views-for-upgrade");
    let plain = r#"
type Stop { key id: text, name: text }
saved ver = 1
view Row(stop: Stop, v: int) {
  saved note = "init-{v}"
  text("{note}")
  button("Save") { note = "user-note" }
}
screen Home() {
  button("Bump") { ver += 1 }
  Row(Stop { id: "a", name: "Ada" }, ver)
}
fn start() { go(Home()) }
"#;
    let mut phone = Phone::start(plain, &folder2, "start");
    phone.press("Save");
    phone.shows(&["user-note"]);
    drop(phone);

    // Release 2 adds `for v`: keeps "user-note" and adopts `v = 1`, then resets when `v` becomes 2.
    let with_for = plain.replace(
        "saved note = \"init-{v}\"",
        "saved note = \"init-{v}\" for v",
    );
    let phone = Phone::start(&with_for, &folder2, "start");
    phone.shows(&["user-note"]);
    drop(phone);
    // Restart again at v=1: still "user-note".
    let phone = Phone::start(&with_for, &folder2, "start");
    phone.shows(&["user-note"]);
    // Release 3 removes `for v`: still keeps "user-note"!
    drop(phone);
    let phone = Phone::start(plain, &folder2, "start");
    phone.shows(&["user-note"]);
    drop(phone);

    // Back to release 2 and bump `ver` to 2 -> resets!
    let mut phone = Phone::start(&with_for, &folder2, "start");
    phone.press("Bump");
    phone.shows(&["init-2"]);
}

/// One that is made again is the same, also after a restart.
#[test]
fn saved_for_a_value_type_goes_by_what_is_inside() {
    let app = r#"
value type Span { from: int, to: int }
saved to = 2
view Box(span: Span) {
  saved note = "new {span.to}" for span
  text(note)
  button("Save") { note = "mine" }
}
screen Home() {
  button("Longer") { to += 1 }
  Box(Span { from: 1, to })
}
fn start() { go(Home()) }
"#;
    let folder = Folder::new("in-views-for-value");
    let mut phone = Phone::start(app, &folder, "start");
    phone.shows(&["new 2"]);
    phone.press("Save");
    phone.shows(&["mine"]);
    drop(phone);
    let mut phone = Phone::start(app, &folder, "start");
    phone.shows(&["mine"]);
    phone.press("Longer");
    phone.shows(&["new 3"]);
}

#[test]
fn saved_for_refuses_record_without_key() {
    let bad = r#"
type Plain { name: text }
view Box(p: Plain) {
  saved note = "" for p
  text(note)
}
screen Home() { Box(Plain { name: "a" }) }
"#;
    let checked = drip_compiler::check(&[drip_compiler::Source {
        name: "main",
        text: bad,
        plugin: false,
    }]);
    assert!(
        checked.errors.iter().any(|e| e.code == "E073"),
        "{:?}",
        checked.errors
    );
}

#[test]
fn drawing_usual_saved_states_and_records_writes_nothing() {
    use drip_engine::saved::{Batch, Saved, Store, ToyVault, Values};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        values: Values,
        calls: Arc<AtomicUsize>,
        entries: Arc<AtomicUsize>,
    }
    impl Store for CountingStore {
        fn values(&self) -> &Values {
            &self.values
        }
        fn write(&mut self, batch: &Batch) -> std::io::Result<()> {
            if !batch.changes.is_empty() || batch.forget || batch.clear_cache {
                self.calls.fetch_add(1, Ordering::SeqCst);
                self.entries
                    .fetch_add(batch.changes.len(), Ordering::SeqCst);
            }
            Ok(())
        }
        fn sync(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let text = r#"
type Draft { text: text, stars: int = 0 }
type Stop { key id: text, name: text }
scope Account(key id: text) { saved acc_draft = Draft { text: "acc" } }
saved top_count = 0
saved top_draft = Draft { text: "top" }

view Row(stop: Stop, tick: int) in Account {
  saved open = false
  saved draft = Draft { text: stop.name }
  text("{stop.name}:{open}:{draft.stars}:{tick}:{top_count}:{top_draft.stars}:{acc_draft.stars}")
  button("Star {stop.name}") { draft.stars += 1 }
}

state tick = 0
screen Home() in Account {
  button("Redraw") { tick += 1 }
  Row(Stop { id: "a", name: "Ada" }, tick)
  Row(Stop { id: "b", name: "Bay" }, tick)
}
fn open_home() in Account { go(Home()) }
fn start() { Account.open("u1").open_home() }
"#;

    let calls = Arc::new(AtomicUsize::new(0));
    let entries = Arc::new(AtomicUsize::new(0));
    let saved = Saved::with(
        CountingStore {
            values: Values::default(),
            calls: calls.clone(),
            entries: entries.clone(),
        },
        ToyVault::new(1),
    )
    .unwrap();
    let mut app = App::new(text, Some(saved), BEGIN);
    app.does(|live, out| live.deliver(out, &Window::begins()).unwrap());
    app.call("start");
    let mut phone = Phone {
        app,
        window: Window::default(),
    };
    // First draw writes nothing to storage.
    phone.draw();
    phone.app.live.saved().unwrap().flush().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0, "first draw wrote");
    assert_eq!(entries.load(Ordering::SeqCst), 0, "first draw entries");

    // Repeated redraws write nothing to storage.
    for _ in 0..3 {
        phone.press("Redraw");
    }
    phone.app.live.saved().unwrap().flush().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0, "redraws wrote");
    assert_eq!(entries.load(Ordering::SeqCst), 0, "redraw entries");

    // Mutating a saved record in an event writes once, and later redraws write nothing more.
    phone.press("Star Ada");
    phone.app.live.saved().unwrap().flush().unwrap();
    let after_star = calls.load(Ordering::SeqCst);
    assert_eq!(after_star, 1, "expected 1 write after user edit");
    for _ in 0..3 {
        phone.press("Redraw");
    }
    phone.app.live.saved().unwrap().flush().unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        after_star,
        "redraws after user edit should not write"
    );
}

#[test]
fn generic_view_growing_recursion_is_rejected_quickly() {
    let direct = r#"
view a<T>(x: T, n: int) {
  saved count = 0
  text("{count}")
  if n > 0 { a([x], n - 1) }
}
screen Home() { a(1, 3) }
fn start() { go(Home()) }
"#;
    let mutual = r#"
view a<T>(x: T, n: int) {
  saved count = 0
  text("{count}")
  if n > 0 { b([x], n - 1) }
}
view b<U>(y: U, n: int) {
  a(y, n)
}
screen Home() { a(1, 3) }
fn start() { go(Home()) }
"#;
    for (label, text) in [("direct", direct), ("mutual", mutual)] {
        let checked = drip_compiler::check(&[drip_compiler::Source {
            name: "main",
            text,
            plugin: false,
        }]);
        assert!(
            checked.errors.iter().any(|e| e.code == "E101"),
            "{label}: expected E101, got {:?}",
            checked.errors
        );
        assert!(checked.app.is_none(), "{label}: should not produce an app");
    }
}

#[test]
fn generic_view_function_types_stay_distinct_and_bytes_are_deterministic() {
    let text = r#"
fn inc(x: int) -> int { x + 1 }
fn fmt_int(x: int) -> text { "{x}" }
view Box<T>(key name: text, f: T) {
  saved clicks = 0
  text("{name}:{clicks}")
  button("Tap {name}") { clicks += 1 }
}
screen Home() {
  Box("same", inc)
  Box("same", fmt_int)
}
fn start() { go(Home()) }
"#;
    // Building the same source 20 times must yield identical module bytes.
    let mut first: Option<Vec<u8>> = None;
    for run in 0..20 {
        let checked = drip_compiler::check(&[drip_compiler::Source {
            name: "main",
            text,
            plugin: false,
        }]);
        assert!(checked.errors.is_empty(), "run {run}: {:?}", checked.errors);
        let app = checked.app.unwrap();
        let start = app
            .decls
            .iter()
            .position(|d| d.name == "start")
            .expect("start");
        let built = drip_compiler::build_to_run(&app, &[start]).unwrap();
        let bytes = drip_code::encode(&built.module);
        match &first {
            Some(prev) => assert_eq!(*prev, bytes, "module bytes differed on build {run}"),
            None => first = Some(bytes),
        }
    }

    // Two uses with different function types and the same key keep separate saved values.
    let folder = Folder::new("in-views-fn-types");
    let mut phone = Phone::start(text, &folder, "start");
    phone.shows(&["same:0"]);
    // Press the first "Tap same" button; only one of the two views should change to 1.
    phone.press("Tap same");
    let texts: Vec<String> = phone.window.texts().into_iter().map(|it| it.1).collect();
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == "same:1").count(),
        1,
        "{texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == "same:0").count(),
        1,
        "{texts:?}"
    );
    drop(phone);

    let phone = Phone::start(text, &folder, "start");
    let texts: Vec<String> = phone.window.texts().into_iter().map(|it| it.1).collect();
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == "same:1").count(),
        1,
        "after restart: {texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == "same:0").count(),
        1,
        "after restart: {texts:?}"
    );
}

#[test]
fn renaming_type_in_generic_view_keeps_saved_value() {
    let v1 = r#"
type Todo { key id: text, title: text }
view Pick<T>(item: T, show: (T) -> text) {
  saved chosen = false
  text("{show(item)}:{chosen}")
  button("Flip {show(item)}") { chosen = !chosen }
}
screen Home() {
  Pick(Todo { id: "a", title: "Alpha" }, it => it.title)
  Pick(Todo { id: "b", title: "Beta" }, it => it.title)
}
fn start() { go(Home()) }
"#;
    let v2 = r#"
type Task was Todo { key id: text, title: text }
view Pick<T>(item: T, show: (T) -> text) {
  saved chosen = false
  text("{show(item)}:{chosen}")
  button("Flip {show(item)}") { chosen = !chosen }
}
screen Home() {
  Pick(Task { id: "a", title: "Alpha" }, it => it.title)
  Pick(Task { id: "b", title: "Beta" }, it => it.title)
}
fn start() { go(Home()) }
"#;
    let folder = Folder::new("in-views-rename-type");
    let mut phone = Phone::start(v1, &folder, "start");
    phone.shows(&["Alpha:false", "Beta:false"]);
    phone.press("Flip Alpha");
    phone.shows(&["Alpha:true", "Beta:false"]);
    drop(phone);

    let phone = Phone::start(v2, &folder, "start");
    phone.shows(&["Alpha:true", "Beta:false"]);
    drop(phone);

    // Rollback to v1 still sees its own saved value under `Todo`.
    let phone = Phone::start(v1, &folder, "start");
    phone.shows(&["Alpha:true", "Beta:false"]);
    drop(phone);

    // Nested `[Task]` and renaming both the type AND the saved variable in one release, plus `enum ... was ...`.
    let v1_nested = r#"
type Todo { key id: text, title: text }
enum Stage { Open, Done }
view Group<T>(key name: text, items: [T]) {
  saved folded = false
  text("{name}:{folded}")
  button("Fold {name}") { folded = !folded }
}
view Badge<T>(key name: text, item: T) {
  saved pinned = false
  text("b-{name}:{pinned}")
  button("Pin {name}") { pinned = !pinned }
}
screen Home() {
  Group("g", [Todo { id: "a", title: "Alpha" }])
  Badge("s", Stage.Open)
}
fn start() { go(Home()) }
"#;
    let v2_nested = r#"
type Task was Todo { key id: text, title: text }
enum Status was Stage { Open, Done }
view Group<T>(key name: text, items: [T]) {
  saved closed = false was folded
  text("{name}:{closed}")
  button("Fold {name}") { closed = !closed }
}
view Badge<T>(key name: text, item: T) {
  saved pinned = false
  text("b-{name}:{pinned}")
  button("Pin {name}") { pinned = !pinned }
}
screen Home() {
  Group("g", [Task { id: "a", title: "Alpha" }])
  Badge("s", Status.Open)
}
fn start() { go(Home()) }
"#;
    let folder2 = Folder::new("in-views-rename-nested");
    let mut phone = Phone::start(v1_nested, &folder2, "start");
    phone.press("Fold g");
    phone.press("Pin s");
    phone.shows(&["g:true", "b-s:true"]);
    drop(phone);

    let phone = Phone::start(v2_nested, &folder2, "start");
    phone.shows(&["g:true", "b-s:true"]);

    // Declaring `was` for a type name that still exists is rejected with E078.
    let bad = r#"
type Todo { key id: text }
type Task was Todo { key id: text }
"#;
    let checked = drip_compiler::check(&[drip_compiler::Source {
        name: "main",
        text: bad,
        plugin: false,
    }]);
    assert!(
        checked.errors.iter().any(|e| e.code == "E078"),
        "{:?}",
        checked.errors
    );
}

#[test]
fn generic_view_saved_in_input_default_works() {
    let text = r#"
view Pick<T>(key name: text, item: T) {
  saved open = false
  text("{name}:{open}")
  button("Flip {name}") { open = !open }
}
view Frame(body: view = Pick("def", 1)) {
  body()
}
view Wrap(body: view = Pick("wrap", "hi")) {
  body()
}
screen Home() {
  Frame()
  Wrap()
}
fn start() { go(Home()) }
"#;
    let folder = Folder::new("in-views-default-arg");
    let mut phone = Phone::start(text, &folder, "start");
    phone.shows(&["def:false", "wrap:false"]);
    phone.press("Flip def");
    phone.press("Flip wrap");
    phone.shows(&["def:true", "wrap:true"]);
    drop(phone);

    let phone = Phone::start(text, &folder, "start");
    phone.shows(&["def:true", "wrap:true"]);
}

#[test]
fn over_screen_saved_restores_across_restart_and_page_panel_change() {
    let as_panel = r#"
screen Note(id: text) -> bool over dialog {
  saved draft = "empty"
  text("{id}:{draft}")
  button("Keep") { draft = "kept" }
  button("Done") { back(true) }
}
screen Home() {
  text("home")
  button("Open") {
    let ok = ask(Note("trip-1")) else { return }
    if ok { toast("saved") }
  }
}
fn start() { open(Home()) }
"#;
    let folder = Folder::new("in-views-over-screen");
    let mut phone = Phone::start(as_panel, &folder, "start");
    phone.press("Open");
    phone.shows(&["home", "trip-1:empty"]);
    phone.press("Keep");
    phone.shows(&["trip-1:kept"]);
    phone.press("Done");
    drop(phone);

    // Restarting as an `over dialog` restores the saved value.
    let mut phone = Phone::start(as_panel, &folder, "start");
    phone.press("Open");
    phone.shows(&["home", "trip-1:kept"]);
    drop(phone);

    // Switching the screen between panel and full page uses the same `saved` keys.
    let as_page = as_panel.replace("-> bool over dialog {", "-> bool {");
    let mut phone = Phone::start(&as_page, &folder, "start");
    phone.press("Open");
    phone.shows(&["trip-1:kept"]);
}
