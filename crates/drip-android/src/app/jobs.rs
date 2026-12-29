//! Runs the blocks of words such as `job Sync(every: 2h) { }` when the phone has time for them. One at a time, because two that fetch the
//! same thing would only take from each other what the phone gives an app in the background. An event from outside, such as a button on a
//! notification, waits for none of them, because the user does.

use super::App;
use crate::engine::Phone;
use crate::values::{Job, Say};
use drip_code::border::{APP, Value};
use drip_engine::live::{End, Out};
use std::collections::{BTreeSet, VecDeque};
use std::time::Duration;

/// How long an event waits for a `main` that isn't over. The user has done something, and a `main` can go on for as long as the app runs.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Jobs {
    waiting: VecDeque<Job>,
    now: Option<Works>,
    woken: Vec<Woken>,
    /// Events that an answer in Drip sent while the app was awake for something, such as `Notices.pressed` when Android told of a button. The app
    /// stays awake for them too.
    sent: Vec<String>,
    /// The task of `main` until it's over. Before that, the scope of a job may not be open yet.
    pub main: Option<u64>,
    /// Whether no other scope is open and no other version is here since the phone heard of the words.
    pub same: bool,
    /// Where the words are that the phone knows. `None` before it heard of them.
    pub known: Option<Vec<(u32, u64)>>,
}

/// The one that runs.
struct Works {
    job: Job,
    /// When it has taken too long.
    ends: Duration,
    /// The scopes that have it, with the start in each. A job in `Account` runs for each one that is open. `None` before it's known.
    left: Option<Vec<(u64, u32)>>,
    task: Option<u64>,
    /// Why it didn't work.
    why: Option<String>,
}

/// An event that Android woke the app for.
struct Woken {
    number: u64,
    /// Until then it waits for `main`, which may open the scopes that an `on` needs.
    begins: Duration,
    ends: Duration,
    event: String,
    /// `None` once each `on` for it has it.
    inputs: Option<Vec<Value>>,
}

impl Jobs {
    pub fn wake(&mut self, news: (u64, String, Vec<Value>), now: Duration, most: Duration) {
        let (number, event, inputs) = news;
        self.woken.push(Woken {
            number,
            begins: now + PATIENCE,
            ends: now + most,
            event,
            inputs: Some(inputs),
        });
    }

    pub fn add(&mut self, job: Job) {
        self.waiting.push_back(job);
    }

    pub fn ends(&self) -> Option<Duration> {
        let now = self.now.iter().map(|it| it.ends);
        let woken = self.woken.iter().map(|it| match it.inputs {
            Some(_) => it.begins.min(it.ends),
            None => it.ends,
        });
        now.chain(woken).min()
    }

    /// What the block of a job says at its end. Nobody else asks for these two.
    pub fn hear(&mut self, effect: &str, inputs: &[Value]) -> bool {
        let is_failure = effect == "word.failed";
        if let (true, Some(works), [Value::Text(why)]) = (is_failure, &mut self.now, inputs) {
            works.why = Some(why.clone());
        }
        is_failure || effect == "word.done"
    }

    pub fn ended(&mut self, task: u64, end: End) {
        if self.main == Some(task) {
            self.main = None;
        }
        let works = self.now.as_mut().filter(|it| it.task == Some(task));
        if let Some(works) = works {
            works.task = None;
            works.why = match end {
                End::Done => works.why.take(),
                End::Bug => Some("a bug".into()),
                _ => Some("its scope is closed".into()),
            };
        }
    }
}

impl App {
    pub fn has_jobs(&self) -> bool {
        let jobs = &self.jobs;
        jobs.now.is_some() || !jobs.waiting.is_empty() || !jobs.woken.is_empty()
    }

    /// Starts something, and gives its task.
    pub(super) fn begins(&mut self, scope: u64, start: u32) -> Option<u64> {
        let before = self.said.all.len();
        self.live.event(&mut self.said, scope, start, Vec::new());
        match self.said.all.get(before) {
            Some(super::Heard::Out(Out::Began { task, .. })) => Some(*task),
            _ => None,
        }
    }

