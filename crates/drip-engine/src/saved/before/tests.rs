use super::super::pretend::Rng;
use super::super::promises::{State, many, state};
use super::super::{Pretend, Saved, ToyVault};
use super::*;

/// The start of the keys of a `saved` that is in no scope.
fn start_of(name: &str) -> Vec<u8> {
    let mut key = vec![0];
    key.extend((name.len() as u32).to_le_bytes());
    key.extend(name.as_bytes());
    key
}

fn key(name: &str, record: &str) -> Bytes {
    [&*start_of(name), record.as_bytes()].concat().into()
}

fn set(name: &str, record: &str, value: impl AsRef<[u8]>) -> (Bytes, Option<Value>) {
    let value = Value {
        bytes: value.as_ref().into(),
        place: Place::Files,
        private: false,
    };
    (key(name, record), Some(value))
}

fn since(release: u64) -> Since {
    Since {
        release,
        names: ["cart", "note", "pins"].map(String::from).into(),
        ..Since::default()
    }
}

fn repair(release: u64, name: &str, from: u64, to: u64) -> Since {
    Since {
        is_new: true,
        restore: [(name.into(), (from, to))].into(),
        ..since(release)
    }
}

fn open(disk: &Pretend, since: Since) -> Saved {
    Saved::open_since_on(disk, ToyVault::default(), since).unwrap()
}

fn write(saved: &mut Saved, changes: impl Into<Changes>) {
    saved.write(changes.into(), false).unwrap();
    saved.flush().unwrap();
}

/// Runs a release that changes this, and ends the app.
fn run(disk: &Pretend, release: u64, changes: impl Into<Changes>) {
    write(&mut open(disk, since(release)), changes);
}

/// Everything of one saved value.
fn part_of(saved: &Saved, name: &str) -> State {
    let start = start_of(name);
    let all = state(&saved.values).into_iter();
    all.filter(|(key, _)| key.starts_with(&start)).collect()
}

fn log(disk: &Pretend) -> Vec<Part> {
    let bytes = disk.folder("device/").read(NAME).unwrap_or_default();
    parts_in(&bytes).map(|it| it.0).unwrap_or_default()
}

#[test]
fn a_repair_puts_back_only_what_it_names() {
    let disk = Pretend::new(0);
    run(&disk, 8, [set("cart", "a", "1"), set("note", "", "old")]);
    let bad = [
        set("cart", "a", "wrong"),
        set("cart", "b", "new"),
        set("note", "", "mine"),
    ];
    run(&disk, 9, bad);
    run(&disk, 9, [set("cart", "a", "worse")]);

    let mut saved = open(&disk, repair(10, "cart", 9, 9));
    let cart: State = [(
        key("cart", "a").to_vec(),
        (b"1".to_vec(), Place::Files, false),
    )]
    .into();
    assert_eq!(part_of(&saved, "cart"), cart);
    assert_eq!(saved.get(&key("note", "")), Some(&b"mine"[..]));
    // It's held until the first screen. Without one the next start does it again, and a release that is undone changed nothing.
    drop(saved);
    assert_eq!(
        open(&disk, since(8)).get(&key("cart", "b")),
        Some(&b"new"[..])
    );

    saved = open(&disk, repair(10, "cart", 9, 9));
    saved.let_go();
    write(&mut saved, [set("cart", "c", "after")]);
    drop(saved);
    let mut now = cart;
    now.insert(
        key("cart", "c").to_vec(),
        (b"after".to_vec(), Place::Files, false),
    );
    // It happens once.
    assert_eq!(part_of(&open(&disk, repair(10, "cart", 9, 9)), "cart"), now);
    assert_eq!(part_of(&open(&disk, repair(11, "cart", 9, 9)), "cart"), now);
}

#[test]
fn a_phone_without_the_bad_release_changes_nothing() {
    let disk = Pretend::new(0);
    run(&disk, 8, [set("cart", "a", "1")]);
    run(&disk, 8, [set("cart", "a", "2")]);
    for (from, to) in [(9, 9), (1, 7)] {
        let saved = open(&disk, repair(10, "cart", from, to));
        assert_eq!(saved.get(&key("cart", "a")), Some(&b"2"[..]));
    }
}

