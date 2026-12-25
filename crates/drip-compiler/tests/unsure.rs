//! The app ends while the server hasn't answered yet, so nobody knows what the server has. The next start asks it.

mod phone;

use drip_code::border::APP;
use phone::{App, BEGIN, Folder};

const TEXT: &str = include_str!("unsure.drip");

fn start(folder: &Folder) -> App {
    App::new(TEXT, Some(folder.open()), BEGIN)
}

/// The app has the posts, with four likes, and shows none.
fn begin(folder: &Folder) -> App {
    let mut app = start(folder);
    app.show("posts");
    app.answers("posts all", "1234");
    app.hide("posts");
    assert_eq!(app.see("posts"), "4 0");
    app
}

fn stopped_after_the_like(name: &str) -> (Folder, App) {
    let folder = Folder::new(name);
    let mut app = begin(&folder);
    app.call("pin");
    app.answers("pin", "ok");
    app.call("like");
    assert_eq!(app.see("posts"), "5* 0!");
    drop(app);
    assert!(folder.has("main.posts unsure"));
    // What was on the screen is there, and nothing is fetched before somebody looks.
    let mut app = start(&folder);
    assert_eq!((app.see("posts").as_str(), app.count), ("5* 0!, old", 0));
    app.show("posts");
    assert_eq!((app.see("posts").as_str(), app.count), ("5* 0!, old", 1));
    (folder, app)
}

#[test]
fn the_server_had_it() {
    let (folder, mut app) = stopped_after_the_like("had");
    app.answers("posts all", "1234*");
    assert_eq!(app.see("posts"), "5* 0!");
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("posts"), "5* 0!");
}

#[test]
fn the_server_had_not() {
    let (folder, mut app) = stopped_after_the_like("not");
    app.answers("posts all", "1234");
    // The pin belongs to the app, so it stays.
    assert_eq!(app.see("posts"), "4 0!");
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("posts"), "4 0!");
}

/// It's still old at the start after that one, when nobody could ask the server.
#[test]
fn it_stays_old_until_the_server_answers() {
    let (folder, mut app) = stopped_after_the_like("signal");
    app.answers("posts all", "");
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("posts"), "5* 0!, old");
}

#[test]
fn an_event_that_is_over_leaves_nothing() {
    for (answer, shown) in [("ok", "5* 0"), ("", "4 0")] {
        let folder = Folder::new(&format!("over{}", answer.len()));
        let mut app = begin(&folder);
        app.call("like");
        app.live.saved().unwrap().flush().unwrap();
        assert!(folder.has("unsure"));
        app.answers("like", answer);
        drop(app);
        let mut app = start(&folder);
        assert_eq!(app.see("posts"), shown);
    }
}

#[test]
fn one_of_two_events_is_enough() {
    let folder = Folder::new("two");
    let mut app = begin(&folder);
    app.call("like");
    app.call("pin");
    app.answers("like", "ok");
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("posts"), "5* 0!, old");
}

/// A plain `saved` has no server to ask.
#[test]
fn a_plain_saved_is_never_unsure() {
    let folder = Folder::new("draft");
    let mut app = begin(&folder);
    app.call("write");
    drop(app);
    assert!(folder.has("some words") && !folder.has("unsure"));
    let mut app = start(&folder);
    assert_eq!(app.see("posts"), "4 0");
}

/// It waits in the files until its scope opens, and goes when that is forgotten.
#[test]
fn in_a_scope() {
    let folder = Folder::new("scope");
    let mut app = start(&folder);
    app.see("own");
    let ann = app.last_place();
    app.look(ann, "own", true);
    app.answers("posts ann", "12");
    app.call("like_own");
    drop(app);
    let mut app = start(&folder);
    app.look(APP, "posts", true);
    drop(app);
    assert!(folder.has("main.own unsure"));
    let mut app = start(&folder);
    assert_eq!(app.see("own"), "2* 0, old");
    app.call("like_own");
    app.call("sign_out");
    drop(app);
    assert!(!folder.has("main.own"));
}

/// The next start is another release, in which the source has a new name. The one before can still come back after that.
#[test]
fn under_a_new_name() {
    let line = "saved source posts: [Post] = fetch_posts(\"all\") fresh for 1d";
    assert!(TEXT.contains(line));
    let new = TEXT.replace(
        line,
        &format!("{} was posts", line.replace("posts:", "news:")),
    );
    let new = new.replace("posts.value", "news.value");
    let new = new.replace("posts.is_old", "news.is_old");
    let folder = Folder::new("renamed-unsure");
    let mut app = begin(&folder);
    app.call("pin");
    app.answers("pin", "ok");
    app.call("like");
    drop(app);
    let renamed = || App::new(&new, Some(folder.open()), BEGIN);
    let mut app = renamed();
    assert_eq!((app.see("posts").as_str(), app.count), ("5* 0!, old", 0));
    drop(app);
    // Nobody asked the server yet.
    let mut app = renamed();
    assert_eq!(app.see("posts"), "5* 0!, old");
    app.show("news");
    app.answers("posts all", "1234");
    assert_eq!(app.see("posts"), "4 0!");
    drop(app);
    assert_eq!(renamed().see("posts"), "4 0!");
    assert_eq!(start(&folder).see("posts"), "5* 0!, old");
}

/// What the user set in an answer keeps it on the phone. When that is taken back, the answer can leave again as any other.
#[test]
fn what_was_undone_keeps_nothing() {
    // The pin fails while the like goes on, after it, or not at all.
    for (likes, pinned) in [("", ""), ("ok", ""), ("", "ok")] {
        let folder = Folder::new(&format!("undone{}{}", likes.len(), pinned.len()));
        let mut app = begin(&folder);
        app.call("pin");
        app.call("like");
        app.answers("pin", pinned);
        app.answers("like", likes);
        let stays = !likes.is_empty() || !pinned.is_empty();
        let shown = app.see("posts");
        app.live.clear_cache();
        drop(app);
        let mut app = start(&folder);
        let there = if stays { &*shown } else { "" };
        assert_eq!(app.see("posts"), there, "{likes} {pinned}");
    }
}