    /// What an answer in Drip sends goes to everyone who hears it, as from native code.
    pub(super) fn sent(&mut self, event: &str, inputs: Vec<Value>) {
        if (self.jobs.now.is_some() || !self.jobs.woken.is_empty())
            && !self.jobs.sent.iter().any(|it| it == event)
        {
            self.jobs.sent.push(event.into());
        }
        self.happened(event, inputs);
    }

    /// Whether an `on` at the top of a file still runs for this event.
    fn hears_still(&self, event: &str) -> bool {
        let starts = self.hears.events.get(event);
        starts.is_some_and(|all| all.iter().any(|it| self.live.is_on(APP, *it)))
    }

    /// A plugin plans what the app has now. One that is gone from the app would wake it for nothing.
    fn tell_words(&mut self, phone: &mut dyn Phone) {
        if self.jobs.main.is_some() || std::mem::replace(&mut self.jobs.same, true) {
            return;
        }
        let places = self.live.word_places();
        if self.jobs.known.as_ref() == Some(&places) {
            return;
        }
        let mut words = self.live.words(&mut self.said);
        self.settle(phone);
        self.jobs.known = Some(places);
        let mut names = BTreeSet::new();
        words.retain(|it| names.insert(it.name.clone()));
        phone.say(&Say::Words(&words));
    }

    /// Gives the events to the app, and tells of each when nothing runs for it any more. A bug there is told as any other.
    fn wake(&mut self, phone: &mut dyn Phone) {
        for at in 0..self.jobs.woken.len() {
            let woken = &mut self.jobs.woken[at];
            let waits = self.jobs.main.is_some() && self.now.run < woken.begins;
            if let Some(inputs) = woken.inputs.take_if(|_| !waits) {
                let event = woken.event.clone();
                phone.say(&Say::Begins {
                    number: woken.number,
                });
                self.happened(&event, inputs);
                self.settle(phone);
            }
        }
        let mut sent = std::mem::take(&mut self.jobs.sent);
        sent.retain(|it| self.hears_still(it));
        self.jobs.sent = sent;
        for woken in std::mem::take(&mut self.jobs.woken) {
            let runs = woken.inputs.is_some()
                || !self.jobs.sent.is_empty()
                || self.hears_still(&woken.event);
            if runs && self.now.run < woken.ends {
                self.jobs.woken.push(woken);
                continue;
            }
            self.flush(phone);
            phone.say(&Say::Worked {
                number: woken.number,
                why: runs.then_some("it took too long"),
            });
        }
    }

    /// Begins the job that is next, and ends one that takes too long. Comes after all that happened.
    pub fn work(&mut self, phone: &mut dyn Phone) {
        self.tell_words(phone);
        self.wake(phone);
        loop {
            if self.jobs.now.is_none() {
                let Some(job) = self.jobs.waiting.pop_front() else {
                    return;
                };
                self.jobs.now = Some(Works {
                    ends: self.now.run + job.most,
                    job,
                    left: None,
                    task: None,
                    why: None,
                });
            }
            let works = self.jobs.now.as_mut().expect("it was there or began now");
            if self.now.run >= works.ends {
                if let Some(task) = works.task.take() {
                    self.live.stop_event(&mut self.said, task);
                    self.settle(phone);
                }
                self.ends("it took too long", phone);
                continue;
            }
            if works.task.is_some() {
                return;
            }
            if let Some(left) = &mut works.left {
                match left.pop() {
                    Some((scope, start)) => {
                        let task = self.begins(scope, start);
                        self.jobs.now.as_mut().expect("it's still there").task = task;
                        self.settle(phone);
                    }
                    // `wake` looks each time whether they still run.
                    None if !self.jobs.sent.is_empty() => return,
                    None => self.ends("", phone),
                }
                continue;
            }
            if self.jobs.main.is_some() {
                return;
            }
            let words = self.live.words(&mut self.said).into_iter();
            let words = words.filter(|it| it.name == works.job.name);
            let left: Vec<_> = words.filter_map(|it| Some((it.scope, it.start?))).collect();
            if !left.is_empty() {
                works.left = Some(left);
                phone.say(&Say::Begins {
                    number: works.job.number,
                });
            } else {
                self.ends("the app has no such job now", phone);
            }
        }
    }

