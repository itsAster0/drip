//! The cases of docs/live.md, by the names they have there. An app is a few functions in the small instructions of
//! `examples/live/toy.rs`, and what the outside hears is text: `start 3 1 0` is call 3, for effect 1, with input 0.

#[path = "../examples/live/toy.rs"]
mod toy;

use drip_code::border::Value;
use drip_engine::live::{APP, Out};
use drip_engine::saved::{Folders, Saved, ToyVault};
use toy::{App, CARD, Ins, Ins::*, Module, Tells, View};

/// The kind of scope that belongs to one account. It's in the app, which is kind 0.
const ACCOUNT: u32 = 1;
const DEVELOPING: bool = true;
const RELEASED: bool = false;

/// The likes of a card, in the state of the app.
const LIKES: u32 = 5;
/// Shapes of types
const INT: u64 = 0;
const TEXT: u64 = 1;

fn module(states: &[(u32, u32, u64)], funcs: &[(u32, &[Ins])]) -> Module {
    Module {
        states: states.to_vec(),
        funcs: funcs.iter().map(|(n, code)| (*n, code.to_vec())).collect(),
        input: INT,
        ..Module::default()
    }
}

impl App {
    #[track_caller]
    fn heard(&mut self, wanted: &str) {
        let said = self.said();
        assert_eq!(self.said_text(&said), wanted);
    }

    #[track_caller]
    fn holds(&self, scope: u64, name: u32, wanted: i64) {
        assert_eq!(self.value(self.state(scope, name), 1), wanted.to_string());
    }
}

/// Function 1 sets the likes to its input, then asks the network, with `else undo`.
fn likes() -> App {
    let like = [Write(0, LIKES, 0), Call(1, 1, 0, true)];
    App::new(module(&[(0, LIKES, INT)], &[(1, &like)]))
}

// Where the docs didn't work

/// Two likes without network. Both fail, and none may stay.
#[test]
fn mine_leaves() {
    let mut app = likes();
    app.event(APP, 1, 1);
    app.event(APP, 1, 2);
    app.heard("began 2 0, start 3 1 1, began 4 0, start 5 1 2");
    app.answer(3, None);
    app.holds(APP, LIKES, 2);
    app.answer(5, None);
    app.holds(APP, LIKES, 0);

    // The other way round
    app.event(APP, 1, 1);
    app.event(APP, 1, 2);
    app.said();
    app.answer(9, None);
    app.holds(APP, LIKES, 1);
    app.answer(7, None);
    app.holds(APP, LIKES, 0);
}

/// An event writes 1, waits, writes 2 and has a bug. It goes back to 1, which was there when it waited.
#[test]
fn bug_after_pause() {
    let event = [
        Num(1, 1),
        Write(0, LIKES, 1),
        Call(2, 1, 0, false),
        Num(1, 2),
        Write(0, LIKES, 1),
        Bug,
    ];
    let mut app = App::new(module(&[(0, LIKES, INT)], &[(1, &event)]));
    app.event(APP, 1, 0);
    app.answer(3, Some(7));
    app.heard("began 2 0, start 3 1 0, ended 2 bug");
    app.holds(APP, LIKES, 1);
}

/// Function 1 asks twice, one after the other, and keeps the second answer.
fn asks(shape: u64) -> Module {
    let twice = [
        Call(1, 1, 0, false),
        Call(2, 2, 0, false),
        Write(0, LIKES, 2),
    ];
    module(&[(0, LIKES, shape)], &[(1, &twice)])
}

/// The first answer comes twice. It isn't taken for the second one.
#[test]
fn answer_twice() {
    let mut app = App::new(asks(INT));
    app.event(APP, 1, 0);
    app.answer(3, Some(7));
    app.answer(3, Some(7));
    app.heard("began 2 0, start 3 1 0, start 4 2 0, dropped 3");
    app.answer(4, Some(8));
    app.holds(APP, LIKES, 8);
}

/// The likes become a text while a task waits that would write a number. While developing, the task is stopped first.
#[test]
fn type_waits() {
    let mut app = App::new(asks(INT));
    app.event(APP, 1, 0);
    app.load(asks(TEXT), RELEASED);
    app.heard("began 2 0, start 3 1 0, later");

    app.load(asks(TEXT), DEVELOPING);
    app.answer(3, Some(7));
    app.heard("cancel 3, ended 2 stopped, loaded 4, dropped 3");
}

/// State that keeps its type stays, and other state starts again.
#[test]
fn state_of_another_type_starts_again() {
    let set = [Num(1, 3), Write(0, 5, 1), Write(0, 6, 1)];
    let version = |shape| module(&[(0, 5, INT), (0, 6, shape)], &[(1, &set)]);
    let mut app = App::new(version(INT));
    app.event(APP, 1, 0);
    app.load(version(TEXT), RELEASED);
    app.heard("began 2 0, ended 2 done 0, later");
    app.load(version(TEXT), DEVELOPING);
    app.holds(APP, 5, 3);
    app.holds(APP, 6, 0);
}

/// No account is open when the type of its state changes. But an old task that waits is about to open one.
#[test]
fn compare_code() {
    let opens = |shape| {
        let event = [Call(1, 1, 0, false), Enter(0, ACCOUNT, 1)];
        module(&[(ACCOUNT, 6, shape)], &[(1, &event)])
    };
    let mut app = App::new(opens(INT));
    app.event(APP, 1, 0);
    app.load(opens(TEXT), RELEASED);
    app.heard("began 2 0, start 3 1 0, later");
}

