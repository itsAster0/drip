//! Making room for `saved` values, from the source to the files and back: which answers leave the phone, and which never do.

mod phone;

use phone::{App, BEGIN, Folder};

const TEXT: &str = include_str!("room.drip");
const DAY: i64 = 24 * 60 * 60_000;
/// An answer takes a bit more than this.
const SIZE: usize = 4000;

fn start(text: &str, folder: &Folder, now: i64, most: usize) -> App {
    let mut saved = folder.open();
    saved.set_most(most);
    App::new(text, Some(saved), now)
}

/// Fetches the feed of the page that the script is at. It's on a screen until `hide`.
fn show(app: &mut App, page: usize) -> u64 {
    app.see("feed");
    let place = app.last_place();
    app.look(place, "feed", true);
    app.answers(&format!("feed {page}"), &"x".repeat(SIZE));
    place
}

/// Fetches the feeds 1 to `count`, one each day. None of them is on a screen after that.
fn fill(app: &mut App, count: usize) {
    for page in 1..=count {
        let place = show(app, page);
        app.look(place, "feed", false);
        app.moves(DAY);
        app.call("next");
    }
    app.call("first");
}

fn clean(app: &mut App) {
    while app.live.clean(1000) {}
}

/// The feeds that a phone with these files has.
fn kept(folder: &Folder, count: usize) -> Vec<usize> {
    let mut app = start(TEXT, folder, BEGIN + 50 * DAY, 1 << 20);
    let mut all = vec![];
    for page in 1..=count {
        if app.see("feed").starts_with("4000") {
            all.push(page);
        }
        app.call("next");
    }
    all
}

#[test]
fn the_one_that_was_not_used_for_longest_goes_first() {
    let folder = Folder::new("longest");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    fill(&mut app, 5);
    // The first one was fetched before all others, but somebody looked at it since.
    app.see("feed");
    let place = app.live.scopes().nth(1).unwrap().0;
    app.look(place, "feed", true);
    app.look(place, "feed", false);
    assert_eq!(app.count, 5);
    drop(app);

    // Near the limit: 4 of them have room, but not 5. Nothing leaves before somebody cleans up.
    let mut app = start(TEXT, &folder, BEGIN + 5 * DAY, 6 * SIZE);
    assert_eq!(app.see("feed"), "4000 4");
    clean(&mut app);
    assert_eq!(app.not_saved, 0);
    drop(app);
    assert_eq!(kept(&folder, 5), [1, 3, 4, 5]);
}

/// For a while it can be a bit more than the limit, so that no event waits for what has to go.
#[test]
fn the_phone_makes_room_after_an_event() {
    let folder = Folder::new("after");
    let mut app = start(TEXT, &folder, BEGIN, 5 * SIZE);
    fill(&mut app, 4);
    app.call("write");
    app.answers("note", &"n".repeat(SIZE));
    assert_eq!(app.not_saved, 0);
    drop(app);
    assert_eq!(kept(&folder, 4), [1, 2, 3, 4]);
    let mut app = start(TEXT, &folder, BEGIN + 9 * DAY, 5 * SIZE);
    clean(&mut app);
    assert_eq!(app.see("note"), "4000");
    drop(app);
    assert_eq!(kept(&folder, 4), [3, 4]);
}

/// Without any cleanup before it, the event itself makes room in the end, and only as much as it needs.
#[test]
fn an_event_has_room_at_once() {
    let folder = Folder::new("event");
    let mut app = start(TEXT, &folder, BEGIN, 5 * SIZE);
    fill(&mut app, 4);
    app.call("write");
    app.answers("note", &"n".repeat(SIZE * 3 / 2));
    assert_eq!(app.not_saved, 0);
    drop(app);
    assert_eq!(kept(&folder, 4), [2, 3, 4]);
    let mut app = start(TEXT, &folder, BEGIN + 9 * DAY, 5 * SIZE);
    assert_eq!(app.see("note"), "6000");
}

