//! Sources whose answer comes more than once. The test is the server: it takes connections, sends, breaks them and sends late.

mod phone;

use phone::{App, BEGIN, Folder, module};

const SECOND: i64 = 1_000;
const HOUR: i64 = 3_600 * SECOND;
const TEXT: &str = include_str!("connected.drip");

fn new() -> App {
    App::new(TEXT, None, BEGIN)
}

/// The posts are shown and connected, with two of them.
fn connected(app: &mut App) -> u64 {
    app.show("posts");
    begins(app)
}

fn begins(app: &mut App) -> u64 {
    let wire = app.connects("posts");
    app.answers("all", "a 1,b 2");
    wire
}

#[test]
fn an_answer_comes_more_than_once() {
    let mut app = new();
    app.show("posts");
    assert_eq!(app.see("posts"), ", loading");
    let wire = app.connects("posts");
    assert_eq!(app.see("posts"), ", loading");
    app.answers("all", "a 1,b 2");
    assert_eq!(app.see("posts"), "a1 b2");
    app.sends(wire, &["a 5"]);
    assert_eq!(app.see("posts"), "a5 b2");
    // Each of them counts, however fast they come.
    app.sends(wire, &["b 3", "c 1", "b 4"]);
    assert_eq!(app.see("posts"), "a5 b4 c1");
    assert_eq!(app.see("heard"), "4 4");
    // It's right for as long as it's connected, also without a message.
    app.moves(1_000 * HOUR);
    assert_eq!((app.see("posts").as_str(), app.count), ("a5 b4 c1", 2));
}

/// It ends with the last screen, and begins with everything when one is there again.
#[test]
fn it_ends_with_the_last_screen() {
    let mut app = new();
    let wire = connected(&mut app);
    let late = app.next_of(wire).unwrap();
    app.hide("posts");
    // The wait for a message, and the connection itself.
    assert_eq!(app.cancelled, 2);
    assert_eq!(app.see("posts"), "a1 b2, old");
    app.sends_late(late, &["a 9"]);
    assert_eq!(app.see("posts"), "a1 b2, old");
    app.moves(HOUR);
    assert_eq!(app.count, 2);
    app.show("posts");
    assert_eq!(app.see("posts"), "a1 b2, old, loading");
    let new = app.connects("posts");
    app.sends_late(late, &["a 9"]);
    app.answers("all", "a 7");
    assert_eq!(app.see("posts"), "a7");
    app.sends_late(late, &["a 9"]);
    app.sends(new, &["a 8"]);
    assert_eq!(app.see("posts"), "a8");
}

#[test]
fn a_broken_one_begins_again_with_everything() {
    let mut app = new();
    let wire = connected(&mut app);
    app.moves(HOUR);
    app.sends(wire, &[]);
    assert_eq!(app.see("posts"), "a1 b2, old, It took too long");
    app.moves(SECOND - 1);
    assert_eq!(app.count, 2);
    app.moves(SECOND + 1);
    assert_eq!(app.see("posts"), "a1 b2, old, loading, It took too long");
    app.connects("posts");
    app.answers("all", "b 3");
    assert_eq!(app.see("posts"), "b3");
}

/// One that breaks as soon as it's there waits longer each time, with jitter in half to full of each step. One that lasted begins from 1-2 seconds.
#[test]
fn it_waits_longer_when_it_never_lasts() {
    let mut app = new();
    app.show("posts");
    for wait in [2, 4, 8, 16] {
        let wire = begins(&mut app);
        let count = app.count;
        app.sends(wire, &[]);
        let half = wait * SECOND / 2;
        app.moves(half - 1);
        assert_eq!(app.count, count, "too early after {wait} seconds");
        app.moves(wait * SECOND - (half - 1));
        assert_eq!(app.count, count + 1, "too late after {wait} seconds");
    }
    let wire = begins(&mut app);
    app.moves(HOUR);
    app.sends(wire, &[]);
    let count = app.count;
    app.moves(2 * SECOND);
    assert_eq!(app.count, count + 1);
}

