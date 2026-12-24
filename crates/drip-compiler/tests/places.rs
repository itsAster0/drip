//! `saved`, `saved(in: .cache)` and `saved(in: .device)`, from the source to three folders and back, also when a release moves one.

mod phone;

use drip_engine::window::{Letters, Window};
use phone::{App, BEGIN, Folder};

const TEXT: &str = include_str!("places.drip");
const DAY: i64 = 24 * 60 * 60_000;
const SIZE: usize = 4000;
const ALL: &str = "the draft, first search, 7";

fn start(text: &str, folder: &Folder) -> App {
    App::new(text, Some(folder.open()), BEGIN)
}

/// Another release, in which this one has other places.
fn moved(changes: &[(&str, &str)]) -> String {
    let mut text = TEXT.to_string();
    for (from, to) in changes {
        assert!(text.contains(from));
        text = text.replace(from, to);
    }
    text
}

#[test]
fn each_has_a_folder() {
    let folder = Folder::new("places");
    let mut app = start(TEXT, &folder);
    app.call("write");
    app.call("find");
    assert_eq!(app.see("all"), ALL);
    drop(app);
    for (place, text) in [
        ("files", "the draft"),
        ("device", "main.last_sync"),
        ("cache", "first search"),
        ("cache", "of ann"),
    ] {
        for other in ["files", "device", "cache"] {
            assert_eq!(folder.has_in(other, text), other == place, "{text}");
        }
    }
    let mut app = start(TEXT, &folder);
    assert_eq!(
        (app.see("all").as_str(), &*app.see("found")),
        (ALL, "of ann")
    );
    app.call("sign_out");
    drop(app);
    assert!(!folder.has("of ann"));

    folder.clear_cache();
    let mut app = start(TEXT, &folder);
    assert_eq!(app.see("all"), "the draft, , 7");
    app.call("write");
    drop(app);
    assert_eq!(start(TEXT, &folder).see("all"), ALL);
}

/// Every place becomes another one, and an older release comes back after that. Nobody sets anything on the way.
#[test]
fn a_move_loses_nothing() {
    let next = moved(&[
        ("saved draft", "saved(in: .cache) draft"),
        ("saved(in: .cache) recent", "saved(in: .device) recent"),
        ("saved(in: .device) last_sync", "saved last_sync"),
    ]);
    let folder = Folder::new("moved");
    let mut app = start(TEXT, &folder);
    app.call("write");
    drop(app);
    for _ in 0..2 {
        assert_eq!(start(&next, &folder).see("all"), ALL);
        assert!(folder.has_in("cache", "the draft") && folder.has_in("device", "first search"));
        assert_eq!(start(TEXT, &folder).see("all"), ALL);
        assert!(folder.has_in("files", "the draft") && folder.has_in("cache", "first search"));
    }
    // Now the phone clears the cache each time, so what the last release had there is gone.
    drop(start(&next, &folder));
    folder.clear_cache();
    assert_eq!(start(TEXT, &folder).see("all"), ", first search, 7");
    folder.clear_cache();
    assert_eq!(start(&next, &folder).see("all"), ", , 7");
}

/// One release gives every value another place and a new name. What is under the old name stays where it was, so that the older release
/// finds it there, until nothing needs it any more.
#[test]
fn a_move_with_a_new_name_loses_nothing() {
    let next = moved(&[
        (
            "saved draft = \"\"",
            "saved(in: .cache) words = \"\" was draft",
        ),
        ("  draft = \"the", "  words = \"the"),
        ("{ draft =", "{ words ="),
        ("{draft}", "{words}"),
        ("recent", "searches"),
        (
            "saved(in: .cache) searches: [text] = []",
            "saved(in: .device) searches: [text] = [] was recent",
        ),
        ("last_sync", "synced"),
        (
            "saved(in: .device) synced = 0",
            "saved synced = 0 was last_sync",
        ),
        (
            "saved(in: .cache) found: [text] = []",
            "saved hits: [text] = [] was found",
        ),
        (".found", ".hits"),
    ]);
    let folder = Folder::new("both");
    let mut app = start(TEXT, &folder);
    app.call("write");
    app.call("find");
    drop(app);
    let in_place = |place: &str, names: [&str; 3]| {
        for other in ["files", "device", "cache"] {
            for name in names {
                assert_eq!(folder.has_in(other, name), other == place, "{name}");
            }
        }
    };
    for _ in 0..2 {
        let mut app = start(&next, &folder);
        assert_eq!(app.see("all"), ALL);
        assert_eq!(app.see("found"), "of ann");
        drop(app);
        in_place("files", ["main.draft", "main.synced", "main.hits"]);
        in_place(
            "device",
            ["main.last_sync", "main.searches", "main.searches"],
        );
        in_place("cache", ["main.recent", "main.words", "main.found"]);
        let mut app = start(TEXT, &folder);
        assert_eq!(app.see("all"), ALL);
        assert_eq!(app.see("found"), "of ann");
    }
    // The phone clears the new one, and the old one is still there.
    folder.clear_cache();
    let mut app = start(&next, &folder);
    assert_eq!(app.see("all"), ALL);
    let old = ["main.draft", "main.recent", "main.last_sync"];
    app.live.remove_gone(old.map(String::from).into());
    while app.live.clean(1000) {}
    let keys: Vec<_> = (app.live.saved().unwrap().under(b""))
        .map(|(key, _)| String::from_utf8_lossy(key).into_owned())
        .collect();
    let is_there = |name: &str| keys.iter().any(|key| key.contains(name));
    assert!(old.iter().all(|name| !is_there(name)) && is_there("main.words"));
    drop(app);
    assert_eq!(start(&next, &folder).see("all"), ALL);
    folder.clear_cache();
    assert_eq!(start(&next, &folder).see("all"), ", first search, 7");
}

