//! How sources get old: each line of `docs/spec.md#getting-old`, with a clock and a network that the test moves.

mod phone;

use drip_code::border::{APP, Value};
use phone::{App, BEGIN, Folder, module};

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;

const APP_TEXT: &str = include_str!("old.drip");

fn new() -> App {
    App::new(APP_TEXT, None, BEGIN)
}

/// `fresh for 10m`: older than that, and it's fetched again by itself. The old value stays until the new one is there.
#[test]
fn what_is_shown_is_fetched_again_when_it_gets_old() {
    let mut app = new();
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
    let mut app = new();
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
    let mut app = new();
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
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN);
    app.show("opened");
    app.answers("opened", "one");
    app.moves(1000 * HOUR);
    app.hide("opened");
    app.show("opened");
    assert_eq!((app.see("opened").as_str(), app.count), ("one", 1));
    drop(app);
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN + MINUTE);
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
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN);
    app.show("kept");
    app.answers("kept", "one");
    app.hide("kept");
    drop(app);

    // It's as old as it is, also after the app was closed.
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN + 4 * MINUTE);
    assert_eq!(app.see("kept"), "one");
    app.moves(MINUTE);
    assert_eq!(app.see("kept"), "one, old");
    app.moves(24 * HOUR - 5 * MINUTE - 1);
    assert_eq!(app.see("kept"), "one, old");
    app.moves(1);
    assert_eq!(app.see("kept"), "nothing");
    drop(app);
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN);
    assert_eq!(app.see("kept"), "nothing");
    assert_eq!(app.count, 0);
}

/// The value goes before the app shows anything, also when it wasn't open at that time. What is on the screen is fetched again.
#[test]
fn what_got_too_old_while_the_app_was_closed_goes() {
    let folder = Folder::new("closed");
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN);
    app.show("kept");
    app.answers("kept", "one");
    drop(app);
    let mut app = App::new(APP_TEXT, Some(folder.open()), BEGIN + 25 * HOUR);
    assert_eq!(app.see("kept"), "nothing");
    app.show("kept");
    app.answers("kept", "");
    assert_eq!(app.see("kept"), "nothing, No signal");
}

/// Both take a duration that is worked out from state.
#[test]
fn how_long_it_is_fresh_follows_state() {
    let mut app = new();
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

#[test]
fn how_long_it_is_kept_follows_state() {
    let mut app = new();
    app.show("passing");
    app.answers("passing", "one");
    app.hide("passing");
    app.moves(MINUTE);
    assert_eq!(app.see("passing"), "one");
    app.call("board");
    assert_eq!(app.see("passing"), "nothing");
    app.show("passing");
    app.answers("passing", "two");
    app.hide("passing");
    app.moves(10 * SECOND - 1);
    assert_eq!(app.see("passing"), "two");
    app.moves(1);
    assert_eq!(app.see("passing"), "nothing");
}

/// After a failure it waits longer each time, with jitter in half to full of each step.
#[test]
fn after_a_failure_it_waits_longer_each_time() {
    let mut app = new();
    app.show("news");
    for wait in [2, 4, 8, 16, 32, 64, 128, 256, 300, 300] {
        app.answers("news", "");
        assert_eq!(app.see("news"), "nothing, No signal");
        let half = wait * SECOND / 2;
        app.moves(half - 1);
        assert!(app.asked.is_empty(), "too early after {wait} seconds");
        app.moves(wait * SECOND - (half - 1));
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

/// Different phones spread their retries across `[base / 2, base]` instead of retrying in lockstep.
#[test]
fn failures_spread_with_different_seeds() {
    let mut delays = std::collections::BTreeSet::new();
    for seed in 1u64..=16 {
        let mut app = new();
        app.live.set_backoff_seed(seed);
        app.show("news");
        app.answers("news", "");
        let due = app.live.next_tick().expect("retry scheduled");
        let delay = due - app.now;
        assert!(
            (SECOND..=2 * SECOND).contains(&delay),
            "delay {delay} out of [1000, 2000]"
        );
        delays.insert(delay);
    }
    assert!(
        delays.len() > 8,
        "expected distinct jittered delays, got {delays:?}"
    );
}

/// It tries again when the network is back, and `refresh()` never waits.
#[test]
fn the_network_and_refresh_end_the_wait() {
    let mut app = new();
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
    let mut app = new();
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

/// The wait after a failure goes on from the time that it is now.
#[test]
fn a_clock_that_was_set_back_does_not_make_the_wait_longer() {
    let mut app = new();
    app.show("news");
    app.answers("news", "");
    app.now -= HOUR;
    app.moves(SECOND);
    assert_eq!(app.asked.len(), 0);
    app.moves(2 * SECOND);
    assert_eq!(app.asked.len(), 1);
}

/// Or it would be fetched again and again as fast as the network can.
#[test]
fn every_answer_is_kept_for_a_second() {
    let mut app = new();
    app.show("brief");
    app.answers("brief", "one");
    assert_eq!((app.see("brief").as_str(), app.count), ("one", 1));
    app.moves(SECOND);
    assert_eq!(
        (app.see("brief").as_str(), app.count),
        ("nothing, loading", 2)
    );
}

/// Each set of inputs has its own age, and a late answer never gets into another one.
#[test]
fn a_late_answer_stays_with_its_inputs() {
    let mut app = new();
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

/// Typing on leaves the search for "app". Its answer comes all the same, and changes nothing.
#[test]
fn an_answer_that_nobody_waits_for_changes_nothing() {
    let mut app = new();
    app.see("app");
    let first = app.last_place();
    app.look(first, "found", true);
    let call = app.asked[0].0;
    app.look(first, "found", false);
    app.see("apple");
    let second = app.last_place();
    app.look(second, "found", true);
    app.answers("apple", "apple pie");
    app.answers_late(call, "app pie");
    assert_eq!(app.see("apple"), "apple pie");
    assert_eq!(app.see("app"), "nothing");
}

/// The 32 that were left last stay, and what a screen shows does too.
#[test]
fn places_for_inputs_go() {
    let mut app = new();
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
    let mut app = new();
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

/// What was expired during a fetch that failed or was cancelled says nothing about the answer of the next one.
#[test]
fn expire_during_a_lost_fetch_is_over_with_it() {
    for fails in [true, false] {
        let mut app = new();
        app.show("news");
        app.answers("news", "one");
        app.call("expire_news");
        app.call("expire_news");
        if fails {
            app.answers("news", "");
        }
        app.hide("news");
        app.call("get_news");
        app.answers("news", "two");
        assert_eq!((app.see("news").as_str(), app.count), ("two", 3));
    }
}

/// Leaving cancels the fetch, unless code waits for it.
#[test]
fn leaving_cancels_the_fetch() {
    let mut app = new();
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
    let mut app = new();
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
    let mut app = new();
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
    let mut app = new();
    app.show("news");
    app.show("plain");
    app.answers("plain", "one");
    let text = APP_TEXT;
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
