pub(crate) mod pretend;

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

use super::files::Files;
use super::format::{Records, VERSION, checksum, header};
use super::values::{Batch, Values};
use super::*;
use pretend::{Pretend, Rng};

/// Small, so that files are often written anew.
const SMALL: usize = 150;

/// Each key with its value and whether it can be fetched again.
type State = BTreeMap<Vec<u8>, (Vec<u8>, bool)>;

fn state(values: &Values) -> State {
    let mut out = State::new();
    for (side, fetched) in [(&values.kept, false), (&values.fetched, true)] {
        for (key, value) in &side.map {
            let old = out.insert(key.to_vec(), (value.to_vec(), fetched));
            assert_eq!(old, None, "a key is in both files");
        }
    }
    assert_eq!(values.size(), size(&out));
    out
}

fn size(state: &State) -> usize {
    state.iter().map(|(k, v)| size_of(k, &v.0)).sum()
}

fn without_fetched(state: &State) -> State {
    let kept = state.iter().filter(|(_, value)| !value.1);
    kept.map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn set(key: &str, value: impl AsRef<[u8]>, fetched: bool) -> (Bytes, Option<Value>) {
    let value = Value {
        bytes: value.as_ref().into(),
        fetched,
        private: false,
    };
    (key.as_bytes().into(), Some(value))
}

fn kept(key: &str, value: impl AsRef<[u8]>) -> Changes {
    Changes::from([set(key, value, false)])
}

fn fetched(key: &str, value: impl AsRef<[u8]>) -> Changes {
    Changes::from([set(key, value, true)])
}

/// The engine's side without its thread, next to a plain list of what may be on the disk.
struct App {
    disk: Pretend,
    files: Files<Pretend>,
    values: Values,
    batch: Batch,
    /// The state after each event since the last flush that went well. An older one must never come back.
    may_be: Vec<State>,
    /// Only a loss of power may bring back one before this.
    written: usize,
    /// `clear_fetched` doesn't wait for the events before it, so it may be alone on the disk.
    cleared: Vec<State>,
    count: usize,
    /// Forgotten, and not saved again since.
    forgotten: Vec<&'static [u8]>,
}

fn without(values: &Values, prefix: &[u8]) -> Changes {
    let keys = values.under(prefix).map(|(key, _)| key);
    keys.map(|key| (key.clone(), None)).collect()
}

fn forget(saved: &mut Saved, prefix: &[u8]) {
    let changes = without(&saved.values, prefix);
    saved.write(changes, true).unwrap();
}

const ACCOUNTS: [&str; 3] = ["ann|", "bob|", "app|"];

impl App {
    fn start(disk: &Pretend) -> Self {
        disk.world().restart();
        let (files, unread) = Files::open(disk.clone(), SMALL).unwrap();
        assert_eq!(unread, 0);
        let values = files.values().clone();
        App {
            disk: disk.clone(),
            may_be: vec![state(&values)],
            files,
            values,
            batch: Batch::default(),
            written: 0,
            cleared: Vec::new(),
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
            } else if let Some((value, is_fetched)) = self.values.find(key.as_bytes())
                && rng.percent(20)
            {
                changes.extend([set(&key, value, is_fetched)]);
            } else {
                self.count += 1;
                let long = "-".repeat(rng.below(60));
                let value = format!("{account}{}{long}", self.count);
                changes.extend([set(&key, value, rng.percent(40))]);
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

    fn clear_fetched(&mut self) {
        self.cleared.extend(self.may_be.iter().map(without_fetched));
        let changes = self.values.without_fetched();
        self.event(changes);
        self.batch.clear_fetched = true;
    }

    fn write(&mut self) -> bool {
        let went_well = self.files.write(&mem::take(&mut self.batch)).is_ok();
        if went_well {
            self.written = self.may_be.len() - 1;
        }
        went_well
    }

    fn flush(&mut self) -> bool {
        let went_well = self.write() & self.files.sync().is_ok();
        if went_well {
            self.may_be = vec![state(&self.values)];
            self.written = 0;
            self.cleared.clear();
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
        let (files, _) = Files::open(self.disk.clone(), SMALL).unwrap();
        let found = state(files.values());
        let from = if power { 0 } else { self.written };
        let at = self.may_be[from..].iter().rposition(|s| *s == found);
        if let Some(at) = at {
            self.may_be.truncate(from + at + 1);
        } else {
            assert!(
                self.cleared.contains(&found),
                "power {power}: found {found:?}\nbut it may be {:?}",
                &self.may_be[from..]
            );
            self.may_be.push(found);
        }
        self.written = self.may_be.len() - 1;
        self.values = files.values().clone();
        self.files = files;
        self.batch = Batch::default();
        // It may have crashed before it forgot.
        self.forgotten.clear();
    }

    /// Whatever happened, saving works from here on.
    fn finish(&mut self) {
        self.files.settle().unwrap();
        self.event(kept("app|last", "1"));
        assert!(self.flush());
        self.crash(true);
        assert_eq!(state(&self.values), self.may_be[0]);
        assert_eq!(self.may_be.len(), 1);
    }
}

fn random_case(seed: u64) {
    let mut rng = Rng(seed);
    let disk = Pretend::new(rng.bits());
    let mut app = App::start(&disk);
    for _ in 0..=rng.below(4) {
        if rng.percent(80) {
            let mut world = disk.world();
            world.left = rng.below(60);
            world.part = rng.below(101);
        }
        // The app can also crash before the writer has settled, but then nothing was written either.
        let _ = app.files.settle();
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
            match rng.below(20) {
                0 => app.forget(ACCOUNTS[rng.below(3)]),
                1 => app.clear_fetched(),
                _ => app.random_event(&mut rng),
            }
            match rng.below(10) {
                // Waits for the next one, as while the writer is busy.
                0..=2 => {}
                3 => {
                    app.flush();
                }
                4 => {
                    let _ = app.files.sync();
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

/// Runs `case` for each number below `count`, on every core. The number is in the output of one that fails.
pub(crate) fn many(count: u64, case: fn(u64)) {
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
                    let result = std::panic::catch_unwind(|| case(seed));
                    assert!(result.is_ok(), "case {seed} failed");
                }
            });
        }
    });
}

#[test]
fn random_events_and_crashes() {
    many(100_000, random_case);
}

/// A story in which everything happens once: both files, both ways to write them, forgetting and clearing.
fn story(app: &mut App) {
    let _ = app.files.settle();
    let steps: [&dyn Fn(&mut App); 12] = [
        &|app| app.event(kept("app|dark", "true")),
        &|app| app.event(fetched("ann|marks", "ann|9 and 10")),
        &|app| {
            let both = [set("ann|pin", "ann|3", false), set("ann|x", "ann|4", true)];
            app.event(both.into());
        },
        &|app| {
            app.flush();
        },
        &|app| app.event(fetched("bob|marks", "bob|".repeat(30))),
        // Goes to the other file.
        &|app| app.event(kept("ann|marks", "ann|11")),
        &|app| app.event(fetched("bob|marks", "bob|".repeat(35))),
        &|app| app.event(kept("app|note", "n".repeat(200))),
        &|app| app.forget("ann|"),
        &|app| app.event(fetched("bob|marks", "bob|8")),
        &|app| app.clear_fetched(),
        &|app| app.event([set("bob|a", "bob|1", true), set("bob|b", "bob|2", false)].into()),
    ];
    for step in steps {
        step(app);
        app.write();
    }
    app.flush();
}

#[test]
fn stopping_at_every_step() {
    let disk = Pretend::new(0);
    story(&mut App::start(&disk));
    let steps = disk.world().steps;
    assert!(steps > 50, "only {steps} steps");
    for left in 0..=steps {
        for part in [0, 1, 50, 99, 100] {
            for seed in 0..40 {
                let disk = Pretend::new(seed);
                let mut app = App::start(&disk);
                disk.world().left = left;
                disk.world().part = part;
                story(&mut app);
                assert_eq!(disk.world().stopped, left < steps);
                app.crash(seed > 0);
                app.finish();
            }
        }
    }
}

/// Files as an app leaves them, without any that were written anew, and the state after each event.
fn some_files() -> (Pretend, Vec<State>) {
    let disk = Pretend::new(1);
    let (mut files, _) = Files::open(disk.clone(), 1 << 20).unwrap();
    let mut values = Values::default();
    let mut states = vec![State::new()];
    let mut batches = Vec::new();
    for i in 0..12 {
        let name = format!("k{}", i % 5);
        let value = format!("value {i}");
        batches.push(match i % 4 {
            0 => fetched(&format!("f{name}"), value),
            3 => [("fk0".as_bytes().into(), None), set(&name, value, false)].into(),
            _ => kept(&name, value),
        });
    }
    for changes in batches {
        values.apply(&changes);
        states.push(state(&values));
        let batch = Batch {
            changes,
            ..Batch::default()
        };
        files.write(&batch).unwrap();
    }
    files.sync().unwrap();
    (disk, states)
}

/// Opens a copy of the disk with other bytes in one file, looks at it, and checks that saving still works.
fn open_damaged(disk: &Pretend, name: &str, bytes: &[u8]) -> State {
    let copy = Pretend::new(0);
    let names = disk.world().file_names();
    for other in names {
        copy.world().put(&other, disk.world().bytes(&other));
    }
    copy.world().put(name, bytes);
    let (mut files, unread) = Files::open(copy.clone(), SMALL).unwrap();
    let found = state(files.values());
    assert!(unread <= bytes.len().max(disk.world().bytes(name).len()));

    files.settle().unwrap();
    let batch = Batch {
        changes: kept("new", "1"),
        ..Batch::default()
    };
    files.write(&batch).unwrap();
    files.sync().unwrap();
    let mut expected = found.clone();
    expected.insert(b"new".to_vec(), (b"1".to_vec(), false));
    let (again, unread) = Files::open(copy, SMALL).unwrap();
    assert_eq!((state(again.values()), unread), (expected, 0));
    found
}

fn part(state: &State, fetched: bool) -> State {
    let part = state.iter().filter(|(_, value)| value.1 == fetched);
    part.map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn check_damaged(disk: &Pretend, states: &[State], name: &str, bytes: &[u8]) {
    let found = open_damaged(disk, name, bytes);
    if name == "saved" {
        assert!(states.contains(&found), "{found:?}");
    } else {
        // Nothing happens to the other file.
        assert_eq!(part(&found, false), part(states.last().unwrap(), false));
        let found = part(&found, true);
        assert!(states.iter().any(|s| part(s, true) == found), "{found:?}");
    }
}

#[test]
fn damage_at_every_place() {
    let (disk, states) = some_files();
    let names = disk.world().file_names();
    assert_eq!(names.len(), 2);
    for name in names {
        let good = disk.world().bytes(&name).clone();
        for at in 0..good.len() {
            for with in [1, 0x80, 0xff, good[at]] {
                let mut bytes = good.clone();
                bytes[at] ^= with;
                check_damaged(&disk, &states, &name, &bytes);
            }
            check_damaged(&disk, &states, &name, &good[..at]);
            let mut bytes = good.clone();
            bytes.remove(at);
            check_damaged(&disk, &states, &name, &bytes);
            bytes.splice(at..at, [good[at], 0]);
            check_damaged(&disk, &states, &name, &bytes);
        }
        let mut rng = Rng(7);
        for _ in 0..5_000 {
            let mut bytes = good.clone();
            for _ in 0..=rng.below(3) {
                let from = rng.below(bytes.len());
                let to = from + rng.below(bytes.len() - from + 1);
                match rng.below(3) {
                    0 => bytes[from..to].fill(0),
                    1 => bytes[from..to].fill_with(|| rng.bits() as u8),
                    // The same bytes again, as when a block is written to the wrong place.
                    _ => bytes.copy_within(from..to, rng.below(good.len() - (to - from) + 1)),
                }
            }
            check_damaged(&disk, &states, &name, &bytes);
        }
    }
}

#[test]
fn damage_keeps_what_comes_before_it() {
    let (disk, states) = some_files();
    let good = disk.world().bytes("saved").clone();
    // The first 16 bytes aren't needed to read the rest.
    assert_eq!(
        open_damaged(&disk, "saved", &[&[0; 16], &good[16..]].concat()),
        states[12]
    );
    let mut records = Records::new(&good).unwrap();
    let mut ends = vec![records.end.size];
    while records.next().is_some() {
        ends.push(records.end.size);
    }
    for (count, pair) in ends.windows(2).enumerate() {
        let mut bytes = good.clone();
        bytes[pair[1] - 1] ^= 1;
        assert_eq!(open_damaged(&disk, "saved", &bytes), states[count]);
    }
}

#[test]
fn a_newer_version_is_refused_and_not_changed() {
    let (disk, _) = some_files();
    let names = disk.world().file_names();
    for name in names {
        let good = disk.world().bytes(&name).clone();
        disk.world().bytes(&name)[..16].copy_from_slice(&header(VERSION + 1));
        let before: Vec<_> = disk.world().all_bytes().concat();
        let steps = disk.world().steps;
        let error = Saved::open_on(disk.clone(), ToyVault::default()).err();
        assert_eq!(error, Some(Error::Newer(VERSION + 1)));
        assert_eq!(disk.world().steps, steps);
        assert_eq!(disk.world().all_bytes().concat(), before);
        *disk.world().bytes(&name) = good;
    }
    assert!(Saved::open_on(disk, ToyVault::default()).is_ok());
}

#[test]
fn the_checksum_is_the_known_one() {
    assert_eq!(checksum(0, b"123456789"), 0x995d_c9bb_df19_39fa);
    let bytes: Vec<u8> = (0..100).collect();
    for at in 0..100 {
        let (a, b) = bytes.split_at(at);
        assert_eq!(checksum(checksum(0, a), b), checksum(0, &bytes));
    }
}

/// With the thread: whatever it was doing when everything stops, a whole event is what comes back.
#[test]
fn the_thread_writes_whole_events() {
    many(2_000, |seed| {
        let mut rng = Rng(seed);
        let disk = Pretend::new(rng.bits());
        disk.world().left = rng.below(80);
        disk.world().part = rng.below(101);
        let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
        let mut promised = 0;
        let count = 1 + rng.below(40);
        for i in 1..=count {
            let value = i.to_string();
            let changes = [set("a", &value, false), set("b", &value, true)];
            saved.write(changes.into(), false).unwrap();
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
        let saved = Saved::open_on(disk, ToyVault::default()).unwrap();
        assert_eq!(saved.get(b"a"), saved.get(b"b"));
        let found = saved.get(b"a").map_or(0, |value| {
            let text = str::from_utf8(value).unwrap();
            text.parse().unwrap()
        });
        assert!((promised..=count).contains(&found));
        assert!(!everything || found == count);
    });
}

/// While a new release hasn't shown its first screen, only the memory knows what it saves.
#[test]
fn held_values_reach_the_disk_only_once_they_may() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    let before = [set("a|x", "1", false), set("a|f", "2", true)];
    saved.write(before.into(), false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let change = |saved: &mut Saved| {
        saved.write(kept("b", "3"), false).unwrap();
        assert_eq!(saved.get(b"b"), Some(&b"3"[..]));
        saved.clear_fetched();
        assert_eq!(saved.get(b"a|f"), None);
        forget(saved, b"a|");
        assert_eq!(saved.get(b"a|x"), None);
        saved.write(kept("a|x", "4"), false).unwrap();
    };

    // The release never shows a screen. Not even closing the app writes anything.
    let bytes = disk.world().all_bytes().concat();
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    saved.hold();
    change(&mut saved);
    assert_eq!(saved.flush(), Err(Error::Held));
    drop(saved);
    assert_eq!(disk.world().all_bytes().concat(), bytes);

    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"a|x"), Some(&b"1"[..]));
    saved.hold();
    change(&mut saved);
    saved.let_go();
    assert_eq!(saved.get(b"a|x"), Some(&b"4"[..]));
    saved.flush().unwrap();
    drop(saved);
    let (files, _) = Files::open(disk, SMALL).unwrap();
    let expected: Changes = [set("a|x", "4", false), set("b", "3", false)].into();
    let mut values = Values::default();
    values.apply(&expected);
    assert_eq!(*files.values(), values);
}

#[test]
fn write_does_not_wait_for_the_disk() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    {
        // The writer can't do anything while this is held.
        let _world = disk.world();
        for i in 0..1000 {
            saved.write(kept("a", i.to_string()), false).unwrap();
        }
        assert_eq!(saved.trouble(), None);
    }
    saved.flush().unwrap();
    assert!(disk.world().bytes("saved").len() < 1000);
}

#[test]
fn a_change_is_synced_without_a_flush() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    saved.write(kept("a", "1"), false).unwrap();
    saved.flush().unwrap();
    saved.write(kept("a", "a later value"), false).unwrap();
    let start = Instant::now();
    let is_safe = || {
        let world = disk.world();
        let all = world.all_bytes();
        all.iter().all(|b| b.windows(7).any(|w| w == b"a later"))
    };
    while !is_safe() {
        assert!(start.elapsed() < SYNC_AFTER * 20);
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_full_disk_loses_nothing() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    saved.write(kept("a", "1"), false).unwrap();
    saved.write(fetched("f", [7; 5000]), false).unwrap();
    saved.flush().unwrap();

    let full = Error::Disk(ErrorKind::StorageFull);
    disk.world().space = 5200;
    saved.write(kept("b", [1; 1000]), false).unwrap();
    assert_eq!(saved.flush(), Err(full));
    assert_eq!(saved.trouble(), Some(full));
    let (files, _) = Files::open(disk.clone(), PIECE).unwrap();
    assert_eq!(files.values().get(b"a").map(|v| &**v), Some(&b"1"[..]));
    assert_eq!(files.values().get(b"b"), None);

    // Clearing what can be fetched again makes room, and then `b` is written too.
    saved.clear_fetched();
    saved.flush().unwrap();
    assert_eq!(saved.trouble(), None);
    drop(saved);
    let saved = Saved::open_on(disk, ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"a"), Some(&b"1"[..]));
    assert_eq!(saved.get(b"b"), Some(&[1; 1000][..]));
    assert_eq!(saved.get(b"f"), None);
}

