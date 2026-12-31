//! The files behind `saved`. Keys and values are bytes here. `docs/saved.md` has the format, and what a crash can lose.
//!
//! [`Saved`] belongs to the engine's thread. It has every value in memory, and hands what changed to a thread that writes.

mod before;
pub(crate) mod disk;
mod files;
mod format;
pub(crate) mod pretend;
pub mod promises;
#[cfg(test)]
pub(crate) mod tests;
mod values;
mod vault;

use std::fmt;
use std::io::{self, ErrorKind};
use std::mem;
use std::ops::Bound;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use before::Before;
pub use before::Since;
pub use disk::{Disk, Folder};
pub use drip_code::Place;
use drip_code::border::Kept;
use files::Files;
use format::size_of;
pub use pretend::{Pretend, World};
use values::Seal;
pub use values::{Batch, Bytes, Changes, Value, Values};
pub use vault::{Opened, ToyVault, Vault};

/// The most that a value may take together with its key.
pub const MAX_VALUE: usize = 1 << 20;
/// The most that all values may take together with their keys. All of them are in memory.
pub const MAX_STORE: usize = 32 << 20;

/// A change is safe from a loss of power at most this long after it was written.
const SYNC_AFTER: Duration = Duration::from_secs(1);
const PIECE: usize = 64 << 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The files are from a release with this version of the format. They stay as they are.
    Newer(u32),
    /// A value would take this many bytes, more than the second number.
    ValueTooLarge(usize, usize),
    /// All values would take this many bytes, more than the other number, the configured total.
    StoreTooLarge(usize, usize),
    /// A value has more lists, maps and enums inside each other than `Value::DEEPEST`.
    TooDeep,
    /// Everything waits for [`Saved::let_go`].
    Held,
    /// The phone's secure store can't seal something private now. It counts as a write that failed.
    Vault,
    /// `StorageFull` when the phone has no space left.
    Disk(ErrorKind),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Disk(error.kind())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Newer(version) => write!(
                f,
                "a newer release of the app wrote the saved values, in version {version} of the format"
            ),
            Error::ValueTooLarge(size, most) => write!(
                f,
                "a saved value takes {size} bytes with its key, and {most} is the most"
            ),
            Error::StoreTooLarge(size, most) => write!(
                f,
                "the saved values take {size} bytes together, and {most} is the most"
            ),
            Error::TooDeep => write!(
                f,
                "a saved value has more than {} lists, maps or enums inside each other",
                drip_code::border::Value::DEEPEST
            ),
            Error::Held => write!(
                f,
                "nothing is saved before the first screen of a new release is there"
            ),
            Error::Vault => write!(f, "the phone's secure store doesn't take a private value"),
            Error::Disk(kind) => write!(f, "the saved values can't be read or written: {kind}"),
        }
    }
}

impl std::error::Error for Error {}

/// Where the values are kept: the engine's files, or what a plugin brings. `docs/saved.md` says what each one promises, and
/// [`promises::check`] tries it.
///
/// It's opened before the app's first screen, and the screen waits for that. From then on it belongs to a thread of its own, so it may
/// take its time, and no tap waits. It keeps all values in memory: the bytes are shared with the engine, so that costs little.
pub trait Store: Send + 'static {
    /// Everything that is there. A private value is sealed, and stays so here. The engine asks this once, at the start.
    fn values(&self) -> &Values;

    /// How many bytes it couldn't read. After a crash that can be what was being written.
    fn unread(&self) -> usize {
        0
    }

    /// Comes once, before the first write. What was read may be from an app that crashed, so a loss of power could still take it. After
    /// this it can't.
    fn settle(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Writes all of `batch` or nothing, as the next start sees it. After an error the next call writes what is missing as well, also
    /// when its own batch is empty.
    fn write(&mut self, batch: &Batch) -> io::Result<()>;

    /// Makes all that was written safe from a loss of power. It comes at most a second after a write.
    fn sync(&mut self) -> io::Result<()>;
}

