//! What a plugin in Rust uses. `drip native` writes its types and interfaces, and docs/native.md says how it all works.
//! `android/plugin` is the same for Kotlin.

mod kinds;

#[cfg(not(panic = "unwind"))]
compile_error!("drip-plugin needs panic = \"unwind\" so catch_unwind can catch plugin panics");

pub use drip_code::border::Value;
pub use kinds::{Image, Kind, Map, Shared, Slots, wrong, zeros};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// So many results of an effect come on their own. More go into one record, and so does a value of a `T!` then.
const MOST_RESULTS: usize = 8;

/// Why something failed, as in the language. `Offline`, `Denied` and `Full` promise that nothing happened, so a script may do it again.
/// When that isn't sure, it's one of the others.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    Offline,
    TimedOut,
    Denied,
    Full,
    /// With a text for the user.
    Failed(String),
}

impl Error {
    /// Its place among the cases of the language.
    pub fn case(&self) -> i64 {
        match self {
            Error::Offline => 0,
            Error::TimedOut => 1,
            Error::Denied => 2,
            Error::Full => 3,
            Error::Failed(_) => 4,
        }
    }
}

/// What a plugin tells the engine, from any thread.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    Answer {
        call: u64,
        results: Vec<Value>,
    },
    /// Something happened that an `on` may wait for, such as `camera.Camera.code`.
    Happened {
        event: String,
        inputs: Vec<Value>,
    },
    /// For the developer. No value of the user may be in it.
    Trouble(String),
}

/// All plugins in Rust of an app. `drip native` writes this.
pub trait Plugins {
    /// Gives `false` when none of them does this effect. `call` is 0 for one that is only told.
    fn asked(&mut self, call: u64, effect: &str, inputs: &[Value]) -> bool;

    /// Gives `false` when none of them owns this event.
    fn listening(&mut self, _event: &str, _yes: bool) -> bool {
        false
    }
}

/// The app that a plugin is in.
#[derive(Clone)]
pub struct App {
    tell: Arc<dyn Fn(Told) + Send + Sync>,
    calls: Arc<Mutex<BTreeMap<u64, Waiting>>>,
}

#[derive(Default)]
struct Waiting {
    /// It was answered. What it opened may still be open.
    answered: bool,
    on_cancel: Vec<Box<dyn FnOnce() + Send>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(tell: impl Fn(Told) + Send + Sync + 'static) -> App {
        App {
            tell: Arc::new(tell),
            calls: Arc::default(),
        }
    }

    /// For the developer. No value of the user may be in it.
    pub fn trouble(&self, why: impl Into<String>) {
        (self.tell)(Told::Trouble(why.into()));
    }

    /// Something happened that an `on` may wait for. The interfaces that `drip native` writes call this with the right type.
    pub fn happened<T: Kind>(&self, event: &str, value: T) {
        let mut inputs = vec![];
        value.write(&mut inputs);
        let event = event.into();
        (self.tell)(Told::Happened { event, inputs });
    }

    /// Runs what an answer does with a call. A panic in there is a failure of the effect and not of the app.
    pub fn starts<T: Kind>(
        &self,
        number: u64,
        effect: &str,
        opens: bool,
        run: impl FnOnce(Call<T>),
    ) {
        lock(&self.calls).insert(number, Waiting::default());
        let call = Call {
            number,
            opens,
            app: self.clone(),
            gives: std::marker::PhantomData,
        };
        if catch_unwind(AssertUnwindSafe(|| run(call))).is_err() {
            self.trouble(format!("the plugin for `{effect}` panicked"));
            self.crashed(number, None);
        }
    }

    /// The same for what can fail.
    pub fn tries<T: Kind>(
        &self,
        number: u64,
        effect: &str,
        opens: bool,
        run: impl FnOnce(Tries<T>),
    ) {
        self.starts(number, effect, opens, |call: Call<T>| {
            let app = call.app.clone();
            let run = AssertUnwindSafe(|| run(Tries(call)));
            if catch_unwind(run).is_err() {
                app.trouble(format!("the plugin for `{effect}` panicked"));
                app.crashed(number, Some(failure::<T>(Error::Failed(STOPPED.into()))));
            }
        });
    }

