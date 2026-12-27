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

const STAY: &str = r#"use net

type Ticket { key id: int, code: text, pinned: bool = false }
type Pass { key id: int, label: text, qr: private text }

state trip = 1
state who = "ann"
state city = "paris"

saved draft = ""
saved(in: .device) device_tag = "phone-1"
saved(in: .device) source tickets(n: int): [Ticket] = fetch_tickets(n) fresh for 60d
saved(in: .device) source short_pass: [Ticket] = fetch_short() fresh for 1h keep for 1d
saved(in: .device) source secret_passes: [Pass] = fetch_passes() fresh for 60d
saved(in: .cache) source news: [Ticket] = fetch_news() fresh for 60d

scope Account(key name: text) {
  saved source in .device
  saved fav = ""
  saved source trips: [Ticket] = fetch_trips(name) fresh for 60d
  saved(in: .cache) source alerts: [Ticket] = fetch_alerts(name) fresh for 60d
}

fn fetch_tickets(n: int) -> [Ticket]! {
  let body = Net.get("tickets {n}")
  if body == "" { fail("offline") }
  return [Ticket { id: 1, code: body }]
}
fn fetch_short() -> [Ticket]! {
  let body = Net.get("short")
  if body == "" { fail("offline") }
  return [Ticket { id: 1, code: body }]
}
fn fetch_passes() -> [Pass]! {
  let body = Net.get("passes")
  if body == "" { fail("offline") }
  return [Pass { id: 1, label: "Gate A", qr: body }]
}
fn fetch_news() -> [Ticket]! {
  let body = Net.get("news")
  if body == "" { fail("offline") }
  return [Ticket { id: 1, code: body }]
}
fn fetch_trips(person: text) -> [Ticket]! {
  let body = Net.get("trips {person}")
  if body == "" { fail("offline") }
  return [Ticket { id: 1, code: body }]
}
fn fetch_alerts(person: text) -> [Ticket]! {
  let body = Net.get("alerts {person}")
  if body == "" { fail("offline") }
  return [Ticket { id: 1, code: body }]
}

fn first_trip() { trip = 1 }
fn next_trip() { trip += 1 }
fn pick_ann() { who = "ann"  city = "paris" }
fn pick_bob() { who = "bob"  city = "oslo" }
fn send_pin() -> nil! {
  let r = Net.get("save_pin")
  if r == "" { fail("offline") }
}
fn pin_and_fail() {
  if let t = tickets(trip).value.get(0) { t.pinned = true }
  send_pin() else undo
}
fn set_fav() { Account.open(who).fav = "window" }
fn forget_ann() { Account.forget("ann") }
fn forget_bob() { Account.forget("bob") }
fn write_draft() { draft = Net.get("draft") }
fn set_tag() { device_tag = "phone-2" }

fn see_ticket() -> text {
  tickets(trip).value.map(it => if it.pinned { "{it.code}*" } else { it.code }).join(",")
}
fn see_short() -> text { short_pass.value.map(it => it.code).join(",") }
fn see_pass() -> text {
  if let p = secret_passes.value.get(0) {
    if p.qr == "QR-SECRET-999" { "{p.label}:ok" } else { "{p.label}:other" }
  } else {
    ""
  }
}
fn see_news() -> text { news.value.map(it => it.code).join(",") }
fn see_trip() -> text { Account.open(who).trips.value.map(it => it.code).join(",") }
fn see_alerts() -> text { Account.open(who).alerts.value.map(it => it.code).join(",") }
fn see_fav() -> text { Account.open(who).fav }
fn see_tag() -> text { device_tag }
fn see_draft() -> text { draft }
"#;

fn fetch_one(app: &mut App, trip: usize, body: &str) -> u64 {
    app.see("ticket");
    let place = app.last_place();
    app.look(place, "tickets", true);
    app.answers(&format!("tickets {trip}"), body);
    place
}

