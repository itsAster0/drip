//! A `saved source` from the source to the files and back: after a restart, and in the next release.

mod phone;

use drip_code::border::APP;
use phone::{App, BEGIN, Folder};

const TEXT: &str = include_str!("kept.drip");
const MINUTE: i64 = 60_000;

const BUSES: &str = "bus 1 (first, last 4 rain) bus 2 ()";

fn start(text: &str, folder: &Folder, now: i64) -> App {
    App::new(text, Some(folder.open()), now)
}

/// Shows it, answers and hides it again.
fn fetch(app: &mut App, scope: u64, name: &str, path: &str, body: &str) {
    app.look(scope, name, true);
    app.answers(path, body);
    app.look(scope, name, false);
}

/// It's there before anything was fetched, it isn't loading, and it isn't fetched again before it's old.
#[test]
fn it_is_there_after_a_restart() {
    let folder = Folder::new("restart");
    let mut app = start(TEXT, &folder, BEGIN);
    assert_eq!(app.see("buses"), "");
    assert_eq!(app.see("best"), "nothing");
    fetch(&mut app, APP, "buses", "buses", "bus");
    fetch(&mut app, APP, "best", "best", "the best");
    fetch(&mut app, APP, "plain", "plain", "plain");
    assert_eq!(app.see("monday"), "");
    let monday = app.last_place();
    fetch(&mut app, monday, "times", "times 7 mon", "at 8");
    assert_eq!(app.see("trips"), "");
    let ann = app.last_place();
    fetch(&mut app, ann, "trips", "trips ann", "home");
    let all = [
        ("buses", BUSES),
        ("best", "the best"),
        ("monday", "at 8 late"),
        ("sunday", ""),
        ("trips", "home"),
        ("plain", "plain"),
    ];
    for (name, value) in all {
        assert_eq!(app.see(name), value);
    }
    drop(app);

    let mut app = start(TEXT, &folder, BEGIN + 4 * MINUTE);
    for (name, value) in all {
        let value = if name == "plain" { "nothing" } else { value };
        assert_eq!(app.see(name), value);
    }
    // Also when a screen shows them.
    app.show("buses");
    app.show("best");
    assert_eq!((app.see("buses").as_str(), app.count), (BUSES, 0));
    app.moves(MINUTE);
    assert_eq!(app.see("buses"), format!("{BUSES}, old, loading"));
    assert_eq!(app.see("best"), "the best, old, loading");
    // The old one stays when the fetch fails, and in the files too.
    app.answers("buses", "");
    drop(app);
    let mut app = start(TEXT, &folder, BEGIN + 6 * MINUTE);
    assert_eq!((app.see("buses"), app.count), (format!("{BUSES}, old"), 0));
}

/// No fetch gives `starred`, so it belongs to the app, and is saved like the rest.
#[test]
fn what_the_app_set_in_it_stays() {
    let folder = Folder::new("starred");
    let mut app = start(TEXT, &folder, BEGIN);
    fetch(&mut app, APP, "buses", "buses", "bus");
    app.call("star");
    drop(app);
    let mut app = start(TEXT, &folder, BEGIN + 5 * MINUTE);
    let starred = "bus 1 (first, last 4 rain) bus 2* ()";
    assert_eq!(app.see("buses"), format!("{starred}, old"));
    fetch(&mut app, APP, "buses", "buses", "new");
    drop(app);
    let mut app = start(TEXT, &folder, BEGIN + 6 * MINUTE);
    assert_eq!(app.see("buses"), "new 1 (first, last 4 rain) new 2* ()");
}

#[test]
fn a_new_field_gets_its_default() {
    let folder = Folder::new("field");
    let mut app = start(TEXT, &folder, BEGIN);
    fetch(&mut app, APP, "buses", "buses", "bus");
    drop(app);
    let text = TEXT.replace("day: date? = nil", "seats: int = 40");
    let text = text.replace("({bus.stops", "{bus.seats} ({bus.stops");
    assert_ne!(text, TEXT);
    let mut app = start(&text, &folder, BEGIN + MINUTE);
    app.show("buses");
    let shown = app.see("buses");
    assert_eq!(shown, "bus 1 40 (first, last 4 rain) bus 2 40 ()");
    assert_eq!(app.count, 0);
}