/// While tasks need two versions, a third one waits, or stops the tasks of the oldest.
#[test]
fn third_version() {
    let mut app = App::new(asks(INT));
    app.event(APP, 1, 0);
    app.load(asks(INT), RELEASED);
    app.event(APP, 1, 0);
    app.said();
    app.load(asks(INT), RELEASED);
    app.heard("later");
    app.load(asks(INT), DEVELOPING);
    app.heard("cancel 3, ended 2 stopped, loaded 7");
    assert_eq!(app.live.versions().collect::<Vec<_>>(), [7, 4]);

    // The old code goes with its last task.
    app.answer(6, None);
    app.answer(8, None);
    app.heard("start 8 2 0, ended 5 done 0");
    assert_eq!(app.live.versions().collect::<Vec<_>>(), [7]);
}

/// Function 1 calls `single fn` 2 of the app with its input, and gives back what that got from the network.
fn shares() -> Module {
    let caller = [Single(1, 2, 0, 0, false), Done(1)];
    let single = [Call(1, 1, 0, false), Done(1)];
    module(&[], &[(1, &caller), (2, &single)])
}

/// A caller in the new code waits until the run of the old version is over, and then starts one of its own.
#[test]
fn single_waits() {
    let mut app = App::new(shares());
    app.event(APP, 1, 0);
    app.load(shares(), RELEASED);
    app.event(APP, 1, 0);
    app.heard("began 2 0, began 3 0, start 4 1 0, loaded 5, began 6 5");
    app.answer(4, Some(7));
    app.heard("ended 3 done 7, ended 2 done 7, began 7 5, start 8 1 0");
    app.answer(8, Some(9));
    app.heard("ended 7 done 9, ended 6 done 9");
}

// The other rules

/// Two callers with the same input share a run. One with another input waits for its turn.
#[test]
fn single_joins() {
    let mut app = App::new(shares());
    app.event(APP, 1, 0);
    app.event(APP, 1, 0);
    app.event(APP, 1, 5);
    app.heard("began 2 0, began 3 0, start 4 1 0, began 5 0, joined 3, began 6 0");
    app.answer(4, Some(7));
    app.heard("ended 3 done 7, ended 2 done 7, ended 5 done 7, began 7 0, start 8 1 5");
}

/// A record that only a note still knows survives cleanup.
#[test]
fn notes_are_roots() {
    let keep = [
        Make(1),
        Make(2),
        Num(3, 9),
        Set(2, 20, 3),
        Write(0, LIKES, 2),
    ];
    let like = [Num(1, 1), Write(0, LIKES, 1), Call(1, 1, 0, true)];
    let mut app = App::new(module(&[(0, LIKES, INT)], &[(1, &keep), (2, &like)]));
    app.event(APP, 1, 0);
    app.event(APP, 2, 0);
    app.cleanup();
    assert_eq!(app.rows(), 1);
    app.answer(4, None);
    assert_eq!(app.value(app.state(APP, LIKES), 1), "(9 0)");
}

/// Its screen goes away and comes back. The answer to the first fetch comes last, and changes nothing. After an update, a
/// refresh starts again with the new code.
#[test]
fn old_fetch() {
    let source = || module(&[(0, 5, INT)], &[(5, &[Call(1, 1, 0, false), Done(1)])]);
    let mut app = App::new(source());
    app.refresh(APP, 5);
    app.leave(APP, 5);
    app.refresh(APP, 5);
    app.heard("began 2 0, start 3 1 0, cancel 3, ended 2 stopped, began 4 0, start 5 1 0");
    app.answer(5, Some(8));
    app.answer(3, Some(7));
    app.heard("ended 4 done 8, dropped 3");
    app.holds(APP, 5, 8);

    app.refresh(APP, 5);
    app.refresh(APP, 5);
    app.load(source(), RELEASED);
    app.refresh(APP, 5);
    app.heard(
        "began 6 0, start 7 1 0, joined 6, loaded 8, cancel 7, ended 6 stopped, began 9 8, start 10 1 0",
    );
}

/// Accounts with state 6, opened by function 1 and closed by function 2. State 5 belongs to the app.
fn accounts(more: &[(u32, &[Ins])]) -> App {
    let open: (u32, &[Ins]) = (1, &[Enter(0, ACCOUNT, 1)]);
    let close: (u32, &[Ins]) = (2, &[Exit(0, ACCOUNT)]);
    let funcs = [&[open, close], more].concat();
    App::new(module(&[(0, 5, INT), (ACCOUNT, 6, INT)], &funcs))
}

/// Function 1 sets the likes to 1 and has parts 2 and 3. Each of them sets the likes to its own number, asks and ends.
fn parts(undo: bool, second: [Ins; 2]) -> App {
    let [call, end] = second;
    let around = [
        Num(1, 1),
        Write(0, LIKES, 1),
        Together(2, vec![(2, 0), (3, 0)], undo),
        Done(3),
    ];
    let first = [Num(1, 2), Write(0, LIKES, 1), Call(1, 2, 0, false), Done(1)];
    let second = [Num(1, 3), Write(0, LIKES, 1), call, end];
    App::new(module(
        &[(0, LIKES, INT)],
        &[(1, &around), (2, &first), (3, &second)],
    ))
}

const BEGAN: &str = "began 2 0, began 3 0, began 4 0, start 5 2 0, start 6 3 0";

/// All parts start at once, and the event goes on after the last one.
#[test]
fn parts_all() {
    let mut app = parts(false, [Call(1, 3, 0, false), Done(1)]);
    app.event(APP, 1, 0);
    app.heard(BEGAN);
    app.answer(6, Some(9));
    app.heard("ended 4 done 9");
    app.answer(5, Some(8));
    app.heard("ended 3 done 8, ended 2 done 8");
    app.holds(APP, LIKES, 3);
}

