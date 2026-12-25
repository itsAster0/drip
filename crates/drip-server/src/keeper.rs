//! Takes releases and changes, and gives phones what follows from them. It keeps nothing in memory between two requests, so it can stop at
//! any moment, and several can use the same store.
//!
//! The order is always the same: first the parts of a release, then the change in the log, which is the one step that counts, then `state`,
//! then what phones ask for. Whatever is missing after a stop is made again from the log.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::sync::Arc;

use drip_engine::release::{Key, MAX_FILE, Name, Verify, file_path, sha256};
use drip_release::{Refused, take};

use crate::state::{Book, Change, Entry, Landed, State, is_app};
use crate::store::Store;

/// How often somebody else may be faster before this gives up.
const TRIES: usize = 50;
/// Who does the steps of a plan.
pub const PLAN: &str = "the plan";
/// An app that came with a higher turn than this would have a list for each of them.
const MAX_TURN: u32 = 1000;

/// Why something wasn't done.
#[derive(Debug)]
pub enum Trouble {
    /// It isn't here.
    Missing(String),
    /// Nobody with the key of the app signed it.
    Signature,
    /// It doesn't fit what is here, or isn't right.
    Refused(String),
    /// Somebody else was faster, so whoever asked has to look again.
    Changed(String),
    /// A file here isn't what was written. Only a person can say what to do.
    Damaged(String),
    Disk(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Trouble::Disk(error)
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Trouble::Signature => write!(f, "{}", Refused::Signature),
            Trouble::Missing(why)
            | Trouble::Refused(why)
            | Trouble::Changed(why)
            | Trouble::Damaged(why) => write!(f, "{why}"),
            Trouble::Disk(error) => write!(f, "The server can't read or write its files: {error}"),
        }
    }
}

type Result<T, E = Trouble> = std::result::Result<T, E>;

/// A part of a release: a module, which phones ask for, or a paper, which only developers do.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Part {
    File(Name),
    Paper(Name),
}

impl Part {
    fn name(self) -> Name {
        match self {
            Part::File(name) | Part::Paper(name) => name,
        }
    }

    fn path(self, app: &str) -> String {
        match self {
            Part::File(name) => file_path(name),
            Part::Paper(name) => format!("apps/{app}/papers/{name}"),
        }
    }
}

/// What came of a change.
#[derive(Debug)]
pub struct Done {
    pub book: Book,
    /// Phones don't get it yet, for this reason. The program tries again by itself.
    pub late: Option<String>,
}

/// As [`Verify`], for several threads at once.
pub type Check = dyn Fn(&[u8], &[u8], &[u8]) -> bool + Send + Sync;

pub struct Keeper {
    pub store: Box<dyn Store>,
    /// In seconds since 1970.
    pub now: Box<dyn Fn() -> u64 + Send + Sync>,
    pub verify: Arc<Check>,
    /// Tells whoever runs the server. Never a secret.
    pub tell: Box<dyn Fn(&str) + Send + Sync>,
}

fn state_path(app: &str) -> String {
    format!("apps/{app}/state")
}

fn log_path(app: &str, number: u64) -> String {
    format!("apps/{app}/log/{number}")
}

impl Keeper {
    pub fn apps(&self) -> Result<Vec<String>> {
        let names = self.store.list("apps")?;
        Ok(names.into_iter().filter(|it| is_app(it)).collect())
    }

    fn text(&self, path: &str) -> Result<Option<String>> {
        let bytes = self.store.read(path)?;
        Ok(bytes.map(|it| String::from_utf8_lossy(&it).into_owned()))
    }

    /// Every change of an app so far. When `state` and the log don't agree, it first mends the one that is wrong.
    pub fn book(&self, app: &str) -> Result<Book> {
        if !is_app(app) {
            return Err(Trouble::Missing(format!("`{app}` isn't the id of an app")));
        }
        let state = self.store.read(&state_path(app))?;
        let kept = state.as_deref().and_then(Book::read);
        let kept = kept.filter(|it| it.state.app == app);
        let mut fits = false;
        if let Some(book) = &kept {
            // The last change has the SHA-256 of all before it, so this one file proves the rest.
            let last = self.store.read(&log_path(app, book.count()))?;
            fits = last.is_some_and(|it| sha256(&it) == book.last());
        }
        let mut book = match kept {
            Some(book) if fits => book,
            kept => self.mend(app, state.as_deref(), kept)?,
        };
        while let Some(text) = self.text(&log_path(app, book.count() + 1))? {
            let path = log_path(app, book.count() + 1);
            book.add(&text).ok_or_else(|| damaged(&path))?;
        }
        Ok(book)
    }