#[test]
fn only_the_first_change_in_a_release_is_kept() {
    let disk = Pretend::new(0);
    let mut saved = open(&disk, since(1));
    write(&mut saved, [set("cart", "a", "0")]);
    let size = disk.world().bytes("device/before").len();
    for i in 1..20 {
        write(&mut saved, [set("cart", "a", i.to_string())]);
    }
    assert_eq!(disk.world().bytes("device/before").len(), size);
    assert_eq!(log(&disk)[0].old, [(key("cart", "a"), None)].into());
}

#[test]
fn answers_and_the_cache_are_not_kept() {
    let disk = Pretend::new(0);
    let mut cached = set("cart", "a", "1");
    cached.1.as_mut().unwrap().place = Place::Cache;
    let all = [cached, set("feed", "", "1"), set("cart updated", "", "1")];
    run(&disk, 1, all);
    assert_eq!(log(&disk), []);
}

#[test]
fn what_is_private_stays_sealed() {
    let disk = Pretend::new(0);
    let secret = |text: &str| {
        let mut all = set("cart", "a", text);
        all.1.as_mut().unwrap().private = true;
        [all]
    };
    run(&disk, 1, secret("the first secret"));
    run(&disk, 2, secret("the second secret"));
    let holds = |text: &str| {
        let world = disk.world();
        let mut all = world.all_bytes().into_iter();
        all.any(|bytes| bytes.windows(text.len()).any(|it| it == text.as_bytes()))
    };
    assert!(!holds("secret"));
    let saved = open(&disk, repair(3, "cart", 2, 2));
    assert_eq!(saved.get(&key("cart", "a")), Some(&b"the first secret"[..]));
    assert!(saved.is_private(&key("cart", "a")));
    drop(saved);
    // After a move to another phone the key is gone, and so is the value.
    let other = ToyVault::new(5);
    let saved = Saved::open_since_on(&disk, other, repair(3, "cart", 2, 2)).unwrap();
    assert_eq!(saved.get(&key("cart", "a")), None);
}

#[test]
fn what_was_forgotten_never_comes_back() {
    let disk = Pretend::new(0);
    run(&disk, 1, [set("cart", "a", "someone")]);
    run(&disk, 2, [set("cart", "a", "someone else")]);
    let mut saved = open(&disk, since(2));
    saved
        .write([(key("cart", "a"), None)].into(), true)
        .unwrap();
    saved.flush().unwrap();
    // Nor is anything kept that this release changes after it.
    write(&mut saved, [set("cart", "a", "somebody new")]);
    write(&mut saved, [set("cart", "a", "the last")]);
    drop(saved);
    assert_eq!(log(&disk), [Part::gap(2)]);
    let left = disk.world().bytes("device/before").clone();
    assert!(!left.windows(7).any(|it| it == b"someone"));
    let saved = open(&disk, repair(3, "cart", 2, 2));
    assert_eq!(saved.get(&key("cart", "a")), Some(&b"the last"[..]));
    drop(saved);
    // The next release begins again.
    run(&disk, 3, [set("cart", "a", "wrong")]);
    let saved = open(&disk, repair(4, "cart", 3, 3));
    assert_eq!(saved.get(&key("cart", "a")), Some(&b"the last"[..]));
}

#[test]
fn a_name_that_is_gone_leaves_nothing() {
    let disk = Pretend::new(0);
    run(&disk, 1, [set("cart", "a", "someone")]);
    run(
        &disk,
        2,
        [set("cart", "a", "someone else"), set("note", "", "1")],
    );
    let mut later = since(3);
    later.names.remove("cart");
    write(&mut open(&disk, later), [(key("cart", "a"), None)]);
    let left = disk.world().bytes("device/before").clone();
    assert!(!left.windows(7).any(|it| it == b"someone"));
    assert_eq!(log(&disk).len(), 1);
}

