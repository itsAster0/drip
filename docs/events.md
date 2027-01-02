# State and events

What step 6 of the [plan](plan.md) adds to [the module](module.md), and how the interpreter and the [engine](live.md) share the
work. The module is built and checked in [drip-code](../crates/drip-code/src/lib.rs), which describes each instruction. The
interpreter, the engine and the compiler still have to be built, by this page.

**The interpreter runs instructions and owns every value. The engine decides what runs, and never looks at a value.**

## New in a module

| Part | Holds |
|---|---|
| `sources` | Which states and starts are a [source](sources.md) |
| `scopes` | Each kind of scope: its name, the kind around it, the types of its key, and whether many can be open at once. Kind 0 is the app, and isn't in the table |
| `states` | Each `state` and `saved`: its kind of scope, name, type as the language has it, and the function for its first values. For a `saved` also its shape |
| `shapes` | The types of what is saved, with the names of fields and cases, and the function for each field's default |
| `effects` | Each effect that is used: its name, the types of its inputs and results |
| `starts` | Functions that the engine starts, by name: events, `on` and `single fn` |
| `groups` | The functions of each `together` |
| `values` | Each type of functions that are values, with all functions of that type that the app makes a value of |
| `Func` | `pauses`, `sets`: what it may do. `inside`: it belongs to the scope in its first input |