/// One part fails. The other is cancelled before the event goes on, and its answer is dropped. What both changed stays, or goes
/// back with `else undo`.
#[test]
fn parts_undo() {
    for (undo, ended, likes) in [(false, "done 0", 3), (true, "undone", 0)] {
        let mut app = parts(undo, [Call(1, 3, 0, false), Fail]);
        app.event(APP, 1, 0);
        app.answer(6, None);
        app.answer(5, Some(8));
        app.heard(&format!(
            "{BEGAN}, ended 4 failed, cancel 5, ended 3 stopped, ended 2 {ended}, dropped 5"
        ));
        app.holds(APP, LIKES, likes);
    }
}

/// `else undo` in a part takes back the whole event, though nothing around it says so. What another event wrote stays.
#[test]
fn undo_in_part() {
    let mut app = parts(false, [Call(1, 3, 0, true), Done(1)]);
    app.event(APP, 1, 0);
    app.answer(5, Some(8));
    app.answer(6, None);
    app.heard(&format!(
        "{BEGAN}, ended 3 done 8, ended 4 undone, ended 2 undone"
    ));
    app.holds(APP, LIKES, 0);
}

/// A cancelled part had a part of its own, which changed something. That goes back too.
#[test]
fn undo_reaches_parts_of_parts() {
    let around = [Together(2, vec![(2, 0), (3, 0)], true), Done(2)];
    let middle = [Together(2, vec![(4, 0)], false), Done(2)];
    let fails = [Call(1, 3, 0, false), Fail];
    let inner = [Num(1, 2), Write(0, LIKES, 1), Call(1, 4, 0, false), Done(1)];
    let mut app = App::new(module(
        &[(0, LIKES, INT)],
        &[(1, &around), (2, &middle), (3, &fails), (4, &inner)],
    ));
    app.event(APP, 1, 0);
    app.heard("began 2 0, began 3 0, began 4 0, began 5 0, start 6 3 0, start 7 4 0");
    app.holds(APP, LIKES, 2);
    app.answer(6, None);
    app.heard("ended 4 failed, ended 3 stopped, cancel 7, ended 5 stopped, ended 2 undone");
    app.holds(APP, LIKES, 0);
}

/// One part is in `account.page()` when that account closes. Without `together` the event would be stopped there, so it's stopped
/// here too, with the part that has nothing to do with the account.
#[test]
fn part_inside_another_scope() {
    let around = [Together(2, vec![(4, 0), (5, 0)], false), Write(0, 5, 2)];
    let page = [Num(1, 3), Into(1), Call(2, 1, 0, false), Back];
    let other = [Call(2, 2, 0, false)];
    let mut app = accounts(&[(3, &around), (4, &page), (5, &other)]);
    app.event(APP, 1, 0);
    app.event(APP, 3, 0);
    app.said();
    app.event(APP, 2, 0);
    app.heard(
        "began 9 0, ended 4 stopped, cancel 7, ended 5 stopped, cancel 8, ended 6 stopped, closed 3, ended 9 done 0",
    );
    assert_eq!(app.live.tasks().count(), 0);
}

/// A part closes the account that another part is in. That stops the event, so this part ends where it would wait.
#[test]
fn part_stops_its_own_event() {
    let around = [Together(2, vec![(4, 0), (5, 0)], false)];
    let page = [Num(1, 3), Into(1), Call(2, 1, 0, false), Back];
    let close = [Call(2, 2, 0, false), Exit(0, ACCOUNT), Call(2, 3, 0, false)];
    let mut app = accounts(&[(3, &around), (4, &page), (5, &close)]);
    app.event(APP, 1, 0);
    app.event(APP, 3, 0);
    app.said();
    app.answer(8, Some(0));
    app.heard("ended 4 stopped, cancel 7, ended 5 stopped, closed 3, ended 6 stopped");
    assert_eq!(app.live.tasks().count(), 0);
}

// Sources with inputs

/// The kind of scope that holds the seats of one bus, and the source in it.
const BUS: u32 = 2;
const SEATS: u32 = 7;

/// Function 1 opens an account and 2 closes it. Function 3 copies the seats of bus 5 to state 5 of the app.
fn seats() -> App {
    let fetch = [Call(1, 7, 0, false), Done(1)];
    let copy = [Peek(1, 0, BUS, 5, SEATS), Write(0, 5, 1), Done(1)];
    App::new(module(
        &[(0, 5, INT), (BUS, SEATS, INT)],
        &[
            (1, &[Enter(0, ACCOUNT, 1)]),
            (2, &[Exit(0, ACCOUNT)]),
            (3, &copy),
            (SEATS, &fetch),
        ],
    ))
}

impl App {
    /// A screen shows the seats of this bus. Gives the number of their scope.
    fn show(&mut self, scope: u64, bus: i64) -> u64 {
        let place = self.source(scope, BUS, bus, true).expect("it's open");
        self.refresh(place, SEATS);
        place
    }
}

/// Two buses are on the screen, and the answers come in the other order.
#[test]
fn inputs_apart() {
    let mut app = seats();
    assert_eq!((app.show(APP, 5), app.show(APP, 6)), (2, 5));
    app.heard("opened 2, began 3 0, start 4 7 5, opened 5, began 6 0, start 7 7 6");
    app.answer(7, Some(60));
    app.answer(4, Some(50));
    app.holds(2, SEATS, 50);
    app.holds(5, SEATS, 60);
    app.event(APP, 3, 0);
    app.holds(APP, 5, 50);
}