#[test]
fn three_releases_and_four_megabytes_are_the_most() {
    let disk = Pretend::new(0);
    for release in 1..=5 {
        run(&disk, release, [set("cart", "a", release.to_string())]);
    }
    let releases: Vec<u64> = log(&disk).iter().map(|it| it.release).collect();
    assert_eq!(releases, [2, 3, 4, 5]);
    assert!(log(&disk)[0].is_gap);
    // What is left is from the middle of the bad ones.
    let got = |from, to| {
        let saved = open(&disk, repair(6, "cart", from, to));
        String::from_utf8(saved.get(&key("cart", "a")).unwrap().to_vec()).unwrap()
    };
    assert_eq!([got(2, 3), got(3, 4), got(5, 5)], ["5", "2", "4"]);

    let large = |by: u8, i: u8| set("note", &i.to_string(), vec![by; 900_000]);
    let some = |by: u8, count: u8| (0..count).map(|i| large(by, i)).collect::<Changes>();
    run(&disk, 6, some(6, 5));
    run(&disk, 7, some(7, 3));
    let mut saved = open(&disk, since(8));
    // The first one fits next to those of release 7. For the second one they have to go, and the fifth is too much.
    for (i, parts) in [(0, 4), (1, 2), (2, 2), (3, 2), (4, 1)] {
        write(&mut saved, [large(8, i)]);
        assert!(disk.world().bytes("device/before").len() <= MOST);
        assert_eq!(log(&disk).len(), parts, "{i}");
    }
    drop(saved);
    assert_eq!(log(&disk), [Part::gap(8)]);
}

/// The phone calls itself by the smaller number again after a way back.
#[test]
fn a_way_back_in_between_is_no_problem() {
    let disk = Pretend::new(0);
    run(&disk, 3, [set("cart", "a", "good")]);
    run(&disk, 4, [set("cart", "a", "wrong")]);
    run(&disk, 3, [set("cart", "a", "wrong, and more")]);
    let saved = open(&disk, repair(5, "cart", 4, 4));
    assert_eq!(saved.get(&key("cart", "a")), Some(&b"good"[..]));
}