#[test]
fn reconnects_spread_across_seeds() {
    let mut delays = std::collections::BTreeSet::new();
    for seed in 1u64..=16 {
        let mut app = new();
        app.live.set_backoff_seed(seed);
        let wire = connected(&mut app);
        app.sends(wire, &[]);
        let due = app.live.next_tick().expect("reconnect scheduled");
        let delay = due - app.now;
        assert!(
            (SECOND..=2 * SECOND).contains(&delay),
            "delay {delay} out of [1000, 2000]"
        );
        delays.insert(delay);
    }
    assert!(
        delays.len() > 8,
        "expected distinct reconnect delays, got {delays:?}"
    );
}

#[test]
fn another_network_begins_it_again() {
    let mut app = new();
    let wire = connected(&mut app);
    app.online();
    assert!(app.next_of(wire).is_none());
    assert_eq!(app.see("posts"), "a1 b2, old, loading");
    begins(&mut app);
    assert_eq!(app.see("posts"), "a1 b2");
}

#[test]
fn it_ends_when_the_app_goes_to_the_back() {
    let mut app = new();
    let wire = connected(&mut app);
    app.does(|live, out| live.away(out, true));
    assert!(app.next_of(wire).is_none());
    app.online();
    app.moves(HOUR);
    assert_eq!((app.see("posts").as_str(), app.count), ("a1 b2, old", 2));
    app.does(|live, out| live.away(out, false));
    assert_eq!(app.see("posts"), "a1 b2, old, loading");
    // Also one that isn't there yet when the user leaves.
    let wire = app.connects("posts");
    app.does(|live, out| live.away(out, true));
    app.answers("all", "a 4");
    assert!(app.next_of(wire).is_none());
    assert_eq!(app.see("posts"), "a4, old");
    app.does(|live, out| live.away(out, false));
    assert_eq!(app.see("posts"), "a4, old, loading");
}

#[test]
fn refresh_and_expire_begin_it_again() {
    for what in ["again", "expire"] {
        let mut app = new();
        // Before the first answer there is nothing to begin again.
        app.show("posts");
        app.call(what);
        assert_eq!(app.count, 1, "{what}");
        let wire = app.connects("posts");
        app.answers("all", "a 1");
        if what == "expire" {
            // That answer may be from before.
            assert!(app.next_of(wire).is_none());
            app.connects("posts");
            app.answers("all", "a 1");
        }
        // One that expires as soon as it's there would never stop beginning again, so it has to last a little.
        app.moves(10 * SECOND);
        let count = app.count;
        app.call(what);
        assert_eq!(app.see("posts"), "a1, old, loading", "{what}");
        assert_eq!(app.count, count + 1, "{what}");
        app.connects("posts");
        app.answers("all", "a 2");
        assert_eq!(app.see("posts"), "a2", "{what}");
    }
}

/// `loading` also goes back to false when a `refresh()` is undone. That isn't an answer.
#[test]
fn a_refresh_that_is_undone_gives_nothing() {
    let mut app = new();
    app.call("again_or_undo");
    let wire = app.connects("posts");
    app.answers("again", "");
    assert_eq!(app.see("posts"), ", loading");
    app.answers("all", "a 1,b 2");
    // No screen shows it, so it ends after its answer.
    assert_eq!(app.see("posts"), "a1 b2, old");
    assert!(app.next_of(wire).is_none());
}

/// What the user does stays apart from what the server sends.
#[test]
fn the_user_changes_it_meanwhile() {
    let mut app = new();
    let wire = connected(&mut app);
    app.call("pin");
    app.call("like_or_undo");
    assert_eq!(app.see("posts"), "a101! b2");
    // It says something about another post, so the like stays on the screen.
    app.sends(wire, &["b 3"]);
    assert_eq!(app.see("posts"), "a101! b3");
    app.answers("like", "");
    assert_eq!(app.see("posts"), "a1! b3");
    app.call("like_or_undo");
    app.sends(wire, &["a 2"]);
    app.answers("like", "");
    assert_eq!(app.see("posts"), "a2! b3");
}