/// Function 4 forgets bus 5 and reads its seats right after that, in the same run. They are gone, like in the model.
#[test]
fn input_forgotten() {
    let mut app = App::new(module(
        &[(0, 5, INT), (BUS, SEATS, INT)],
        &[
            (
                4,
                &[
                    Forget(0, BUS, 5),
                    Peek(1, 0, BUS, 5, SEATS),
                    Write(0, 5, 1),
                    Done(1),
                ],
            ),
            (SEATS, &[Call(1, 7, 0, false), Done(1)]),
        ],
    ));
    app.show(APP, 5);
    app.answer(4, Some(50));
    app.said();
    app.event(APP, 4, 9);
    app.heard("began 5 0, closed 2, ended 5 done 0");
    app.holds(APP, 5, 0);
}

/// Bus 5 leaves the screen. Only its own fetch is cancelled.
#[test]
fn input_leaves() {
    let mut app = seats();
    app.show(APP, 5);
    app.show(APP, 6);
    app.said();
    app.leave(2, SEATS);
    app.answer(7, Some(60));
    app.heard("cancel 4, ended 3 stopped, ended 6 done 60");
}

/// Bus 5 leaves the screen and comes back. Its answer is there again, unless it was forgotten.
#[test]
fn input_kept() {
    for (kept, place, value) in [(1, 2, 50), (0, 6, 0)] {
        let mut app = seats();
        app.show(APP, 5);
        app.answer(4, Some(50));
        app.leave(2, SEATS);
        app.forget(kept);
        assert_eq!(app.source(APP, BUS, 5, true), Some(place));
        app.holds(place, SEATS, value);
    }
}

/// The ones that left last are kept, not the ones that came last.
#[test]
fn input_order() {
    let mut app = seats();
    for bus in [5, 6, 7] {
        app.source(APP, BUS, bus, true);
    }
    for place in [4, 2, 3] {
        app.leave(place, SEATS);
    }
    app.said();
    app.forget(1);
    app.heard("closed 2, closed 4");
}

/// An event asks for bus 5, and no screen shows it. It isn't forgotten before the answer is there.
#[test]
fn input_busy() {
    let mut app = seats();
    app.source(APP, BUS, 5, false);
    app.refresh(2, SEATS);
    app.said();
    app.forget(0);
    app.answer(4, Some(50));
    app.heard("ended 3 done 50");
    app.forget(0);
    app.heard("closed 2");
}

/// Bus 5 is forgotten and shown again. The answer to the first fetch comes now.
#[test]
fn input_late() {
    let mut app = seats();
    app.show(APP, 5);
    app.leave(2, SEATS);
    app.forget(0);
    app.source(APP, BUS, 5, true);
    app.said();
    app.answer(4, Some(50));
    app.heard("dropped 4");
    app.holds(6, SEATS, 0);
}

/// The seats belong to an account here. They go with it, and none can be shown there any more.
#[test]
fn inputs_close() {
    let mut app = seats();
    app.event(APP, 1, 0);
    app.show(3, 5);
    app.said();
    app.event(APP, 2, 0);
    app.heard("began 7 0, cancel 6, ended 5 stopped, closed 3, closed 4, ended 7 done 0");
    assert_eq!(app.source(3, BUS, 5, true), None);
}

/// An event closes its own account and goes on. It still sees the state until it waits. Then it's stopped, and its call
/// isn't made.
#[test]
fn close_own() {
    let leave = [
        Num(1, 8),
        Write(0, 6, 1),
        Exit(1, ACCOUNT),
        Read(2, 0, 6),
        Write(1, 5, 2),
        Call(1, 1, 0, false),
    ];
    let mut app = accounts(&[(3, &leave)]);
    app.event(APP, 1, 0);
    app.event(3, 3, 0);
    app.heard("began 2 0, opened 3, ended 2 done 0, began 4 0, closed 3, ended 4 stopped");
    app.holds(APP, 5, 8);
    app.holds(3, 6, 0);
    app.event(3, 3, 0);
    app.heard("refused");
}

/// Here docs/live.md and the model disagree. An event closes its account and then calls a `single fn` of the app. The event
/// is stopped. By the document its call isn't made. In the model the run begins all the same, and nobody hears of it before
/// it asks for something. This does what the model does.
#[test]
fn run_of_a_stopped_caller() {
    let caller = [Exit(1, ACCOUNT), Single(1, 4, 1, 0, false)];
    let single = [Call(1, 1, 0, false), Done(1)];
    let mut app = accounts(&[(3, &caller), (4, &single)]);
    app.event(APP, 1, 0);
    app.said();
    app.event(3, 3, 0);
    app.heard("began 4 0, closed 3, ended 4 stopped, start 6 1 0");
}

// The proposals under "Questions for the owner"

/// Two likes, only the first fails: 2 stays.
#[test]
fn not_followed() {
    let mut app = likes();
    app.event(APP, 1, 1);
    app.event(APP, 1, 2);
    app.answer(3, None);
    app.answer(5, Some(0));
    app.holds(APP, LIKES, 2);
}

/// An account closes while one of its events waits that changed state of the app. The change stays.
#[test]
fn stopped_stays() {
    let mut app = accounts(&[(3, &[Num(1, 1), Write(1, 5, 1), Call(2, 1, 0, true)])]);
    app.event(APP, 1, 0);
    app.event(3, 3, 0);
    app.said();
    app.event(APP, 2, 0);
    app.heard("began 6 0, cancel 5, ended 4 stopped, closed 3, ended 6 done 0");
    app.holds(APP, 5, 1);
}