#[test]
fn what_the_user_set_or_sees_never_leaves() {
    let folder = Folder::new("never");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    fill(&mut app, 2);
    app.see("feed");
    app.call("pin");
    drop(app);
    // Also after a restart, and after a new answer.
    let mut app = start(TEXT, &folder, BEGIN + 70 * DAY, 3 * SIZE + SIZE / 2);
    assert_eq!(app.see("feed"), "4000 4*");
    let place = show(&mut app, 1);
    app.look(place, "feed", false);
    app.call("next");
    app.call("next");
    show(&mut app, 3);
    clean(&mut app);
    // The second one left. What is left has to stay, so there is no room for this.
    app.call("write");
    app.answers("note", &"n".repeat(SIZE * 2));
    assert_eq!(app.not_saved, 1);
    clean(&mut app);
    drop(app);
    assert_eq!(kept(&folder, 3), [1, 3]);
    let mut app = start(TEXT, &folder, BEGIN + 71 * DAY, 1 << 20);
    assert_eq!(
        (app.see("feed"), app.see("note")),
        ("4000 4*".into(), "0".into())
    );
}

/// What had no room changes nothing for the event after it.
#[test]
fn an_event_that_is_refused_is_in_nobodys_way() {
    let folder = Folder::new("refused");
    let mut app = start(TEXT, &folder, BEGIN, 5 * SIZE);
    fill(&mut app, 4);
    // Only the other three could leave.
    let place = app.live.scopes().nth(4).unwrap().0;
    app.look(place, "feed", true);
    for size in [SIZE * 9 / 2, SIZE * 9] {
        app.call("write");
        app.answers("note", &"n".repeat(size));
    }
    assert_eq!(app.not_saved, 2);
    app.call("write");
    app.answers("note", &"n".repeat(SIZE * 3 / 2));
    assert_eq!(app.not_saved, 2);
    // Also for the phone when it has nothing else to do, and for what isn't on a screen any more.
    app.look(place, "feed", false);
    app.live.saved().unwrap().set_most(3 * SIZE);
    clean(&mut app);
    drop(app);
    assert_eq!(kept(&folder, 4), []);
    let mut app = start(TEXT, &folder, BEGIN + 9 * DAY, 5 * SIZE);
    assert_eq!(app.see("note"), "6000");
}

/// A bit more than the limit is only for what can leave again.
#[test]
fn what_the_user_set_stays_below_the_limit() {
    let folder = Folder::new("below");
    let mut app = start(TEXT, &folder, BEGIN, 5 * SIZE);
    let place = show(&mut app, 1);
    app.look(place, "feed", false);
    app.call("write");
    app.answers("note", &"n".repeat(SIZE * 17 / 4));
    assert_eq!(app.not_saved, 0);
    app.call("pin");
    assert_eq!(app.not_saved, 1);
    clean(&mut app);
    drop(app);
    assert_eq!(kept(&folder, 1), []);
    // With room for it, it's saved.
    let mut app = start(TEXT, &folder, BEGIN + DAY, 6 * SIZE);
    assert_eq!(app.see("note"), "17000");
    let place = show(&mut app, 1);
    app.look(place, "feed", false);
    app.call("pin");
    assert_eq!(app.not_saved, 0);
    clean(&mut app);
    drop(app);
    assert_eq!(kept(&folder, 1), [1]);
}

/// The app that runs doesn't lose anything, and what comes next is saved as a whole.
#[test]
fn what_left_can_come_back() {
    let folder = Folder::new("back");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    fill(&mut app, 3);
    let room = |app: &mut App, bytes| app.live.saved().unwrap().set_most(bytes);
    room(&mut app, 100);
    clean(&mut app);
    room(&mut app, 1 << 20);
    app.call("pin");
    assert_eq!(app.see("feed"), "4000 4*");
    // The same answer again
    app.call("next");
    app.moves(70 * DAY);
    let place = app.live.scopes().nth(2).unwrap().0;
    app.look(place, "feed", true);
    app.answers("feed 2", &"x".repeat(SIZE));
    drop(app);
    assert_eq!(kept(&folder, 3), [1, 2]);
}

