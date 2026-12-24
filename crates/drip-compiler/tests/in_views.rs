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