/// A bug in a `single fn` stops its callers too. `else undo` there takes back its own changes, and its callers get a failure.
#[test]
fn single_fails() {
    let caller = [
        Num(1, 1),
        Write(0, 5, 1),
        Single(2, 2, 0, 0, false),
        Write(0, 7, 1),
    ];
    for (end, heard, went_on) in [(Fail, "undone", 1), (Bug, "bug", 0)] {
        // Its call fails: with `else undo` in the first round, with a bug after it in the second.
        let undo = matches!(end, Fail);
        let single = [Num(1, 1), Write(0, 6, 1), Call(1, 1, 0, undo), end];
        let states = [(0, 5, INT), (0, 6, INT), (0, 7, INT)];
        let mut app = App::new(module(&states, &[(1, &caller), (2, &single)]));
        app.event(APP, 1, 0);
        app.said();
        app.answer(4, None);
        let caller = if undo { "done 0" } else { "bug" };
        app.heard(&format!("ended 3 {heard}, ended 2 {caller}"));
        app.holds(APP, 5, 1);
        app.holds(APP, 6, i64::from(!undo));
        app.holds(APP, 7, went_on);
    }
}

/// A task of the app calls `account.page()`. While it's in there, it's stopped with the account. Using an account that is
/// closed stops it too.
#[test]
fn inside_another_scope() {
    let page = [
        Num(1, 3),
        Into(1),
        Write(0, 6, 1),
        Call(2, 1, 0, false),
        Back,
        Write(0, 5, 1),
    ];
    let mut app = accounts(&[(3, &page)]);
    app.event(APP, 1, 0);
    app.event(APP, 3, 0);
    app.said();
    app.answer(5, Some(0));
    app.heard("ended 4 done 0");
    app.holds(3, 6, 3);
    app.holds(APP, 5, 3);

    app.event(APP, 3, 0);
    app.event(APP, 2, 0);
    app.heard(
        "began 6 0, start 7 1 0, began 8 0, cancel 7, ended 6 stopped, closed 3, ended 8 done 0",
    );
    app.event(APP, 3, 0);
    app.heard("began 9 0, ended 9 stopped");
}

/// It's out of the account again when that closes, so it goes on. Its `else undo` doesn't bring the account's state back.
#[test]
fn undo_after_the_scope_closed() {
    let page = [
        Num(1, 3),
        Into(1),
        Write(0, 6, 1),
        Back,
        Write(0, 5, 1),
        Call(2, 1, 0, true),
    ];
    let mut app = accounts(&[(3, &page)]);
    app.event(APP, 1, 0);
    app.event(APP, 3, 0);
    app.event(APP, 2, 0);
    app.said();
    app.answer(5, None);
    app.heard("ended 4 undone");
    app.holds(APP, 5, 0);
    assert!(app.has_state(APP) && !app.has_state(3));
}

/// A tap waits while its view goes. It goes on and still sees the state, which goes with it. An `on` is stopped.
#[test]
fn view_is_gone() {
    const VIEW: u32 = 2;
    let tap = [Call(1, 1, 0, false), Read(2, 0, 7), Write(1, 5, 2)];
    let on = [Num(1, 4), Write(0, 7, 1), Call(1, 1, 0, false)];
    let states = [(0, 5, INT), (VIEW, 7, INT)];
    let mut app = App::new(module(&states, &[(1, &tap), (2, &on)]));
    let view = app.live.show(&mut app.phone, APP, VIEW).unwrap();
    let other = app.live.show(&mut app.phone, APP, VIEW).unwrap();
    app.on(view, 2, 0);
    app.event(view, 1, 0);
    app.said();
    app.live.hide(&mut app.phone, view);
    app.heard("closed 2, cancel 5, ended 4 stopped");
    app.event(view, 1, 0);
    app.heard("refused");
    app.holds(view, 7, 4);
    app.answer(7, Some(0));
    app.holds(APP, 5, 4);
    app.holds(view, 7, 0);
    assert_eq!(
        app.live.scopes().collect::<Vec<_>>(),
        [(APP, 0), (other, VIEW)]
    );
}

/// The same semester in two accounts has `saved` values of its own in each.
#[test]
fn path_has_all_keys() {
    const SEMESTER: u32 = 2;
    let open = |account| [Enter(0, ACCOUNT, account)];
    let semester = [Enter(0, SEMESTER, 7)];
    let mut app = App::new(module(&[], &[(1, &open(1)), (2, &open(2)), (3, &semester)]));
    app.event(APP, 1, 0);
    app.event(3, 3, 0);
    app.heard("began 2 0, opened 3, ended 2 done 0, began 4 0, opened 5, ended 4 done 0");
    let first: Vec<_> = app.live.path(5).collect();
    app.event(APP, 2, 0);
    app.event(7, 3, 0);
    app.heard("began 6 0, closed 3, closed 5, opened 7, ended 6 done 0, began 8 0, opened 9, ended 8 done 0");
    assert_eq!(first, [(SEMESTER, 7), (ACCOUNT, 1), (0, 0)]);
    assert_eq!(
        app.live.path(9).collect::<Vec<_>>(),
        [(SEMESTER, 7), (ACCOUNT, 2), (0, 0)]
    );
}

/// Events that wait for an `on` when a new version comes run in the new code. With another type of input, they are dropped.
#[test]
fn waits_for_on() {
    let version = |input| {
        let mut new = module(&[], &[(1, &[Call(1, 1, 0, false)])]);
        new.input = input;
        new
    };
    let mut app = App::new(version(INT));
    app.on(APP, 1, 0);
    app.on(APP, 1, 0);
    app.on(APP, 1, 0);
    app.heard("began 2 0, start 3 1 0");
    app.load(version(INT), RELEASED);
    app.answer(3, Some(0));
    app.heard("loaded 4, ended 2 done 0, began 5 4, start 6 1 0");
    app.load(version(TEXT), RELEASED);
    app.answer(6, Some(0));
    app.heard("loaded 7, ended 5 done 0");
}

// Rules that only docs/events.md has

const OTHER: u32 = 6;