/// The folder for each [`Place`]. All can be the same one.
pub struct Folders<'a> {
    /// The phone never clears it, and puts it into backups: `filesDir` on Android.
    pub files: &'a Path,
    /// In no backup: `noBackupFilesDir`.
    pub device: &'a Path,
    /// Cleared when the phone is short of space: `cacheDir`.
    pub cache: &'a Path,
}

impl<'a> Folders<'a> {
    /// For a computer, which clears nothing.
    pub fn one(folder: &'a Path) -> Self {
        Folders {
            files: folder,
            device: folder,
            cache: folder,
        }
    }
}

/// What the app read, for a recording of what a user did, and what it reads in a replay. See `docs/replay.md`.
#[derive(Default)]
pub struct Reads {
    /// Since somebody last looked: the `first` of the state, and what was there.
    pub read: Vec<(u32, Option<Kept>)>,
    /// By the name of the state, in this order. For a state that isn't here the files count.
    pub given: Vec<(String, Option<Kept>)>,
}

pub struct Saved {
    /// Nothing when nobody writes down what the user does.
    pub reads: Option<Reads>,
    values: Values,
    most: usize,
    each: usize,
    trim: usize,
    unread: usize,
    /// What waits for the first screen of a new release.
    held: Option<Waits>,
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    /// The writer has something to do.
    work: Condvar,
    /// A flush is done.
    done: Condvar,
}

/// What the writer hasn't got yet.
#[derive(Default)]
struct Waits {
    /// Values from before a bad release, which come before everything else.
    put_back: Changes,
    batch: Batch,
}

impl Waits {
    fn add(&mut self, later: Waits) {
        self.put_back.extend(later.put_back);
        self.batch.add(later.batch);
    }

    fn is_empty(&self) -> bool {
        self.put_back.is_empty() && self.batch.is_empty()
    }
}

#[derive(Default)]
struct Inbox {
    waits: Waits,
    flush: bool,
    flushed: Option<Result<(), Error>>,
    close: bool,
    trouble: Option<Error>,
}

impl Shared {
    /// It's only held for a moment, never while the disk works.
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox
            .lock()
            .expect("nothing panics while it holds this")
    }
}

impl Saved {
    /// Reads everything. Damaged files are no error: see [`Saved::unread`].
    pub fn open(folders: &Folders, vault: impl Vault) -> Result<Self, Error> {
        Self::open_for(folders, vault, Duration::ZERO)
    }

    /// The same, waiting up to `wait` if another process is still releasing the folder lock.
    pub fn open_for(folders: &Folders, vault: impl Vault, wait: Duration) -> Result<Self, Error> {
        let files = Folder::locked_for(folders.files, wait)?;
        let mut device = Folder::new(folders.device)?;
        if device.path() != files.path() {
            device.lock_for(wait)?;
        }
        let cache = Folder::new(folders.cache)?;
        Self::open_on([files, device, cache], vault)
    }

    /// The same for a release. It keeps what a value was before this release first changed it, and puts back what a bad one saved. For a new
    /// release it also [holds](Saved::hold) everything.
    pub fn open_since(
        folders: &Folders,
        vault: impl Vault,
        wait: Duration,
        since: Since,
    ) -> Result<Self, Error> {
        let files = Folder::locked_for(folders.files, wait)?;
        let mut device = Folder::new(folders.device)?;
        if device.path() != files.path() {
            device.lock_for(wait)?;
        }
        let cache = Folder::new(folders.cache)?;
        let old = Folder::new(folders.device)?;
        let store = Files::open([files, device, cache], PIECE)?;
        Self::with_old(store, vault, Some((old, since)))
    }

    /// The same for a test on a computer, whose files are only in memory.
    pub fn in_memory(disk: &Pretend, vault: impl Vault) -> Result<Self, Error> {
        Self::open_on(disk.places(), vault)
    }

