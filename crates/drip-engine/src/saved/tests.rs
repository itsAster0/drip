use std::io::ErrorKind;
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

use super::files::Files;
use super::format::{End, Reader, Records, VERSION, checksum, header, put_change};
use super::pretend::Rng;
use super::promises::{State, cached, check, kept, part, set, state, without};
use super::*;
use std::sync::atomic::Ordering;

/// Small, so that files are often written anew.
const SMALL: usize = 150;

fn forget(saved: &mut Saved, prefix: &[u8]) {
    let changes = without(&saved.values, prefix);
    saved.write(changes, true).unwrap();
}

#[test]
fn the_files_keep_every_promise() {
    check(|disks| Files::open(disks, SMALL));
}

/// As on a phone, and for `drip test` in memory.
#[test]
fn with_large_pieces_too() {
    check(|disks| Files::open(disks, PIECE));
}

/// Files as an app leaves them, without any that were written anew, and the state after each event.
fn some_files() -> (Pretend, Vec<State>) {
    let disk = Pretend::new(1);
    let mut files = Files::open(disk.places(), 1 << 20).unwrap();
    let mut values = Values::default();
    let mut states = vec![State::new()];
    let mut batches = Vec::new();
    for i in 0..12 {
        let name = format!("k{}", i % 5);
        let value = format!("value {i}");
        batches.push(match i % 4 {
            0 => cached(&format!("f{name}"), value),
            2 => [set(&format!("d{name}"), value, Place::Device)].into(),
            3 => [
                ("fk0".as_bytes().into(), None),
                set(&name, value, Place::Files),
            ]
            .into(),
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
    let mut files = Files::open(copy.places(), SMALL).unwrap();
    let unread = files.unread();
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
    expected.insert(b"new".to_vec(), (b"1".to_vec(), Place::Files, false));
    let again = Files::open(copy.places(), SMALL).unwrap();
    assert_eq!((state(again.values()), again.unread()), (expected, 0));
    found
}

fn check_damaged(disk: &Pretend, states: &[State], name: &str, bytes: &[u8]) {
    let found = open_damaged(disk, name, bytes);
    if name == "files/saved" {
        assert!(states.contains(&found), "{found:?}");
    } else {
        // Nothing happens to the other files.
        let damaged = match name.split('/').next() {
            Some("device") => Place::Device,
            _ => Place::Cache,
        };
        for place in Place::ALL.into_iter().filter(|it| *it != damaged) {
            assert_eq!(part(&found, place), part(states.last().unwrap(), place));
        }
        let found = part(&found, damaged);
        assert!(
            states.iter().any(|s| part(s, damaged) == found),
            "{found:?}"
        );
    }
}

#[test]
fn damage_at_every_place() {
    let (disk, states) = some_files();
    let names = disk.world().file_names();
    assert_eq!(names.len(), 3);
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
    let good = disk.world().bytes("files/saved").clone();
    // The first 16 bytes aren't needed to read the rest.
    assert_eq!(
        open_damaged(&disk, "files/saved", &[&[0; 16], &good[16..]].concat()),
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
        assert_eq!(open_damaged(&disk, "files/saved", &bytes), states[count]);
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
        let error = Saved::open_on(disk.places(), ToyVault::default()).err();
        assert_eq!(error, Some(Error::Newer(VERSION + 1)));
        assert_eq!(disk.world().steps, steps);
        assert_eq!(disk.world().all_bytes().concat(), before);
        *disk.world().bytes(&name) = good;
    }
    assert!(Saved::open_on(disk.places(), ToyVault::default()).is_ok());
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

/// While a new release hasn't shown its first screen, only the memory knows what it saves.
#[test]
fn held_values_reach_the_disk_only_once_they_may() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let before = [set("a|x", "1", Place::Files), set("a|f", "2", Place::Cache)];
    saved.write(before.into(), false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let change = |saved: &mut Saved| {
        saved.write(kept("b", "3"), false).unwrap();
        assert_eq!(saved.get(b"b"), Some(&b"3"[..]));
        saved.clear_cache();
        assert_eq!(saved.get(b"a|f"), None);
        forget(saved, b"a|");
        assert_eq!(saved.get(b"a|x"), None);
        saved.write(kept("a|x", "4"), false).unwrap();
    };

    // The release never shows a screen. Not even closing the app writes anything.
    let bytes = disk.world().all_bytes().concat();
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    saved.hold();
    change(&mut saved);
    assert_eq!(saved.flush(), Err(Error::Held));
    drop(saved);
    assert_eq!(disk.world().all_bytes().concat(), bytes);

    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"a|x"), Some(&b"1"[..]));
    saved.hold();
    change(&mut saved);
    saved.let_go();
    assert_eq!(saved.get(b"a|x"), Some(&b"4"[..]));
    saved.flush().unwrap();
    drop(saved);
    let files = Files::open(disk.places(), SMALL).unwrap();
    let expected: Changes = [set("a|x", "4", Place::Files), set("b", "3", Place::Files)].into();
    let mut values = Values::default();
    values.apply(&expected);
    assert_eq!(*files.values(), values);
}

#[test]
fn a_change_is_synced_without_a_flush() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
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
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    saved.write(kept("a", "1"), false).unwrap();
    saved.write(cached("f", [7; 5000]), false).unwrap();
    saved.flush().unwrap();

    let full = Error::Disk(ErrorKind::StorageFull);
    disk.world().space = 5200;
    saved.write(kept("b", [1; 1000]), false).unwrap();
    assert_eq!(saved.flush(), Err(full));
    assert_eq!(saved.trouble(), Some(full));
    let files = Files::open(disk.places(), PIECE).unwrap();
    assert_eq!(files.values().get(b"a").map(|v| &**v), Some(&b"1"[..]));
    assert_eq!(files.values().get(b"b"), None);

    // Clearing the cache makes room, and then `b` is written too.
    saved.clear_cache();
    saved.flush().unwrap();
    assert_eq!(saved.trouble(), None);
    drop(saved);
    let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"a"), Some(&b"1"[..]));
    assert_eq!(saved.get(b"b"), Some(&[1; 1000][..]));
    assert_eq!(saved.get(b"f"), None);
}

