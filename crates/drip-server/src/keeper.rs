//! Takes releases and changes, and gives phones what follows from them. What it remembers between two requests is only a copy that the log
//! proves each time, so it can stop at any moment, and several can use the same store.
//!
//! The order is always the same: first the parts of a release, then the change in the log, which is the one step that counts, then `state`,
//! then what phones ask for. Whatever is missing after a stop is made again from the log.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use drip_engine::release::{
    Key, MAX_FILE, Name, Verify, encode_next, file_path, packed_file_path, sha256,
};
use drip_release::{Refused, take};

use crate::pack;
use crate::state::{Book, Change, Entry, Landed, Rollout, State, is_app};
use crate::store::{Dated, Store};

/// How often somebody else may be faster before this gives up.
const TRIES: usize = 50;
/// When anybody could read who made which release.
pub const OPEN: &str = "Warning: everybody can read `apps/` in the bucket, with the history of each app\n  Fix: only `files/` and the folder of each app are for everybody";
/// Who does the steps of a plan.
pub const PLAN: &str = "the plan";
/// So many modules are read at once, and are in memory together.
const AT_ONCE: usize = 64;
/// The same for lists and changes, which are small.
const SMALL: usize = 500;
/// An app that came with a higher turn than this would have a list for each of them.
const MAX_TURN: u32 = 1000;
/// Only refresh an existing module's date when it is at least this old (12 hours); `prune` spares anything younger than a day.
pub const REFRESH_AFTER: u64 = 12 * 3_600;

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

    pub(crate) fn path(self, app: &str) -> String {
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
    /// The last book of each app, only so that `state` isn't read each time. The log says each time whether it still counts.
    pub seen: Mutex<BTreeMap<String, Seen>>,
}

pub struct Seen {
    book: Book,
    /// `state` was right when it had this many changes.
    state: u64,
    published: u64,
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

    /// Every change of an app so far. When `state` and the log don't agree, it first mends the one that is wrong.
    pub fn book(&self, app: &str) -> Result<Book> {
        if !is_app(app) {
            return Err(Trouble::Missing(format!("`{app}` isn't the id of an app")));
        }
        // On its own line, so that nobody waits for it from here on.
        let seen = self.seen().get(app).map(|it| it.book.clone());
        if let Some(book) = seen
            && let Some(book) = self.go_on(book)?
        {
            return Ok(book);
        }
        let state = self.store.read(&state_path(app))?;
        let kept = state.as_deref().and_then(Book::read);
        let kept = kept.filter(|it| it.state.app == app);
        if let Some(book) = &kept
            && let Some(book) = self.go_on(book.clone())?
        {
            return Ok(book);
        }
        let book = self.mend(app, state.as_deref(), kept)?;
        let gone = || damaged(&state_path(app));
        self.go_on(book)?.ok_or_else(gone)
    }

    // Public posts must never turn into bucket lookups. Each tick also sees other servers’ releases.
    pub(crate) fn knows(&self, app: &str, release: u64, undone: &BTreeSet<u64>) -> bool {
        self.seen().get(app).is_some_and(|seen| {
            let slips = &seen.book.state.slips;
            (release == 0 || slips.contains_key(&release))
                && undone.iter().all(|n| slips.contains_key(n))
        })
    }