    pub(crate) fn open_on(disks: [impl Disk; 3], vault: impl Vault) -> Result<Self, Error> {
        Self::with(Files::open(disks, PIECE)?, vault)
    }

    #[cfg(test)]
    fn open_since_on(disk: &Pretend, vault: impl Vault, since: Since) -> Result<Self, Error> {
        let store = Files::open(disk.places(), PIECE)?;
        Self::with_old(store, vault, Some((disk.folder("device/"), since)))
    }

    /// Keeps the values in another store than the engine's files.
    pub fn with(store: impl Store, vault: impl Vault) -> Result<Self, Error> {
        Self::with_old(store, vault, None::<(Folder, Since)>)
    }

    fn with_old<D: Disk>(
        store: impl Store,
        mut vault: impl Vault,
        old: Option<(D, Since)>,
    ) -> Result<Self, Error> {
        let mut values = store.values().clone();
        values.open_private(&mut vault);
        let is_new = old.as_ref().is_some_and(|it| it.1.is_new);
        let put_back = old.as_ref().map(|(disk, since)| {
            let sealed = before::read_back(disk, since);
            // Half of them would be a mix. The next start tries it again.
            values::opened(sealed, &mut vault).unwrap_or_default()
        });
        let before = old.map(|(disk, since)| Before::new(disk, since));
        let unread = store.unread();
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let seal = Seal::new(vault, store.values(), &values);
        let writer = thread::Builder::new().name("saved".into());
        let writer = writer.spawn(move || run(&theirs, store, seal, before))?;
        let mut saved = Saved {
            reads: None,
            values,
            most: MAX_STORE,
            each: MAX_VALUE,
            trim: MAX_STORE / 8 * 7,
            unread,
            held: is_new.then(Waits::default),
            shared,
            writer: Some(writer),
        };
        saved.give(Waits {
            put_back: put_back.unwrap_or_default(),
            batch: Batch::default(),
        });
        Ok(saved)
    }

    /// How many bytes at the end of the files `open` couldn't read. After a crash that is what was being written. More
    /// than that is damage, and every change from there on is lost.
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// From here on, changes stay in memory until [`Saved::let_go`]. Without that they are gone when the app ends. For a
    /// release that may still be undone: see `Releases::is_new`.
    pub fn hold(&mut self) {
        self.held.get_or_insert_default();
    }