    /// Whoever asked for it hears of it when nothing can be lost any more: the phone may end the app right after that.
    fn ends(&mut self, why: &str, phone: &mut dyn Phone) {
        self.flush(phone);
        let works = self.jobs.now.take().expect("only the one that runs ends");
        let why = Some(why)
            .filter(|it| !it.is_empty())
            .or(works.why.as_deref());
        phone.say(&Say::Worked {
            number: works.job.number,
            why,
        });
    }
}

#[cfg(test)]
pub mod tests {
    use crate::app::tests::{Runs, module_with};
    use crate::values::{News, read, tests::job};
    use drip_code::border::Value;
    use std::time::Duration;

    const JOBS: &str = r#"
        use more
        state log = ""
        fn say(what: text) { log = "{log}{what} " }
        effect Net { get(path: text) -> text }
        job Slow(every: 2h) {
          say("begins")
          say(Net.get("a"))
        }
        job Quick(every: 1h) { say("quick") }
        job Fails(every: 1h) {
          say("tries")
          return fail("no network")
        }
        job Bug(every: 1h) {
          let all: [int] = []
          say("{all[1]}")
        }
        scope Account(key id: text) {
          job Sync(every: 1h) { say("synced {id}") }
        }
        screen Home() {
          text("log {log}")
          button("In") { Account.open("ada") }
          button("Out") { Account.close() }
        }
        fn main() {
          open(Home())
          wait(1s)
          Account.open("bob")
        }
    "#;
    pub const MORE: &str = "
        pub type Job { name: text, every: duration, run: () -> nil! }
        pub word fn job(name: text, every: duration, run: () -> nil!) -> Job { Job { name, every, run } }
    ";

    fn asks(runs: &mut Runs, number: u64, name: &str) {
        let news: News = read(&job(number, &format!("main.{name}"), 60_000)).unwrap();
        runs.hear(news);
        runs.wait(0);
    }

    fn worked(runs: &mut Runs) -> Vec<(u64, Option<String>)> {
        std::mem::take(&mut runs.phone.worked)
    }

    fn failed(number: u64, why: &str) -> (u64, Option<String>) {
        (number, Some(why.into()))
    }

    #[test]
    fn one_job_at_a_time() {
        let mut runs = Runs::of(&module_with(JOBS, MORE));
        runs.wait(1_000);
        asks(&mut runs, 1, "Slow");
        asks(&mut runs, 2, "Quick");
        assert!(runs.shows("log begins "), "the other one waits");
        assert_eq!(runs.phone.begun, [1]);
        assert_eq!(worked(&mut runs), []);
        runs.answers("main.Net.get", &[Value::Text("news".into())]);
        runs.wait(0);
        assert!(runs.shows("log begins news quick "));
        assert_eq!(worked(&mut runs), [(1, None), (2, None)]);
        assert_eq!(runs.phone.begun, [1, 2]);
        assert!(!runs.app.has_jobs());
    }

    #[test]
    fn why_a_job_did_not_work() {
        let mut runs = Runs::of(&module_with(JOBS, MORE));
        runs.wait(1_000);
        asks(&mut runs, 1, "Fails");
        asks(&mut runs, 2, "Bug");
        asks(&mut runs, 3, "Quick");
        let bug = failed(2, "a bug");
        assert_eq!(worked(&mut runs), [failed(1, "no network"), bug, (3, None)]);
        assert!(runs.shows("log tries quick "));
        assert_eq!(
            runs.phone.troubles.len(),
            1,
            "the bug itself goes the usual way"
        );
    }