    /// Either of the two can be made from the other. What was wrong goes to `damaged`, because a person may still need it.
    fn mend(&self, app: &str, state: Option<&[u8]>, kept: Option<Book>) -> Result<Book> {
        let names = self.store.list(&format!("apps/{app}/log"))?;
        let last = names.iter().filter_map(|it| it.parse::<u64>().ok()).max();
        let last = last.unwrap_or(0);
        if last == 0 && state.is_none() {
            return Err(Trouble::Missing(format!("There is no app {app} here")));
        }
        let mut log: Option<Book> = None;
        let mut bad = None;
        for number in 1..=last {
            let text = self.text(&log_path(app, number))?.unwrap_or_default();
            let good = match &mut log {
                None => {
                    log = Book::new(&text).filter(|it| it.state.app == app);
                    log.is_some()
                }
                Some(book) => book.add(&text).is_some(),
            };
            if !good {
                bad = Some(number);
                break;
            }
        }
        let is_start = |a: &Book, b: &Book| b.texts().starts_with(a.texts());
        let mut book = match (log, kept) {
            // Changes that only `state` still has.
            (Some(log), Some(kept)) if is_start(&log, &kept) => kept,
            (Some(log), _) if bad.is_none() => log,
            (None, Some(kept)) => kept,
            _ => return Err(damaged(&log_path(app, bad.unwrap_or(1)))),
        };
        while book.count() < last {
            let path = log_path(app, book.count() + 1);
            let text = self.text(&path)?.unwrap_or_default();
            book.add(&text).ok_or_else(|| damaged(&path))?;
        }
        for (at, text) in book.texts().iter().enumerate() {
            let path = log_path(app, at as u64 + 1);
            self.right(&path, text.as_bytes())?;
        }
        let path = state_path(app);
        if state.is_some() {
            self.right(&path, &book.bytes())?;
        } else {
            self.store.replace(&path, &book.bytes())?;
        }
        Ok(book)
    }

    /// Makes a file what it has to be, and keeps what was there.
    fn right(&self, path: &str, bytes: &[u8]) -> Result<()> {
        let was = self.store.read(path)?;
        if was.as_deref() == Some(bytes) {
            return Ok(());
        }
        if let Some(was) = was {
            let aside = format!("damaged/{}-{}", path.replace('/', "-"), sha256(&was));
            self.store.create(&aside, &was)?;
            (self.tell)(&format!(
                "{path} was damaged. It's right again, and what it held is in {aside}"
            ));
        } else {
            (self.tell)(&format!("{path} was missing. It's there again"));
        }
        Ok(self.store.replace(path, bytes)?)
    }

    /// Adds one change, and says whether there was one. `decide` sees what is there now, and is asked again when somebody else was faster.
    fn change(
        &self,
        app: &str,
        mut decide: impl FnMut(&Book) -> Result<Option<(String, Change)>>,
    ) -> Result<(Book, bool)> {
        for _ in 0..TRIES {
            let mut book = self.book(app)?;
            let Some((by, change)) = decide(&book)? else {
                return Ok((book, false));
            };
            let text = book.next(change.clone(), &by, (self.now)());
            if book.add(&text).is_none() {
                let mut state = book.state.clone();
                let why = state.apply(&change, (self.now)()).err();
                return Err(Trouble::Refused(
                    why.unwrap_or("This change can't be written".into()),
                ));
            }
            if self
                .store
                .create(&log_path(app, book.count()), text.as_bytes())?
            {
                return Ok((book, true));
            }
        }
        Err(Trouble::Changed(
            "Too many people change this app at once. Try again".into(),
        ))
    }

    /// From here on nothing can undo the change, so a failure is only late.
    fn done(&self, book: Book) -> Done {
        let app = &book.state.app;
        let state = self.store.replace(&state_path(app), &book.bytes());
        let late = state.map_err(Trouble::Disk).and_then(|()| self.show(app));
        let late = late.err().map(|it| it.to_string());
        if let Some(why) = &late {
            (self.tell)(&format!(
                "{app}: phones don't get change {} yet: {why}",
                book.count()
            ));
        }
        Done { book, late }
    }