#[test]
fn each_input_has_a_connection_of_its_own() {
    let mut app = new();
    assert_eq!(app.see("room"), "nothing");
    let place = app.last_place();
    app.look(place, "room", true);
    let wire = app.connects("a");
    app.sends(wire, &["hello", "there"]);
    assert_eq!(app.see("room"), "hello there");
    // However long that takes.
    app.moves(2 * HOUR);
    assert_eq!(app.see("room"), "hello there");
    app.look(place, "room", false);
    assert_eq!(app.see("room"), "hello there, old");
    // `keep for` counts from the end of the connection.
    app.moves(HOUR - 1);
    assert_eq!(app.see("room"), "hello there, old");
    app.moves(1);
    assert_eq!(app.see("room"), "nothing");
}

/// What was given before a bug stays. What came with it is taken back, and the next connection brings it.
#[test]
fn a_bug_ends_the_connection() {
    let mut app = new();
    let wire = connected(&mut app);
    app.sends(wire, &["a 5"]);
    app.sends(wire, &["a 6", "bug"]);
    assert_eq!(app.see("posts"), "a5 b2, old");
    assert_eq!(app.see("heard"), "1 1");
    app.moves(2 * SECOND);
    begins(&mut app);
    assert_eq!(app.see("posts"), "a1 b2");
}

/// The answer is there before the app connects, and it's old then.
#[test]
fn a_saved_one_connects_after_a_start() {
    let folder = Folder::new("connected");
    let mut app = App::new(TEXT, Some(folder.open()), BEGIN);
    let wire = connected(&mut app);
    app.call("pin");
    app.sends(wire, &["a 5"]);
    drop(app);
    let mut app = App::new(TEXT, Some(folder.open()), BEGIN + SECOND);
    assert_eq!(app.see("posts"), "a5! b2, old");
    connected(&mut app);
    assert_eq!(app.see("posts"), "a1! b2");
}

#[test]
fn a_new_version_connects_anew() {
    let mut app = new();
    let wire = connected(&mut app);
    let (new, _) = module(&TEXT.replace("likes: 0 }", "likes: 7 }"));
    app.does(|live, out| live.load(out, new, true));
    assert!(app.next_of(wire).is_none());
    assert_eq!(app.see("posts"), "a1 b2, old, loading");
    begins(&mut app);
    assert_eq!(app.see("posts"), "a1 b2");
}

/// It isn't connected any more as soon as the block is over.
#[test]
fn one_that_ends_at_once_waits_too() {
    let mut app = new();
    app.show("brief");
    assert_eq!(app.see("brief"), "only once, old");
    app.hide("brief");
    app.moves(HOUR);
    assert_eq!(app.see("brief"), "nothing");
}

/// An hour of messages needs no more memory than a minute of them.
#[test]
fn many_messages_leave_nothing_behind() {
    let mut app = new();
    let wire = connected(&mut app);
    let mut most = 0;
    for n in 0..5_000 {
        app.sends(wire, &[&format!("a {n}")]);
        if n == 100 {
            most = app.live.notes_held();
        }
    }
    assert_eq!(app.see("posts"), "a4999 b2");
    assert!(app.live.notes_held() <= most, "{}", app.live.notes_held());
}

#[test]
fn two_with_the_same_key_are_an_error() {
    let mut app = new();
    app.show("posts");
    let wire = app.connects("posts");
    app.answers("all", "a 1,a 2");
    let why = "In the answer, `Post` number 2 has the same key as one before it";
    assert_eq!(app.see("posts"), format!(", loading, {why}"));
    // The connection goes on.
    app.sends(wire, &["a 3"]);
    assert_eq!(app.see("posts"), "a3");
}