    fn seen(&self) -> MutexGuard<'_, BTreeMap<String, Seen>> {
        self.seen.lock().unwrap_or_else(|it| it.into_inner())
    }

    /// Adds what came later. `None` when the log is another one.
    fn go_on(&self, mut book: Book) -> Result<Option<Book>> {
        let app = book.state.app.clone();
        let path = |number| log_path(&app, number);
        let paths = [path(book.count()), path(book.count() + 1)];
        let mut read = self.store.read_all(&paths)?;
        let mut next = read.pop().flatten();
        // The last change has the SHA-256 of all before it, so this one file proves the rest.
        let last = read.pop().flatten();
        if last.is_none_or(|it| sha256(&it) != book.last()) {
            return Ok(None);
        }
        while let Some(text) = next {
            let at = path(book.count() + 1);
            let text = String::from_utf8_lossy(&text);
            book.add(&text).ok_or_else(|| damaged(&at))?;
            next = self.store.read(&path(book.count() + 1))?;
        }
        let mut seen = self.seen();
        let state = seen.get(&app).map_or(0, |it| it.state);
        let now = book.clone();
        let published = seen.get(&app).map_or(0, |it| it.published);
        seen.insert(
            app,
            Seen {
                book: now,
                state,
                published,
            },
        );
        Ok(Some(book))
    }

    /// `state` has all of these changes now.
    fn state_is_right(&self, book: &Book) {
        if let Some(seen) = self.seen().get_mut(&book.state.app) {
            seen.state = book.count();
        }
    }

    /// Either of the two can be made from the other. What was wrong goes to `damaged`, because a person may still need it.
    fn mend(&self, app: &str, state: Option<&[u8]>, kept: Option<Book>) -> Result<Book> {
        let names = self.store.list(&format!("apps/{app}/log"))?;
        let last = names.iter().filter_map(|it| it.parse::<u64>().ok()).max();
        let last = last.unwrap_or(0);
        if last == 0 && state.is_none() {
            return Err(Trouble::Missing(format!("There is no app {app} here")));
        }
        let paths: Vec<String> = (1..=last).map(|it| log_path(app, it)).collect();
        let mut texts = vec![];
        for some in paths.chunks(SMALL) {
            let all = self.store.read_all(some)?.into_iter();
            texts.extend(
                all.map(|it| String::from_utf8_lossy(&it.unwrap_or_default()).into_owned()),
            );
        }
        let mut log: Option<Book> = None;
        let mut bad = None;
        for (number, text) in (1..).zip(&texts) {
            let good = match &mut log {
                None => {
                    log = Book::new(text).filter(|it| it.state.app == app);
                    log.is_some()
                }
                Some(book) => book.add(text).is_some(),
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
            let at = book.count() as usize;
            book.add(&texts[at]).ok_or_else(|| damaged(&paths[at]))?;
        }
        self.right_log(&book)?;
        let path = state_path(app);
        if state.is_some() {
            self.right(&path, &book.bytes())?;
        } else {
            self.store.replace(&path, &book.bytes())?;
        }
        Ok(book)
    }

    /// Reads all of the log, and mends what isn't as it was.
    fn right_log(&self, book: &Book) -> Result<()> {
        let path = |at: u64| log_path(&book.state.app, at);
        let texts: Vec<(String, &String)> = (1..).map(path).zip(book.texts()).collect();
        for some in texts.chunks(SMALL) {
            let paths: Vec<String> = some.iter().map(|it| it.0.clone()).collect();
            for ((path, text), is) in some.iter().zip(self.store.read_all(&paths)?) {
                if is.as_deref() != Some(text.as_bytes()) {
                    self.right(path, text.as_bytes())?;
                }
            }
        }
        Ok(())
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
        if state.is_ok() {
            self.state_is_right(&book);
        }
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

    pub(crate) fn published(&self, app: &str) -> Option<u64> {
        self.seen()
            .get(app)
            .map(|it| it.published)
            .filter(|n| *n != 0)
    }

    /// Makes the files that phones ask for what they have to be.
    pub fn show(&self, app: &str) -> Result<()> {
        for _ in 0..TRIES {
            let book = self.book(app)?;
            let shown = book.state.shown();
            let path = format!("ext/switches/{app}");
            let bytes = book.state.switches.file();
            // The log is authoritative even if a damaged file exceeds the read limit.
            // A problem publishing switches must never block a release or repair.
            let mut trouble = match self.store.read(&path) {
                Ok(Some(old)) if old == bytes => None,
                _ => self.store.replace(&path, &bytes).err().map(Trouble::Disk),
            };
            let papers: BTreeSet<Part> = shown.values().map(|it| Part::Paper(it.signed)).collect();
            let papers: Vec<Part> = papers.into_iter().collect();
            let signed = self.parts(app, &papers)?;
            let signed: BTreeMap<Part, Result<Vec<u8>>> =
                papers.iter().copied().zip(signed).collect();
            let paths: Vec<String> = shown.keys().cloned().collect();
            let there = self.store.read_all(&paths)?;
            for ((path, it), there) in shown.iter().zip(there) {
                let signed = match &signed[&Part::Paper(it.signed)] {
                    Ok(signed) => signed,
                    Err(why) => {
                        trouble.get_or_insert_with(|| Trouble::Damaged(why.to_string()));
                        continue;
                    }
                };
                let bytes: Vec<u8> = match &it.next {
                    Some((share, rule)) => encode_next(*share, rule, signed),
                    None => signed.clone(),
                };
                if there.as_deref() != Some(&bytes) {
                    self.store.replace(path, &bytes)?;
                }
            }
            // By channel, short name and turn (skipping `<app>/preview/` which is one level deeper).
            let preview_root = format!("{app}/preview");
            let preview_prefix = format!("{preview_root}/");
            for path in self.store.list_deep(app, 2)? {
                if !path.starts_with(&preview_prefix) && !shown.contains_key(&path) {
                    self.store.remove(&path)?;
                }
            }
            for path in self.store.list_deep(&preview_root, 2)? {
                if !shown.contains_key(&path) {
                    self.store.remove(&path)?;
                }
            }
            // Another program may have written something older over it meanwhile, or this one over something newer.
            if self.book(app)?.count() == book.count() {
                if trouble.is_none()
                    && let Some(seen) = self.seen().get_mut(app)
                {
                    seen.published = seen.published.max(book.count());
                }
                return trouble.map_or(Ok(()), Err);
            }
        }
        Err(Trouble::Changed(
            "Too many people change this app at once".into(),
        ))
    }

    /// A part whose bytes are as its name says.
    pub fn part(&self, app: &str, part: Part) -> Result<Vec<u8>> {
        self.parts(app, &[part])?.remove(0)
    }

    /// Several at once, each with what is wrong with it. Only when the store itself can't there are none.
    pub(crate) fn parts(&self, app: &str, parts: &[Part]) -> Result<Vec<Result<Vec<u8>>>> {
        let paths: Vec<String> = parts.iter().map(|it| it.path(app)).collect();
        let all = self.store.read_all(&paths)?;
        let all = parts
            .iter()
            .zip(paths)
            .zip(all)
            .map(|((part, path), bytes)| {
                let bytes = bytes.ok_or_else(|| Trouble::Missing(format!("{path} isn't here")))?;
                let good = sha256(&bytes) == part.name();
                good.then_some(bytes).ok_or_else(|| damaged(&path))
            });
        Ok(all.collect())
    }

    fn part_dated(&self, app: &str, part: Part) -> Result<Dated> {
        self.parts_dated(app, &[part])?.remove(0)
    }

    fn parts_dated(&self, app: &str, parts: &[Part]) -> Result<Vec<Result<Dated>>> {
        let paths: Vec<String> = parts.iter().map(|it| it.path(app)).collect();
        let all = self.store.read_all_dated(&paths)?;
        let all = parts.iter().zip(paths).zip(all).map(|((part, path), got)| {
            let (bytes, modified) =
                got.ok_or_else(|| Trouble::Missing(format!("{path} isn't here")))?;
            let good = sha256(&bytes) == part.name();
            good.then_some((bytes, modified))
                .ok_or_else(|| damaged(&path))
        });
        Ok(all.collect())
    }

    fn is_stale(&self, modified: Option<u64>) -> bool {
        modified.is_none_or(|at| (self.now)().saturating_sub(at) >= REFRESH_AFTER)
    }

    /// Writes `files/<name>.gz` once when packing makes `plain` smaller.
    /// A missing `gzip` binary or incompressible module leaves the plain file alone without error.
    fn put_packed(&self, name: Name, plain: &[u8]) -> Result<()> {
        let packed = match pack::pack(plain) {
            Ok(Some(packed)) => packed,
            Ok(None) => return Ok(()),
            Err(why) => {
                (self.tell)(&format!("`gzip` didn't pack files/{name}: {why}"));
                return Ok(());
            }
        };
        let path = packed_file_path(name);
        if self.store.create(&path, &packed)? {
            return Ok(());
        }
        match self.store.read_dated(&path)? {
            None => {
                self.store.create(&path, &packed)?;
                Ok(())
            }
            Some((existing, modified)) => {
                let good = pack::gunzip(&existing, MAX_FILE as usize)
                    .ok()
                    .is_some_and(|unpacked| sha256(&unpacked) == name);
                if !good {
                    self.right(&path, &packed)
                } else if self.is_stale(modified) {
                    self.store.touch(&path, &existing).map_err(touch_failed)
                } else {
                    Ok(())
                }
            }
        }
    }

    /// Refreshes `files/<name>.gz`'s date together with its plain file when present and stale.
    fn touch_packed(&self, name: Name) -> Result<()> {
        let path = packed_file_path(name);
        if let Some((packed, modified)) = self.store.read_dated(&path)?
            && self.is_stale(modified)
        {
            self.store.touch(&path, &packed).map_err(touch_failed)?;
        }
        Ok(())
    }

    /// Keeps a part, before the release that it belongs to. A damaged one gets right again this way.
    pub fn put(&self, app: &str, part: Part, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_FILE as usize || sha256(bytes) != part.name() {
            let why = format!("These bytes aren't {}", part.name());
            return Err(Trouble::Refused(why));
        }
        let path = part.path(app);
        if self.store.create(&path, bytes)? {
            if let Part::File(name) = part {
                self.put_packed(name, bytes)?;
            }
            return Ok(());
        }
        match self.part_dated(app, part) {
            Err(Trouble::Damaged(_)) => {
                self.right(&path, bytes)?;
                if let Part::File(name) = part {
                    self.put_packed(name, bytes)?;
                }
                Ok(())
            }
            Ok((_, modified)) => {
                // Refresh the date of an existing module only when it is at least 12 hours old.
                if let Part::File(name) = part {
                    if self.is_stale(modified) {
                        self.store.touch(&path, bytes).map_err(touch_failed)?;
                    }
                    self.put_packed(name, bytes)?;
                }
                Ok(())
            }
            Err(other) => Err(other),
        }
    }

    /// Which of these have to be sent.
    pub fn lacks(&self, app: &str, parts: &BTreeSet<Part>) -> Result<Vec<Part>> {
        let parts: Vec<Part> = parts.iter().copied().collect();
        let mut out = vec![];
        for some in parts.chunks(AT_ONCE) {
            let there = self.parts_dated(app, some)?;
            let mut present_files = vec![];
            for (part, got) in some.iter().zip(there) {
                match got {
                    Ok((bytes, modified)) => {
                        // A release that reuses an old module won't PUT it again; give it a fresh
                        // date here when it is at least 12 hours old so a concurrent `prune` spares it.
                        if let Part::File(name) = *part {
                            if self.is_stale(modified) {
                                self.store
                                    .touch(&part.path(app), &bytes)
                                    .map_err(touch_failed)?;
                            }
                            present_files.push(name);
                        }
                    }
                    Err(_) => out.push(*part),
                }
            }
            if !present_files.is_empty() {
                let gz_paths: Vec<String> = present_files
                    .iter()
                    .map(|name| packed_file_path(*name))
                    .collect();
                let gz_all = self.store.read_all_dated(&gz_paths)?;
                for ((name, gz_path), got) in present_files.into_iter().zip(gz_paths).zip(gz_all) {
                    let Some((packed, modified)) = got else {
                        // A plain file alone (incompressible or no `gzip`) is not missing.
                        continue;
                    };
                    let good = pack::gunzip(&packed, MAX_FILE as usize)
                        .ok()
                        .is_some_and(|unpacked| sha256(&unpacked) == name);
                    if !good {
                        out.push(Part::File(name));
                    } else if self.is_stale(modified) {
                        self.store.touch(&gz_path, &packed).map_err(touch_failed)?;
                    }
                }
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
        self.take_release(app, signed, None, None)
    }

    /// Takes a release with an optional rollout override (when `drip release --send` passes `--share` or `--for`).
    pub fn take_with(&self, app: &str, signed: &[u8], rollout: Option<Rollout>) -> Result<Done> {
        self.take_release(app, signed, rollout, None)
    }

    /// Takes a preview release and creates or extends its `preview/<slug>` channel atomically.
    pub fn take_preview(&self, app: &str, signed: &[u8], ttl: u64) -> Result<Done> {
        self.take_release(app, signed, None, Some(ttl))
    }

    fn take_release(
        &self,
        app: &str,
        signed: &[u8],
        rollout: Option<Rollout>,
        preview_ttl: Option<u64>,
    ) -> Result<Done> {
        let disk = RefCell::new(None);
        // A new release is compared with the lists of all older ones. They are read together, as soon as somebody asks for one of them: by
        // then the signature was right.
        let olds = RefCell::new(BTreeSet::new());
        let read = RefCell::new(BTreeMap::new());
        let one = |part: Part| {
            if olds.borrow().contains(&part) {
                let all: Vec<Part> = olds.take().into_iter().collect();
                for some in all.chunks(SMALL) {
                    let there = some.iter().copied().zip(self.parts(app, some)?);
                    // One with trouble is asked for alone again, and says it then.
                    let good = there.filter_map(|(part, it)| Some((part, it.ok()?)));
                    read.borrow_mut().extend(good);
                }
            }
            let there = read.borrow().get(&part).cloned();
            there.map_or_else(|| self.part(app, part), Ok)
        };
        let part = |part| {
            one(part).map_err(|why| {
                let text = why.to_string();
                if let Trouble::Disk(error) = why {
                    *disk.borrow_mut() = Some(error);
                }
                text
            })
        };
        let touched = RefCell::new(BTreeSet::new());
        let file_part = |name: Name| {
            let (bytes, modified) = match self.part_dated(app, Part::File(name)) {
                Ok(got) => got,
                Err(why) => {
                    let text = why.to_string();
                    if let Trouble::Disk(error) = why {
                        *disk.borrow_mut() = Some(error);
                    }
                    return Err(text);
                }
            };
            // Also refresh the date right before the log entry is written if it is still at least
            // 12 hours old (for example, if `lacks` ran long ago or was skipped).
            if touched.borrow_mut().insert(name) && self.is_stale(modified) {
                if let Err(error) = self.store.touch(&Part::File(name).path(app), &bytes) {
                    let wrapped = io::Error::new(
                        error.kind(),
                        format!("could not refresh module date before release: {error}"),
                    );
                    let text = Trouble::Disk(io::Error::new(wrapped.kind(), wrapped.to_string()))
                        .to_string();
                    *disk.borrow_mut() = Some(wrapped);
                    return Err(text);
                }
                if let Err(why) = self.touch_packed(name) {
                    let text = why.to_string();
                    if let Trouble::Disk(error) = why {
                        *disk.borrow_mut() = Some(error);
                    }
                    return Err(text);
                }
            }
            Ok(bytes)
        };
        let verify = self.verify.clone();
        let verify: Box<Verify> =
            Box::new(move |key, text, signature| verify(key, text, signature));
        let mut channels = Vec::new();
        let took = self.change(app, |book| {
            let slips = book.state.slips.values();
            let papers = slips.flat_map(|(_, it)| it.papers()).map(Part::Paper);
            *olds.borrow_mut() = papers
                .filter(|it| !read.borrow().contains_key(it))
                .collect();
            let paper = |name| part(Part::Paper(name));
            let took = take(&book.state.known(), signed, &*verify, paper, file_part);
            if let Some(error) = disk.take() {
                return Err(error.into());
            }
            let took = took.map_err(|why| match why {
                Refused::Signature => Trouble::Signature,
                Refused::Later { .. } => Trouble::Changed(why.to_string()),
                Refused::Wrong(why) => Trouble::Refused(why),
            })?;
            Ok(took.map(|it| {
                // Keep the previous share too, before the incoming one replaces it.
                channels = book
                    .state
                    .lands_in(&it.slip)
                    .iter()
                    .map(|name| book.state.channels.get(name).cloned().unwrap_or_default())
                    .collect();
                let landed = Landed {
                    switches: crate::switches::defaults(it.exports),
                    signed: signed.into(),
                    key: it.key,
                    air: it.air,
                    ways_back: it.ways_back,
                    room: it.room,
                    rollout: rollout.clone(),
                    preview_ttl,
                };
                (it.slip.by, Change::Release(Box::new(landed)))
            }))
        });
        // Also when it was here already: whoever sends it again may do so because this stopped too early.
        took.map(|(book, added)| {
            let done = self.done(book);
            if added {
                crate::patches::landed(&*self.store, &done.book.state, &channels, |name| {
                    part(Part::Paper(name))
                });
            }
            done
        })
    }

    /// Does what somebody with a login asks. `seen` is the number of the last change that they have seen: what they said yes to has to be
    /// what happens.
    pub fn ask(&self, app: &str, seen: u64, change: &Change, by: &str) -> Result<Done> {
        if matches!(
            change,
            Change::App { .. }
                | Change::Release(_)
                | Change::Step(_)
                | Change::Begin(_)
                | Change::Bad { .. }
                | Change::Forget(_)
                | Change::Switch(
                    _,
                    crate::switches::Action::Begin | crate::switches::Action::Step
                )
        ) {
            return Err(Trouble::Refused("Nobody can ask for that".into()));
        }
        self.change(app, |book| {
            is_seen(book, seen)?;
            Ok(Some((by.into(), change.clone())))
        })
        .map(|(book, _)| self.done(book))
    }

    /// What a start does first. An older file of the log can be damaged for long before anybody needs it, and as long as `state` still has it
    /// whole it can be made again. So all of them are read once.
    pub fn begin(&self) -> Result<()> {
        for app in self.apps()? {
            if let Err(why) = self.book(&app).and_then(|book| self.right_log(&book)) {
                (self.tell)(&format!("{app}: {why}"));
            }
            if self.store.is_public(&state_path(&app))? {
                (self.tell)(OPEN);
            }
        }
        self.tick()
    }

    /// Does what `due` says, when it still says so with what is there by now.
    pub(crate) fn by_itself(
        &self,
        app: &str,
        by: &str,
        due: impl Fn(&Book) -> Option<Change>,
    ) -> Result<()> {
        let (book, did) = self.change(app, |book| Ok(due(book).map(|it| (by.into(), it))))?;
        if did {
            self.done(book);
        }
        Ok(())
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
        let right = self.seen().get(app).map(|it| it.state);
        if right != Some(book.count()) {
            if self.store.read(&state_path(app))?.as_deref() != Some(&book.bytes()) {
                self.store.replace(&state_path(app), &book.bytes())?;
            }
            self.state_is_right(&book);
        }
        for name in book.state.switches.values.keys() {
            let due = |book: &Book| book.state.switches.due(name, (self.now)());
            if due(&book).is_some() {
                let (book, did) = self.change(app, |book| {
                    Ok(due(book).map(|action| (PLAN.into(), Change::Switch(name.clone(), action))))
                })?;
                if did {
                    self.done(book);
                }
            }
        }
        for name in book.state.ended.keys() {
            let over = |book: &Book| {
                let until = book.state.ended.get(name);
                until
                    .is_some_and(|it| *it <= (self.now)())
                    .then(|| Change::Forget(name.clone()))
            };
            if over(&book).is_some() {
                self.by_itself(app, PLAN, over)?;
            }
        }
        for name in book.state.channels.keys() {
            let expired = |state: &State| {
                state
                    .channels
                    .get(name)
                    .is_some_and(|it| it.expired_at((self.now)()))
            };
            if expired(&book.state) {
                let (book, did) = self.change(app, |book| {
                    Ok(expired(&book.state).then(|| (PLAN.into(), Change::Expire(name.clone()))))
                })?;
                if did {
                    self.done(book);
                }
                continue;
            }
            let begin_due = |state: &State| {
                state
                    .channels
                    .get(name)
                    .is_some_and(|it| it.begin_ready((self.now)()))
            };
            if begin_due(&book.state) {
                let (book, did) = self.change(app, |book| {
                    Ok(begin_due(&book.state).then(|| (PLAN.into(), Change::Begin(name.clone()))))
                })?;
                if did {
                    self.done(book);
                }
                continue;
            }
            let step_due = |state: &State| {
                state
                    .channels
                    .get(name)
                    .is_some_and(|it| it.step_ready((self.now)()))
            };
            if !step_due(&book.state) {
                continue;
            }
            let (book, did) = self.change(app, |book| {
                Ok(step_due(&book.state).then(|| (PLAN.into(), Change::Step(name.clone()))))
            })?;
            if did {
                self.done(book);
            }
        }
        self.show(app)
    }
}

/// Whether nothing was changed since somebody looked.
pub fn is_seen(book: &Book, seen: u64) -> Result<()> {
    if book.count() == seen {
        return Ok(());
    }
    let last = book.entries().next_back().expect("there is one");
    Err(Trouble::Changed(format!(
        "Meanwhile {} has changed something else. Nothing was done. Look again",
        last.by
    )))
}

fn touch_failed(error: io::Error) -> Trouble {
    Trouble::Disk(io::Error::new(
        error.kind(),
        format!("could not refresh module date before release: {error}"),
    ))
}

fn damaged(path: &str) -> Trouble {
    Trouble::Damaged(format!(
        "{path} on the server is damaged. Phones keep getting what they got, and nothing changes until somebody puts a good copy there"
    ))
}