/// Function 1 sets the likes to its input. Function 9 runs after each change of the app, and adds 1 to state 6.
fn counts(event: &[Ins], after: &[Ins]) -> App {
    let mut module = module(
        &[(0, LIKES, INT), (0, OTHER, INT)],
        &[(1, event), (9, after)],
    );
    module.after = vec![(0, 9)];
    App::new(module)
}

const COUNT: [Ins; 3] = [Read(1, 0, OTHER), Add(1, 1, 1), Write(0, OTHER, 1)];

/// It runs once after an event that changed something. What it changes itself starts it no more.
#[test]
fn after_a_change() {
    let mut app = counts(&[Write(0, LIKES, 0), Write(0, LIKES, 0)], &COUNT);
    app.event(APP, 1, 3);
    app.heard("began 2 0, ended 2 done 3, began 3 0, ended 3 done 0");
    app.holds(APP, OTHER, 1);
}

/// A bug and `else undo` in the same run leave nothing that changed.
#[test]
fn no_after_without_a_change() {
    for (event, end) in [
        (&[Num(1, 1)][..], "done 3"),
        (&[Write(0, LIKES, 0), Bug], "bug"),
        (&[Write(0, LIKES, 0), Undo], "done 3"),
    ] {
        let mut app = counts(event, &COUNT);
        app.event(APP, 1, 3);
        app.heard(&format!("began 2 0, ended 2 {end}"));
        app.holds(APP, LIKES, 0);
    }
}

/// It runs at the pause, and again when that change is taken back.
#[test]
fn after_an_undo() {
    let mut app = counts(&[Write(0, LIKES, 0), Call(1, 1, 0, true)], &COUNT);
    app.event(APP, 1, 3);
    app.heard("began 2 0, start 3 1 3, began 4 0, ended 4 done 0");
    app.answer(3, None);
    app.heard("ended 2 undone, began 5 0, ended 5 done 0");
    app.holds(APP, LIKES, 0);
    app.holds(APP, OTHER, 2);
}

/// Two events come while it waits. It runs once more for both.
#[test]
fn after_that_still_runs() {
    let mut app = counts(&[Write(0, LIKES, 0)], &[Call(1, 1, 0, false)]);
    app.event(APP, 1, 1);
    app.event(APP, 1, 2);
    app.event(APP, 1, 3);
    app.heard("began 2 0, ended 2 done 1, began 3 0, start 4 1 0, began 5 0, ended 5 done 2, began 6 0, ended 6 done 3");
    app.answer(4, Some(0));
    app.heard("ended 3 done 0, began 7 0, start 8 1 0");
    app.answer(8, Some(0));
    app.heard("ended 7 done 0");
}

/// It calls a `single fn` that changes something each time. That ends too.
#[test]
fn after_calls_a_single() {
    let after = [Single(1, 2, 0, 0, false)];
    let mut module = module(
        &[(0, LIKES, INT)],
        &[
            (1, &[Write(0, LIKES, 0)]),
            (2, &[Write(0, LIKES, 0)]),
            (9, &after),
        ],
    );
    module.after = vec![(0, 9)];
    let mut app = App::new(module);
    app.event(APP, 1, 1);
    app.heard("began 2 0, ended 2 done 1, began 3 0, began 4 0, ended 4 done 0, ended 3 done 0");
}

/// The app comes first, then its scopes by number, and one that waits is answered after them.
#[test]
fn after_in_each_scope() {
    let event = [Enter(0, ACCOUNT, 1), Single(1, 2, 0, 0, false)];
    let mut module = module(
        &[],
        &[
            (1, &event),
            (2, &[Done(0)]),
            (8, &[Num(0, 8)]),
            (9, &[Num(0, 9)]),
        ],
    );
    module.after = vec![(ACCOUNT, 8), (0, 9)];
    let mut app = App::new(module);
    app.event(APP, 1, 0);
    app.heard("began 2 0, opened 3, began 4 0, began 5 0, ended 5 done 9, began 6 0, ended 6 done 8, ended 4 done 0, ended 2 done 0");
}

/// Function 9 waits for its turn and then adds 1 to state 6. It begins with the app and each time it's over, also after a bug.
#[test]
fn every_starts_again() {
    let mut turn = vec![Call(1, 1, 0, false)];
    turn.extend(COUNT);
    let with = |code: &[Ins]| {
        let mut module = module(&[(0, OTHER, INT)], &[(9, code)]);
        module.every = vec![(0, 9)];
        module
    };
    let mut app = App::new(with(&turn));
    app.heard("began 2 0, start 3 1 0");
    app.answer(3, Some(0));
    app.heard("ended 2 done 0, began 4 0, start 5 1 0");
    app.holds(APP, OTHER, 1);

    // Another version comes. The one that only waits begins there right away.
    turn.push(Bug);
    app.load(with(&turn), RELEASED);
    app.heard("cancel 5, ended 4 stopped, loaded 6, began 7 6, start 8 1 0");
    app.answer(8, Some(0));
    app.heard("ended 7 bug, began 9 6, start 10 1 0");
    app.holds(APP, OTHER, 1);

    // One that never waits would go on for ever.
    let mut app = App::new(with(&[Bug]));
    app.heard("began 2 0, ended 2 bug");
    app.event(APP, 9, 0);
    app.heard("began 3 0, ended 3 bug");
}

