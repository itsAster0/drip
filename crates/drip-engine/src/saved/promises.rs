//! What every store behind `saved` promises, as tests. The engine's own files pass them, and so does each store that a plugin brings:
//! `tests/stores.rs` has a small one.
//!
//! They stop the app at every step of the disk, take the power away, fill the disk, let a sync fail, clear the cache and damage each
//! byte. For that, the store has to reach its files through [`Disk`](super::Disk). `docs/saved.md` has the promises in words.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use super::format::size_of;
use super::pretend::Rng;
use super::{Batch, Bytes, Changes, Error, Place, Pretend, Saved, Store, ToyVault, Value, Values};

/// Opens a store on the folders of the three places: `Files`, `Device` and `Cache`.
type Open<'a, S> = &'a (dyn Fn([Pretend; 3]) -> Result<S, Error> + Sync);

/// Tries every promise. It takes some seconds, and panics at the first one that isn't kept.
pub fn check<S: Store>(open: impl Fn([Pretend; 3]) -> Result<S, Error> + Sync) {
    any_bytes(&open);
    a_backup_has_only_the_files_of_the_app(&open);
    a_full_disk_loses_nothing(&open);
    clearing_the_cache_needs_no_room(&open);
    no_tap_waits_and_the_first_screen_has_all(&open);
    stopping_at_every_step(&open);
    a_cleared_cache_stays_away_after_a_flush(&open);
    many(100_000, |seed| random_case(&open, seed));
    many(2_000, |seed| the_thread_writes_whole_events(&open, seed));
    damage_is_no_value(&open);
}

fn opened<S: Store>(open: Open<S>, disk: &Pretend) -> S {
    match open(disk.places()) {
        Ok(store) => store,
        Err(error) => panic!("it has to open whatever is on the disk, and said: {error}"),
    }
}

/// Each key with its value, where it is and whether it's private.
pub(super) type State = BTreeMap<Vec<u8>, (Vec<u8>, Place, bool)>;

pub(super) fn state(values: &Values) -> State {
    let mut out = State::new();
    for place in Place::ALL {
        for (key, value) in values.in_place(place) {
            let new = (value.bytes.to_vec(), place, value.private);
            let old = out.insert(key.to_vec(), new);
            assert_eq!(old, None, "a key is in two files");
        }
    }
    assert_eq!(values.size(), size(&out));
    out
}

fn shown(state: &State) -> String {
    let all = state.iter().map(|(k, (v, place, private))| {
        let text = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .trim_end_matches('-')
                .to_string()
        };
        let sealed = if *private { " private" } else { "" };
        format!("{}={} {place:?}{sealed}", text(k), text(v))
    });
    all.collect::<Vec<_>>().join(", ")
}

fn size(state: &State) -> usize {
    state.iter().map(|(k, v)| size_of(k, &v.0)).sum()
}