#[test]
fn sizes_have_a_limit() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    let most = MAX_VALUE - size_of(b"00", b"");
    let mut two = kept("00", vec![0; most + 1]);
    two.extend(kept("small", "1"));
    assert_eq!(
        saved.write(two, false),
        Err(Error::ValueTooLarge(MAX_VALUE + 1))
    );
    assert_eq!(saved.get(b"small"), None);

    let count = MAX_STORE / MAX_VALUE;
    for i in 0..count {
        saved
            .write(kept(&format!("{i:02}"), vec![0; most]), false)
            .unwrap();
    }
    let mut more = kept("small", "1");
    let size = MAX_STORE + size_of(b"small", b"1");
    assert_eq!(
        saved.write(more.clone(), false),
        Err(Error::StoreTooLarge(size, MAX_STORE))
    );
    assert_eq!(saved.get(b"small"), None);
    // The same event has room when it also removes something.
    more.insert(b"00"[..].into(), None);
    saved.write(more, false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let saved = Saved::open_on(disk, ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"small"), Some(&b"1"[..]));
    assert_eq!(saved.get(b"00"), None);
}

/// A folder of its own on the real disk, which goes away at the end.
struct RealFolder(std::path::PathBuf);

impl RealFolder {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("drip-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&path);
        RealFolder(path)
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for RealFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn on_a_real_disk() {
    let folder = RealFolder::new("saved");
    let mut saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
    saved.write(kept("1|a", "one"), false).unwrap();
    saved.write(fetched("1|b", "two"), false).unwrap();
    saved.write(kept("12|a", "three"), false).unwrap();
    drop(saved);

    let mut saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
    assert_eq!(saved.unread(), 0);
    assert_eq!(saved.get(b"1|a"), Some(&b"one"[..]));
    assert_eq!(saved.get(b"1|b"), Some(&b"two"[..]));
    forget(&mut saved, b"1|");
    saved.flush().unwrap();
    assert_eq!(folder.names(), ["saved"]);
    let bytes = fs::read(folder.0.join("saved")).unwrap();
    assert!(!bytes.windows(2).any(|w| w == b"1|"));
    drop(saved);

    let saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"1|a"), None);
    assert_eq!(saved.get(b"12|a"), Some(&b"three"[..]));
}