#[test]
fn a_phone_without_space_keeps_what_the_user_set() {
    let folder = Folder::new("space");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    fill(&mut app, 3);
    app.call("pin");
    app.live.clear_cache();
    app.call("next");
    app.call("pin");
    drop(app);
    assert_eq!(kept(&folder, 3), [1, 2]);
}

/// Once it's too old, nothing of the user is in it any more.
#[test]
fn an_empty_one_belongs_to_nobody() {
    let folder = Folder::new("empty");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    app.show("short");
    app.answers("feed 0", &"x".repeat(SIZE));
    app.call("pin_short");
    app.moves(DAY);
    assert_eq!(app.see("short"), "");
    app.answers("feed 0", &"y".repeat(SIZE));
    assert_eq!(app.see("short"), "4000 4");
    app.hide("short");
    app.live.clear_cache();
    drop(app);
    assert!(!folder.has("yyyy"));
}

/// A release makes a plain `saved` out of a source. From then on nothing can bring it back.
#[test]
fn it_stays_when_it_is_no_source_any_more() {
    let folder = Folder::new("plain");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    app.show("names");
    app.answers("names", &"x".repeat(SIZE));
    drop(app);
    let source = "saved source names: [text] = fetch_names() fresh for 60d";
    let text = TEXT.replace(source, "saved names: [text] = []");
    let text = text.replace("names.value.map", "names.map");
    let mut app = start(&text, &folder, BEGIN, 100);
    clean(&mut app);
    app.live.clear_cache();
    drop(app);
    let mut app = start(&text, &folder, BEGIN, 1 << 20);
    assert_eq!(app.see("names"), "4000");
}

/// With its time, so nothing is fetched again, and with what the user set in it.
#[test]
fn an_answer_goes_along_to_a_new_name() {
    let folder = Folder::new("renamed");
    let mut app = start(TEXT, &folder, BEGIN, 1 << 20);
    fill(&mut app, 2);
    app.see("feed");
    app.call("pin");
    drop(app);
    let new = TEXT.replace(" feed(page: int)", " posts(page: int)");
    let new = new.replace("feed(page).value", "posts(page).value");
    let line = "fetch_feed(page) fresh for 60d";
    let was = new.replace(line, &format!("{line} was feed"));
    let mut app = start(&was, &folder, BEGIN + 5 * DAY, 1 << 20);
    for shown in ["4000 4*", "4000 4"] {
        assert_eq!(app.see("feed"), shown);
        let place = app.last_place();
        app.look(place, "posts", true);
        app.look(place, "posts", false);
        app.call("next");
    }
    assert_eq!(app.count, 0);
    drop(app);
    // The one that the user changed is no answer that can leave, under both names.
    let mut app = start(&new, &folder, BEGIN + 9 * DAY, SIZE);
    clean(&mut app);
    drop(app);
    let mut app = start(&new, &folder, BEGIN + 9 * DAY, 1 << 20);
    assert_eq!(app.see("feed"), "4000 4*");
    app.call("next");
    assert_eq!(app.see("feed"), "");
    drop(app);
    assert_eq!(kept(&folder, 2), [1]);
}

#[test]
fn pressure_keeps_an_answer_available_offline() {
    for saved in [true, false] {
        let folder = Folder::new(if saved { "backed" } else { "only-copy" });
        let text = if saved {
            TEXT.into()
        } else {
            TEXT.replace("saved source feed", "source feed")
        };
        let mut app = start(&text, &folder, BEGIN, 1 << 20);
        fill(&mut app, 3);
        app.call("pin");
        app.call("next");
        app.see("feed");
        let place = app.last_place();
        app.look(place, "feed", true);
        clean(&mut app);
        let before = app.live.scopes().count();
        app.does(|live, out| assert_eq!(live.release_idle(out), saved));
        clean(&mut app);
        assert_eq!(app.live.scopes().count(), before - usize::from(saved));
        app.call("next");
        assert_eq!(app.see("feed"), "4000 4");
        app.call("first");
        assert_eq!(app.see("feed"), "4000 4*");
        assert_eq!(app.count, 3);
    }
}