#[test]
fn source_places_survive_cache_clear_and_move_in_both_directions() {
    let folder = Folder::new("source-stay");
    let mut app = start(STAY, &folder);
    // Fetch two parameterized `.device` tickets (1 and 2), `.cache` news, and scoped `.device` trips + `.cache` alerts + plain `saved`.
    let p1 = fetch_one(&mut app, 1, "BOARD-101");
    app.look(p1, "tickets", false);
    app.call("next_trip");
    let p2 = fetch_one(&mut app, 2, "BOARD-202");
    app.look(p2, "tickets", false);
    app.show("news");
    app.answers("news", "LIVE-NEWS");
    app.hide("news");
    app.call("set_fav");
    let acct = app.last_place();
    app.see("trip");
    let ptrip = app.last_place();
    app.look(ptrip, "trips", true);
    app.answers("trips ann", "EUROSTAR-9");
    app.look(ptrip, "trips", false);
    app.see("alerts");
    app.look(acct, "alerts", true);
    app.answers("alerts ann", "GATE-CHANGE");
    app.look(acct, "alerts", false);
    drop(app);

    // Verify exact folders: `.device` in device, `.cache` in cache, plain `saved` (`fav`) in files.
    assert!(folder.has_in("device", "BOARD-101") && !folder.has_in("cache", "BOARD-101"));
    assert!(folder.has_in("device", "BOARD-202") && !folder.has_in("cache", "BOARD-202"));
    assert!(folder.has_in("device", "EUROSTAR-9") && !folder.has_in("cache", "EUROSTAR-9"));
    assert!(folder.has_in("cache", "LIVE-NEWS") && !folder.has_in("device", "LIVE-NEWS"));
    assert!(folder.has_in("cache", "GATE-CHANGE") && !folder.has_in("device", "GATE-CHANGE"));
    assert!(folder.has_in("files", "window") && !folder.has_in("device", "window"));

    // Clear cache -> `.device` answers and plain `saved` survive; `.cache` answers are gone.
    folder.clear_cache();
    let mut app = start(STAY, &folder);
    assert_eq!(app.see("ticket"), "BOARD-101");
    app.call("next_trip");
    assert_eq!(app.see("ticket"), "BOARD-202");
    assert_eq!(app.see("news"), "");
    assert_eq!(app.see("trip"), "EUROSTAR-9");
    assert_eq!(app.see("alerts"), "");
    assert_eq!(app.see("fav"), "window");
    // Refetch news so we can move BOTH directions in an update.
    app.show("news");
    app.answers("news", "LIVE-NEWS-2");
    app.hide("news");
    drop(app);

    // Update: swap `tickets` to `.cache` and `news` to `.device`, without any `was` rename!
    // Only open `tickets(1)` (leave `tickets(2)` closed to verify idle `move_closed` moves it too).
    let swapped = STAY
        .replace(
            "saved(in: .device) source tickets",
            "saved(in: .cache) source tickets",
        )
        .replace(
            "saved(in: .cache) source news",
            "saved(in: .device) source news",
        );
    let mut app = start(&swapped, &folder);
    assert_eq!(app.see("ticket"), "BOARD-101");
    assert_eq!(app.see("news"), "LIVE-NEWS-2");
    while app.live.clean(1000) {}
    drop(app);
    // Verify moved data reached the new folders, including closed `tickets(2)`.
    assert!(folder.has_in("cache", "BOARD-101"));
    assert!(folder.has_in("cache", "BOARD-202"));
    assert!(folder.has_in("device", "LIVE-NEWS-2"));

    // Swap back to STAY (`.cache` -> `.device` and `.device` -> `.cache`): nothing lost.
    let mut app = start(STAY, &folder);
    while app.live.clean(1000) {}
    assert_eq!(app.see("ticket"), "BOARD-101");
    app.call("next_trip");
    assert_eq!(app.see("ticket"), "BOARD-202");
    assert_eq!(app.see("news"), "LIVE-NEWS-2");
    drop(app);

    // Clearing cache now removes `news` (moved back to `.cache`) and keeps both `tickets` (`.device`):
    // no second copy of `news` stayed behind in `.device`.
    folder.clear_cache();
    let mut app = start(STAY, &folder);
    assert_eq!(app.see("ticket"), "BOARD-101");
    app.call("next_trip");
    assert_eq!(app.see("ticket"), "BOARD-202");
    assert_eq!(app.see("news"), "");
    drop(app);

    // Move `tickets` back to `.cache` (leaving `tickets(2)` closed), then clear cache:
    // both `tickets(1)` and closed `tickets(2)` disappear, proving no second copy stayed in `.device`.
    let mut app = start(&swapped, &folder);
    assert_eq!(app.see("ticket"), "BOARD-101");
    while app.live.clean(1000) {}
    drop(app);
    folder.clear_cache();
    let mut app = start(&swapped, &folder);
    assert_eq!(app.see("ticket"), "");
    app.call("next_trip");
    assert_eq!(app.see("ticket"), "");
}

