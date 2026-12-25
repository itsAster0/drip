mod log;

use crate::plugin::all::{All, AllEvents, Mark, Session, Shape, Slots, Tag, Tree, Way, Wide};
use drip_plugin::{App, Call, Error, Image, Map, Tries};
use log::Log;

pub struct AllAnswer {
    app: App,
    log: Log,
}

impl AllAnswer {
    pub fn new(app: App) -> Self {
        AllAnswer { app, log: Log::default() }
    }
}

impl All for AllAnswer {
    fn plain(&mut self, call: Call<Vec<String>>, a: i64, b: f64, c: bool, d: String) {
        // From another thread, and after this function is over.
        std::thread::spawn(move || call.done(vec![a.to_string(), b.to_string(), c.to_string(), d]));
    }

    fn tag(&mut self, call: Call<Tag>, tag: Tag) {
        call.done(tag);
    }

    fn maybe(&mut self, call: Call<Option<i64>>, a: Option<i64>, b: Option<String>, c: Option<Tag>, d: Option<i64>) {
        let all = [a, b.map(|it| it.len() as i64), c.map(|it| it.name.len() as i64), d];
        let sum = all.iter().flatten().sum();
        call.done(all.iter().any(Option::is_some).then_some(sum));
    }

    fn tree(&mut self, call: Tries<Tree>, tree: Tree) {
        call.done(tree);
    }

    fn way(&mut self, call: Tries<Way>, way: Way, many: Vec<Way>) {
        if many.iter().all(|it| *it == way) { call.done(way) } else { call.fail(Error::Full) }
    }

    fn shape(&mut self, call: Tries<Shape>, shape: Shape) {
        AllEvents(self.app.clone()).shaped(shape.clone());
        call.done(shape);
    }

    fn shapes(&mut self, call: Call<Vec<Shape>>, shapes: Vec<Shape>) {
        call.done(shapes);
    }

    fn slots(&mut self, call: Tries<Slots>, slots: Slots) {
        call.done(slots);
    }

    fn wide(&mut self, call: Tries<Wide>, wide: Wide) {
        call.done(wide);
    }

    fn marks(&mut self, call: Call<Map<Mark, i64>>, marks: Map<Mark, i64>, names: Map<String, Shape>) {
        let more = marks.0.into_iter().map(|(mark, it)| (mark, it + names.0.len() as i64));
        call.done(Map(more.collect()));
    }

    fn names(&mut self, call: Tries<Map<String, Shape>>, names: Map<String, Shape>) {
        call.done(names);
    }

    fn picture(&mut self, call: Tries<Image>, image: Image, small: Option<Image>) {
        call.done(small.unwrap_or(image));
    }

    fn secret(&mut self, call: Call<String>, of: String) {
        call.done(of);
    }

    fn fails(&mut self, call: Tries<()>, why: Error) {
        call.fail(why);
    }

    fn fails_wide(&mut self, call: Tries<Shape>, why: Error) {
        call.fail(why);
    }

    fn breaks(&mut self, _: Tries<i64>) {
        panic!("the password is 1234");
    }

    fn open(&mut self, call: Tries<()>, name: String) {
        if name.is_empty() {
            return call.fail(Error::Denied);
        }
        let log = self.log.clone();
        log.add(format!("open {name}"));
        call.on_cancel(move || log.add(format!("close {name}")));
        call.done(());
    }

    fn use_(&mut self, call: Tries<String>, session: Session, for_: String) {
        call.done(format!("{for_} {}", session.number > 0));
    }

    fn told(&mut self, text: String) {
        self.log.add(format!("told {text}"));
        AllEvents(self.app.clone()).heard(text);
        AllEvents(self.app.clone()).done();
    }

    fn log(&mut self, call: Call<Vec<String>>) {
        call.done(self.log.all());
    }

    fn never(&mut self, call: Tries<()>) {
        let log = self.log.clone();
        call.on_cancel(move || log.add("cancel".into()));
        // Kept somewhere, as by a library that never answers.
        std::mem::forget(call);
    }
}

/// Shows the test what it hears.
pub struct LogAnswer;

impl LogAnswer {
    pub fn new(_: App) -> Self {
        println!("the log is ready");
        LogAnswer
    }
}

impl crate::plugin::language::Log for LogAnswer {
    fn said(&mut self, message: String) {
        println!("said {message}");
    }

    fn took(&mut self, name: String, time: i64) {
        // A `wait` counts from the moment that `Clock.now()` gives. What the event did before the `span` is missing here, so only the
        // script can tell whether the wait was long enough.
        println!("{name} took {}", (0..5000).contains(&time));
    }
}