    #[test]
    fn a_job_that_takes_too_long_ends() {
        let mut runs = Runs::of(&module_with(JOBS, MORE));
        runs.wait(1_000);
        asks(&mut runs, 1, "Slow");
        runs.wait(59_999);
        assert_eq!(worked(&mut runs), []);
        runs.wait(1);
        assert_eq!(worked(&mut runs), [failed(1, "it took too long")]);
        assert_eq!(runs.phone.cancelled.len(), 1);
        // What it did before its last pause stays, and the next one has all its time.
        assert!(runs.shows("log begins "));
        asks(&mut runs, 2, "Quick");
        assert_eq!(worked(&mut runs), [(2, None)]);
    }

    fn wakes(runs: &mut Runs, number: u64, event: &str) {
        runs.hear(News::Wakes {
            number,
            most: Duration::from_secs(60),
            event: format!("main.Bell.{event}"),
            inputs: vec![Value::Text(format!("{number}"))],
        });
        runs.wait(0);
    }

    #[test]
    fn an_event_that_wakes_the_app() {
        const EVENTS: &str = r#"
            use more
            effect Net { get(path: text) -> text }
            effect Bell { on pressed: text  on nobody: text  on bad: text }
            saved log = ""
            fn say(what: text) { log = "{log}{what} " }
            on Bell.pressed { what =>
              say("begins {what}")
              say(Net.get("a"))
            }
            on Bell.bad { what =>
              let all: [int] = []
              say("{all[1]}")
            }
            job Slow(every: 2h) { wait(1m) }
            screen Home() { text("log {log}") }
            fn main() {
              open(Home())
              wait(WAITS)
              say("main")
            }
        "#;
        let app = |waits: &str| Runs::of(&module_with(&EVENTS.replace("WAITS", waits), MORE));
        let mut runs = app("1s");
        wakes(&mut runs, 1, "pressed");
        wakes(&mut runs, 2, "pressed");
        assert!(runs.app.has_jobs() && runs.shows("log "));
        runs.wait(1_000);
        assert!(runs.shows("log main begins 1 "), "one after the other");
        assert_eq!(worked(&mut runs), []);
        runs.answers("main.Net.get", &[Value::Text("a".into())]);
        assert!(runs.shows("log main begins 1 a begins 2 "));
        runs.answers("main.Net.get", &[Value::Text("b".into())]);
        runs.wait(0);
        assert_eq!(worked(&mut runs), [(1, None), (2, None)]);
        // It waits for no job, an app without an `on` for it has nothing to do, and a bug is no reason to come again.
        asks(&mut runs, 3, "Slow");
        wakes(&mut runs, 4, "nobody");
        wakes(&mut runs, 5, "bad");
        assert_eq!(worked(&mut runs), [(4, None), (5, None)]);
        assert_eq!(runs.phone.troubles.len(), 1);
        wakes(&mut runs, 6, "pressed");
        runs.wait(60_000);
        let late = failed(6, "it took too long");
        assert!(worked(&mut runs).contains(&late));
        assert!(!runs.app.has_jobs());
        // A `main` that goes on for ever keeps nobody waiting for long.
        let mut runs = app("9h");
        wakes(&mut runs, 1, "pressed");
        runs.wait(4_999);
        assert!(runs.shows("log "));
        assert_eq!(runs.rests(), Some(Duration::from_millis(1)));
        runs.wait(1);
        assert!(runs.shows("log begins 1 "));
    }