#[test]
fn kill_in_the_middle_of_moving_a_source_leaves_newest_whole_answer_and_no_second_copy() {
    use drip_engine::saved::{Pretend, Saved, ToyVault};
    let as_cache = STAY.replace(
        "saved(in: .device) source tickets",
        "saved(in: .cache) source tickets",
    );
    let as_device = STAY.to_string();

    for (from_src, to_src, from_dir, to_dir) in [
        (&as_cache, &as_device, "cache/", "device/"),
        (&as_device, &as_cache, "device/", "cache/"),
    ] {
        // Measure how many disk steps the move + fresh answer takes.
        let count_steps = {
            let disk = Pretend::new(1);
            let mut app = App::new(
                from_src,
                Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                BEGIN,
            );
            let p = fetch_one(&mut app, 1, "WHOLE-OLD-111");
            app.look(p, "tickets", false);
            app.live.saved().unwrap().flush().unwrap();
            drop(app);

            disk.world().steps = 0;
            let mut app = App::new(
                to_src,
                Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                BEGIN + 70 * DAY,
            );
            let p = fetch_one(&mut app, 1, "WHOLE-NEW-222");
            app.look(p, "tickets", false);
            app.live.saved().unwrap().flush().unwrap();
            drop(app);
            disk.world().steps
        };
        assert!(count_steps > 0);

        for kill_at in 0..=count_steps {
            for part in [0usize, 100] {
                let disk = Pretend::new(kill_at as u64 + 7);
                let mut app = App::new(
                    from_src,
                    Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                    BEGIN,
                );
                let p = fetch_one(&mut app, 1, "WHOLE-OLD-111");
                app.look(p, "tickets", false);
                app.live.saved().unwrap().flush().unwrap();
                drop(app);

                // Kill mid-move at `kill_at`.
                {
                    let mut w = disk.world();
                    w.left = kill_at;
                    w.part = part;
                }
                let mut app = App::new(
                    to_src,
                    Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                    BEGIN + 70 * DAY,
                );
                let p = fetch_one(&mut app, 1, "WHOLE-NEW-222");
                app.look(p, "tickets", false);
                let _ = app.live.saved().unwrap().flush();
                drop(app);

                // Restart and recover: newest whole answer wins, and after settle no second copy stays behind.
                disk.world().restart();
                let mut app = App::new(
                    to_src,
                    Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                    BEGIN + 71 * DAY,
                );
                let got = app.see("ticket");
                assert!(
                    got == "WHOLE-OLD-111" || got == "WHOLE-NEW-222",
                    "kill_at={kill_at} part={part} got={got:?}"
                );
                while app.live.clean(1000) {}
                app.live.saved().unwrap().flush().unwrap();
                drop(app);

                // After recovery, the answer lives in `to_dir`, and clearing `.cache` proves
                // no live second copy stays behind in the old place.
                {
                    let mut w = disk.world();
                    let names = w.file_names();
                    let in_to = names
                        .iter()
                        .filter(|n| n.starts_with(to_dir))
                        .any(|n| w.bytes(n).windows(got.len()).any(|s| s == got.as_bytes()));
                    assert!(
                        in_to,
                        "kill_at={kill_at} part={part} {from_dir}->{to_dir} got={got} files={names:?}"
                    );
                }
                disk.world().clear_cache();
                let mut app = App::new(
                    to_src,
                    Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
                    BEGIN + 72 * DAY,
                );
                let after_clear = app.see("ticket");
                let expected = if to_dir == "device/" {
                    got.as_str()
                } else {
                    ""
                };
                assert_eq!(
                    after_clear, expected,
                    "kill_at={kill_at} part={part} {from_dir}->{to_dir} got={got}"
                );
            }
        }
    }
}