/// The files of the older release stay as they are until the first screen of the new one is there.
#[test]
fn a_release_that_shows_nothing_moves_nothing() {
    let next = moved(&[("saved draft", "saved(in: .cache) draft")]);
    let folder = Folder::new("held");
    let mut app = start(TEXT, &folder);
    app.call("write");
    drop(app);
    let mut saved = folder.open();
    saved.hold();
    let mut app = App::new(&next, Some(saved), BEGIN);
    assert_eq!(app.see("all"), ALL);
    drop(app);
    folder.clear_cache();
    assert_eq!(start(TEXT, &folder).see("all"), "the draft, , 7");
}

#[test]
fn a_new_version_moves_it_while_the_app_runs() {
    let folder = Folder::new("live");
    let mut app = start(TEXT, &folder);
    app.call("write");
    let next = moved(&[("saved draft", "saved(in: .device) draft")]);
    let (module, _) = phone::module(&next);
    app.does(|live, out| live.load(out, module, true));
    assert_eq!(app.see("all"), ALL);
    drop(app);
    assert!(folder.has_in("device", "the draft"));
    assert_eq!(start(&next, &folder).see("all"), ALL);
}

/// Sets both values in the cache and fetches a feed, each a day after the one before. Then there is room for only two.
fn full(folder: &Folder, screen: bool) -> App {
    let mut app = start(TEXT, folder);
    for name in ["search", "filter"] {
        app.call(if name == "search" { "search" } else { "pick" });
        app.answers(name, &"x".repeat(SIZE));
        app.moves(DAY);
    }
    app.see("sizes");
    let place = app.last_place();
    app.look(place, "feed", true);
    app.answers("feed 1", &"x".repeat(SIZE));
    app.look(place, "feed", false);
    assert_eq!(app.see("sizes"), "4000 4000 1");
    if screen {
        app.does(|live, out| live.deliver(out, &Window::begins()).unwrap());
        app.call("open_searches");
        app.does(|live, out| drop(live.present(out, &mut Letters).unwrap()));
    }
    app.live.saved().unwrap().set_most(3 * SIZE);
    while app.live.clean(1000) {}
    app
}

#[test]
fn what_was_set_longest_ago_makes_room_first() {
    let folder = Folder::new("room");
    let mut app = full(&folder, false);
    // The app that runs still has it, and when it changes, all of it is saved again.
    assert_eq!(app.see("sizes"), "4000 4000 1");
    drop(app);
    let mut app = start(TEXT, &folder);
    assert_eq!(app.see("sizes"), "0 4000 1");
    app.live.clear_cache();
    app.call("write");
    drop(app);
    let mut app = start(TEXT, &folder);
    assert_eq!(app.see("sizes"), "12 0 0");
    assert_eq!(app.see("all"), ALL);
}

#[test]
fn what_a_screen_shows_stays() {
    let folder = Folder::new("shown");
    drop(full(&folder, true));
    assert_eq!(start(TEXT, &folder).see("sizes"), "4000 0 1");
}

/// A plain `saved` and one for this phone never leave, however full it is.
#[test]
fn only_the_cache_makes_room() {
    let folder = Folder::new("only");
    let mut app = start(TEXT, &folder);
    app.call("write");
    app.live.saved().unwrap().set_most(100);
    while app.live.clean(1000) {}
    app.call("note");
    app.answers("note", &"x".repeat(SIZE));
    assert_eq!(app.not_saved, 1);
    drop(app);
    assert_eq!(start(TEXT, &folder).see("all"), "the draft, , 7");
}