    #[test]
    fn the_app_stays_awake_for_what_an_answer_in_drip_sends() {
        let app = r#"
            use more
            effect Net { get(path: text) -> text }
            state log = ""
            on Notes.pressed { what =>
              log = "{log}begins {what} "
              let got = Net.get("a")
              log = "{log}{got}"
            }
            job Presses(every: 2h) { Notes.ask("job") }
            screen Home() {
              text("log {log}")
              button("Ask") { Notes.ask("tap") }
            }
            fn main() { open(Home()) }
        "#;
        // The event stands before a function on purpose: both are counted in the order of the effect.
        let plugin = r#"
            pub effect Bell { on rang: text }
            pub effect Notes { on pressed: text  ask(what: text) -> nil }
            answer Notes { ask(what: text) -> nil { happen(Notes.pressed, what) } }
            on Bell.rang { what => happen(Notes.pressed, "of {what}") }
        "#;
        let mut runs = Runs::of(&module_with(app, &format!("{MORE}{plugin}")));
        let wakes = |runs: &mut Runs, number: u64| {
            runs.hear(News::Wakes {
                number,
                most: Duration::from_secs(60),
                event: "more.Bell.rang".into(),
                inputs: vec![Value::Text("a bell".into())],
            });
            runs.wait(0);
        };
        wakes(&mut runs, 1);
        assert!(runs.shows("log begins of a bell "));
        assert_eq!(worked(&mut runs), [], "the `on` of the app still runs");
        runs.answers("main.Net.get", &[Value::Text("one ".into())]);
        runs.wait(0);
        assert_eq!(worked(&mut runs), [(1, None)]);
        assert!(runs.shows("log begins of a bell one "));
        asks(&mut runs, 2, "Presses");
        assert_eq!(worked(&mut runs), []);
        runs.answers("main.Net.get", &[Value::Text("two ".into())]);
        runs.wait(0);
        assert_eq!(worked(&mut runs), [(2, None)]);
        // It has no longer than what woke the app.
        wakes(&mut runs, 3);
        runs.wait(60_000);
        assert_eq!(worked(&mut runs), [failed(3, "it took too long")]);
        assert!(!runs.app.has_jobs());
        // Without Android waiting, nobody has to stay awake.
        runs.press("Ask");
        runs.wait(0);
        assert!(!runs.app.has_jobs());
        // It waits for its turn, as the `on` still has the event before.
        assert!(runs.shows("log begins of a bell one begins job two begins of a bell "));
        runs.answers("main.Net.get", &[Value::Text("three ".into())]);
        runs.wait(0);
        let all = "log begins of a bell one begins job two begins of a bell three begins tap ";
        assert!(runs.shows(all));
        assert!(!runs.app.has_jobs());
        assert_eq!(runs.phone.troubles, [""; 0]);
    }

    #[test]
    fn the_phone_hears_which_words_there_are() {
        let mut runs = Runs::of(&module_with(JOBS, MORE));
        assert_eq!(runs.phone.words, [[""; 0]; 0], "`main` isn't over");
        runs.wait(1_000);
        let top = ["main.Slow", "main.Quick", "main.Fails", "main.Bug"];
        let all = [&top[..], &["main.Sync"]].concat();
        assert_eq!(runs.phone.words, std::slice::from_ref(&all));
        // Two accounts have the same job, and the phone plans it once.
        runs.press("In");
        asks(&mut runs, 1, "Quick");
        runs.phone.words.clear();
        runs.press("Out");
        runs.wait(0);
        assert_eq!(runs.phone.words, [top]);
        runs.press("In");
        runs.wait(0);
        assert_eq!(runs.phone.words[1], all);
        asks(&mut runs, 2, "Quick");
        assert_eq!(runs.phone.words.len(), 2, "nothing is told twice");
    }

    #[test]
    fn nothing_is_fetched_for_screens_that_nobody_sees() {
        let text = r#"
            use more
            effect Net { get(path: text) -> text! }
            source news: text = Net.get("news") fresh for 1s
            job Sync(every: 1h) { wait(1m) }
            screen Home() { text("news {news.value ?? "none"}") }
            fn main() { open(Home()) }
        "#;
        let mut runs = Runs::of(&module_with(text, MORE));
        let news = |text: &str| {
            let ok = [Value::Bool(false), Value::Int(0), Value::Nil];
            let end = [Value::Text("".into()), Value::Text(text.into())];
            [&ok[..], &end[..]].concat()
        };
        runs.answers("main.Net.get", &news("one"));
        asks(&mut runs, 1, "Sync");
        runs.hear(News::Leaves);
        let blocks = runs.phone.blocks;
        for _ in 0..5 {
            runs.wait(1_000);
        }
        assert_eq!((runs.phone.calls.len(), runs.phone.blocks), (0, blocks));
        // It isn't woken for a screen either.
        let rests = runs.rests().unwrap();
        assert!(rests > std::time::Duration::from_secs(10), "{rests:?}");
        // What was there comes back at once, and is fetched then because it's old.
        runs.comes_back();
        assert!(runs.shows("news one"));
        runs.answers("main.Net.get", &news("two"));
        assert!(runs.shows("news two"));
    }