/// A value of another type counts as never fetched, and its time doesn't make it look fresh. Another time is kept.
#[test]
fn another_type_is_fetched_again() {
    let folder = Folder::new("type");
    let mut app = start(TEXT, &folder, BEGIN);
    fetch(&mut app, APP, "buses", "buses", "bus");
    fetch(&mut app, APP, "best", "best", "the best");
    fetch(&mut app, APP, "ticket", "ticket", "abc-secret");
    drop(app);
    let text = TEXT.replace(
        "Until(minutes: int, why: text)",
        "Until(minutes: int, because: int)",
    );
    let text = text.replace(".Until(4, \"rain\")", ".Until(4, 5)");
    assert_ne!(text, TEXT);
    let mut app = start(&text, &folder, BEGIN + MINUTE);
    assert_eq!(app.see("buses"), "");
    assert_eq!(app.see("best"), "nothing");
    assert_eq!(app.see("ticket"), "right");
    app.show("ticket");
    assert_eq!(app.count, 0);
    app.show("buses");
    assert_eq!(app.see("buses"), ", loading");
    app.answers("buses", "bus");
    drop(app);
    let mut app = start(&text, &folder, BEGIN + 2 * MINUTE);
    assert_eq!(app.see("buses"), "bus 1 (first, last 4 5) bus 2 ()");
}

/// The time when it came stays, so a fetch comes when it would have come for the old one.
#[test]
fn it_gets_another_type_under_a_new_name() {
    let folder = Folder::new("turned");
    let mut app = start(TEXT, &folder, BEGIN);
    fetch(&mut app, APP, "buses", "buses", "bus");
    fetch(&mut app, APP, "best", "best", "the best");
    drop(app);
    let text = TEXT
        .replace(
            "saved source best: Bus = fetch_best() fresh for 5m",
            "saved source top: Top = fetch_top() fresh for 5m was best: Bus => Top { bus: best, place: 1 }\n\
             type Top { bus: Bus, place: int }\n\
             fn fetch_top() -> Top! { let bus = fetch_best() else fail  return Top { bus: bus, place: 2 } }",
        )
        .replace("best.value { it.name }", "top.value { \"{it.bus.name} {it.place}\" }")
        .replace("best.is_old, best.loading", "top.is_old, top.loading");
    let mut app = start(&text, &folder, BEGIN + 4 * MINUTE);
    assert_eq!(app.see("best"), "the best 1");
    app.show("top");
    assert_eq!(app.count, 0);
    app.moves(MINUTE);
    assert_eq!(app.see("best"), "the best 1, old, loading");
    app.answers("best", "new");
    assert_eq!(app.see("best"), "new 2");
    drop(app);
    // The older release has its own.
    let mut app = start(TEXT, &folder, BEGIN + 6 * MINUTE);
    assert_eq!(app.see("best"), "the best, old");
    drop(app);
    // A list has no `?` in its state, and one that nobody fetched has nothing to make it from.
    let text = text.replace(
        "buses: [Bus] = fetch_buses() fresh for 5m",
        "fleet: [int] = fetch_ids() fresh for 5m was buses: [Bus] => buses.map(it => it.id)",
    );
    let text = text.replace(
        "buses.value.map(it => see_bus(it)).join(\" \"), buses.is_old, buses.loading",
        "\"{fleet.value.len}\", fleet.is_old, fleet.loading",
    );
    let text = text.replace(
        "fn star() { buses.value[1].starred = true }\n",
        "fn fetch_ids() -> [int]! { [] }\n",
    );
    let mut app = start(&text, &folder, BEGIN + 6 * MINUTE);
    assert_eq!(app.see("buses"), "2, old");
}

#[test]
fn what_is_private_is_sealed() {
    let folder = Folder::new("sealed");
    let mut app = start(TEXT, &folder, BEGIN);
    fetch(&mut app, APP, "ticket", "ticket", "abc-secret");
    fetch(&mut app, APP, "best", "best", "in-sight");
    drop(app);
    assert!(folder.has("in-sight") && !folder.has("abc-secret"));
    let mut app = start(TEXT, &folder, BEGIN + MINUTE);
    assert_eq!(app.see("ticket"), "right");
}

#[test]
fn it_is_forgotten_with_its_scope() {
    let folder = Folder::new("forgotten");
    let mut app = start(TEXT, &folder, BEGIN);
    app.see("trips");
    let ann = app.last_place();
    fetch(&mut app, ann, "trips", "trips ann", "to-the-sea");
    drop(app);
    assert!(folder.has("to-the-sea"));
    let mut app = start(TEXT, &folder, BEGIN + MINUTE);
    assert_eq!(app.see("trips"), "to-the-sea");
    app.call("forget");
    assert_eq!(app.see("trips"), "");
    drop(app);
    assert!(!folder.has("to-the-sea"));
}