#[test]
fn sizes_have_a_limit() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let most = MAX_VALUE - size_of(b"00", b"");
    let mut two = kept("00", vec![0; most + 1]);
    two.extend(kept("small", "1"));
    assert_eq!(
        saved.write(two, false),
        Err(Error::ValueTooLarge(MAX_VALUE + 1, MAX_VALUE))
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
    let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"small"), Some(&b"1"[..]));
    assert_eq!(saved.get(b"00"), None);
}

/// "Clear cache" in the settings of a phone removes the folder too, also while the app runs.
#[test]
fn a_real_cache_can_go_while_the_app_runs() {
    let folder = RealFolder::new("cleared");
    let [files, device, cache] = ["files", "device", "cache/saved"].map(|it| folder.0.join(it));
    let folders = Folders {
        files: &files,
        device: &device,
        cache: &cache,
    };
    let mut saved = Saved::open(&folders, ToyVault::default()).unwrap();
    saved.write(cached("news", "1"), false).unwrap();
    saved
        .write([set("seen", "1", Place::Device)].into(), false)
        .unwrap();
    saved.flush().unwrap();
    assert!(device.join("device-1").exists() && cache.join("cache-1").exists());
    for number in ["2", "3"] {
        fs::remove_dir_all(folder.0.join("cache")).unwrap();
        saved.write(cached("other", number), false).unwrap();
        saved.flush().unwrap();
        assert_eq!(saved.trouble(), None);
    }
    drop(saved);
    fs::remove_dir_all(folder.0.join("cache")).unwrap();
    let mut saved = Saved::open(&folders, ToyVault::default()).unwrap();
    assert_eq!((saved.get(b"news"), saved.unread()), (None, 0));
    assert_eq!(saved.get(b"seen"), Some(&b"1"[..]));
    saved.write(cached("news", "4"), false).unwrap();
    drop(saved);
    let mut saved = Saved::open(&folders, ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"news"), Some(&b"4"[..]));
    // Forgetting has to work too when there is no folder to forget in.
    fs::remove_dir_all(folder.0.join("cache")).unwrap();
    forget(&mut saved, b"");
    saved.flush().unwrap();
    assert_eq!(saved.trouble(), None);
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
    let mut saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    saved.write(kept("1|a", "one"), false).unwrap();
    saved.write(cached("1|b", "two"), false).unwrap();
    saved.write(kept("12|a", "three"), false).unwrap();
    drop(saved);

    let mut saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    assert_eq!(saved.unread(), 0);
    assert_eq!(saved.get(b"1|a"), Some(&b"one"[..]));
    assert_eq!(saved.get(b"1|b"), Some(&b"two"[..]));
    forget(&mut saved, b"1|");
    saved.flush().unwrap();
    assert_eq!(folder.names(), ["saved"]);
    let bytes = fs::read(folder.0.join("saved")).unwrap();
    assert!(!bytes.windows(2).any(|w| w == b"1|"));
    drop(saved);

    let saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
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
    let mut saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    let key = |i: usize| format!("Account|23BCE0001|courses|{i:05}");
    let place = |cached| if cached { Place::Cache } else { Place::Files };
    for i in 0..10_000 {
        let value = vec![i as u8; 500];
        let changes = [set(&key(i), value, place(i % 2 == 0))];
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
        let saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
        times.push(start.elapsed());
        assert_eq!(saved.values.side(Place::Files).map.len(), 5_000);
        assert_eq!(saved.values.side(Place::Cache).map.len(), 5_000);
    }
    show("open", times);

    // With the log of what each value was before this release, for values whose keys are as the engine makes them.
    let start_of = [&[0][..], &8u32.to_le_bytes(), b"app.many"].concat();
    let many = |i: usize| -> Bytes { [&*start_of, &(i as u32).to_be_bytes()].concat().into() };
    let all = |value: u8| -> Changes {
        let one = |i| {
            let value = Value {
                bytes: [value; 500][..].into(),
                place: Place::Files,
                private: false,
            };
            (many(i), Some(value))
        };
        (0..2_000).map(one).collect()
    };
    let release = |release, restore: &[(String, (u64, u64))]| Since {
        release,
        names: ["app.many".to_string()].into(),
        restore: restore.iter().cloned().collect(),
        is_new: release == 6,
    };
    for (name, number) in [("without the log", 0), ("with the log", 5)] {
        let folders = Folders::one(&folder.0);
        let mut saved = match number {
            0 => Saved::open(&folders, ToyVault::default()).unwrap(),
            _ => {
                let since = release(number, &[]);
                Saved::open_since(&folders, ToyVault::default(), Duration::ZERO, since).unwrap()
            }
        };
        saved.write(all(number as u8 + 1), false).unwrap();
        saved.flush().unwrap();
        for (what, value) in [("first", number as u8 + 2), ("second", number as u8 + 3)] {
            let mut times = Vec::new();
            for (key, change) in all(value).into_iter().take(200) {
                saved.write([(key, change)].into(), false).unwrap();
                let start = Instant::now();
                saved.flush().unwrap();
                times.push(start.elapsed());
            }
            show(&format!("{what} changes {name}, with a flush"), times);
        }
    }
    let bad = [("app.many".to_string(), (5, 5))];
    for (name, restore) in [("open with the log", &[][..]), ("and put 2,000 back", &bad)] {
        let mut times = Vec::new();
        for _ in 0..100 {
            let since = release(6, restore);
            let start = Instant::now();
            let folders = Folders::one(&folder.0);
            let saved = Saved::open_since(&folders, ToyVault::default(), Duration::ZERO, since);
            times.push(start.elapsed());
            // Held, so that the next one does the same again.
            drop(saved.unwrap());
        }
        show(name, times);
    }

    let mut saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    for (name, count, pause) in [
        ("write 1 value, one every 2 ms", 1, 2),
        ("write 1 value, without a pause", 1, 0),
        ("write 100 values, one every 2 ms", 100, 2),
    ] {
        for is_cached in [false, true] {
            let mut times = Vec::new();
            for i in 0..2_000 {
                let changes: Changes = (0..count)
                    .map(|n| {
                        set(
                            &key((i * 7 + n) * 2 + usize::from(!is_cached)),
                            [i as u8; 500],
                            place(is_cached),
                        )
                    })
                    .collect();
                let start = Instant::now();
                saved.write(changes, false).unwrap();
                times.push(start.elapsed());
                thread::sleep(Duration::from_millis(pause));
            }
            show(&format!("{name}, cached {is_cached}"), times);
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
    disk.world().bytes("files/saved").len()
}

#[test]
fn what_the_files_have_is_not_written_again() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let mut all = private("login", "secret");
    all.extend(kept("dark", "1"));
    all.extend(cached("news", "2"));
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
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let before = length(&mut saved, &disk);
    saved.write(private("login", "secret"), false).unwrap();
    assert_eq!(length(&mut saved, &disk), before);
    all.extend(kept("dark", "3"));
    saved.write(all, false).unwrap();
    let one = 12 + 32 + size_of(b"dark", b"3");
    assert_eq!(length(&mut saved, &disk), before + one);

    // The same bytes, but in another file or sealed, are a change.
    let before = length(&mut saved, &disk);
    saved.write(private("dark", "3"), false).unwrap();
    assert!(length(&mut saved, &disk) > before);
    saved.write(kept("news", "2"), false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    assert!(saved.is_private(b"dark") && !saved.is_cached(b"news"));
    assert_eq!(saved.get(b"login"), Some(&b"secret"[..]));
}

#[test]
fn a_like_that_is_undone_in_time_writes_nothing() {
    let disk = Pretend::new(0);
    let mut files = Files::open(disk.places(), PIECE).unwrap();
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
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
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

    let saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    assert_eq!(saved.get(b"login"), Some(&b"secret 4999"[..]));
    assert!(saved.is_private(b"login") && !saved.is_private(b"dark"));
    drop(saved);

    // Another phone gets a copy of the files, but not the key.
    let saved = Saved::open_on(disk.places(), ToyVault::new(1)).unwrap();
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

    fn open(&mut self, sealed: &[u8]) -> Opened {
        self.1.open(sealed)
    }
}

/// A secure store that says "not now" to the next so many questions.
struct Shy(Arc<std::sync::atomic::AtomicUsize>, ToyVault);

impl Vault for Shy {
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        self.1.seal(value)
    }

    fn open(&mut self, sealed: &[u8]) -> Opened {
        let less = |left: usize| left.checked_sub(1);
        match self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, less)
        {
            Ok(_) => Opened::NotNow,
            Err(_) => self.1.open(sealed),
        }
    }
}