    /// The same for what is only told.
    pub fn told(&self, effect: &str, run: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            self.trouble(format!("the plugin for `{effect}` panicked"));
        }
    }

    /// Nobody waits for this call any more, or what it opened is closed. The engine calls it.
    pub fn cancelled(&self, number: u64) -> bool {
        let Some(waiting) = lock(&self.calls).remove(&number) else {
            return false;
        };
        for run in waiting.on_cancel {
            self.close_one(run);
        }
        true
    }

    /// The engine is over, so everything that is still open is closed.
    pub fn ended(&self) {
        let open: Vec<u64> = lock(&self.calls).keys().copied().collect();
        for call in open {
            self.cancelled(call);
        }
    }

    fn close_one(&self, run: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            self.trouble("a plugin panicked while it closed something");
        }
    }

    /// Cleans up an unanswered call after a panic, running registered cancel hooks before sending any failure answer.
    fn crashed(&self, call: u64, results: Option<Vec<Value>>) {
        let waiting = {
            let mut calls = lock(&self.calls);
            match calls.get(&call) {
                Some(it) if !it.answered => calls.remove(&call),
                _ => None,
            }
        };
        let Some(waiting) = waiting else {
            return;
        };
        for run in waiting.on_cancel {
            self.close_one(run);
        }
        if let Some(results) = results {
            (self.tell)(Told::Answer { call, results });
        }
    }

    fn answer(&self, call: u64, stays: bool, results: Vec<Value>) {
        let mut calls = lock(&self.calls);
        let Some(waiting) = calls.get_mut(&call).filter(|it| !it.answered) else {
            return;
        };
        waiting.answered = true;
        // What is open can still be closed.
        let gone = if stays { None } else { calls.remove(&call) };
        drop(calls);
        drop(gone);
        (self.tell)(Told::Answer { call, results });
    }
}

/// What the user reads when a plugin panicked.
const STOPPED: &str = "Something went wrong";

/// A script that waits for a `T`.
pub struct Call<T> {
    /// Also the number of the handle, for a call that opens something.
    pub number: u64,
    opens: bool,
    app: App,
    gives: std::marker::PhantomData<fn(T)>,
}

impl<T: Kind> Call<T> {
    /// The script goes on. Only the first answer counts, and after a cancel none does.
    pub fn done(self, value: T) {
        let mut results = vec![];
        value.write(&mut results);
        if results.len() > MOST_RESULTS {
            results = vec![Value::Record(results)];
        }
        self.app.answer(self.number, self.opens, results);
    }
}

impl<T> Call<T> {
    /// Runs once on the engine's thread when nobody waits any more, or when what the call opened is closed. When that has
    /// happened already, it runs here and now.
    pub fn on_cancel(&self, run: impl FnOnce() + Send + 'static) {
        if let Some(waiting) = lock(&self.app.calls).get_mut(&self.number) {
            waiting.on_cancel.push(Box::new(run));
            return;
        }
        self.app.close_one(run);
    }
}

/// A script that waits for a `T!`.
pub struct Tries<T>(Call<T>);

impl<T: Kind> Tries<T> {
    pub fn number(&self) -> u64 {
        self.0.number
    }

    /// The script goes on. Only the first answer counts, and after a cancel none does.
    pub fn done(self, value: T) {
        let Tries(call) = self;
        let mut results = vec![Value::Bool(false)];
        results.extend(zeros::<Error>());
        results.extend(together(value));
        call.app.answer(call.number, call.opens, results);
    }

    pub fn fail(self, why: Error) {
        let Tries(call) = self;
        call.app.answer(call.number, false, failure::<T>(why));
    }

    /// As in [`Call::on_cancel`].
    pub fn on_cancel(&self, run: impl FnOnce() + Send + 'static) {
        self.0.on_cancel(run);
    }
}

/// The slots of the value of a `T!`. They are in one record when there would be too many results.
fn together<T: Kind>(value: T) -> Vec<Value> {
    let mut slots = vec![];
    value.write(&mut slots);
    if 1 + Error::SIZE + T::SIZE > MOST_RESULTS && T::SIZE > 1 {
        slots = vec![Value::Record(slots)];
    }
    slots
}