    /// Makes the files that phones ask for what they have to be.
    pub fn show(&self, app: &str) -> Result<()> {
        for _ in 0..TRIES {
            let book = self.book(app)?;
            let shown = book.state.shown();
            // One that can't be given out doesn't keep the others back.
            let mut trouble = None;
            for (path, it) in &shown {
                let signed = match self.part(app, Part::Paper(it.signed)) {
                    Ok(signed) => signed,
                    Err(Trouble::Disk(error)) => return Err(error.into()),
                    Err(why) => {
                        trouble.get_or_insert(why);
                        continue;
                    }
                };
                let bytes: Vec<u8> = it.share.into_iter().chain(signed).collect();
                if self.store.read(path)?.as_deref() != Some(&bytes) {
                    self.store.replace(path, &bytes)?;
                }
            }
            for path in self.phone_files(app)? {
                if !shown.contains_key(&path) {
                    self.store.remove(&path)?;
                }
            }
            // Another program may have written something older over it meanwhile, or this one over something newer.
            if self.book(app)?.count() == book.count() {
                return trouble.map_or(Ok(()), Err);
            }
        }
        Err(Trouble::Changed(
            "Too many people change this app at once".into(),
        ))
    }

    fn phone_files(&self, app: &str) -> Result<Vec<String>> {
        let mut all = vec![];
        for channel in self.store.list(app)? {
            for short_name in self.store.list(&format!("{app}/{channel}"))? {
                let folder = format!("{app}/{channel}/{short_name}");
                let names = self.store.list(&folder)?;
                all.extend(names.iter().map(|it| format!("{folder}/{it}")));
            }
        }
        Ok(all)
    }

    /// A part whose bytes are as its name says.
    pub fn part(&self, app: &str, part: Part) -> Result<Vec<u8>> {
        let path = part.path(app);
        let bytes = self.store.read(&path)?;
        let bytes = bytes.ok_or_else(|| Trouble::Missing(format!("{path} isn't here")))?;
        if sha256(&bytes) != part.name() {
            return Err(damaged(&path));
        }
        Ok(bytes)
    }

    /// Keeps a part, before the release that it belongs to. A damaged one gets right again this way.
    pub fn put(&self, app: &str, part: Part, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_FILE as usize || sha256(bytes) != part.name() {
            let why = format!("These bytes aren't {}", part.name());
            return Err(Trouble::Refused(why));
        }
        let path = part.path(app);
        if self.store.create(&path, bytes)? {
            return Ok(());
        }
        match self.part(app, part) {
            Err(Trouble::Damaged(_)) => self.right(&path, bytes),
            other => other.map(|_| ()),
        }
    }

    /// Which of these have to be sent.
    pub fn lacks(&self, app: &str, parts: &BTreeSet<Part>) -> Result<Vec<Part>> {
        let mut out = vec![];
        for &part in parts {
            match self.part(app, part) {
                Ok(_) => {}
                Err(Trouble::Missing(_) | Trouble::Damaged(_)) => out.push(part),
                Err(other) => return Err(other),
            }
        }
        Ok(out)
    }

    /// Adds an app with its public keys. Later only a release with the second key changes the first one, and nobody the second.
    pub fn add_app(&self, app: &str, key: Key, second: Vec<u8>, by: &str) -> Result<Done> {
        if !is_app(app) || key.turn > MAX_TURN {
            return Err(Trouble::Refused(format!("`{app}` can't be an app here")));
        }
        let change = Change::App {
            app: app.into(),
            key,
            second,
        };
        let first = Entry {
            number: 1,
            after: None,
            at: (self.now)(),
            by: by.into(),
            change,
        };
        let text = first.encode();
        let Some(new) = Book::new(&text) else {
            return Err(Trouble::Refused("These keys can't be read".into()));
        };
        match self.book(app) {
            Err(Trouble::Missing(_)) => {}
            Err(other) => return Err(other),
            Ok(there) => return self.same_app(there, &new),
        }
        if self.store.create(&log_path(app, 1), text.as_bytes())? {
            return Ok(self.done(new));
        }
        self.same_app(self.book(app)?, &new)
    }