#[test]
fn forget_and_keep_for_remove_device_answers_including_closed_accounts() {
    let folder = Folder::new("device-remove");
    let mut app = start(STAY, &folder);
    // Open two accounts; `ann` gets closed when `bob` opens.
    app.call("pick_ann");
    app.see("trip");
    let p_ann = app.last_place();
    app.look(p_ann, "trips", true);
    app.answers("trips ann", "ANN-PARIS-7");
    app.look(p_ann, "trips", false);

    app.call("pick_bob");
    app.see("trip");
    let p_bob = app.last_place();
    app.look(p_bob, "trips", true);
    app.answers("trips bob", "BOB-OSLO-9");
    app.look(p_bob, "trips", false);

    // Fetch `short_pass` (keep for 1d) and also pin a `.device` ticket then undo it.
    app.show("short_pass");
    app.answers("short", "SHORT-PASS-1");
    app.hide("short_pass");
    let pt = fetch_one(&mut app, 1, "UNDO-TEST");
    app.look(pt, "tickets", false);
    app.call("pin_and_fail");
    app.answers("save_pin", "");
    drop(app);
    // After `else undo`, `tickets(1)` returned to `.device`, not `.cache` or `.files`.
    assert!(folder.has_in("device", "UNDO-TEST") && !folder.has_in("cache", "UNDO-TEST"));
    assert!(folder.has_in("device", "ANN-PARIS-7") && folder.has_in("device", "BOB-OSLO-9"));
    assert!(folder.has_in("device", "SHORT-PASS-1"));

    // Forget closed account `ann` and open account `bob`; advance past `keep for 1d`.
    let mut app = start(STAY, &folder);
    app.call("forget_ann");
    app.call("forget_bob");
    app.moves(2 * DAY);
    assert_eq!(app.see("short"), "");
    drop(app);

    assert!(!folder.has("ANN-PARIS-7"));
    assert!(!folder.has("BOB-OSLO-9"));
    let reopened = folder.open();
    assert!(
        !reopened.under(b"").any(|(_, v)| {
            v.windows(b"SHORT-PASS-1".len())
                .any(|w| w == b"SHORT-PASS-1")
        }),
        "keep for 1d must remove SHORT-PASS-1 from saved"
    );
    drop(reopened);
    let mut app = start(STAY, &folder);
    assert_eq!(app.see("short"), "");
    assert_eq!(app.see("ticket"), "UNDO-TEST");
    assert!(folder.has_in("device", "UNDO-TEST"));
}

#[test]
fn private_device_answers_are_sealed() {
    use drip_engine::saved::{Pretend, Saved, ToyVault};
    let disk = Pretend::new(42);
    let mut app = App::new(
        STAY,
        Some(Saved::in_memory(&disk, ToyVault::new(1)).unwrap()),
        BEGIN,
    );
    app.show("secret_passes");
    app.answers("passes", "QR-SECRET-999");
    app.hide("secret_passes");
    app.live.saved().unwrap().flush().unwrap();
    drop(app);

    // Plaintext must not appear anywhere on disk.
    let needle = b"QR-SECRET-999";
    for bytes in disk.world().all_bytes() {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle),
            "private device answer stored in plaintext"
        );
    }

    // Clear cache -> private `.device` answer still opens with the same key.
    disk.world().clear_cache();
    let mut app = App::new(
        STAY,
        Some(Saved::in_memory(&disk, ToyVault::new(1)).unwrap()),
        BEGIN + DAY,
    );
    assert_eq!(app.see("pass"), "Gate A:ok");
    drop(app);

    // Lost vault key -> starts fresh cleanly, never leaks or crashes.
    let mut app = App::new(
        STAY,
        Some(Saved::in_memory(&disk, ToyVault::new(2)).unwrap()),
        BEGIN + DAY,
    );
    assert_eq!(app.see("pass"), "");
}