    /// Whether changes are currently held in memory pending [`Saved::let_go`].
    pub(crate) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// The release stays, so what it changed may be written.
    pub fn let_go(&mut self) {
        if let Some(waits) = self.held.take() {
            self.send(waits);
        }
    }

    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        self.values.get(key).map(|value| &**value)
    }

    /// The same, and where it is.
    pub(crate) fn find(&self, key: &[u8]) -> Option<(&[u8], Place)> {
        self.values
            .find(key)
            .map(|(value, place)| (&**value, place))
    }

    #[cfg(test)]
    pub(crate) fn is_cached(&self, key: &[u8]) -> bool {
        self.values.side(Place::Cache).map.contains_key(key)
    }

    /// The first key after this one in this place.
    pub(crate) fn next_in(&self, place: Place, after: &[u8]) -> Option<&Bytes> {
        let from = (Bound::Excluded(after), Bound::Unbounded);
        let mut all = self.values.side(place).map.range::<[u8], _>(from);
        all.next().map(|(key, _)| key)
    }

    /// The first key after this one.
    pub(crate) fn next(&self, after: &[u8]) -> Option<&Bytes> {
        let places = Place::ALL.into_iter();
        places.filter_map(|place| self.next_in(place, after)).min()
    }

    /// Adds the removal of all in `place` that starts with this, and gives how many bytes that takes now.
    pub(crate) fn remove_in(&self, place: Place, prefix: &[u8], changes: &mut Changes) -> usize {
        let from = (Bound::Included(prefix), Bound::Unbounded);
        let all = self.values.side(place).map.range::<[u8], _>(from);
        let all = all.take_while(|(key, _)| key.starts_with(prefix));
        let mut size = 0;
        for (key, value) in all {
            size += size_of(key, value);
            changes.insert(key.clone(), None);
        }
        size
    }

    /// How many bytes all values take with their keys.
    pub fn size(&self) -> usize {
        self.values.size()
    }

    pub(crate) fn cache_size(&self) -> usize {
        self.values.side(Place::Cache).size
    }

    pub(crate) fn device_size(&self) -> usize {
        self.values.side(Place::Device).size
    }

    /// Whether `self.size() + new` could exceed `self.most`, so exact accounting is needed.
    pub(crate) fn near_most(&self, changes: &Changes) -> bool {
        let new: usize = changes
            .iter()
            .filter_map(|(key, change)| Some(size_of(key, &change.as_ref()?.bytes)))
            .sum();
        self.size() + new > self.most
    }

    /// How many bytes in `Place::Device` belong to evictable source answers before and after `changes`.
    pub(crate) fn device_evictable_bytes(
        &self,
        changes: &Changes,
        is_answer: impl Fn(&[u8]) -> bool,
    ) -> (usize, usize) {
        let side = self.values.side(Place::Device);
        let mut before = 0usize;
        for (key, value) in &side.map {
            if is_answer(key) {
                before += size_of(key, value);
            }
        }
        let mut after = before;
        for (key, change) in changes {
            if let Some(old) = side.map.get(key)
                && is_answer(key)
            {
                after -= size_of(key, old);
            }
            if let Some(new) = change
                && new.place == Place::Device
                && is_answer(key)
            {
                after += size_of(key, &new.bytes);
            }
        }
        (before, after)
    }

    pub fn configure(&mut self, s: drip_code::settings::Settings) {
        self.most = s.saved as usize;
        self.each = s.each as usize;
        self.trim = s.trim as usize;
    }

    pub(crate) fn trim_at(&self) -> usize {
        self.trim
    }

    /// Another limit than [`MAX_STORE`], so that a test can reach it.
    pub fn set_most(&mut self, bytes: usize) {
        self.most = bytes;
        self.trim = bytes / 8 * 7;
    }

    /// How many bytes have to go before these changes fit. What makes it smaller is always fine. For a while an eighth more than the limit
    /// is fine too, when that much can be trimmed (`.cache` and `.device` source answers): an event doesn't wait until it's removed. What
    /// can never be trimmed (plain `saved`, plain `saved(in: .device)` and user-edited answers) alone has to be within the limit.
    pub(crate) fn over_with(&self, changes: &Changes, evictable_device: (usize, usize)) -> usize {
        if !self.near_most(changes) {
            return 0;
        }
        let sizes = self.values.size_after(changes);
        let size: usize = sizes.iter().sum();
        let over = size.saturating_sub(self.most);
        let (dev_before, dev_after) = evictable_device;
        let evictable_before = self.cache_size() + dev_before;
        let evictable_after = sizes[Place::Cache as usize] + dev_after;
        let stays = size.saturating_sub(evictable_after);
        let stays_before = self.size().saturating_sub(evictable_before);
        if stays > self.most && stays > stays_before {
            return over;
        }
        if size <= self.size() || over <= evictable_before.min(self.most / 8) {
            return 0;
        }
        over
    }

    /// For tests
    #[cfg(test)]
    pub(crate) fn is_in(&self, place: Place, key: &[u8]) -> bool {
        self.values.side(place).map.contains_key(key)
    }

    /// Whether the value of this key is sealed in the files.
    pub fn is_private(&self, key: &[u8]) -> bool {
        self.values.is_private(key)
    }

    /// Every key that starts with `prefix`, with its value. End the prefix so that `1` doesn't also mean `12`.
    pub fn under(&self, prefix: &[u8]) -> impl Iterator<Item = (&Bytes, &Bytes)> {
        self.values.under(prefix)
    }

    /// Every key that starts with `prefix`, to remove it. Also those of private values that couldn't be opened in this start.
    pub(crate) fn keys(&self, prefix: &[u8]) -> impl Iterator<Item = &Bytes> {
        self.values.keys(prefix)
    }

    /// Takes everything that one event changed. After an error, which is always about a size, nothing has changed. This
    /// doesn't wait for the disk; what goes wrong there is in [`Saved::trouble`]. With `forget`, new files are written, so that
    /// nothing of what these changes remove stays in the old ones. It's gone from the disk after a `flush` that went well.
    pub fn write(&mut self, changes: Changes, forget: bool) -> Result<(), Error> {
        self.write_with_evictable(changes, forget, (0, 0))
    }

    pub(crate) fn write_with_evictable(
        &mut self,
        changes: Changes,
        forget: bool,
        evictable_device: (usize, usize),
    ) -> Result<(), Error> {
        for (key, change) in &changes {
            let size = change.as_ref().map_or(0, |v| size_of(key, &v.bytes));
            if size > self.each && !self.get(key).is_some_and(|old| size <= size_of(key, old)) {
                return Err(Error::ValueTooLarge(size, self.each));
            }
        }
        let over = self.over_with(&changes, evictable_device);
        if over > 0 {
            return Err(Error::StoreTooLarge(self.most + over, self.most));
        }
        self.give_batch(Batch {
            changes,
            forget,
            ..Batch::default()
        });
        Ok(())
    }

    /// Writes values again that are there already, sealed or to another place. No limit is in the way, because they bring nothing new. When
    /// one gets sealed, new files are written, so that it doesn't stay readable in the old ones.
    pub(crate) fn move_as_it_is(&mut self, changes: Changes) {
        let mut all = changes.iter();
        let forget =
            all.any(|(key, it)| it.as_ref().is_some_and(|it| it.private) && !self.is_private(key));
        if !changes.is_empty() {
            self.give_batch(Batch {
                changes,
                forget,
                ..Batch::default()
            });
        }
    }

    /// Removes every value in the cache. It frees space first and needs none for that, so it also works when the phone is full.
    pub fn clear_cache(&mut self) {
        let changes = self.values.without_cache();
        self.give_batch(Batch {
            changes,
            clear_cache: true,
            ..Batch::default()
        });
    }

    fn give_batch(&mut self, batch: Batch) {
        self.give(Waits {
            put_back: Changes::new(),
            batch,
        });
    }

    fn give(&mut self, waits: Waits) {
        self.values.apply(&waits.put_back);
        self.values.apply(&waits.batch.changes);
        match &mut self.held {
            Some(held) => held.add(waits),
            None => self.send(waits),
        }
    }

    fn send(&self, waits: Waits) {
        self.shared.inbox().waits.add(waits);
        self.shared.work.notify_one();
    }

    /// Waits until everything given so far is on the disk, also after a loss of power. After an error nothing that was on
    /// the disk is lost, the rest is still in memory, and the next `write` or `flush` tries all of it again.
    pub fn flush(&mut self) -> Result<(), Error> {
        if self.held.is_some() {
            return Err(Error::Held);
        }
        let mut inbox = self.shared.inbox();
        inbox.flush = true;
        self.shared.work.notify_one();
        loop {
            if let Some(result) = inbox.flushed.take() {
                return result;
            }
            let woken = self.shared.done.wait(inbox);
            inbox = woken.expect("nothing panics while it holds this");
        }
    }

    /// Why the last write failed, or `None` once a later one went well and wrote that too.
    pub fn trouble(&self) -> Option<Error> {
        self.shared.inbox().trouble
    }
}