fn without_cache(state: &State) -> State {
    let kept = state.iter().filter(|(_, value)| value.1 != Place::Cache);
    kept.map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub(super) fn set(key: &str, value: impl AsRef<[u8]>, place: Place) -> (Bytes, Option<Value>) {
    let value = Value {
        bytes: value.as_ref().into(),
        place,
        private: false,
    };
    (key.as_bytes().into(), Some(value))
}

pub(super) fn kept(key: &str, value: impl AsRef<[u8]>) -> Changes {
    Changes::from([set(key, value, Place::Files)])
}

pub(super) fn cached(key: &str, value: impl AsRef<[u8]>) -> Changes {
    Changes::from([set(key, value, Place::Cache)])
}

pub(super) fn part(state: &State, place: Place) -> State {
    let part = state.iter().filter(|(_, value)| value.1 == place);
    part.map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub(super) fn without(values: &Values, prefix: &[u8]) -> Changes {
    let keys = values.under(prefix).map(|(key, _)| key);
    keys.map(|key| (key.clone(), None)).collect()
}

/// The engine's side without its thread, next to a plain list of what may be on the disk.
struct App<'a, S> {
    disk: Pretend,
    open: Open<'a, S>,
    store: S,
    values: Values,
    batch: Batch,
    /// The state after each event since the last flush that went well. An older one must never come back.
    may_be: Vec<State>,
    /// Only a loss of power may bring back one before this.
    written: usize,
    /// `clear_cache` doesn't wait for the events before it, so it may be alone on the disk.
    cleared: Vec<State>,
    /// The phone cleared the cache while the app ran, so any state may be there without it. It comes back when something in
    /// it changes.
    phone_cleared: bool,
    /// The same, before the app started again. It counts until everything is written.
    phone_cleared_before: bool,
    count: usize,
    /// Forgotten, and not saved again since.
    forgotten: Vec<&'static [u8]>,
}

type Step<'a, S> = &'a dyn Fn(&mut App<S>);

const ACCOUNTS: [&str; 3] = ["ann|", "bob|", "app|"];

impl<'a, S: Store> App<'a, S> {
    fn start(disk: &Pretend, open: Open<'a, S>) -> Self {
        disk.world().restart();
        let store = opened(open, disk);
        assert_eq!(store.unread(), 0);
        let values = store.values().clone();
        App {
            disk: disk.clone(),
            may_be: vec![state(&values)],
            open,
            store,
            values,
            batch: Batch::default(),
            written: 0,
            cleared: Vec::new(),
            phone_cleared: false,
            phone_cleared_before: false,
            count: 0,
            forgotten: Vec::new(),
        }
    }

    fn event(&mut self, changes: Changes) {
        for key in changes.keys() {
            self.forgotten.retain(|prefix| !key.starts_with(prefix));
        }
        self.values.apply(&changes);
        self.batch.changes.extend(changes);
        self.may_be.push(state(&self.values));
    }

    fn random_event(&mut self, rng: &mut Rng) {
        let mut changes = Changes::new();
        for _ in 0..=rng.below(4) {
            let account = ACCOUNTS[rng.below(3)];
            let key = format!("{account}{}", rng.below(5));
            if rng.percent(25) {
                changes.insert(key.as_bytes().into(), None);
            } else if let Some((value, place)) = self.values.find(key.as_bytes())
                && rng.percent(20)
            {
                changes.extend([set(&key, value, place)]);
            } else {
                self.count += 1;
                let long = "-".repeat(rng.below(60));
                let value = format!("{account}{}{long}", self.count);
                let (key, mut change) = set(&key, value, Place::ALL[rng.below(3)]);
                // A store only has to say later that it is.
                if let Some(value) = &mut change {
                    value.private = rng.percent(20);
                }
                changes.insert(key, change);
            }
        }
        self.event(changes);
    }

    fn forget(&mut self, prefix: &'static str) {
        let changes = without(&self.values, prefix.as_bytes());
        self.event(changes);
        self.batch.forget = true;
        self.forgotten.push(prefix.as_bytes());
    }

    fn clear_cache(&mut self) {
        self.cleared.extend(self.may_be.iter().map(without_cache));
        let changes = self.values.without_cache();
        self.event(changes);
        self.batch.clear_cache = true;
    }

    fn write(&mut self) -> bool {
        let went_well = self.store.write(&mem::take(&mut self.batch)).is_ok();
        if went_well {
            self.written = self.may_be.len() - 1;
        }
        went_well
    }

    fn flush(&mut self) -> bool {
        let went_well = self.write() & self.store.sync().is_ok();
        if went_well {
            self.may_be = vec![state(&self.values)];
            self.written = 0;
            self.cleared.clear();
            self.phone_cleared_before = false;
            let world = self.disk.world();
            for prefix in &self.forgotten {
                for bytes in world.all_bytes() {
                    let found = bytes.windows(prefix.len()).any(|w| w == *prefix);
                    assert!(!found, "forgotten, but still in a file");
                }
            }
        }
        went_well
    }

    /// The app is gone. Starts it again and looks at what is there.
    fn crash(&mut self, power: bool) {
        self.disk.world().restart();
        // A sync that failed can't be seen after the app has started again: the bytes are there, and the next sync says
        // that all is well. docs/saved.md names this gap, so here such a crash always comes with a loss of power.
        let power = power || self.disk.world().a_sync_failed();
        if power {
            self.disk.world().lose_power();
        }
        let clears = self.disk.world().rng.percent(20);
        if clears {
            self.disk.world().clear_cache();
        }
        let store = opened(self.open, &self.disk);
        let found = state(store.values());
        if clears {
            self.may_be = self.may_be.iter().map(without_cache).collect();
        }
        self.phone_cleared_before |= mem::take(&mut self.phone_cleared);
        let from = if power { 0 } else { self.written };
        let may_miss = self.phone_cleared_before;
        let fits = |s: &State| *s == found || may_miss && without_cache(s) == found;
        let at = self.may_be[from..].iter().rposition(fits);
        if let Some(at) = at {
            // The cache may be gone only until the power goes too: the app removed its file, and crashed before it synced the
            // folder. So the state that still had it stays possible until everything is written.
            let same = self.may_be[from + at] == found;
            self.may_be.truncate(from + at + usize::from(!same));
            self.may_be.push(found);
        } else {
            assert!(
                self.cleared.contains(&found),
                "power {power}: found {}\nbut it may be\n{}",
                shown(&found),
                self.may_be[from..]
                    .iter()
                    .map(shown)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            self.may_be.push(found);
        }
        self.written = self.may_be.len() - 1;
        self.values = store.values().clone();
        self.store = store;
        self.batch = Batch::default();
        // It may have crashed before it forgot.
        self.forgotten.clear();
    }

    /// Whatever happened, saving works from here on.
    fn finish(&mut self) {
        self.store.settle().expect("nothing is in the way any more");
        self.event(kept("app|last", "1"));
        assert!(self.flush());
        self.crash(true);
        assert_eq!(state(&self.values), self.may_be[0]);
        assert_eq!(self.may_be.len(), 1);
    }
}

fn random_case<S: Store>(open: Open<S>, seed: u64) {
    let mut rng = Rng(seed);
    let disk = Pretend::new(rng.bits());
    let mut app = App::start(&disk, open);
    for _ in 0..=rng.below(4) {
        if rng.percent(80) {
            let mut world = disk.world();
            world.left = rng.below(60);
            world.part = rng.below(101);
        }
        // The app can also crash before the writer has settled, but then nothing was written either.
        let _ = app.store.settle();
        for _ in 0..rng.below(20) {
            if rng.percent(15) {
                let mut world = disk.world();
                let more = rng.below(300);
                world.space = match rng.below(2) {
                    0 => usize::MAX,
                    _ => world.all_bytes().iter().map(|b| b.len()).sum::<usize>() / 2 + more,
                };
                world.bad_sync = [0, 0, 30][rng.below(3)];
            }
            if rng.percent(5) {
                disk.world().clear_cache();
                app.phone_cleared = true;
            }
            match rng.below(20) {
                0 => app.forget(ACCOUNTS[rng.below(3)]),
                1 => app.clear_cache(),
                _ => app.random_event(&mut rng),
            }
            match rng.below(10) {
                // Waits for the next one, as while the writer is busy.
                0..=2 => {}
                3 => {
                    app.flush();
                }
                4 => {
                    let _ = app.store.sync();
                }
                _ => {
                    app.write();
                }
            }
            if disk.world().stopped {
                break;
            }
        }
        app.crash(rng.percent(60));
    }
    app.finish();
}

/// A story in which everything happens once: all files, both ways to write them, moving in both directions, forgetting and clearing.
fn story<S: Store>(app: &mut App<S>) {
    let _ = app.store.settle();
    use Place::{Cache, Device, Files};
    let steps: [Step<S>; 16] = [
        &|app| app.event(kept("app|dark", "true")),
        &|app| app.event(cached("ann|marks", "ann|9 and 10")),
        &|app| {
            let all = [
                set("ann|pin", "ann|3", Files),
                set("ann|x", "ann|4", Cache),
                set("ann|seen", "ann|5", Device),
            ];
            app.event(all.into());
        },
        &|app| {
            app.flush();
        },
        &|app| app.event(cached("bob|marks", "bob|".repeat(30))),
        // Goes to another file, and comes back.
        &|app| app.event(kept("ann|marks", "ann|11")),
        &|app| {
            let two = [
                set("ann|pin", "ann|3", Cache),
                set("bob|x", "bob|6", Device),
            ];
            app.event(two.into());
        },
        &|app| {
            let two = [set("ann|pin", "ann|3", Files), set("bob|x", "bob|6", Cache)];
            app.event(two.into());
        },
        &|app| app.event([set("bob|long", "bob|".repeat(45), Device)].into()),
        &|app| app.event([set("bob|long", "bob|".repeat(50), Device)].into()),
        &|app| app.event(cached("bob|marks", "bob|".repeat(35))),
        &|app| app.event(kept("app|note", "n".repeat(200))),
        &|app| app.forget("ann|"),
        &|app| app.event(cached("bob|marks", "bob|8")),
        &|app| app.clear_cache(),
        &|app| {
            let all = Place::ALL.map(|place| set(&format!("bob|{place:?}"), "bob|1", place));
            app.event(all.into());
        },
    ];
    for step in steps {
        step(app);
        app.write();
    }
    app.flush();
}

/// The app and then the phone stop at each step that the store asks of the disk, with a part of that step done.
fn stopping_at_every_step<S: Store>(open: Open<S>) {
    let disk = Pretend::new(0);
    story(&mut App::start(&disk, open));
    let steps = disk.world().steps;
    assert!(
        steps > 10,
        "only {steps} steps: does it write to the disk that it gets?"
    );
    many(steps as u64 + 1, |left| {
        for part in [0, 1, 50, 99, 100] {
            for seed in 0..40 {
                let disk = Pretend::new(seed);
                let mut app = App::start(&disk, open);
                disk.world().left = left as usize;
                disk.world().part = part;
                story(&mut app);
                assert_eq!(disk.world().stopped, (left as usize) < steps);
                app.crash(seed > 0);
                app.finish();
            }
        }
    });
}

/// The app stops at each step of `clear_cache` and starts again. When it has flushed, no loss of power brings the cache back.
fn a_cleared_cache_stays_away_after_a_flush<S: Store>(open: Open<S>) {
    many(20, |left| {
        for part in [0, 100] {
            for seed in 0..40 {
                let disk = Pretend::new(seed);
                let mut app = App::start(&disk, open);
                app.event(cached("ann|marks", "ann|9"));
                app.event(kept("ann|dark", "true"));
                assert!(app.flush());
                app.clear_cache();
                disk.world().left = left as usize;
                disk.world().part = part;
                app.write();
                // The first crash leaves everything that was done, also a name that isn't safe yet.
                app.crash(false);
                app.finish();
            }
        }
    });
}

fn one(changes: Changes) -> Batch {
    Batch {
        changes,
        ..Batch::default()
    }
}

/// Writes this and gives what the next start finds, after a loss of power.
fn after(open: Open<impl Store>, disk: &Pretend, batch: &Batch) -> State {
    let mut store = opened(open, disk);
    store.settle().expect("nothing is in the way");
    store.write(batch).expect("there is room for it");
    store.sync().expect("nothing is in the way");
    drop(store);
    disk.world().lose_power();
    state(opened(open, disk).values())
}

/// Keys and values are bytes and mean nothing. Both can be empty, and a value can be large.
fn any_bytes<S: Store>(open: Open<S>) {
    let all: Vec<u8> = (0..=255).collect();
    let mut changes = Changes::new();
    for (at, place) in Place::ALL.into_iter().enumerate() {
        for (key, bytes) in [
            (vec![at as u8], all.clone()),
            (vec![at as u8, 0], vec![]),
            (all[at..].to_vec(), vec![0; 40]),
            (vec![at as u8; 300], vec![at as u8; 1_000_000]),
        ] {
            let value = Value {
                bytes: bytes.into(),
                place,
                private: at == 1,
            };
            changes.insert(key.into(), Some(value));
        }
    }
    let empty = Value {
        bytes: [][..].into(),
        place: Place::Files,
        private: false,
    };
    changes.insert([][..].into(), Some(empty));
    let mut values = Values::default();
    values.apply(&changes);
    let disk = Pretend::new(0);
    let found = after(open, &disk, &one(changes));
    assert!(found == state(&values), "other bytes came back");
}

/// Another phone gets only the folder of `Files`. It finds what is in it, and saves anew.
fn a_backup_has_only_the_files_of_the_app<S: Store>(open: Open<S>) {
    let disk = Pretend::new(0);
    let all: Changes = Place::ALL.map(|it| set(&format!("{it:?}"), "1", it)).into();
    let whole = after(open, &disk, &one(all.clone()));
    let copy = Pretend::new(0);
    let names = disk.world().file_names();
    for name in names.iter().filter(|it| it.starts_with("files/")) {
        let bytes = disk.world().bytes(name).clone();
        copy.world().put(name, &bytes);
    }
    let store = opened(open, &copy);
    assert_eq!(store.unread(), 0, "a missing folder is no damage");
    assert_eq!(state(store.values()), part(&whole, Place::Files));
    drop(store);
    assert_eq!(after(open, &copy, &one(all)), whole);
}

/// The change stays in memory, and is written once there is room. Clearing the cache makes some.
fn a_full_disk_loses_nothing<S: Store>(open: Open<S>) {
    let disk = Pretend::new(0);
    let mut saved = with(open, &disk);
    let give =
        |saved: &mut Saved, changes| saved.write(changes, false).expect("it isn't too large");
    give(&mut saved, kept("a", "1"));
    give(&mut saved, cached("f", [7; 50_000]));
    saved.flush().expect("there is room");
    let used = disk.world().used();
    disk.world().space = used;
    give(&mut saved, kept("b", vec![1; used]));
    let full = Err(Error::Disk(ErrorKind::StorageFull));
    assert_eq!(saved.flush(), full, "it has to say that the disk is full");
    let there = state(opened(open, &disk).values());
    assert!(there.contains_key(&b"a"[..]) && !there.contains_key(&b"b"[..]));
    // Less than the cache took, so it can't wait with removing that.
    give(&mut saved, [(b"b"[..].into(), None)].into());
    give(&mut saved, kept("c", [1; 5_000]));
    saved.clear_cache();
    assert_eq!(saved.flush(), Ok(()), "clearing the cache makes room");
    drop(saved);
    let saved = with(open, &disk);
    assert_eq!(saved.get(b"c"), Some(&[1; 5_000][..]));
    assert_eq!((saved.get(b"b"), saved.get(b"f")), (None, None));
}

/// The phone asks for that when its disk is full, so the first step has to be the one that makes room.
fn clearing_the_cache_needs_no_room<S: Store>(open: Open<S>) {
    let disk = Pretend::new(0);
    let mut store = opened(open, &disk);
    let there = [kept("a", "1"), cached("f", [7; 50_000])].map(one);
    for batch in &there {
        store.write(batch).expect("there is room");
    }
    store.sync().expect("nothing is in the way");
    let used = disk.world().used();
    disk.world().space = used;
    let mut batch = one([(b"f"[..].into(), None), set("c", [1; 5_000], Place::Files)].into());
    batch.clear_cache = true;
    let result = store.write(&batch);
    result.expect("clearing the cache makes room, before anything else is written");
}

fn with<S: Store>(open: Open<S>, disk: &Pretend) -> Saved {
    Saved::with(opened(open, disk), ToyVault::default()).expect("a thread can start")
}

/// With the engine's thread: a change is there at once while the disk stands still, and the next start has it before anything else. What is
/// private is on the disk only sealed.
fn no_tap_waits_and_the_first_screen_has_all<S: Store>(open: Open<S>) {
    let disk = Pretend::new(0);
    let mut saved = with(open, &disk);
    let secret = |text: String| {
        let value = Value {
            bytes: text.as_bytes().into(),
            place: Place::Files,
            private: true,
        };
        Changes::from([(b"key"[..].into(), Some(value))])
    };
    {
        // The store can't do anything while this is held.
        let _world = disk.world();
        for i in 0..1000 {
            let changes = secret(format!("the secret {i}"));
            saved.write(changes, false).expect("it isn't too large");
        }
        assert_eq!(saved.get(b"key"), Some(&b"the secret 999"[..]));
    }
    drop(saved);
    let saved = with(open, &disk);
    assert_eq!(saved.get(b"key"), Some(&b"the secret 999"[..]));
    assert!(
        saved.is_private(b"key"),
        "the store forgot that it's private"
    );
    let world = disk.world();
    let shown = |bytes: &&[u8]| bytes.windows(10).any(|it| it == b"the secret");
    assert!(!world.all_bytes().iter().any(shown));
}

/// Whatever the thread was doing when everything stops, a whole event is what comes back.
fn the_thread_writes_whole_events<S: Store>(open: Open<S>, seed: u64) {
    let mut rng = Rng(seed);
    let disk = Pretend::new(rng.bits());
    disk.world().left = rng.below(80);
    disk.world().part = rng.below(101);
    let mut saved = with(open, &disk);
    let mut promised = 0;
    let count = 1 + rng.below(40);
    for i in 1..=count {
        let value = i.to_string();
        let changes = [
            set("a", &value, Place::Files),
            set("b", &value, Place::Cache),
            set("c", &value, Place::Device),
        ];
        saved
            .write(changes.into(), false)
            .expect("it isn't too large");
        assert_eq!(saved.get(b"b"), Some(value.as_bytes()));
        if rng.percent(10) && saved.flush().is_ok() {
            promised = i;
        }
    }
    if rng.percent(50) {
        disk.world().stopped = true;
    }
    drop(saved);
    let everything = !disk.world().stopped;
    disk.world().restart();
    disk.world().lose_power();
    let saved = with(open, &disk);
    assert_eq!(saved.get(b"a"), saved.get(b"b"));
    assert_eq!(saved.get(b"a"), saved.get(b"c"));
    let found = saved.get(b"a").map_or(0, |value| {
        let text = str::from_utf8(value).expect("it was a number");
        text.parse().expect("it was a number")
    });
    assert!((promised..=count).contains(&found));
    assert!(!everything || found == count);
}

/// A file as an app leaves it has other bytes, or some of them are gone. Then an older state can come back, or nothing, but each value was
/// there at some time and what one event changed in a place stays together. The other places keep theirs, unless it was a file of `Files`.
/// And saving goes on.
fn damage_is_no_value<S: Store>(open: Open<S>) {
    let disk = Pretend::new(1);
    let mut store = opened(open, &disk);
    store.settle().expect("nothing is in the way");
    let mut values = Values::default();
    let mut states = vec![State::new()];
    for i in 0..12 {
        let (name, value) = (format!("k{}", i % 5), format!("value {i}"));
        let changes = match i % 4 {
            0 => cached(&format!("f{name}"), value),
            2 => [set(&format!("d{name}"), value, Place::Device)].into(),
            3 => [(b"fk0"[..].into(), None), set(&name, value, Place::Files)].into(),
            _ => kept(&name, value),
        };
        values.apply(&changes);
        states.push(state(&values));
        store.write(&one(changes)).expect("nothing is in the way");
    }
    store.sync().expect("nothing is in the way");
    drop(store);
    let names = disk.world().file_names();
    for name in &names {
        let good = disk.world().bytes(name).clone();
        let try_it = |bytes: &[u8]| {
            let copy = Pretend::new(0);
            for other in &names {
                let bytes = disk.world().bytes(other).clone();
                copy.world().put(other, &bytes);
            }
            copy.world().put(name, bytes);
            let found = state(opened(open, &copy).values());
            for (place, folder) in [
                (Place::Files, "files/"),
                (Place::Device, "device/"),
                (Place::Cache, "cache/"),
            ] {
                let found = part(&found, place);
                let touched = name.starts_with("files/") || name.starts_with(folder);
                let last = if touched { &states[..] } else { &states[12..] };
                assert!(
                    last.iter().any(|it| part(it, place) == found),
                    "after damage in `{name}`, {place:?} has {}",
                    shown(&found)
                );
            }
            let mut want = found;
            want.insert(b"new".to_vec(), (b"1".to_vec(), Place::Files, false));
            assert_eq!(after(open, &copy, &one(kept("new", "1"))), want);
        };
        for at in 0..good.len() {
            for with in [1, 0x80, 0xff] {
                let mut bytes = good.clone();
                bytes[at] ^= with;
                try_it(&bytes);
            }
            try_it(&good[..at]);
            let mut bytes = good.clone();
            bytes.remove(at);
            try_it(&bytes);
            bytes.splice(at..at, [good[at], 0]);
            try_it(&bytes);
        }
        let mut rng = Rng(7);
        for _ in 0..if good.is_empty() { 0 } else { 2_000 } {
            let mut bytes = good.clone();
            let from = rng.below(bytes.len());
            let to = from + rng.below(bytes.len() - from + 1);
            match rng.below(3) {
                0 => bytes[from..to].fill(0),
                1 => bytes[from..to].fill_with(|| rng.bits() as u8),
                // The same bytes again, as when a block is written to the wrong place.
                _ => bytes.copy_within(from..to, rng.below(good.len() - (to - from) + 1)),
            }
            try_it(&bytes);
        }
    }
}
/// Runs `case` for each number below `count`, on every core. The number is in the output of one that fails.
pub(crate) fn many(count: u64, case: impl Fn(u64) + Sync) {
    let next = AtomicU64::new(0);
    let cores = thread::available_parallelism().map_or(4, |n| n.get());
    thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= count {
                        return;
                    }
                    let result = panic::catch_unwind(AssertUnwindSafe(|| case(seed)));
                    assert!(result.is_ok(), "case {seed} failed");
                }
            });
        }
    });
}