/// Starts with a store that doesn't work for this many questions.
fn shy(disk: &Pretend, questions: usize) -> (Saved, Arc<std::sync::atomic::AtomicUsize>) {
    let left = Arc::new(std::sync::atomic::AtomicUsize::new(questions));
    let vault = Shy(left.clone(), ToyVault::default());
    (Saved::open_on(disk.places(), vault).unwrap(), left)
}

const NEVER: usize = usize::MAX / 2;

fn some_private(disk: &Pretend) {
    let (mut saved, _) = shy(disk, 0);
    for i in 0..100 {
        saved
            .write(private(&format!("a/{i}"), "secret"), false)
            .unwrap();
    }
    let mut answer = private("b/answer", "secret");
    answer
        .values_mut()
        .flatten()
        .for_each(|it| it.place = Place::Cache);
    saved.write(answer, false).unwrap();
    saved.write(kept("dark", "yes"), false).unwrap();
}

#[test]
fn a_store_that_works_again_after_a_moment_is_asked_again() {
    let disk = Pretend::new(0);
    some_private(&disk);
    let (saved, _) = shy(&disk, 3);
    assert_eq!(saved.under(b"").count(), 102);
    assert_eq!(saved.get(b"a/7"), Some(&b"secret"[..]));
}

#[test]
fn what_can_not_be_opened_now_is_there_at_the_next_start() {
    let disk = Pretend::new(0);
    some_private(&disk);
    let start = Instant::now();
    let (mut saved, left) = shy(&disk, NEVER);
    // It doesn't wait again for each of the hundred.
    assert_eq!(NEVER - left.load(Ordering::Relaxed), 4);
    assert!(start.elapsed() >= Duration::from_millis(300));
    assert_eq!(saved.under(b"").count(), 1);
    assert_eq!(saved.find(b"a/7"), None);
    assert_eq!(saved.keys(b"").count(), 102);
    // The files are written anew several times.
    let size = saved.size();
    for i in 0..5_000 {
        saved
            .write(kept("dark", format!("{i:040}")), false)
            .unwrap();
        if i % 100 == 0 {
            saved.flush().unwrap();
        }
    }
    saved.write(Changes::new(), true).unwrap();
    // The app sets one, removes one, and another has the size of the new value from then on.
    saved.write(private("a/1", "new"), false).unwrap();
    saved
        .write([(b"a/2"[..].into(), None)].into(), false)
        .unwrap();
    assert_eq!(saved.get(b"a/1"), Some(&b"new"[..]));
    assert!(saved.size() < size);
    saved.flush().unwrap();
    drop(saved);

    let (saved, _) = shy(&disk, 0);
    assert_eq!(saved.under(b"").count(), 101);
    assert_eq!(saved.get(b"a/1"), Some(&b"new"[..]));
    assert_eq!(saved.get(b"a/2"), None);
    assert_eq!(saved.get(b"a/7"), Some(&b"secret"[..]));
    assert_eq!(
        saved.find(b"b/answer"),
        Some((&b"secret"[..], Place::Cache))
    );
}