/// `cargo test --release -p drip-engine measure -- --ignored --nocapture`
#[test]
#[ignore = "it only measures"]
fn measure() {
    fn show(name: &str, mut times: Vec<Duration>) {
        times.sort();
        let at = |part: usize| times[(times.len() - 1) * part / 1000];
        println!(
            "{name}: median {:?}, 99% {:?}, longest {:?}",
            at(500),
            at(990),
            at(1000)
        );
    }
    let folder = RealFolder::new("measure");
    let mut saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
    let key = |i: usize| format!("Account|23BCE0001|courses|{i:05}");
    for i in 0..10_000 {
        let value = vec![i as u8; 500];
        let changes = [set(&key(i), value, i % 2 == 0)];
        saved.write(changes.into(), false).unwrap();
    }
    drop(saved);
    let bytes: u64 = folder
        .names()
        .iter()
        .map(|n| fs::metadata(folder.0.join(n)).unwrap().len())
        .sum();
    println!("10,000 values, {bytes} bytes in {:?}", folder.names());

    let mut times = Vec::new();
    for _ in 0..200 {
        let start = Instant::now();
        let saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
        times.push(start.elapsed());
        assert_eq!(saved.values.kept.map.len(), 5_000);
        assert_eq!(saved.values.fetched.map.len(), 5_000);
    }
    show("open", times);

    let mut saved = Saved::open(&folder.0, ToyVault::default()).unwrap();
    for (name, count, pause) in [
        ("write 1 value, one every 2 ms", 1, 2),
        ("write 1 value, without a pause", 1, 0),
        ("write 100 values, one every 2 ms", 100, 2),
    ] {
        for is_fetched in [false, true] {
            let mut times = Vec::new();
            for i in 0..2_000 {
                let changes: Changes = (0..count)
                    .map(|n| {
                        set(
                            &key((i * 7 + n) * 2 + usize::from(!is_fetched)),
                            [i as u8; 500],
                            is_fetched,
                        )
                    })
                    .collect();
                let start = Instant::now();
                saved.write(changes, false).unwrap();
                times.push(start.elapsed());
                thread::sleep(Duration::from_millis(pause));
            }
            show(&format!("{name}, fetched {is_fetched}"), times);
            let start = Instant::now();
            saved.flush().unwrap();
            println!("  flush after it: {:?}", start.elapsed());
        }
    }
    let mut times = Vec::new();
    for i in 0..100 {
        saved.write(kept(&key(1), [i; 500]), false).unwrap();
        let start = Instant::now();
        saved.flush().unwrap();
        times.push(start.elapsed());
    }
    show("flush after one value", times);
    let start = Instant::now();
    forget(&mut saved, b"Account|");
    let given = start.elapsed();
    saved.flush().unwrap();
    println!(
        "forget 10,000 values: {given:?}, then flush {:?}",
        start.elapsed()
    );
}