/// A few releases, some of them bad, next to a list of what everything was when each began.
#[test]
fn a_repair_gives_what_was_there_before_the_first_bad_release() {
    let exact = std::sync::atomic::AtomicUsize::new(0);
    many(20_000, |seed| {
        let mut rng = Rng(seed);
        let disk = Pretend::new(seed);
        // The release, the cart when it began, whether it changed that, and whether the user forgot something in it.
        let mut runs: Vec<(u64, State, bool, bool)> = vec![];
        let mut last = 0;
        for _ in 0..1 + rng.below(5) {
            let back = last > 2 && rng.percent(15);
            let release = if back { last - 1 } else { last + 1 };
            last = last.max(release);
            let mut saved = open(&disk, since(release));
            runs.push((release, part_of(&saved, "cart"), false, false));
            for _ in 0..rng.below(5) {
                if rng.percent(20) {
                    drop(saved);
                    saved = open(&disk, since(release));
                }
                let run = runs.last_mut().unwrap();
                let name = ["cart", "note"][rng.below(2)];
                let mut one = set(name, ["", "a", "b"][rng.below(3)], [rng.below(3) as u8]);
                if let Some(value) = &mut one.1 {
                    value.private = rng.percent(20);
                    value.place = [Place::Files, Place::Device][rng.below(2)];
                }
                if rng.percent(30) {
                    one.1 = None;
                }
                run.2 |= name == "cart" && !saved.values.has(&one.0, one.1.as_ref());
                run.3 |= rng.percent(3);
                let is_forgotten = run.3;
                saved.write([one].into(), is_forgotten).unwrap();
                saved.flush().unwrap();
            }
        }
        let from = 1 + rng.below(last as usize) as u64;
        let to = from + rng.below(2) as u64;
        let first = runs
            .iter()
            .position(|it| it.2 && (from..=to).contains(&it.0));

        let mut saved = open(&disk, since(last));
        let (now, note) = (part_of(&saved, "cart"), part_of(&saved, "note"));
        drop(saved);
        saved = open(&disk, repair(last + 1, "cart", from, to));
        let found = part_of(&saved, "cart");
        let expected = first.map_or(&now, |at| &runs[at].1);
        let bad = runs.iter().filter(|it| it.0 >= from);
        let is_kept = bad.clone().count() <= RELEASES && !bad.clone().any(|it| it.3);
        // After a way back a gap can be for a release with a smaller number, and then nothing is put back.
        let has_way_back = runs.windows(2).any(|it| it[1].0 < it[0].0);
        if is_kept && !has_way_back {
            assert_eq!(&found, expected);
            exact.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else {
            assert!(found == *expected || found == now, "{found:?}");
        }
        assert_eq!(part_of(&saved, "note"), note);
        saved.let_go();
        saved.flush().unwrap();
        drop(saved);
        let saved = open(&disk, repair(last + 1, "cart", from, to));
        assert_eq!(part_of(&saved, "cart"), found);
        assert_eq!(part_of(&saved, "note"), note);
    });
    assert!(exact.into_inner() > 10_000);
}

/// A bad release and then its repair stop at every step, also with a loss of power. What was there before the bad one comes back always.
#[test]
fn no_crash_loses_a_value_from_before() {
    let good = [set("cart", "a", "good"), set("cart", "b", "good")];
    let story = |disk: &Pretend| -> Option<()> {
        let open = |since| Saved::open_since_on(disk, ToyVault::default(), since).ok();
        let mut saved = open(since(9))?;
        let changes = [
            vec![set("cart", "a", "wrong"), set("note", "", "1")],
            vec![set("cart", "c", "wrong"), (key("cart", "b"), None)],
            vec![set("cart", "a", "worse")],
        ];
        for one in changes {
            saved.write(one.into_iter().collect(), false).ok()?;
            saved.flush().ok()?;
        }
        drop(saved);
        let mut saved = open(repair(10, "cart", 9, 9))?;
        saved.let_go();
        saved.flush().ok()
    };
    let begin = |seed| {
        let disk = Pretend::new(seed);
        run(&disk, 8, good.clone());
        disk
    };
    let disk = begin(0);
    let expected = part_of(&open(&disk, since(8)), "cart");
    let before = disk.world().steps;
    story(&disk).unwrap();
    let steps = disk.world().steps - before;
    assert!(steps > 20, "{steps}");
    many(steps as u64 + 1, |left| {
        for part in [0, 1, 50, 99, 100] {
            for seed in 0..60 {
                let disk = begin(seed);
                disk.world().left = left as usize;
                disk.world().part = part;
                story(&disk);
                disk.world().restart();
                if seed > 0 {
                    disk.world().lose_power();
                }
                for _ in 0..2 {
                    let mut saved = open(&disk, repair(10, "cart", 9, 9));
                    assert_eq!(
                        part_of(&saved, "cart"),
                        expected,
                        "part {part}, seed {seed}"
                    );
                    saved.let_go();
                    saved.flush().unwrap();
                }
            }
        }
    });
}

#[test]
fn a_full_disk_or_a_failed_sync_writes_nothing_without_its_old_value() {
    many(4_000, |seed| {
        let disk = Pretend::new(seed);
        run(&disk, 8, [set("cart", "a", "good")]);
        let expected = part_of(&open(&disk, since(8)), "cart");
        let mut saved = open(&disk, since(9));
        let room = seed as usize % 200;
        let used = disk.world().used();
        disk.world().space = used + room;
        disk.world().bad_sync = if seed % 2 == 0 { 30 } else { 0 };
        for i in 0..6 {
            let record = ["a", "b", "c"][i % 3];
            saved
                .write([set("cart", record, i.to_string())].into(), false)
                .unwrap();
            let _ = saved.flush();
        }
        drop(saved);
        disk.world().restart();
        disk.world().lose_power();
        let saved = open(&disk, repair(10, "cart", 9, 9));
        assert_eq!(part_of(&saved, "cart"), expected);
    });
}

#[test]
fn damage_never_panics_and_the_log_goes_on() {
    let disk = Pretend::new(0);
    run(&disk, 1, [set("cart", "a", "1"), set("note", "", "1")]);
    run(&disk, 2, [set("cart", "a", "2")]);
    let good = disk.world().bytes("device/before").clone();
    let mut all: Vec<Vec<u8>> = (0..good.len()).map(|cut| good[..cut].to_vec()).collect();
    for at in 0..good.len() {
        let mut bytes = good.clone();
        bytes[at] ^= 1 << (at % 8);
        all.push(bytes);
    }
    for bytes in all {
        let disk = Pretend::new(0);
        run(&disk, 1, [set("cart", "a", "2"), set("note", "", "1")]);
        disk.world().put("device/before", &bytes);
        let saved = open(&disk, repair(3, "cart", 2, 2));
        let found = saved.get(&key("cart", "a")).unwrap().to_vec();
        assert!(found == b"1" || found == b"2");
        drop(saved);
        run(&disk, 3, [set("cart", "a", "3")]);
        let saved = open(&disk, repair(4, "cart", 3, 3));
        // Nobody knows what was in a file whose start is damaged.
        let expected = if parts_in(&bytes).is_some() {
            b"2"
        } else {
            b"3"
        };
        assert_eq!(saved.get(&key("cart", "a")), Some(&expected[..]));
    }
}