#[test]
fn the_cache_is_cleared_without_being_opened() {
    let disk = Pretend::new(0);
    some_private(&disk);
    let (mut saved, _) = shy(&disk, NEVER);
    saved.clear_cache();
    saved.flush().unwrap();
    drop(saved);
    assert!(!holds(&disk, "b/answer"));
    let (saved, _) = shy(&disk, 0);
    assert_eq!(saved.under(b"").count(), 101);
}

#[test]
fn a_secure_store_that_fails_loses_nothing() {
    let disk = Pretend::new(0);
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let vault = || Flaky(broken.clone(), ToyVault::default());
    let mut saved = Saved::open_on(disk.places(), vault()).unwrap();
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
    let files = Files::open(disk.places(), SMALL).unwrap();
    assert_eq!(files.values().get(b"a"), None);

    broken.store(false, Ordering::Relaxed);
    saved.flush().unwrap();
    assert_eq!(saved.trouble(), None);
    drop(saved);
    let saved = Saved::open_on(disk.places(), vault()).unwrap();
    assert_eq!(saved.get(b"login"), Some(&b"secret 2"[..]));
    assert_eq!(saved.get(b"a"), Some(&b"1"[..]));
}

#[test]
fn two_processes_can_not_use_the_same_saved_folder() {
    let folder = RealFolder::new("saved-lock");
    let mut saved = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    saved.write(kept("k", "v"), false).unwrap();
    saved.flush().unwrap();

    // Same folder in the same process is refused.
    let again = Saved::open(&Folders::one(&folder.0), ToyVault::default());
    assert_eq!(again.err(), Some(Error::Disk(ErrorKind::WouldBlock)));

    // Same folder from a second OS process is refused.
    let child = process::Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "saved::tests::second_process_saved_helper",
        ])
        .env("DRIP_TEST_SAVED_FOLDER", &folder.0)
        .status()
        .unwrap();
    assert!(
        child.success(),
        "second process must be refused with WouldBlock"
    );

    drop(saved);
    // No extra lock file left in the folder, and reopening works cleanly.
    assert_eq!(folder.names(), ["saved"]);
    let reopened = Saved::open(&Folders::one(&folder.0), ToyVault::default()).unwrap();
    assert_eq!(reopened.get(b"k"), Some(&b"v"[..]));
    assert_eq!(reopened.unread(), 0);
}

