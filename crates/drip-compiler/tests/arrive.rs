//! Calls that have to arrive: the app of `samples/phone/notes.drip` ends in the middle of one, and starts again from what is in its files.

mod phone;

use drip_code::border::Value;
use phone::{App, BEGIN, Folder};

const NOTES: &str = include_str!("../../../samples/phone/notes.drip");

/// What a finger and the phone would do.
const HANDS: &str = r#"
fn save_first() { Account.open("ada").save_note("Physics", "first") }
fn save_second() { Account.open("ada").save_note("Physics", "second") }
fn run_job() {
  Account.open("ada").SendNotes.run() else { return }
}
fn sign_out() { Account.close() }
fn see_notes() -> text {
  let all = Account.open("ada").notes.all
  return all.map(it => "{it.value.text} {it.tries}{if it.stopped { "!" } else { "" }}").join(", ")
}
fn see_ids() -> text { Account.open("ada").notes.all.map(it => it.id).join(" ") }
"#;

fn start(folder: &Folder) -> App {
    App::new(&format!("{NOTES}{HANDS}"), Some(folder.open()), BEGIN)
}

/// It writes down that it tries, and goes on in the next moment.
fn run_job(app: &mut App) {
    app.call("run_job");
    app.goes_on();
}

fn answers(app: &mut App, note: &str, status: i64) {
    let path = format!("post /notes {note}");
    // With no cookies and no address.
    let page = [
        Value::Text("Why".into()),
        Value::Int(status),
        Value::Text(String::new()),
        Value::Text(String::new()),
    ];
    app.answers_with(&path, Value::Record(page.into()));
    app.goes_on();
}

#[test]
fn it_is_written_down_before_it_is_sent() {
    let folder = Folder::new("arrive-first");
    let mut app = start(&folder);
    app.call("save_first");
    app.call("save_second");
    assert!(app.posted.is_empty() && !app.planned.is_empty());
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("notes"), "first 0, second 0");
    // The same `id` as before, and another one for each.
    let ids = app.see("ids");
    let (one, two) = ids.split_once(' ').unwrap();
    assert!(one.len() >= 40 && two.len() >= 40 && one != two, "{ids}");
    run_job(&mut app);
    assert_eq!(app.posted, [(one.into(), "first".into())]);
    answers(&mut app, "first", 200);
    answers(&mut app, "second", 200);
    assert_eq!(app.see("notes"), "");
    assert_eq!(app.posted[1], (two.into(), "second".into()));
}

/// Nobody knows whether the server has it, so it gets the same `id` again.
#[test]
fn the_app_ends_in_the_middle() {
    let folder = Folder::new("arrive-middle");
    let mut app = start(&folder);
    app.call("save_first");
    run_job(&mut app);
    let sent = app.posted.clone();
    assert_eq!(sent.len(), 1);
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("notes"), "first 1");
    run_job(&mut app);
    assert_eq!(app.posted, sent);
    answers(&mut app, "first", 200);
    assert_eq!(app.see("notes"), "");
    drop(app);
    let mut app = start(&folder);
    assert_eq!(app.see("notes"), "");
}

/// One that ends the app each time must not hold up the others for ever.
#[test]
fn five_times_in_a_row_is_enough() {
    let folder = Folder::new("arrive-five");
    let mut app = start(&folder);
    app.call("save_first");
    app.call("save_second");
    for time in 1..=5 {
        run_job(&mut app);
        assert_eq!(app.posted.last().unwrap().1, "first");
        drop(app);
        app = start(&folder);
        assert_eq!(app.see("notes"), format!("first {time}, second 0"));
    }
    run_job(&mut app);
    answers(&mut app, "second", 200);
    assert_eq!(app.see("notes"), "first 5!");
}

/// The same for a bug in the app's own block, also one before anything is sent.
#[test]
fn a_bug_counts_too() {
    let folder = Folder::new("arrive-bug");
    let line = "let note = call.value";
    assert!(NOTES.contains(line));
    // There is only one, and `tries` is 1 at first.
    let text = NOTES.replace(line, "let note = [call.value][call.tries]");
    let mut app = App::new(&format!("{text}{HANDS}"), Some(folder.open()), BEGIN);
    app.call("save_first");
    for time in 1..=5 {
        run_job(&mut app);
        assert_eq!(app.see("notes"), format!("first {time}"));
    }
    run_job(&mut app);
    assert_eq!(app.see("notes"), "first 5!");
    assert!(app.posted.is_empty());
}

/// An answer in between shows that it isn't the call that ends the app.
#[test]
fn an_answer_begins_the_count_again() {
    let folder = Folder::new("arrive-count");
    let mut app = start(&folder);
    app.call("save_first");
    for _ in 0..3 {
        for _ in 0..4 {
            run_job(&mut app);
            drop(app);
            app = start(&folder);
        }
        run_job(&mut app);
        answers(&mut app, "first", 503);
    }
    assert_eq!(app.see("notes"), "first 15");
}

/// Signing out ends the call where it waits. It belongs to the account, so it's there again with it.
#[test]
fn signing_out_in_the_middle() {
    let folder = Folder::new("arrive-out");
    let mut app = start(&folder);
    app.call("save_first");
    run_job(&mut app);
    app.call("sign_out");
    assert_eq!((app.cancelled, app.asked.len()), (1, 0));
    assert_eq!(app.see("notes"), "first 1");
    run_job(&mut app);
    assert_eq!(app.posted[0], app.posted[1]);
}

/// A release in which a note has another type takes the waiting ones with it.
#[test]
fn a_release_with_another_type() {
    let folder = Folder::new("arrive-update");
    let mut app = start(&folder);
    app.call("save_first");
    run_job(&mut app);
    let sent = app.posted.clone();
    drop(app);
    let old_type = "type Note { course: text, text: text }";
    let new_types = "type OldNote { course: text, text: text }
type Note { course: text, text: text, stars: int }
fn note_from(it: OldNote) -> Note { Note { course: it.course, text: it.text, stars: 1 } }";
    let old_line = "saved notes: outbox.Calls<Note> = outbox.Calls { }";
    let new_line = "saved my_notes: outbox.Calls<Note> = outbox.Calls { }
    was notes: outbox.Calls<OldNote> => outbox.turned(notes, note_from)";
    // Another type needs another name, so everything that uses it says the new one.
    let text = format!("{NOTES}{HANDS}").replace(old_line, "LINE");
    assert!(text.contains(old_type) && text.contains("LINE"));
    let text = text.replace("notes.", "my_notes.");
    let text = text.replace("my_notes.example", "notes.example");
    let text = text.replace("Note { course, text }", "Note { course, text, stars: 0 }");
    let new = (text.replace(old_type, new_types)).replace("LINE", new_line);
    let mut app = App::new(&new, Some(folder.open()), BEGIN);
    assert_eq!(app.see("notes"), "first 1");
    run_job(&mut app);
    assert_eq!(app.posted, sent);
    answers(&mut app, "first", 200);
    assert_eq!(app.see("notes"), "");
}