| Instruction | |
|---|---|
| `GetS` `SetS` | Read or set all values of a state, in the scope that a register holds |
| `AddS` `AddF` | `+=` and `-=` on a state, and on a field: add to what is there, so that [`Undo`](live.md#what-a-note-holds) takes back just that |
| `KeyS` `Outer` `Current` | A part of the key of a scope, the scope around it, the one that is open inside it |
| `Open` `Close` | Open or close a scope. No pause |
| `Forget` | Removes all that is saved for one key of a scope, which may be closed. No pause |
| `Ask` | An effect that answers. Pauses |
| `Tell` | An effect that only [tells](views.md#a-part-is-told-not-returned), such as a part of a view. No pause |
| `Now` | The clock or a random number. No pause, because the engine has both ready before a run begins |
| `NewF` `CallF` | Make a function value, call one |
| `Single` `Together` | A `single fn`, or several functions at once. Pauses |
| `Undo` | Everything this task changed goes back, and it goes on |
| `Quit` | Ends the task from any depth |

**A scope is a value with a type, `Scope(kind)`.** A function `in Account` gets it as its first input. So there is no
hidden scope that an instruction depends on, and calling into a scope is a plain `Call`.

## What the language becomes

| In the language | In the module |
|---|---|
| `T?` | `Opt`, or a Bool and the value for types that have no `Opt` |
| `T!` as a result | A Bool that is true when it failed, then the error, then the value. What doesn't count is zero. More than 8 results: the value goes into a record |
| `else fail`, `else err { }` | `JumpNot` on that Bool. `Ret` with the error, or the block |
| `fail(..)` | `Ret` |
| `else undo` in an event, in a function that it calls, or in a part of `together` | `Undo`, `Quit`. The whole event is over |
| `else undo` in a `single fn` itself | `Undo`, then `Ret` with the error, because others wait for it. It has to give a `T!` |
| `state x = v` | A state. `v` is its `first` function |
| `x += v`, `x -= v` for an `int`, `num`, `duration` or `time` | `v`, then `AddS` or `AddF`. Other signs and types read it, work it out and set it |
| `x`, `x = v` inside a scope | `GetS`, `SetS` with register 0 as the scope, or with `Outer` of it |
| `account.login = login` | `SetS` with the register of `account` |
| `account.page(path)` | `Call`, with the account as the first input |
| `Account.open(number)` | `Open`. The function goes on in the scope it was in. The account is only a value for it |
| `Account.close()` | `Current`, then `Close` when there is one |
| `Account.forget(number)` | `Forget`, with the inputs of `Open` |
| `Account.current` | `Current`: a Bool and the scope |
| `Http.get(url) else ..` | `Ask`, with the results of a `T!`. `wait` and `ask(OtpSheet(otp))` are effects too |
| `Clock.now()`, `Random.int(1, 7)`, `Random.num()` | `Now`. So nothing else runs in between, and the first value of a state can have them |
| `always { }` | The block is a value. The effect `always.begins` tells it to the engine, and at each end of the function `always.ends` comes before the call of the block |
| `wait(until: v)` | A loop: `v`, and when it's false the effect `wait.until`, which says whether this was the first look |
| `single fn f() in Account` | A start with `inside`. `Single` with the account as its first input |
| `together(f(a), g(b))` | `Together`. Something that isn't one call gets a function of its own. All inputs are worked out before it, so no part changes what a later one gets. The code after it looks at the first Bool of each part before it uses a value. When no part can pause, they are plain calls, one after the other |
| `on App.active { }`, a tap | A start |
| `App.wide` | A state of the app, and the start `Window.wide` with a Bool. The engine runs it when the window becomes wide or stops being so, and after it loaded a version. Only a module that reads `App.wide` has both |
| `state x = v for y` | The state, a hidden one with the last `y`, and a start with `after` that compares `y` and sets both |
| `on change(v) { }` | A hidden state with the last `v`, and a start with `after` that compares, sets it, and runs the block |
| `on change(v, after: t) { }` | The same start, with a loop before the block: it sets the last `v`, asks `wait`, and does so again while `v` is another one by then |
| `on every(t) { }` | A start with `every`. It asks the effect `every` with the time, its name and its scope, and then runs the block |
| `let days = ["Mon", "Tue"]` outside of a function | A hidden state, when it isn't one plain value. Its name ends with a number made of all the code that works it out, so a new version keeps the old value as long as that is the same |
| `job CheckForChanges(every: 2h) { }` | A hidden state with what the word made, worked out once. A start `word 0`, which tells the word, the name and each field that is one plain value. And a start `word main.CheckForChanges`, which runs the block and then asks for `word.done`, or for `word.failed` with a message |
| `answer(..)`, `calls(..)` in a test | Only the compiler: in a test build an effect is a function that reads and counts in hidden states of the app, and pauses before it gives the answer. Without an answer it is `Stop` |
| `event { }` in a test | A hidden state with the block, and the effect `event`. Whoever runs the test starts `event`, which runs the block, and answers |
| `happen(Push.opened, note)` in a test | The effect `happen:push.Push.opened`. Whoever runs the test starts each `on` for it, as an engine does when a plugin sends something |
| `Clock.move`, `wait` in a test | Effects. The time belongs to whoever runs the test |
| `Clock.now()`, `Random.int(1, 7)` in a test | A function that reads `Now`, and then gives what `answer(..)` says when there is one. It neither pauses nor counts: whoever runs the test counts, and answers the effect `reads Clock.now` for `calls(Clock.now)` |


`docs/examples/signin.drip` needs nothing else, but its `screen`.

- `sign_in` is a start of the app: `Single`, `Ask` in a loop, `Open`, three `SetS`, `Ret`. When an account was open, that one closes,
  and `sign_in` goes on because it isn't in it.
- `sign_in_again` is a start in `Account`. Two pages that call it wait at one run. When the account closes, all three stop.
- `session == used` is `EqR`: another sign-in makes another record.

### What is open

`Camera.open() { camera => .. }` is one call that stays there after its answer. The engine notes whose block it is.

| What happens | What the phone hears |
|---|---|
| The block is over, also with `return` or a failure | `Cancel` of the call, before anything that comes after the block |
| The task ends while the block runs: a bug, or its screen, scope or `together` is gone | `Cancel` of what it waits for, then of all that it opened, the last one first |
| The task ends before the answer | `Cancel` once. An answer that still comes is `Dropped` |
| The answer is a failure | Nothing. There is nothing to close |

- **So each call has one end, and native code needs no word for closing.** `cancel` means "not needed any more", before and after the answer.
- The script names what is open by the number of its call, and so does the native half. Nobody has to make up numbers.
- A function that runs later can't take along what is open. So the check looks at the values themselves and at what such functions take.

**Words.** `Live::words` runs the starts `word 0`, `word 1` and so on, and gives what they told: no block of the app runs for that, and nothing
changes. So the native half of `background` knows all jobs of the newest version as soon as the module is loaded, and compares them with
those that Android has already. One in a scope is there for each such scope that is open.

- **In the module and not in a list next to it**, because the module is what an update brings. So nothing has to be kept the same in two places.
- A private field isn't told. A list or a record isn't either, until a word needs that. A `T?` of one plain value is told when it's there.
- **`Live::event` with the start of a word runs its block.** The Android library does that [without a screen](native.md#an-engine-without-a-screen).
- `let check = background.job("Check", every: 2h) { }` is only a value. It isn't among the words, because nobody gave it a name for the phone.

### What is only told

`Track.event("opened")` pauses nothing. The engine keeps it with its copies until the task pauses or ends:

| What happens | What becomes of it |
|---|---|
| A pause or the end | `Out::Tell` goes to the phone, before what the task waits for. An answer in Drip gets it as an event of the app |
| A bug or `else undo` | It never happened. What was told before an earlier pause stays told |
| The answer in Drip still works on the one before | It waits for its turn, as an event does for an `on` |
| The new version of the app has no such answer | `Refused` |

- **It's no call, so there is no answer, no failure and no cancelling.** What has to be sent for sure is for whoever answers to keep.
- An answer in Drip belongs to the app. So it goes on when the screen or the account that told it is gone.
- In a test nobody has to answer it. `calls(Track.event)` counts, and `answer(Track.event, name => ..)` sees what it got. The answer in Drip doesn't run there, because a
  test says itself what the world does. It's tested through a function that it calls.

## What was wrong in the first plan

| It said | Why not | Now |
|---|---|---|
| A task has one hidden scope for each kind, and `CallIn` changes it | `Account.open` in the middle of a function, `account.x = v` and `Account?` had no answer | Scopes are values |
| The first change of an event copies a list, later ones don't | The list in the state is shared as soon as it's read or set, so each `GetS`, change, `SetS` copies it | It says so. Changing in place is left out for now |
| A record made by this event needs no notes | After a pause, a bug has to put its fields back to how they were at the pause | Only one made since the last pause needs none |
| A closed state reads as zero | The task would go on with an empty password | The task ends |
| `Undo` ends the task | A `single fn` takes back its own changes and still gives its callers the error | `Undo` goes on, `Quit` ends |
| `together` isn't here | `signin.drip` needs it | `Together` |

## Rules for running

**Numbers.** Scopes, tasks and versions get theirs from the engine, never twice. The app is scope 1, and its first version is 0. Only a
number that `begin` or `load` got and that didn't stay, because of `false` or "later", is used again. Names, kinds and
states get theirs from the interpreter, the same in every version.

**A task** has a stack of its own. `run` runs it until something of `Rest` comes up:

| `Rest` | The engine |
|---|---|
| `Ask` | Reads `asked`, does the effect, then `answer` and `run` |
| `Single` | Joins the run of this start and scope when it has the same version and `same` says yes. With no run there: a new task with `begin_single`. Otherwise it waits until that run ends, and looks again. Then `pass` and `run` |
| `Together` | `begin_part` for each, in order. Then `join` and `run` |
| `Open` | When the scope with this key is open there, `opened` and `run`. That is all it does, too, for a kind with `many`, after making a new one: no other closes. Otherwise it takes a new number and calls `open`. If that is `true`: the old one closes, `opened`, `run`. If it is `false`: `close` of the new one, and the task ends as by a bug. The old one stays open. When the scope around it is closed, the task is `Stopped` |
| `Close` | Closes it and all inside, as below, then `run` |
| `Forget` | Removes what is saved under this key, closes the scope if it's open, then `run`. When the scope around it is closed, the task is `Stopped` |
| `Undo` | `set` for each note it takes back, by the [rule for undo](live.md#rules), then `run` |
| `Done` `Stopped` `Bug` | For a bug, `set` for the notes since the last pause. Then what waits for it, then `free` |

**A pause** is `Ask`, `Single` or `Together`. The engine then starts a new part for notes, and asks `inside` which scopes the task
belongs to. When one of them is closed, the task is stopped and nothing is asked. When a scope closes, each waiting task that is
inside it, or inside a scope in it, is stopped.

**Closing.** Other tasks stop at once. `close` comes when the running task waits or ends, so it still sees its states until then.
After `close`, whatever uses that scope is `Stopped`, also a `Single` in it.

**Single.** The run is a task of its own, with its own notes. It goes on when its callers are gone. `Done`: `pass` to each that joined.
`Bug` or `Stopped`: they are stopped too. So a `single fn` that may reach a `Quit` doesn't build. Waiting for itself doesn't either.

**Together.** The parts and the task that waits for them are one event. A part that is
`Done` stays until `join`, and `failed` says whether it stops the others. Those are `None` in `join`. Their results are zeros, so their first Bool says that they didn't fail: the
code looks at the first Bool of every part before it uses a value of any. A `Bug` or `Stopped`
in one ends them all. A bug takes back what its own part changed since that part's last pause, and `Undo` in a part what all of
them changed. [Live swap](live.md#rules) has the whole rule, with its proof.

**Steps.** A task has `Limits.steps` until its next pause, and its whole event has as many until it waits for something from outside.
Without the second rule, a loop around a `single fn` or `together` would hold up the app for ever. The engine keeps one count for each
event and gives it to `run`, which ends the task with `Bug::Time` when it's used up.

- All parts of a `together` share the count of their event. That of a `single fn` is added to each event that waited for its result.
- Each `run` counts as 1,000 steps more, and 100 for each task that waits, because that is about what it costs the engine.
- **All that scripts set off shares one more count until everything waits.** That is each answer in Drip that was told something, each `on` of a
  value or a source, and each fetch that a script caused. One of them alone is an event with few steps. But a source that asks again whenever
  it has changed would go on for ever, and so would an answer that changes a value whose `on change` tells it again. With one count, the one that
  uses it up ends with `Bug::Time`, and so does each that comes after it until everything waits. What the user or the phone began has its own
  count, so it isn't in danger.
- **Every call from outside sets all counts back to 0.** The engine works until everything waits, so a task that is still there has waited
  for something outside. A loop that asks the network each time goes on for as long as it likes.

First values count for themselves.

**Notes.** `changes` comes before every change of a cell, and the engine leaves out what it doesn't need. The interpreter doesn't call it for
a record that the task made itself since its last pause. So `Undo` doesn't change the fields of such a record. One that a first value made
while the task opened a scope isn't its own.

**After an event.** When a run has come to a pause or an end, and it changed something that wasn't taken back, all starts with `after` run once
in each open scope of their kind, the app first, then scopes by number, in the order of the newest module. Each is an `on`: never twice
at once in a scope. When it still runs, it runs once more after that. What these change starts none again, also in a `single fn`
or a part that they start, or two of them could go on for ever. Opening or closing a scope is a change. So is taking back what was
changed before the last pause, because an `after` has already seen it. A task that waits is only
answered after them.

**A new version** comes between runs. In this order:

1. `load`. It changes nothing yet, so the engine can compare `Code` and say "later".
2. Stop the tasks that [the rules](live.md#rules) name. `free` them.
3. `unload` versions without tasks, `close` scopes whose kind no version has, `forget` states that no version has.
4. `fill`.
5. Only then start or answer something.

At the start of the app: `load`, then `open` for scope 1. When that gives `false`, the app goes on, and what has no value is zero.

**Saved values.** After each call from outside, all that it changed in a `saved` goes to [the files](saved.md) together. So an event
that waits is saved in parts, one for each pause, as a bug takes them back. A later `else undo` is saved too. The key of a value is made
of the names and keys of the scopes around it, and its own name. A first value isn't saved before something changes it.

Each record in a `saved` has an entry of its own in the files, so a change of a field writes only that record. Next to the value is
[its shape](saved.md#what-a-saved-looks-like). A release with another shape reads it by the names of the fields:

| Change | What happens |
|---|---|
| A new field with a default | Each record that lacks it gets what its default function gives |
| A field that is gone, or fields in another order | Nothing else |
| Anything else, or a default with a bug | `Out::NoFit`. The state gets its first value, and the old bytes stay until the script sets it |

It works in both directions, so an older release can come back. The first change after such an update writes the whole value anew, in the
new shape. What `Forget` removes doesn't come back with `Undo`. What the event saves there after it counts.

**When something from outside doesn't fit** its types, `begin` and `answer` give `false`. An event is dropped then. An answer ends the
task as by a bug.

## The calls

[`drip_code::border`](../crates/drip-code/src/border.rs) has them, and a test compares it with this page. drip-vm implements
`Interpreter`, and drip-engine implements `Engine`. Neither needs the other one, so each is tested alone with a simple stand-in.
What the engine tells the app, such as "ask the network", is its own matter: `Outside` keeps only `say`.

`log` and `span` are the effects `log`, `span.begins` and `span.ends`, which [tell](module.md). The engine hands them on at once, in the
middle of the run, as `Out::Log`, `Out::SpanBegan` and `Out::SpanEnded` with the number of the task. So they are there also when the run
ends as a bug, and drawing never takes them for a part. The outside looks at the clock, because the engine has none. A task that is
stopped inside a `span` says no end, so all its spans end with `Out::Ended`. On a phone they go to the [answer of `Log`](native.md#the-log-and-bugs).

```rust
/// The scope of the whole app. Its kind is 0.
pub const APP: u64 = 1;

/// One value that `Undo` and bugs can put back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cell {
    /// A state has a `value` for each of its values, by [`State::first`].
    State { scope: u64, value: u32 },
    /// Each field of each record type has a column of its own.
    Field { column: u32, row: u32 },
}

/// What the engine has to know about a version.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Code {
    /// All kinds of scopes but the app.
    pub kinds: Vec<Kind>,
    /// In the order of the module, which says more about each `saved`.
    pub states: Vec<State>,
    pub starts: Vec<Start>,
    pub sources: Vec<Source>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kind {
    pub kind: u32,
    /// What the script calls it.
    pub name: u32,
    /// The kind around it. 0 is the app.
    pub parent: u32,
    /// [`Rest::Open`] of one closes no other. See [`Scope::many`](crate::Scope::many).
    pub many: bool,
}

/// Two versions fit when a state with the same kind and name has the same `first` in both. That number stands for the name, the
/// types and [`ScopeState::means`](crate::ScopeState::means) together. So a cell never holds a value of another type, whatever the
/// engine does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub kind: u32,
    pub name: u32,
    /// Its values are `first`, `first + 1`, .., as many as `count`.
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start {
    pub name: u32,
    /// The kind of scope that it runs in. 0 is the app.
    pub kind: u32,
    /// Equal for equal types of all inputs, without the scope that it runs in.
    pub inputs: u32,
    pub after: bool,
    pub every: bool,
}

/// A `source`: the name of its fetch, and each of its states by [`State::first`]. See [`crate::Source`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Source {
    /// The kind of scope that it's in. 0 is the app.
    pub kind: u32,
    pub fetch: u32,
    pub value: u32,
    pub updated: u32,
    pub old: u32,
    pub loading: u32,
    pub error: u32,
    pub fresh: Option<u32>,
    pub keep: Option<u32>,
    /// The names of what runs after an answer that was different.
    pub changed: Vec<u32>,
}

/// A value outside of the interpreter, for plugins, the app and tests. The value of an `Opt` is `Nil` or what is in it.
/// `Nil` is also the record that nobody may write, so that a result that doesn't count needs no made-up fields.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Nil,
    Int(i64),
    Num(f64),
    Bool(bool),
    Text(String),
    List(Vec<Value>),
    /// In its order. No key is there twice.
    Map(Vec<(Value, Value)>),
    /// Its fields.
    Record(Vec<Value>),
    Scope(u64),
    /// A record that stays where it is. Only [`Interpreter::state_values`] and [`Interpreter::row_values`] give it.
    Row(Row),
    /// The record at this place in [`Kept::rows`], and only there.
    Kept(u32),
}

/// A record in the interpreter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Row {
    pub record: u32,
    pub row: u32,
}

/// What the phone kept for a `saved`. A record can be in it several times, and lead to itself.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Kept {
    pub values: Vec<Value>,
    /// The fields of each record.
    pub rows: Vec<Vec<Value>>,
}

impl Value {
    /// How many lists, maps and records can be inside each other. A record can lead to itself, and a value has an end. So one that is
    /// deeper is [`Bug::Depth`](crate::Bug::Depth) at its `Ask`, and doesn't fit when it comes from outside.
    pub const DEEPEST: usize = 100;
}

/// Why [`Interpreter::run`] came back. After the first three the task waits, and that is a pause.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rest {
    /// The name of an effect. Goes on after [`Interpreter::answer`].
    Ask { effect: u32 },
    /// The name of a `single fn` and the scope that it runs in. Goes on after [`Interpreter::pass`].
    Single { start: u32, scope: u64 },
    /// How many functions start at once. Goes on after [`Interpreter::join`].
    Together { parts: u32 },

    /// Opens a scope. No pause. Goes on after [`Interpreter::opened`].
    Open { parent: u64, kind: u32, key: u64 },
    /// Closes a scope. No pause. The next `run` goes on.
    Close { scope: u64 },
    /// Forgets what is saved for this key, which may be open or not. No pause. The next `run` goes on.
    Forget { parent: u64, kind: u32, key: u64 },
    /// Takes back all that this task changed. No pause. The next `run` goes on.
    Undo,

    /// It's over, and its results are there until [`Interpreter::free`].
    Done,
    /// It's over without results: `Quit`, or its scope is gone.
    Stopped,
    /// It's over. The interpreter keeps the bug and its place until the next `run`, for whoever owns it to show.
    Bug,
}

/// What a run asks of the engine in the middle of it. `Live` does this too between runs, for cleanup.
pub trait Engine: Hears {
    /// Comes before a change of a cell, with what it holds, which has the mark, and what is added to that when it's an `AddF` or `AddS`.
    /// Not for a record that this task made since its last pause.
    fn changes(&mut self, cell: Cell, old: u64, more: Option<More>);
    /// Whether the engine already has a note for this cell since the last pause (or keeps no notes), so `changes` won't keep `old`.
    fn noted(&self, cell: Cell) -> bool;
    /// The open scope of this kind right inside `parent`.
    fn current(&self, parent: u64, kind: u32) -> Option<u64>;
    /// What the phone kept for this `saved`. `open` and `fill` ask before they run the function for its first values, and only run it
    /// when nothing is there or it doesn't have the types.
    fn saved(&self, scope: u64, first: u32) -> Option<&Kept>;
    /// Every record that the engine knows as part of a `saved`. Cleanup starts from them too, so that no other record gets the row of
    /// one before the engine heard that it's gone.
    fn rows(&self, each: &mut dyn FnMut(Row));
    /// Every note that something can still go back to. Cleanup starts from the row in the cell, and from the old value.
    fn notes(&self, each: &mut dyn FnMut(Cell, u64));
}

/// All that the engine needs to run scripts.
pub trait Interpreter {
    // Names and versions
    fn name(&mut self, text: &str) -> u32;
    fn text(&self, name: u32) -> &str;
    /// Changes no state and runs nothing.
    fn load(&mut self, version: u64, module: Checked) -> Code;
    /// No task needs this version any more.
    fn unload(&mut self, version: u64);

    // Scopes and states
    /// A new scope. Its states get their first values, those of the newest version first. One that isn't there yet reads as zero.
    /// A bug gives `false`, and so does a first value that uses a closed scope or opens one. For the app itself, `parent`, `kind` and `key` are 0.
    /// So is the `key` of a view, whose kind has none.
    fn open(
        &mut self,
        scope: u64,
        parent: u64,
        kind: u32,
        key: u64,
        engine: &mut impl Engine,
    ) -> bool;
    /// After a new version: the same for all states that aren't there yet, in all scopes. A state whose first value has a bug,
    /// or uses a closed scope, stays zero. Gives how many of those there are.
    fn fill(&mut self, engine: &mut impl Engine) -> usize;
    /// The scope goes, with its states. Its number stays known to be closed.
    fn close(&mut self, scope: u64);
    /// Puts back an old value from a note, or sets what the engine keeps of a source. That is no change, so there is no note of it. Does
    /// nothing for a scope that is closed.
    fn set(&mut self, cell: Cell, old: u64);
    /// No loaded version has this state any more. All its values in this scope go.
    fn forget(&mut self, scope: u64, first: u32);

    /// The values behind the key of a scope. Of one for `Forget` only until the next `run`.
    fn key_values(&self, key: u64) -> Vec<Value>;
    /// All values of a state. A record in them is a [`Value::Row`], or `Nil` for the one that nobody may write. Nothing when lists and
    /// maps are more than [`Value::DEEPEST`] inside each other.
    fn state_values(&self, scope: u64, first: u32) -> Option<Vec<Value>>;
    /// The same for the fields of a record.
    fn row_values(&self, row: Row) -> Option<Vec<Value>>;
    /// The record that a column belongs to.
    fn record(&self, column: u32) -> u32;
    /// Runs the function that gives a field its value when it's left out, a [`Field::default`](crate::Field::default) of this
    /// version. Nothing after a bug. Each record in it is a new one.
    fn default_value(&mut self, version: u64, func: u32, engine: &mut impl Engine) -> Option<Vec<Value>>;
    /// Runs the function of a [`Turn`](crate::Turn) of this version with what the phone kept. Nothing when that doesn't have the types, or
    /// after a bug.
    fn turn(&mut self, version: u64, func: u32, old: &Kept, engine: &mut impl Engine) -> Option<Kept>;

    // Tasks. Each has a stack of its own, until `free`
    /// A new task for a function that something outside starts. When the function is inside a scope, that is `scope`, and `inputs`
    /// are the others. Gives `false`, and makes no task, when they don't fit.
    fn begin(
        &mut self,
        task: u64,
        version: u64,
        start: u32,
        scope: u64,
        inputs: Vec<Value>,
    ) -> bool;
    /// A new task for the `Single` that `caller` waits at.
    fn begin_single(&mut self, task: u64, caller: u64);
    /// A new task for one of the functions of the `Together` that `caller` waits at, counted from 0.
    fn begin_part(&mut self, task: u64, caller: u64, part: u32);
    /// Runs the task until something of [`Rest`] comes up. `used` counts the steps of its whole event since something came from outside.
    /// This adds its own, and ends with `Bug::Time` when they are more than an event may take.
    fn run(&mut self, task: u64, used: &mut u64, engine: &mut impl Engine) -> Rest;
    /// The scopes that its functions are inside of right now.
    fn inside(&self, task: u64) -> Vec<u64>;
    fn free(&mut self, task: u64);

    // What a task waits for
    /// The inputs of the `Ask` that it waits at.
    fn asked(&self, task: u64) -> Vec<Value>;
    /// The inputs of a worker `Ask`, packed into column and text blocks.
    fn asked_packed(&self, task: u64, limit: usize) -> Result<Packed, Bug>;
    /// The results of that `Ask`. When they don't have its types, gives `false` and changes nothing.
    fn answer(&mut self, task: u64, results: Vec<Value>) -> bool;
    /// The packed results of a worker `Ask`. Gives `false` and changes nothing when damaged or wrong types.
    fn answer_packed(&mut self, task: u64, results: Packed) -> bool;
    /// The same for one result that the engine kept: what a screen answered.
    fn answer_held(&mut self, task: u64, held: Held) -> bool;
    /// The result of its `Open`, which is a scope of that kind.
    fn opened(&mut self, task: u64, scope: u64);
    /// Whether `caller` waits at a `Single` with the inputs that `run` began with. Only when all are Int, Num, Bool, Text or
    /// Scope, or there are none.
    fn same(&self, run: u64, caller: u64) -> bool;
    /// The results of `run`, which is done, are those of the `Single` that `caller` waits at.
    fn pass(&mut self, run: u64, caller: u64);
    /// Whether a part that is done gave `true` as its first result.
    fn failed(&self, part: u64) -> bool;
    /// The results of the parts, in their order, are those of the `Together` that `caller` waits at. `None` was stopped, and
    /// gives zeros.
    fn join(&mut self, parts: &[Option<u64>], caller: u64);

    // Memory
    /// Does some cleanup between runs, and says whether there is more to do.
    fn clean(&mut self, work: usize, engine: &impl Engine) -> bool;
}
```

## Time

**A start with `every`** runs when its scope opens, and again each time it's over. For the app that is when it starts.

- Each turn is an event of its own. So `else undo` ends one turn and the next one comes. A bug does the same.
- It never runs twice at once, and closing the scope ends it.
- The next turn uses the newest version. One that only waits for its turn doesn't keep an old version: it's stopped and begins
  again in the new one. The time goes on from the last turn.
- One that ends before its first pause, such as by a bug while it works out the time, isn't started again until its scope opens
  or a version comes. Otherwise it would run without an end.

**`Timers` in the engine** answers the effect `every`. It keeps the time of the last turn by name and scope.

| Decision | Reason |
|---|---|
| The next turn counts from when the last one was due, not from its end | A clock that shows seconds never skips one |
| After a long block or a phone that slept comes one turn, not all that were missed | Nobody needs twenty old ones, and they would cost battery |
| At least 1 ms between two turns, also for `every(0s)` | The app stays usable |
| The time is worked out before each turn | `every(if fast { 1s } else { 1m })` works. It counts from the next turn |
| `after:` runs the block once the value stayed the same for that long | No clock to compare, no more states. After the last change it takes at most about twice the time |
| It also runs when the value changed and changed back | It compares with what it last saw. One run too many does no harm, because `on change` only brings something in step |

## Why it's safe

| Danger | What prevents it |
|---|---|
| A state is read with another type, also with two versions loaded | The number of a state stands for its kind, name, types and `means`. Another type is another number, so another place. The engine's comparing only decides which tasks stop |
| A state is read before it is set | `open` and `fill` make every value zero first. Zero is a value of every type |
| The number of a scope is used as another type | It has a type of its own that only `Open`, `Outer`, `Current`, `NoRow` and inputs give. Numbers are never used again. The interpreter keeps the kind of each number, and compares it wherever the engine or the outside gives it one |
| A scope of an older version is used | A kind has the same number only when its name, the kinds around it and its key are the same |
| An answer has the wrong type | The interpreter compares each value down to the last item, before it changes anything |
| Cleanup misses what a waiting task uses | It starts from the stacks of all tasks until `free`, those that are done too. The last function counts by `Checked::states` at its instruction, with the inputs in their row. Its callers count by `Checked::waiting` |
| Cleanup misses what a run began with | `same` compares it when the registers have something else by then. So it's kept until `free`, also while the run runs |
| Cleanup misses an old value | It starts from `notes`: the row of each field, and each old value |
| A list changes that a note, a state or another task still has | Each list in a state, field, item, note, or given to another task has the mark, and a list with the mark is copied before a change |
| What a pause leaves in the arena | It moves out at each pause, before anything else runs |
| A function loses the scope it's in | The check refuses to set, take or give away register 0 of one that is `inside` |

A random check in drip-code runs accepted modules in several tasks, with scopes, notes and shared runs, and looks at each of these
that concerns registers and marks.

drip-vm has a test for each row in `dangers.rs`. The random apps of drip-fuzz run on the real interpreter with a simple engine, two
versions, answers and closed scopes. With cleanup at every chance and with a tiny arena they give the same.

## Left out for now

- Views and screens as scopes, their inputs, and what a tap brings along: step 7. So also the inside of `ask(OtpSheet(otp))`.
- Changing a list in a state in place. It's in the [backlog](later.md#changing-a-list-in-place), with a rule for notes.

## Who builds what

| Who | Builds | Tests alone with |
|---|---|---|
| Interpreter | `Interpreter` in drip-vm: stacks by task, versions, states, `Value` | An `Engine` that keeps a list of notes, and a script of answers |
| Engine | `Engine` in drip-engine. `Live` calls `Interpreter` instead of `Outside` | An `Interpreter` with made-up steps, as the traces have now |
| Compiler | The table above | `check`, and the module as text |

The compiler also has to:

- Sort first values so that each comes after those it reads. A circle doesn't build.
- Write `means` and the names of records with everything that an old value depends on, down to the cases of each `enum`.
- Write a shape for each `saved`, and for every type in it. `lower/shapes.rs` does that.
  - `Plain` has the name of the language: `int`, `date`, or the path of a `type` such as `CourseId`. A `new [int]` has the shape of `[int]`. Records and enums have their path
    without inputs, and a type with inputs has one shape for each set of them. Two types never share a name.
  - Each record type of the language has one `Record` shape, so a type that holds itself leads back to the same number. Two of them
    can share a record of the module, such as `Box<date>` and `Box<int>`.
  - `slots` are the types of the registers. The check compares them with the parts: `T?` is an `Opt` where that can be, and else a Bool
    before T. An enum has its case first, then for an `error` the `Opt` of its text. `Part::slots` says where each value of a case is.
  - An enum that is kept in a record, and an item of several slots, have no shape for that record. Nobody sees it.
  - `Field::default` is a function without inputs that gives the default of the field. It's there for every field that has one, and it
    may not pause or set state. It may read constants of the module.
  - `T!`, a function or a scope in a `saved` doesn't build. `private T` has the shape of T, and `ScopeState::private` says that
    something in the state is private.
  - An `enum` that is the key of a map is only the number of its case, so its shape there is never an `error`.
- Turn `Account.forget(..)` into `Forget`.
- Refuse `else undo` in a function that a `single fn` can call, and in a `single fn` that gives no `T!`. Refuse a `single fn` that can
  wait for itself.
- Refuse `on change` that sets state other than its own hidden one.
- Refuse an `always` that isn't right in the body of a function, or whose block can wait. Refuse a `wait(until: ..)` that changes something or reads no state.

## What the model added

`model/README.md` says what is proved, and [live](live.md) has the rules of the engine.

| File | |
|---|---|
| `Code` `Read` `Check` `States` | The type, the seven tables, the flags and the thirteen instructions, version 4 of the bytes |
| `Run` | States and scopes. At each pause, any answer and any change by others of the right types. `never_wrong` then holds for tasks that wait, and for two versions |
| `Share` | The mark for states, notes, and what goes from one task to another |
| `Live` | `together`, `Undo` that goes on, `Quit`, failures as results, first values, starts with `after`. Then `state_is_history`, `one_run` and `cleanup_unseen` again |

**Done when** two versions of one module run on the real interpreter through all 2,160 orders of the [live](live.md) model with the same
trace, a bug in the middle of an event leaves every state as it was, and a warm tap that sets a state asks the system for no memory.