    #[test]
    fn a_job_of_a_scope_waits_for_main_and_no_longer() {
        let mut runs = Runs::of(&module_with(JOBS, MORE));
        asks(&mut runs, 1, "Sync");
        assert_eq!(worked(&mut runs), []);
        runs.wait(1_000);
        assert_eq!(worked(&mut runs), [(1, None)]);
        assert!(runs.shows("log synced bob "));
        runs.press("Out");
        asks(&mut runs, 2, "Sync");
        asks(&mut runs, 3, "Never");
        let why = "the app has no such job now";
        assert_eq!(worked(&mut runs), [failed(2, why), failed(3, why)]);
    }

    #[test]
    fn a_cold_job_waits_for_main_past_five_seconds() {
        let text = r#"
            use more
            state log = ""
            fn say(what: text) { log = "{log}{what} " }
            job Top(every: 1h) { say("top") }
            scope Account(key id: text) {
              job Sync(every: 1h) { say("sync-{id}") }
            }
            screen Home() { text("log {log}") }
            fn main() {
              open(Home())
              Account.open("ada")
              wait(10s)
              Account.open("bob")
              say("ready")
            }
        "#;
        let mut runs = Runs::of(&module_with(text, MORE));
        asks(&mut runs, 1, "Top");
        asks(&mut runs, 2, "Sync");
        // Neither top-level nor scoped jobs start while `main` still runs, even past 5 seconds.
        runs.wait(5_000);
        assert!(runs.shows("log "));
        assert_eq!(runs.phone.begun, [] as [u64; 0]);
        assert_eq!(worked(&mut runs), []);
        runs.wait(4_999);
        assert!(runs.shows("log "));
        assert_eq!(runs.phone.begun, [] as [u64; 0]);
        // Once `main` ends, both run in order and see the final state and scope opened by `main`.
        runs.wait(1);
        assert_eq!(worked(&mut runs), [(1, None), (2, None)]);
        assert_eq!(runs.phone.begun, [1, 2]);
        assert!(runs.shows("log ready top sync-bob "));
        assert!(!runs.shows("sync-ada"));
        assert!(!runs.app.has_jobs());
    }

    #[test]
    fn a_cold_job_retries_when_main_outlasts_its_time() {
        let text = r#"
            use more
            state log = ""
            effect Gate { wait_for_job() -> text }
            job Sync(every: 1h) { log = "ran" }
            screen Home() { text("log {log}") }
            fn main() {
              open(Home())
              // Waits on something only the job would produce: must not block forever or overlap.
              log = Gate.wait_for_job()
            }
        "#;
        let mut runs = Runs::of(&module_with(text, MORE));
        let news: News = read(&job(1, "main.Sync", 30_000)).unwrap();
        runs.hear(news);
        runs.wait(0);
        // Past 5s it is still waiting for `main`, never running beside it.
        runs.wait(5_000);
        assert!(runs.shows("log "));
        assert_eq!(runs.phone.begun, [] as [u64; 0]);
        assert_eq!(worked(&mut runs), []);
        runs.wait(24_999);
        assert_eq!(runs.rests(), Some(Duration::from_millis(1)));
        assert_eq!(worked(&mut runs), []);
        // When the job's time runs out, it ends as failed so Android tries it again, without running.
        runs.wait(1);
        assert_eq!(worked(&mut runs), [failed(1, "it took too long")]);
        assert_eq!(runs.phone.begun, [] as [u64; 0]);
        assert!(runs.shows("log "));
        assert!(!runs.app.has_jobs());
    }
}