fn failure<T: Kind>(why: Error) -> Vec<Value> {
    let mut results = vec![Value::Bool(true)];
    why.write(&mut results);
    if 1 + Error::SIZE + T::SIZE > MOST_RESULTS && T::SIZE > 1 {
        results.push(Value::Nil);
    } else {
        results.extend(zeros::<T>());
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn only_the_first_answer_counts_and_a_cancel_closes_once() {
        let (said, hears) = channel();
        let app = App::new(move |told| said.send(told).unwrap());
        let mut kept = None;
        let (closed, closes) = channel();
        app.tries::<()>(3, "camera.Camera.open", true, |call| {
            assert_eq!(call.number(), 3);
            let closed = closed.clone();
            call.on_cancel(move || closed.send("closed").unwrap());
            call.done(());
        });
        let good = [
            Value::Bool(false),
            Value::Int(0),
            Value::Nil,
            Value::Text(String::new()),
        ];
        let results = good.to_vec();
        assert_eq!(hears.try_recv(), Ok(Told::Answer { call: 3, results }));
        assert!(app.cancelled(3) && !app.cancelled(3));
        assert_eq!(closes.try_iter().collect::<Vec<_>>(), ["closed"]);
        // Somebody left before the answer.
        app.starts::<i64>(4, "a.A.b", false, |call| kept = Some(call));
        assert!(app.cancelled(4));
        let call = kept.unwrap();
        call.on_cancel(move || closed.send("at once").unwrap());
        call.done(1);
        assert_eq!(closes.try_iter().collect::<Vec<_>>(), ["at once"]);
        assert!(hears.try_recv().is_err());
        // Answered and forgotten, so there's nothing to cancel.
        app.starts::<i64>(5, "a.A.b", false, |call| call.done(7));
        assert!(!app.cancelled(5));
        // What is open when the engine ends is closed too.
        let (closed, closes) = channel();
        app.tries::<()>(6, "a.A.open", true, |call| {
            call.on_cancel(move || closed.send(()).unwrap());
            call.done(());
        });
        app.ended();
        app.ended();
        assert_eq!(closes.try_iter().count(), 1);
    }

    #[test]
    fn a_panic_is_a_failure_without_its_message() {
        let (said, hears) = channel();
        let app = App::new(move |told| said.send(told).unwrap());
        app.tries::<String>(1, "a.A.b", false, |_| panic!("the password is 1234"));
        app.starts::<String>(2, "a.A.c", false, |_| panic!("the password is 1234"));
        app.told("a.A.d", || panic!("the password is 1234"));
        let all: Vec<Told> = hears.try_iter().collect();
        assert_eq!(all.len(), 4);
        assert!(!format!("{all:?}").contains("1234"));
        let Told::Answer { call: 1, results } = &all[1] else {
            panic!("{all:?}");
        };
        assert_eq!(results[..2], [Value::Bool(true), Value::Int(4)]);
    }

    #[test]
    fn a_panic_runs_on_cancel_and_immediate_on_cancel_is_guarded() {
        let (said, hears) = channel();
        let app = App::new(move |told| said.send(told).unwrap());
        let (closed, closes) = channel();
        // `tries` panicking before answering must still run its `on_cancel` cleanup.
        let c1 = closed.clone();
        app.tries::<String>(1, "a.A.b", false, |call| {
            call.on_cancel(move || c1.send("tries").unwrap());
            panic!("boom 1");
        });
        assert_eq!(closes.try_iter().collect::<Vec<_>>(), ["tries"]);
        assert!(!app.cancelled(1));
        let all: Vec<Told> = hears.try_iter().collect();
        assert!(
            all.iter()
                .any(|t| matches!(t, Told::Answer { call: 1, .. }))
        );

        // `starts` panicking before answering must also run its `on_cancel` cleanup.
        let c2 = closed.clone();
        app.starts::<String>(2, "a.A.c", false, |call| {
            call.on_cancel(move || c2.send("starts").unwrap());
            panic!("boom 2");
        });
        assert_eq!(closes.try_iter().collect::<Vec<_>>(), ["starts"]);
        assert!(!app.cancelled(2));

        // A panic inside `on_cancel` during crash cleanup must still send the failure answer.
        app.tries::<String>(3, "a.A.d", false, |call| {
            call.on_cancel(|| panic!("cleanup secret 5678"));
            panic!("boom 3");
        });
        let all: Vec<Told> = hears.try_iter().collect();
        assert!(
            all.iter()
                .any(|t| matches!(t, Told::Answer { call: 3, .. }))
        );
        assert!(!format!("{all:?}").contains("5678"));

        // Immediate `on_cancel` on an already-cancelled call must catch panics.
        let mut kept = None;
        app.starts::<i64>(4, "a.A.e", false, |call| kept = Some(call));
        assert!(app.cancelled(4));
        let call = kept.unwrap();
        call.on_cancel(|| panic!("late secret 9999"));
        let all: Vec<Told> = hears.try_iter().collect();
        assert!(all.iter().any(|t| matches!(t, Told::Trouble(_))));
        assert!(!format!("{all:?}").contains("9999"));

        // An open handle already answered before a panic stays open until the engine cancels it.
        let c5 = closed.clone();
        app.tries::<()>(5, "a.A.open", true, |call| {
            call.on_cancel(move || c5.send("later").unwrap());
            call.done(());
            panic!("after done");
        });
        assert!(closes.try_recv().is_err());
        assert!(app.cancelled(5));
        assert_eq!(closes.try_iter().collect::<Vec<_>>(), ["later"]);
    }

    #[test]
    fn many_slots_go_into_one_record() {
        type Wide = (i64, (i64, (i64, (i64, i64))));
        let (said, hears) = channel();
        let app = App::new(move |told| said.send(told).unwrap());
        app.tries::<Wide>(1, "a.A.b", false, |call| call.done((1, (2, (3, (4, 5))))));
        app.tries::<Wide>(2, "a.A.b", false, |call| call.fail(Error::Offline));
        let all: Vec<Told> = hears.try_iter().collect();
        for (told, last) in all
            .iter()
            .zip([Value::Record((1..6).map(Value::Int).collect()), Value::Nil])
        {
            let Told::Answer { results, .. } = told else {
                panic!("{told:?}");
            };
            assert_eq!((results.len(), &results[4]), (5, &last));
        }
    }

    impl<A: Kind, B: Kind> Kind for (A, B) {
        const SIZE: usize = A::SIZE + B::SIZE;
        fn read(from: &mut Slots) -> Self {
            (A::read(from), B::read(from))
        }
        fn write(self, to: &mut Vec<Value>) {
            self.0.write(to);
            self.1.write(to);
        }
        fn zeros(to: &mut Vec<Value>) {
            A::zeros(to);
            B::zeros(to);
        }
    }
}