#[test]
#[ignore = "child process helper for two_processes_can_not_use_the_same_saved_folder"]
fn second_process_saved_helper() {
    let folder = std::path::PathBuf::from(env::var_os("DRIP_TEST_SAVED_FOLDER").unwrap());
    let again = Saved::open(&Folders::one(&folder), ToyVault::default());
    assert_eq!(again.err(), Some(Error::Disk(ErrorKind::WouldBlock)));
}

#[test]
fn lying_link_size_and_number_do_not_panic() {
    let disk = Pretend::new(0);
    // Valid-CRC-64 `saved` file whose links lie with `u64::MAX` for both number and size.
    let mut saved_bytes = header(VERSION).to_vec();
    let mut body = Vec::new();
    for _ in 0..2 {
        body.extend(u64::MAX.to_le_bytes()); // link.number
        body.extend(u64::MAX.to_le_bytes()); // link.size
    }
    put_change(&mut body, b"k", Some((b"v", false)));
    let mut end = End::EMPTY;
    end.add_record(&mut saved_bytes, &body);
    disk.world().put("files/saved", &saved_bytes);
    // Tiny existing files matching `link.number = u64::MAX` so `Files::open` reads both.
    let tiny = header(VERSION);
    disk.world()
        .put(&format!("cache/cache-{}", u64::MAX), &tiny);
    disk.world()
        .put(&format!("device/device-{}", u64::MAX), &tiny);

    let mut files = Files::open(disk.places(), SMALL).unwrap();
    assert_eq!(files.values().get(b"k"), Some(&b"v"[..].into()));
    // Writing to `cache` and `device` increments `link.number` without overflowing.
    let mut changes = cached("c", "1");
    changes.extend([set("d", "2", Place::Device)]);
    files
        .write(&Batch {
            changes,
            ..Batch::default()
        })
        .unwrap();
    files.sync().unwrap();
    let again = Files::open(disk.places(), SMALL).unwrap();
    assert_eq!(again.unread(), 0);
    assert_eq!(again.values().get(b"k"), Some(&b"v"[..].into()));
    assert_eq!(again.values().get(b"c"), Some(&b"1"[..].into()));
    assert_eq!(again.values().get(b"d"), Some(&b"2"[..].into()));
}