#[test]
fn full_disk_shows_new_device_answer_keeps_old_whole_and_reports_trouble_without_value() {
    use drip_engine::saved::{Error, Pretend, Saved, ToyVault};
    use std::io::ErrorKind;

    for extra_space in [0usize, 10, 40, 100] {
        let disk = Pretend::new(99);
        let mut app = App::new(
            STAY,
            Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
            BEGIN,
        );
        let p = fetch_one(&mut app, 1, "PASS-ALPHA-1111");
        app.look(p, "tickets", false);
        app.live.saved().unwrap().flush().unwrap();
        let used = disk.world().used();

        // Phone disk is now full.
        disk.world().space = used + extra_space;
        app.moves(70 * DAY);
        let p = fetch_one(&mut app, 1, "PASS-BETA-2222-SENSITIVE");
        app.look(p, "tickets", false);

        // New answer is shown in memory immediately.
        assert_eq!(app.see("ticket"), "PASS-BETA-2222-SENSITIVE");
        // Disk write fails cleanly, reported in trouble() with NO user value.
        let flushed = app.live.saved().unwrap().flush();
        assert_eq!(flushed, Err(Error::Disk(ErrorKind::StorageFull)));
        let trouble = app.live.saved().unwrap().trouble().expect("trouble set");
        assert_eq!(trouble, Error::Disk(ErrorKind::StorageFull));
        let msg = trouble.to_string();
        assert!(
            !msg.contains("PASS-BETA") && !msg.contains("PASS-ALPHA"),
            "{msg}"
        );
        drop(app);

        // No half file left in `device/`: reopening gives the last whole answer cleanly.
        disk.world().restart();
        let device_files: Vec<_> = disk
            .world()
            .file_names()
            .into_iter()
            .filter(|n| n.starts_with("device/"))
            .collect();
        assert_eq!(
            device_files.len(),
            1,
            "extra_space={extra_space} {device_files:?}"
        );
        let mut app = App::new(
            STAY,
            Some(Saved::in_memory(&disk, ToyVault::default()).unwrap()),
            BEGIN + 71 * DAY,
        );
        assert_eq!(app.see("ticket"), "PASS-ALPHA-1111");
    }
}