/// Writes what is left, and waits for it. What is held is gone.
impl Drop for Saved {
    fn drop(&mut self) {
        self.shared.inbox().close = true;
        self.shared.work.notify_one();
        if let Some(writer) = self.writer.take() {
            // It only fails when the writer panicked, and there is nothing left to save then.
            let _ = writer.join();
        }
    }
}

/// The writer's thread.
fn run(
    shared: &Shared,
    mut store: impl Store,
    mut seal: Seal<impl Vault>,
    mut before: Option<Before<impl Disk>>,
) {
    if let Err(error) = store.settle() {
        shared.inbox().trouble = Some(error.into());
    }
    let mut sync_at: Option<Instant> = None;
    // What isn't sealed yet
    let mut waits = Waits::default();
    loop {
        let mut inbox = shared.inbox();
        let due = loop {
            let left = sync_at.map(|at| at.saturating_duration_since(Instant::now()));
            let due = left == Some(Duration::ZERO);
            if due || !inbox.waits.is_empty() || inbox.flush || inbox.close {
                break due;
            }
            let woken = match left {
                Some(left) => shared.work.wait_timeout(inbox, left).map(|w| w.0).ok(),
                None => shared.work.wait(inbox).ok(),
            };
            inbox = woken.expect("nothing panics while it holds this");
        };
        waits.add(mem::take(&mut inbox.waits));
        let flush = mem::take(&mut inbox.flush);
        let close = inbox.close;
        drop(inbox);

        let write = flush || close || !waits.is_empty();
        let mut result = Ok(false);
        if write {
            result = write_all(&mut store, &mut seal, before.as_mut(), &mut waits);
            if result == Ok(true) {
                sync_at.get_or_insert_with(|| Instant::now() + SYNC_AFTER);
            }
        }
        if flush || close || due {
            result = result.and(store.sync().map(|()| false).map_err(Error::from));
            sync_at = None;
        }

        let mut inbox = shared.inbox();
        // A sync that went well says nothing about a write that failed before it.
        if write || result.is_err() {
            inbox.trouble = result.err();
        }
        if flush {
            inbox.flushed = Some(result.map(|_| ()));
            shared.done.notify_one();
        }
        if close {
            return;
        }
    }
}