/// How many bytes `saved` has after everything is written.
fn length(saved: &mut Saved, disk: &Pretend) -> usize {
    saved.flush().unwrap();
    disk.world().bytes("saved").len()
}

#[test]
fn what_the_files_have_is_not_written_again() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    let mut all = private("login", "secret");
    all.extend(kept("dark", "1"));
    all.extend(fetched("news", "2"));
    saved.write(all.clone(), false).unwrap();
    let before = length(&mut saved, &disk);
    saved.write(all.clone(), false).unwrap();
    saved.write(kept("dark", "2"), false).unwrap();
    // Removes nothing.
    let none = [(b"other"[..].into(), None)].into();
    saved.write(none, false).unwrap();
    assert!(length(&mut saved, &disk) > before);
    drop(saved);

    // Also after a restart, and with something else in the same event.
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    let before = length(&mut saved, &disk);
    saved.write(private("login", "secret"), false).unwrap();
    assert_eq!(length(&mut saved, &disk), before);
    all.extend(kept("dark", "3"));
    saved.write(all, false).unwrap();
    let one = 12 + 16 + size_of(b"dark", b"3");
    assert_eq!(length(&mut saved, &disk), before + one);

    // The same bytes, but in another file or sealed, are a change.
    let before = length(&mut saved, &disk);
    saved.write(private("dark", "3"), false).unwrap();
    assert!(length(&mut saved, &disk) > before);
    saved.write(kept("news", "2"), false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let saved = Saved::open_on(disk, ToyVault::default()).unwrap();
    assert!(saved.is_private(b"dark") && !saved.is_fetched(b"news"));
    assert_eq!(saved.get(b"login"), Some(&b"secret"[..]));
}