/// What it changes counts as for any event, and it ends with its scope.
#[test]
fn every_in_a_scope() {
    let turn = [
        Call(1, 1, 0, false),
        Num(1, 5),
        Write(1, LIKES, 1),
        Call(1, 1, 0, false),
    ];
    let mut module = module(
        &[(0, LIKES, INT), (0, OTHER, INT)],
        &[
            (1, &[Enter(0, ACCOUNT, 1)]),
            (2, &[Exit(0, ACCOUNT)]),
            (7, &COUNT),
            (9, &turn),
        ],
    );
    module.after = vec![(0, 7)];
    module.every = vec![(ACCOUNT, 9)];
    let mut app = App::new(module);
    app.event(APP, 1, 0);
    app.heard(
        "began 2 0, opened 3, ended 2 done 0, began 4 0, ended 4 done 0, began 5 0, start 6 1 0",
    );
    app.answer(6, Some(0));
    app.heard("start 7 1 0, began 8 0, ended 8 done 0");
    app.holds(APP, LIKES, 5);
    app.event(APP, 2, 0);
    app.heard("began 9 0, cancel 7, ended 5 stopped, closed 3, ended 9 done 0, began 10 0, ended 10 done 0");
}

/// `Undo` takes back what the event changed before and after a pause, and what its parts did. Then the event goes on.
#[test]
fn undo_goes_on() {
    let event = [
        Num(1, 1),
        Write(0, LIKES, 1),
        Together(2, vec![(2, 0)], false),
        Undo,
        Num(1, 7),
        Write(0, OTHER, 1),
    ];
    let part = [Num(1, 2), Write(0, LIKES, 1), Write(0, OTHER, 1)];
    let states = [(0, LIKES, INT), (0, OTHER, INT)];
    let mut app = App::new(module(&states, &[(1, &event), (2, &part)]));
    app.event(APP, 1, 0);
    app.heard("began 2 0, began 3 0, ended 3 done 0, ended 2 done 0");
    app.holds(APP, LIKES, 0);
    app.holds(APP, OTHER, 7);
    assert_eq!(app.notes(), 0);
}

/// The first values of account 2 have a bug. Account 1 stays open, and what the event changed goes back.
#[test]
fn open_with_a_bug() {
    let switch = [Num(1, 3), Write(0, LIKES, 1), Enter(0, ACCOUNT, 2)];
    let states = [(0, LIKES, INT), (ACCOUNT, OTHER, INT)];
    let mut module = module(&states, &[(1, &[Enter(0, ACCOUNT, 1)]), (2, &switch)]);
    module.bad = Some(2);
    let mut app = App::new(module);
    app.event(APP, 1, 0);
    app.event(APP, 2, 0);
    app.heard("began 2 0, opened 3, ended 2 done 0, began 4 0, ended 4 bug");
    app.holds(APP, LIKES, 0);
    assert_eq!(
        app.live.scopes().collect::<Vec<_>>(),
        [(1, 0), (3, ACCOUNT)]
    );
}

/// The new version has no accounts. The open one closes with the last task of the old version.
#[test]
fn kind_is_gone() {
    let open = [Enter(0, ACCOUNT, 1), Call(1, 1, 0, false)];
    let mut app = App::new(module(&[(ACCOUNT, OTHER, INT)], &[(1, &open)]));
    app.event(APP, 1, 0);
    let mut new = module(&[], &[]);
    new.gone = vec![ACCOUNT];
    app.load(new, RELEASED);
    app.heard("began 2 0, opened 3, start 4 1 0, loaded 5");
    app.answer(4, Some(0));
    app.heard("ended 2 done 0, closed 3");
}

/// An answer of another type ends the task as a bug does, and an event with such an input is dropped.
#[test]
fn does_not_fit() {
    let mut app = App::new(asks(INT));
    app.live.event(&mut app.phone, APP, 1, vec![Value::Nil]);
    app.event(APP, 1, 0);
    app.live.answer(&mut app.phone, 3, vec![Value::Nil]);
    app.heard("refused, began 2 0, start 3 1 0, ended 2 bug");
}

// States that are `saved`