#[test]
fn hostile_format_lying_lengths_and_cuts() {
    // Lying `u32::MAX` record length never allocates or panics.
    let mut bad_record = header(VERSION).to_vec();
    bad_record.extend(u32::MAX.to_le_bytes());
    bad_record.extend(0u64.to_le_bytes());
    let mut records = Records::new(&bad_record).unwrap();
    assert!(records.next().is_none());

    // Lying `u32::MAX` key and value lengths inside a valid-CRC record.
    for body in [
        [&[1u8][..], &u32::MAX.to_le_bytes(), &0u32.to_le_bytes()].concat(),
        [&[1u8][..], &0u32.to_le_bytes(), &u32::MAX.to_le_bytes()].concat(),
        [&[0u8][..], &u32::MAX.to_le_bytes()].concat(),
        vec![3u8, 0, 0, 0, 0],
    ] {
        assert!(Reader(&body).changes().is_none());
        let mut file = header(VERSION).to_vec();
        let mut end = End::EMPTY;
        end.add_record(&mut file, &body);
        for cut in 0..=file.len() {
            let disk = Pretend::new(0);
            disk.world().put("files/saved", &file[..cut]);
            let files = Files::open(disk.places(), SMALL).unwrap();
            assert!(files.values().get(b"anything").is_none());
        }
    }
}

/// Saved files move in backups between 32-bit and 64-bit phones, so both must write and read the exact same bytes.
#[test]
fn saved_file_bytes_are_word_size_independent() {
    let mut changes = kept("k", "val");
    changes.insert(
        b"big"[..].into(),
        Some(Value {
            bytes: i64::MAX.to_le_bytes().as_slice().into(),
            place: Place::Files,
            private: false,
        }),
    );
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    saved.write(changes, false).unwrap();
    saved.flush().unwrap();
    drop(saved);

    let written = disk.world().bytes("files/saved").clone();

    // Fixed wire bytes: header (16 B) + record header (12 B) + two empty links (32 B) + sorted changes ("big", "k").
    const EXPECTED: [u8; 93] = [
        b'S', b'A', b'V', b'E', 1, 0, 0, 0, 116, 249, 188, 68, 7, 220, 131, 225, 65, 0, 0, 0, 43,
        10, 254, 199, 33, 219, 14, 222, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 3, 0, 0, 0, 8, 0, 0, 0, b'b', b'i', b'g', 255, 255,
        255, 255, 255, 255, 255, 127, 1, 1, 0, 0, 0, 3, 0, 0, 0, b'k', b'v', b'a', b'l',
    ];
    assert_eq!(written.as_slice(), &EXPECTED);

    // Reading the exact fixed bytes back works identically on 32-bit and 64-bit.
    let disk2 = Pretend::new(0);
    disk2.world().put("files/saved", &EXPECTED);
    let reopened = Saved::open_on(disk2.places(), ToyVault::default()).unwrap();
    assert_eq!(reopened.get(b"k"), Some(&b"val"[..]));
    assert_eq!(reopened.get(b"big"), Some(&i64::MAX.to_le_bytes()[..]));
}

#[test]
fn lower_limits_keep_old_data_and_allow_it_to_shrink() {
    let disk = Pretend::new(0);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    saved.write(kept("x", vec![1; 5000]), false).unwrap();
    saved.flush().unwrap();
    drop(saved);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    saved.configure(drip_code::settings::Settings {
        each: 1024,
        ..Default::default()
    });
    assert_eq!(saved.get(b"x").unwrap().len(), 5000);
    saved.write(kept("x", vec![2; 4000]), false).unwrap();
    let mut both = kept("x", vec![3; 4001]);
    both.extend(kept("y", "small"));
    assert!(matches!(
        saved.write(both, false),
        Err(Error::ValueTooLarge(_, 1024))
    ));
    assert_eq!(saved.get(b"x").unwrap().len(), 4000);
    assert!(saved.get(b"y").is_none());
}