#[test]
fn a_like_that_is_undone_in_time_writes_nothing() {
    let disk = Pretend::new(0);
    let (mut files, _) = Files::open(disk.clone(), PIECE).unwrap();
    let batch = |likes: &str| Batch {
        changes: kept("likes", likes),
        ..Batch::default()
    };
    files.write(&batch("7")).unwrap();
    files.settle().unwrap();
    let before = disk.world().steps;
    let mut both = batch("8");
    both.add(batch("7"));
    files.write(&both).unwrap();
    assert_eq!(disk.world().steps, before);
}

fn private(key: &str, value: &str) -> Changes {
    let mut changes = kept(key, value);
    let values = changes.values_mut().flatten();
    values.for_each(|value| value.private = true);
    changes
}

fn holds(disk: &Pretend, text: &str) -> bool {
    let world = disk.world();
    let files = world.all_bytes();
    let mut windows = files.iter().flat_map(|file| file.windows(text.len()));
    windows.any(|bytes| bytes == text.as_bytes())
}

#[test]
fn what_is_private_is_sealed() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    // The files are written anew several times on the way.
    for i in 0..5_000 {
        let mut changes = private("login", &format!("secret {i}"));
        changes.extend(kept("dark", format!("plain {i}")));
        saved.write(changes, false).unwrap();
        if i % 100 == 0 {
            saved.flush().unwrap();
        }
    }
    assert_eq!(saved.get(b"login"), Some(&b"secret 4999"[..]));
    drop(saved);
    assert!(holds(&disk, "plain 4999") && holds(&disk, "login") && !holds(&disk, "secret"));

    let saved = Saved::open_on(disk.clone(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"login"), Some(&b"secret 4999"[..]));
    assert!(saved.is_private(b"login") && !saved.is_private(b"dark"));
    drop(saved);

    // Another phone gets a copy of the files, but not the key.
    let saved = Saved::open_on(disk, ToyVault::new(1)).unwrap();
    assert_eq!(saved.get(b"login"), None);
    assert_eq!(saved.get(b"dark"), Some(&b"plain 4999"[..]));
}