#[test]
fn unused_device_answers_do_not_pile_up_orphans_and_oldest_go_first_never_shown() {
    let folder = Folder::new("device-room");
    let mut app = start(STAY, &folder);
    app.call("set_tag");
    // Fetch 5 parameterized `.device` answers a day apart, plus a `.cache` news answer.
    let mut places = vec![];
    for trip in 1..=5usize {
        let body = format!("T{trip}-{}", "x".repeat(SIZE));
        let p = fetch_one(&mut app, trip, &body);
        app.look(p, "tickets", false);
        places.push(p);
        app.moves(DAY);
        app.call("next_trip");
    }
    app.show("news");
    app.answers("news", &format!("N-{}", "y".repeat(SIZE)));
    app.hide("news");
    // View trip 1 again so trip 2 is now the oldest unused `.device` answer.
    app.look(places[0], "tickets", true);
    app.look(places[0], "tickets", false);
    // Keep trip 2 SHOWN on screen -> it MUST NOT be evicted even though it's the oldest!
    app.look(places[1], "tickets", true);

    // Trim down to ~4 answers (`warn = 5.5 * SIZE * 7 / 8 = 19,250`, fitting 4 answers):
    // `.cache` (`news`) goes FIRST, then oldest unused `.device` (`trip 3`),
    // while `trip 2` (shown), `trip 1` (used recently), `trip 4`/`5` (newer), and `device_tag` (plain) stay!
    app.live.saved().unwrap().set_most(5 * SIZE + SIZE / 2);
    while app.live.clean(1000) {}
    drop(app);

    let mut app = start(STAY, &folder);
    assert_eq!(app.see("news"), "", "cache goes first");
    assert_eq!(
        app.see("tag"),
        "phone-2",
        "plain saved(in: .device) never leaves"
    );
    let mut kept = vec![];
    for trip in 1..=5usize {
        if app.see("ticket").starts_with(&format!("T{trip}-")) {
            kept.push(trip);
        }
        app.call("next_trip");
    }
    assert_eq!(kept, [1, 2, 4, 5], "trip 3 was oldest unused and left");
    drop(app);

    // Synchronous eviction (`fit`): without calling `clean()`, a write that exceeds `saved`
    // evicts the oldest unused `.device` answer so the new plain `saved` still succeeds.
    let mut app = start(STAY, &folder);
    app.live.saved().unwrap().set_most(4 * SIZE + SIZE / 2);
    app.call("write_draft");
    app.answers("draft", &"d".repeat(SIZE * 3 / 2));
    assert_eq!(app.not_saved, 0);
    drop(app);
    let mut app = start(STAY, &folder);
    assert_eq!(app.see("draft").len(), SIZE * 3 / 2);
    assert_eq!(app.see("tag"), "phone-2");
    drop(app);

    // Orphan cleanup: an update removes `tickets` completely, keeping `device_tag`.
    let stripped = r#"use net
saved draft = ""
saved(in: .device) device_tag = "phone-1"
fn see_tag() -> text { device_tag }
fn see_draft() -> text { draft }
"#;
    // While held (unconfirmed release), orphans are NOT removed yet.
    let mut held_saved = folder.open();
    held_saved.hold();
    let mut app = App::new(stripped, Some(held_saved), BEGIN + 10 * DAY);
    while app.live.clean(1000) {}
    drop(app);
    assert!(
        folder.has_in("device", "T1-"),
        "held release deletes nothing"
    );

    // Once settled (not held), `clean()` removes orphan `.device` answers while keeping plain `device_tag`.
    let mut app = start(stripped, &folder);
    while app.live.clean(1000) {}
    assert_eq!(app.see("tag"), "phone-2");
    drop(app);
    let reopened = folder.open();
    assert!(
        !reopened
            .under(b"")
            .any(|(k, _)| k.windows(b"tickets".len()).any(|w| w == b"tickets")),
        "orphan `.device` ticket keys must be gone after clean()"
    );
    drop(reopened);
    // Even if `tickets` returns later, all orphan answers are gone while `device_tag` stayed.
    let mut app = start(STAY, &folder);
    for _ in 1..=5 {
        assert_eq!(app.see("ticket"), "");
        app.call("next_trip");
    }
    assert_eq!(app.see("tag"), "phone-2");
}

#[test]
fn app_without_device_sources_pays_nothing_extra() {
    let plain = r#"use net
saved source stops: [text] = fetch_stops() fresh for 60d
fn fetch_stops() -> [text]! { [Net.get("stops")] }
fn see_stops() -> text { stops.value.join(",") }
"#;
    let folder = Folder::new("plain-cost");
    let mut app = start(plain, &folder);
    app.show("stops");
    app.answers("stops", "Central");
    app.hide("stops");
    // No device entries, no extra idle work.
    assert!(!app.live.clean(1000));
    drop(app);
    assert!(folder.has_in("cache", "Central"));
    assert!(!folder.has_in("device", "Central"));
    assert!(
        folder.files_in("device").is_empty(),
        "device folder should stay empty"
    );
}