    fn same_app(&self, there: Book, new: &Book) -> Result<Done> {
        let keys = |book: &Book| book.entries().next().map(|it| it.change);
        if keys(&there) == keys(new) {
            return Ok(self.done(there));
        }
        Err(Trouble::Refused(format!(
            "{} is here already, with other keys",
            new.state.app
        )))
    }

    /// Takes a release whose parts are here. drip-release decides whether it's right.
    pub fn take(&self, app: &str, signed: &[u8]) -> Result<Done> {
        let disk = RefCell::new(None);
        let part = |part| {
            self.part(app, part).map_err(|why| {
                let text = why.to_string();
                if let Trouble::Disk(error) = why {
                    *disk.borrow_mut() = Some(error);
                }
                text
            })
        };
        let verify = self.verify.clone();
        let verify: Box<Verify> =
            Box::new(move |key, text, signature| verify(key, text, signature));
        let took = self.change(app, |book| {
            let paper = |name| part(Part::Paper(name));
            let file = |name| part(Part::File(name));
            let took = take(&book.state.known(), signed, &*verify, paper, file);
            if let Some(error) = disk.take() {
                return Err(error.into());
            }
            let took = took.map_err(|why| match why {
                Refused::Signature => Trouble::Signature,
                Refused::Later { .. } => Trouble::Changed(why.to_string()),
                Refused::Wrong(why) => Trouble::Refused(why),
            })?;
            Ok(took.map(|it| {
                let landed = Landed {
                    signed: signed.into(),
                    key: it.key,
                    air: it.air,
                    room: it.room,
                };
                (it.slip.by, Change::Release(Box::new(landed)))
            }))
        });
        // Also when it was here already: whoever sends it again may do so because this stopped too early.
        took.map(|(book, _)| self.done(book))
    }

    /// Does what somebody with a login asks. `seen` is the number of the last change that they have seen: what they said yes to has to be
    /// what happens.
    pub fn ask(&self, app: &str, seen: u64, change: &Change, by: &str) -> Result<Done> {
        if matches!(
            change,
            Change::App { .. } | Change::Release(_) | Change::Step(_)
        ) {
            return Err(Trouble::Refused("Nobody can ask for that".into()));
        }
        self.change(app, |book| {
            if book.count() != seen {
                let last = book.entries().next_back().expect("there is one");
                return Err(Trouble::Changed(format!(
                    "Meanwhile {} has changed something else. Nothing was done. Look again",
                    last.by
                )));
            }
            Ok(Some((by.into(), change.clone())))
        })
        .map(|(book, _)| self.done(book))
    }

    /// What a start does first. An older file of the log can be damaged for long before anybody needs it, and as long as `state` still has it
    /// whole it can be made again. So all of them are read once.
    pub fn begin(&self) -> Result<()> {
        for app in self.apps()? {
            let mended = self.book(&app).and_then(|book| {
                let mut all = book.texts().iter().zip(1..);
                all.try_for_each(|(text, at)| self.right(&log_path(&app, at), text.as_bytes()))
            });
            if let Err(why) = mended {
                (self.tell)(&format!("{app}: {why}"));
            }
        }
        self.tick()
    }

    /// Does the steps of plans that are due, one for each channel, and mends what phones ask for. An app with trouble doesn't stop the others.
    pub fn tick(&self) -> Result<()> {
        for app in self.apps()? {
            if let Err(why) = self.tick_app(&app) {
                (self.tell)(&format!("{app}: {why}"));
            }
        }
        Ok(())
    }

    fn tick_app(&self, app: &str) -> Result<()> {
        let book = self.book(app)?;
        // It's behind when something stopped right after a change.
        if self.store.read(&state_path(app))?.as_deref() != Some(&book.bytes()) {
            self.store.replace(&state_path(app), &book.bytes())?;
        }
        let channels: Vec<String> = book.state.channels.into_keys().collect();
        for name in channels {
            let is_due = |state: &State| {
                let due = state.channels.get(&name).and_then(|it| it.due());
                due.is_some_and(|it| it <= (self.now)())
            };
            let (book, did) = self.change(app, |book| {
                Ok(is_due(&book.state).then(|| (PLAN.into(), Change::Step(name.clone()))))
            })?;
            if did {
                self.done(book);
            }
        }
        self.show(app)
    }
}

fn damaged(path: &str) -> Trouble {
    Trouble::Damaged(format!(
        "{path} on the server is damaged. Phones keep getting what they got, and nothing changes until somebody puts a good copy there"
    ))
}