/// A secure store that fails while this is set
struct Flaky(Arc<std::sync::atomic::AtomicBool>, ToyVault);

impl Vault for Flaky {
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        let broken = self.0.load(Ordering::Relaxed);
        self.1.seal(value).filter(|_| !broken)
    }

    fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        self.1.open(sealed)
    }
}

#[test]
fn a_secure_store_that_fails_loses_nothing() {
    let disk = Pretend::new(0);
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let vault = || Flaky(broken.clone(), ToyVault::default());
    let mut saved = Saved::open_on(disk.clone(), vault()).unwrap();
    saved.write(private("login", "secret 1"), false).unwrap();
    saved.flush().unwrap();

    broken.store(true, Ordering::Relaxed);
    let mut changes = private("login", "secret 2");
    changes.extend(kept("a", "1"));
    saved.write(changes, false).unwrap();
    assert_eq!(saved.flush(), Err(Error::Vault));
    assert_eq!(saved.trouble(), Some(Error::Vault));
    assert!(!holds(&disk, "secret"));
    // What one event changed is on the disk as a whole or not at all.
    let (files, _) = Files::open(disk.clone(), SMALL).unwrap();
    assert_eq!(files.values().get(b"a"), None);

    broken.store(false, Ordering::Relaxed);
    saved.flush().unwrap();
    assert_eq!(saved.trouble(), None);
    drop(saved);
    let saved = Saved::open_on(disk, vault()).unwrap();
    assert_eq!(saved.get(b"login"), Some(&b"secret 2"[..]));
    assert_eq!(saved.get(b"a"), Some(&b"1"[..]));
}