/// A folder for one test, new at the start and gone at the end.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("drip-live-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("a new folder");
        Folder(path)
    }

    /// The app starts with what an earlier one left here.
    fn start(&self, mut module: Module) -> App {
        module.saved = vec![LIKES, OTHER];
        App::with(
            module,
            Some(Saved::open(&Folders::one(&self.0), ToyVault::default()).expect("it opens")),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app and each account have their own. With another type it counts as never saved, and the old value stays on the phone.
#[test]
fn saved_comes_back() {
    let folder = Folder::new("comes-back");
    let version = |shape| {
        let states = [(0, LIKES, shape), (ACCOUNT, OTHER, INT)];
        let funcs: [(u32, &[Ins]); 3] = [
            (1, &[Write(0, LIKES, 0), Enter(0, ACCOUNT, 1)]),
            (2, &[Write(0, OTHER, 0)]),
            (3, &[Enter(0, ACCOUNT, 2)]),
        ];
        module(&states, &funcs)
    };
    let account = |app: &App| app.live.scopes().last().unwrap().0;
    let mut app = folder.start(version(INT));
    app.event(APP, 1, 4);
    app.event(account(&app), 2, 7);
    app.event(APP, 3, 0);
    app.holds(account(&app), OTHER, 0);
    app.event(APP, 1, 5);
    app.holds(account(&app), OTHER, 7);
    drop(app);

    let mut other = folder.start(version(TEXT));
    other.holds(APP, LIKES, 0);
    let state = LIKES;
    assert_eq!(other.said(), [Out::NoFit { scope: APP, state }]);
    drop(other);
    let mut app = folder.start(version(INT));
    app.holds(APP, LIKES, 5);
    app.event(APP, 1, 6);
    app.holds(account(&app), OTHER, 7);
}

/// An event sets the value of its account, closes that and opens the same one again. The new one finds it.
#[test]
fn saved_before_it_closes() {
    let folder = Folder::new("closes");
    let again = [
        Write(0, OTHER, 0),
        Exit(1, ACCOUNT),
        Enter(1, ACCOUNT, 1),
        Bug,
    ];
    let funcs: [(u32, &[Ins]); 2] = [(1, &[Enter(0, ACCOUNT, 1)]), (2, &again)];
    let mut app = folder.start(module(&[(ACCOUNT, OTHER, INT)], &funcs));
    app.event(APP, 1, 0);
    app.event(3, 2, 7);
    app.heard("began 2 0, opened 3, ended 2 done 0, began 4 0, closed 3, opened 5, ended 4 bug");
    app.holds(5, OTHER, 7);
}

/// What `else undo` and a bug take back isn't on the phone either.
#[test]
fn saved_and_taken_back() {
    let folder = Folder::new("taken-back");
    let version = || {
        let like = [Write(0, LIKES, 0), Call(1, 1, 0, true)];
        let bug = [Write(0, LIKES, 0), Bug];
        let set = [Write(0, LIKES, 0)];
        module(&[(0, LIKES, INT)], &[(1, &like), (2, &bug), (3, &set)])
    };
    let mut app = folder.start(version());
    app.event(APP, 3, 1);
    app.event(APP, 1, 2);
    app.answer(4, None);
    app.event(APP, 2, 3);
    drop(app);
    folder.start(version()).holds(APP, LIKES, 1);
}

/// Only a field of the record changes. Later a new version comes that has this state, after one without it.
#[test]
fn saved_records() {
    let folder = Folder::new("records");
    let make = [Make(1), Set(1, 20, 0), Write(0, LIKES, 1)];
    let change = [Read(1, 0, LIKES), Set(1, 21, 0)];
    let version = |states: &[_]| module(states, &[(1, &make), (2, &change)]);
    let both = [(0, LIKES, CARD), (0, OTHER, INT)];
    let mut app = folder.start(version(&both));
    app.event(APP, 1, 4);
    app.event(APP, 2, 5);
    drop(app);
    let mut app = folder.start(version(&both[1..]));
    let mut new = version(&both);
    new.saved = vec![LIKES];
    app.load(new, RELEASED);
    assert_eq!(app.value(app.state(APP, LIKES), 1), "(4 5)");
}

// Screens

/// `Undo` takes back the screen that the event opened before it, and not the one that it opens after it.
#[test]
fn a_screen_after_undo_opens() {
    let view = |name| View {
        name,
        shows: vec![],
        buttons: vec![],
    };
    let two = [Num(1, 2), Tell(Tells::Go, 1), Undo];
    let funcs: [(u32, &[Ins]); 3] = [
        (1, &[Num(1, 1), Tell(Tells::Go, 1), Done(0)]),
        (2, &[&two[..], &[Quit]].concat()),
        (
            3,
            &[&two[..], &[Num(1, 3), Tell(Tells::Go, 1), Quit]].concat(),
        ),
    ];
    let mut module = module(&[], &funcs);
    module.views = vec![view(1), view(2), view(3)];
    let mut app = App::new(module);
    app.opens();
    app.event(APP, 1, 0);
    assert!(app.draw());
    app.said();
    for (func, page, end) in [(2, "1", "undone"), (3, "3", "stopped")] {
        app.event(APP, func, 0);
        assert!(app.draw());
        assert_eq!(app.page(), page, "after event {func}");
        let said = app.said();
        assert!(app.said_text(&said).contains(end), "after event {func}");
    }
}

/// A bug takes back all of its event: what it set, and the screens that it opened or closed. A `single fn` of a scope that is closed is one too.
#[test]
fn a_bug_opens_no_screen() {
    let view = |name| View {
        name,
        shows: vec![],
        buttons: vec![],
    };
    let go = |view, then: &[Ins]| {
        let set = [Num(1, view), Write(0, LIKES, 1), Tell(Tells::Go, 1)];
        [&set, then].concat()
    };
    let page = [Call(1, 1, 0, false)];
    let closed = [
        Num(1, 2),
        Write(1, LIKES, 1),
        Exit(1, ACCOUNT),
        Tell(Tells::Go, 1),
        Single(1, 10, 0, 0, false),
    ];
    let funcs: [(u32, &[Ins]); 5] = [
        (1, &go(1, &[Enter(0, ACCOUNT, 1)])),
        (2, &go(2, &[Bug])),
        (3, &closed),
        (4, &go(2, &[])),
        (10, &page),
    ];
    let mut module = module(&[(0, LIKES, INT)], &funcs);
    module.views = vec![view(1), view(2)];
    let mut app = App::new(module);
    app.opens();
    app.event(APP, 1, 0);
    assert!(app.draw());
    let account = app.live.scopes().last().unwrap().0;
    for (scope, func) in [(APP, 2), (account, 3)] {
        app.event(scope, func, 0);
        assert!(app.draw());
        assert_eq!(app.page(), "1", "after event {func}");
        app.holds(APP, LIKES, 1);
    }
    app.event(APP, 4, 0);
    assert!(app.draw());
    assert_eq!(app.page(), "2");
}

/// Seed 10414 in compare-live. Unlike a typed app, the model can restore a row under an addition.
#[test]
fn undo_restoring_a_record_keeps_its_identity_under_an_addition() {
    let record = [Make(1), Set(1, 20, 0), Write(0, LIKES, 1)];
    let replace = [Write(0, LIKES, 0), Call(1, 1, 0, true)];
    let add = [More(0, LIKES, 0)];
    let mut app = App::new(module(
        &[(0, LIKES, INT)],
        &[(1, &record), (2, &replace), (3, &add)],
    ));
    app.event(APP, 1, 42);
    app.event(APP, 2, 7);
    app.event(APP, 3, 3045);
    app.holds(APP, LIKES, 3052);
    app.answer(4, None);
    assert_eq!(app.value(app.state(APP, LIKES), 1), "(42 0)");
}