/// Writes what waits, and says whether that was anything. After an error it waits still, or the store has it.
fn write_all(
    store: &mut impl Store,
    seal: &mut Seal<impl Vault>,
    mut before: Option<&mut Before<impl Disk>>,
    waits: &mut Waits,
) -> Result<bool, Error> {
    if !waits.put_back.is_empty() {
        let put = put_back(store, seal, before.as_deref_mut(), waits);
        if put.is_err() && waits.batch.clear_cache {
            // The phone may be full, and this makes room.
            store.write(&Batch {
                changes: store.values().without_cache(),
                clear_cache: true,
                ..Batch::default()
            })?;
        }
        put?;
    }
    let changes = seal.sealed(&waits.batch.changes).ok_or(Error::Vault)?;
    let batch = Batch {
        changes,
        ..waits.batch
    };
    if let Some(before) = before {
        before.keep(store.values(), &batch)?;
    }
    waits.batch = Batch::default();
    store.write(&batch)?;
    Ok(!batch.is_empty())
}

/// The old values go to the disk first. Only then they leave the file that had them, so an app that ends in between does it again.
fn put_back(
    store: &mut impl Store,
    seal: &mut Seal<impl Vault>,
    before: Option<&mut Before<impl Disk>>,
    waits: &mut Waits,
) -> Result<(), Error> {
    let changes = seal.sealed(&waits.put_back).ok_or(Error::Vault)?;
    let keys = changes.keys().cloned().collect();
    store.write(&Batch {
        changes,
        ..Batch::default()
    })?;
    store.sync()?;
    if let Some(before) = before {
        before.remove(&keys)?;
    }
    waits.put_back.clear();
    Ok(())
}
