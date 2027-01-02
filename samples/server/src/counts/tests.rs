use super::*;
use drip_server_core::Folder;

const BODY: &str = "drip counts 1
msg 9c4e1a2b3d5f7081
app in.example
build 1f0c2a9b4e8d7c6a
release 1
channel main
day 2026-12-26
id 8f3a1c09e4b27d65a1c3e5f7092b4d68
id_source keystore
starts 4
bad 1
bug_starts 1
crashes 0
cut 1
mem_warn 1
mem_over 1
mem_lower 2
mem_peak 32 2
mem_peak more 1
bug 1 Memory 3:7 0:2
undone 2
";

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("counts-{name}-{}", crate::random().unwrap()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn own(temp: &Temp) -> Own {
    let folder = Folder::new(&temp.0.join("store")).unwrap();
    Own::new(Arc::new(folder), "counts").unwrap()
}

#[test]
fn numbers_places_clocks_and_random_bytes() {
    let day = date("2026-12-26").unwrap();
    let parse = |s: &str| Incoming::parse("in.example", s.as_bytes(), day);
    let msg = parse(BODY).unwrap();
    assert_eq!(msg.day, day);
    assert_eq!(msg.totals.n[LOWER], 2);
    for (from, to) in [
        ("app in.example", "app other.app"),
        ("release 1", "release +1"),
        ("bug 1", "bug 2"),
        ("Memory", "<script>"),
        ("Memory", "$(touch)"),
        ("3:7", "3:-1"),
        ("cut 1", "cut 4"),
        ("2026-12-26", "2026-02-29"),
        ("mem_warn 1", "mem_warn 5"),
        ("mem_peak more", "mem_peak 32"),
        ("mem_peak 32 2", "mem_peak 32 4"),
        ("bad 1", "bad 0"),
        ("id_source keystore\n", ""),
        ("channel main", "channel ../etc"),
        ("crashes 0", "crashes 0\ncrashes 0"),
        ("crashes 0", "crashes 0\nlate_crashes 51"),
        ("crashes 0", "crashes 0\nlate_crashes 1\nlate_crashes 1"),
        ("undone 2", "undone 2\nundone 2"),
        ("build 1f0c2a9b4e8d7c6a", "build 1"),
    ] {
        assert!(parse(&BODY.replace(from, to)).is_none(), "{to}");
    }
    let late_only = "drip counts 1\nmsg 9c4e1a2b3d5f7082\napp in.example\nrelease 1\nday 2026-12-26\nstarts 0\nbad 0\nbug_starts 0\ncrashes 0\nlate_crashes 2\n";
    let parsed_late = parse(late_only).unwrap();
    assert_eq!(parsed_late.totals.n[STARTS], 0);
    assert_eq!(parsed_late.totals.n[BAD], 0);
    assert_eq!(parsed_late.totals.n[LATE_CRASH], 2);
    assert!(parse(&late_only.replace("bad 0", "bad 1")).is_none());
    for offset in [-8, -7, 1, 2] {
        let sent = day.strict_add_signed(offset);
        let msg = parse(&BODY.replace("2026-12-26", &stamp(sent))).unwrap();
        assert_eq!(
            msg.day,
            if (-7..=1).contains(&offset) {
                sent
            } else {
                day
            }
        );
    }
    for n in 0..BODY.len() {
        let mut bytes = BODY.as_bytes()[..n].to_vec();
        let _ = Incoming::parse("in.example", &bytes, day);
        bytes.extend_from_slice(&sha256(&bytes).0);
        assert!(Incoming::parse("in.example", &bytes, day).is_none());
    }
}

#[test]
fn distinct_phones_and_unions() {
    let mut all = Sketch::default();
    let mut halves = [Sketch::default(), Sketch::default()];
    for i in 1..=100_000u64 {
        let hash = hash(&format!("{i:032x}"));
        all.insert(hash);
        halves[i as usize % 2].insert(hash);
        if [100, 256, 1000, 100_000].contains(&i) {
            let mut together = halves[0].clone();
            together.join(&halves[1]);
            together.join(&halves[0]);
            assert_eq!(together.count(), all.count());
            let n = all.count();
            assert!(if i <= 256 {
                n == i
            } else {
                n.abs_diff(i) * 100 < i * 5
            });
        }
    }
}

#[test]
fn a_batch_too_large_to_ever_fit_is_rejected_without_retry() {
    let body = BODY
        .replace("starts 4", "starts 20")
        .replace("bad 1", "bad 17")
        .replace("bug_starts 1", "bug_starts 17")
        .replace("bug 1 Memory", "bug 17 Memory");
    let parse = |s: &str| Incoming::parse("in.example", s.as_bytes(), date("2026-12-26").unwrap());
    assert!(parse(&body.replace("bug 17 Memory", "bug 16 Memory")).is_some());
    assert!(parse(&body).is_none());
}

#[test]
fn duplicate_retries_and_daily_limits() {
    let day = date("2026-12-26").unwrap();
    let mut live = Live::default();
    for i in 0..13 {
        let body = BODY.replace("9c4e1a2b3d5f7081", &format!("{i:016x}"));
        for _ in 0..2 {
            let msg = Incoming::parse("in.example", body.as_bytes(), day).unwrap();
            assert_eq!(
                live.take("in.example", msg).map(|_| ()),
                if i == 12 { Err(429) } else { Ok(()) }
            );
        }
    }
    let d = &live.days[&("in.example".into(), day)];
    assert_eq!(d.rows.values().next().unwrap().n[STARTS], 48);
    assert_eq!(d.undone[&(2, "main".into())], 12);
    assert_eq!(d.people[&(1, "main".into())].count(), 1);
}

fn sample() -> Day {
    let mut live = Live::default();
    live.take(
        "in.example",
        Incoming::parse("in.example", BODY.as_bytes(), date("2026-12-26").unwrap()).unwrap(),
    )
    .unwrap();
    live.days.pop_first().unwrap().1
}

#[test]
fn aggregate_codec_never_accepts_a_cut_file_or_bad_place() {
    let mut data = sample();
    for i in 0..999 {
        data.people
            .entry((1, "main".into()))
            .or_default()
            .insert(hash(&format!("{i}")));
    }
    let bytes = disk::encode(&data, &BTreeSet::new());
    let (copy, _) = disk::decode(&bytes).unwrap();
    assert_eq!(
        copy.people[&(1, "main".into())].count(),
        data.people[&(1, "main".into())].count()
    );
    for n in 0..bytes.len() {
        assert!(disk::decode(&bytes[..n]).is_none());
        let mut changed = bytes[..n].to_vec();
        changed.extend_from_slice(&sha256(&changed).0);
        if n != bytes.len() - 32 {
            assert!(disk::decode(&changed).is_none())
        }
    }
    data.rows
        .values_mut()
        .next()
        .unwrap()
        .bugs
        .insert("<script>".into(), 1);
    assert!(disk::decode(&disk::encode(&data, &BTreeSet::new())).is_none());
}

#[test]
fn older_count_files_are_refused_and_late_crashes_round_trip() {
    let mut data = sample();
    assert_eq!(data.bad_people[&(1, "main".into())].count(), 1);
    assert_eq!(data.bad_people[&(2, "main".into())].count(), 1);
    data.rows.values_mut().next().unwrap().n[LATE_CRASH] = 3;
    let bytes = disk::encode(&data, &BTreeSet::new());
    let (copy, _) = disk::decode(&bytes).unwrap();
    assert_eq!(copy.rows.values().next().unwrap().n[LATE_CRASH], 3);
    for old_tag in *b"1234" {
        let mut stale = bytes.clone();
        stale.truncate(stale.len() - 32);
        stale[2] = old_tag;
        stale.extend(sha256(&stale).0);
        assert!(disk::decode(&stale).is_none());
    }
}

#[test]
fn two_writers_on_a_store_keep_every_part() {
    let temp = Temp::new("writers");
    let store = own(&temp);
    let path = "in.example/2026-12-26";
    let bytes = disk::encode(&sample(), &BTreeSet::new());
    store
        .create(&format!("{path}/part-0000000000000001-1"), &bytes)
        .unwrap();
    disk::compact(&store, path).unwrap();
    store
        .create(&format!("{path}/part-0000000000000001-2"), &bytes)
        .unwrap();
    // A lost acknowledgement re-creates a part that was already folded.
    store
        .create(&format!("{path}/part-0000000000000001-2"), &bytes)
        .unwrap();
    store
        .create(&format!("{path}/part-0000000000000001-3"), &bytes)
        .unwrap();
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| disk::compact(&store, path).unwrap());
        }
    });
    let total = disk::read(&store, path).unwrap();
    assert_eq!(total.rows.values().next().unwrap().n[STARTS], 12);
    assert_eq!(total.people[&(1, "main".into())].count(), 1);
}

#[test]
fn keep_only_retained_days() {
    let temp = Temp::new("expiry");
    let store = own(&temp);
    for day in ["2026-12-25", "2026-12-26"] {
        store
            .create(
                &format!("in.example/{day}/part-0000000000000001-1"),
                &disk::encode(&sample(), &BTreeSet::new()),
            )
            .unwrap();
    }
    disk::maintain(&store, date("2026-12-26").unwrap()).unwrap();
    assert_eq!(
        store.list("in.example/2026-12-25").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(store.list("in.example/2026-12-26").unwrap(), ["snap-1"]);
}

#[test]
fn an_own_id_is_kept_only_for_the_handler_and_never_in_the_day() {
    let day = date("2026-12-26").unwrap();
    let body = BODY
        .replace("id 8f3a1c09e4b27d65a1c3e5f7092b4d68", "id shop-42")
        .replace("id_source keystore", "id_source own");
    let msg = Incoming::parse("in.example", body.as_bytes(), day).unwrap();
    assert_eq!(msg.own_id.as_deref(), Some("shop-42"));
    assert_eq!(msg.totals.n[OWN], 1);
    let mut live = Live::default();
    let message = live.take("in.example", msg).unwrap().unwrap();
    assert_eq!(message.app, "in.example");
    assert_eq!(message.id, "shop-42");
    assert_eq!(message.release, 1);
    assert_eq!(message.channel, "main");
    assert_eq!(message.day, "2026-12-26");
    assert_eq!(message.starts, 4);
    assert_eq!(message.bad, 1);
    assert_eq!(message.bug_starts, 1);
    assert_eq!(message.cut, 1);
    assert_eq!(message.mem_warn, 1);
    assert_eq!(message.mem_lower, 2);
    assert_eq!(message.mem_peak_32, 2);
    assert_eq!(message.mem_peak_more, 1);
    assert_eq!(message.bugs[&"Memory 3:7 0:2".to_string()], 1);
    assert_eq!(message.undone, [2]);
    let data = live.days.pop_first().unwrap().1;
    assert_eq!(
        data.people[&(1, "main".into())].count(),
        1,
        "own ids count as phones"
    );
    assert_eq!(
        data.bad_people[&(1, "main".into())].count(),
        1,
        "own ids with a bad start count as bad phones"
    );
    assert_eq!(data.bad_people[&(2, "main".into())].count(), 1);
    assert_eq!(data.rows.values().next().unwrap().n[STARTS], 4);
    let bytes = disk::encode(&data, &BTreeSet::new());
    assert!(!bytes.windows(b"shop-42".len()).any(|w| w == b"shop-42"));
    let mut report = report::Report::default();
    report.add("2026-12-26", &data);
    let json = String::from_utf8(report.json("in.example", |_| true)).unwrap();
    assert!(json.contains("\"own\":1"), "{json}");
    assert!(json.contains("\"keystore\":0"), "{json}");
    assert!(json.contains("\"random\":0"), "{json}");
    assert!(json.contains("\"phones\":1"), "{json}");
    assert!(!json.contains("shop-42"), "{json}");
    // Unicode is allowed, up to 64 characters, without control characters.
    let good = BODY
        .replace("id 8f3a1c09e4b27d65a1c3e5f7092b4d68", "id caf\u{e9}-42")
        .replace("id_source keystore", "id_source own");
    assert!(Incoming::parse("in.example", good.as_bytes(), day).is_some());
    for bad in [
        BODY.replace("id 8f3a1c09e4b27d65a1c3e5f7092b4d68", "id ")
            .replace("id_source keystore", "id_source own"),
        BODY.replace(
            "id 8f3a1c09e4b27d65a1c3e5f7092b4d68",
            &format!("id {}", "a".repeat(65)),
        )
        .replace("id_source keystore", "id_source own"),
        BODY.replace("id 8f3a1c09e4b27d65a1c3e5f7092b4d68", "id a\tb")
            .replace("id_source keystore", "id_source own"),
    ] {
        assert!(Incoming::parse("in.example", bad.as_bytes(), day).is_none());
    }
    // One own id has the same daily limits as any other id.
    let mut live = Live::default();
    for i in 0..13 {
        let body = body.replace("9c4e1a2b3d5f7081", &format!("{i:016x}"));
        let msg = Incoming::parse("in.example", body.as_bytes(), day).unwrap();
        assert_eq!(
            live.take("in.example", msg).map(|_| ()),
            if i == 12 { Err(429) } else { Ok(()) }
        );
    }
}

#[test]
fn report_joins_days_and_leaves_out_a_damaged_day() {
    let temp = Temp::new("report-damage");
    let store = own(&temp);
    let good = disk::encode(&sample(), &BTreeSet::new());
    let put = |app: &str, day: &str, bytes: &[u8]| {
        store
            .create(&format!("{app}/{day}/part-0000000000000001-1"), bytes)
            .unwrap();
    };
    put("in.a", "2026-12-24", b"DC5 damaged");
    put("in.a", "2026-12-25", &good);
    put("in.b", "2026-12-25", &good);
    let counts = Counts::open(store.clone(), None).unwrap();
    let now = date("2026-12-26").unwrap() * DAY;
    let report = counts.report("in.a", now, now / DAY - 7).unwrap();
    assert_eq!(report.damaged, ["2026-12-24"]);
    let json = String::from_utf8(report.json("in.a", |_| true)).unwrap();
    assert!(json.contains("\"day\":\"2026-12-25\""), "{json}");
    assert!(json.contains("\"starts\":4"), "{json}");
    assert!(json.contains("\"damaged_days\":[\"2026-12-24\"]"), "{json}");
    assert!(!json.contains("2026-12-24\",\"release"), "{json}");
    let limited = String::from_utf8(report.json("in.a", |channel| channel == "beta")).unwrap();
    assert!(!limited.contains("\"channel\":\"main\""), "{limited}");
    assert!(!limited.contains("\"starts\":4"), "{limited}");
    // The newest day is the newest one that this login may see.
    let mut two = counts.report("in.a", now, now / DAY - 7).unwrap();
    let (key, entry) = two.entries.iter().next().unwrap();
    let (release, entry) = (key.1, entry.clone());
    (two.entries).insert(("2026-12-26".into(), release, "secret".into()), entry);
    let seen = String::from_utf8(two.json("in.a", |channel| channel == "main")).unwrap();
    assert!(seen.contains("\"share\":100"), "{seen}");
    let other = counts.report("in.b", now, now / DAY - 7).unwrap();
    assert_eq!(other.damaged.len(), 0);
    assert!(
        String::from_utf8(other.json("in.b", |_| true))
            .unwrap()
            .contains("\"starts\":4")
    );
}

#[test]
fn a_hanging_function_has_one_worker_and_a_bounded_queue() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    let temp = Temp::new("hand-queue");
    let store = own(&temp);
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let started_in = started.clone();
    let release_in = release.clone();
    let before = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("Threads:")?.trim().parse::<usize>().ok())
        });
    let counts = Counts::open(
        store,
        Some(Arc::new(move |_: &Message| {
            started_in.store(true, Ordering::SeqCst);
            let (lock, wait) = &*release_in;
            let mut done = lock.lock().unwrap();
            while !*done {
                done = wait.wait(done).unwrap();
            }
        })),
    )
    .unwrap();
    let day = date("2026-12-26").unwrap();
    let now = day * DAY;
    let began = Instant::now();
    for at in 0..2_000u64 {
        let body = format!(
            "drip counts 1\nmsg {at:016x}\napp in.example\nrelease 1\nday 2026-12-26\nid own-{at}\nid_source own\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
        );
        let message = counts
            .take("in.example", body.as_bytes(), now, |_, _| true)
            .unwrap()
            .unwrap();
        counts.hand(message);
    }
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    for _ in 0..200 {
        if started.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started.load(Ordering::SeqCst));
    assert!(counts.queue_full.load(Ordering::Relaxed));
    if let Some(before) = before {
        let after = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("Threads:")?.trim().parse::<usize>().ok())
            });
        if let Some(after) = after {
            assert!(after <= before + 50, "{before} threads became {after}");
        }
    }
    {
        let (lock, wait) = &*release;
        *lock.lock().unwrap() = true;
        wait.notify_all();
    }
}

#[test]
fn flush_writes_parts_and_drop_writes_the_last_days() {
    let temp = Temp::new("flush");
    let store = own(&temp);
    let counts = Counts::open(store.clone(), None).unwrap();
    let day = date("2026-12-26").unwrap();
    let body = BODY;
    counts
        .take("in.example", body.as_bytes(), day * DAY, |release, _| {
            release == 1
        })
        .unwrap();
    counts.flush().unwrap();
    let names = store.list("in.example/2026-12-26").unwrap();
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("part-"));
    counts
        .take(
            "in.example",
            BODY.replace("9c4e1a2b3d5f7081", "9c4e1a2b3d5f7082")
                .as_bytes(),
            day * DAY,
            |_, _| true,
        )
        .unwrap();
    drop(counts);
    let names = store.list("in.example/2026-12-26").unwrap();
    assert_eq!(names.len(), 2);
}

/// A store that stops before or after one of its writes. After `end`, it writes again.
struct Stopping {
    inner: Own,
    steps: std::sync::atomic::AtomicUsize,
    at: usize,
    after: bool,
    active: std::sync::atomic::AtomicBool,
    stopped: std::sync::atomic::AtomicBool,
}

impl Stopping {
    fn new(inner: Own, at: usize, after: bool) -> Self {
        Self {
            inner,
            steps: std::sync::atomic::AtomicUsize::new(0),
            at,
            after,
            active: std::sync::atomic::AtomicBool::new(true),
            stopped: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn step<T>(&self, write: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        use std::sync::atomic::Ordering;
        if self.active.load(Ordering::SeqCst) && self.stopped.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let now = self.steps.fetch_add(1, Ordering::SeqCst);
        if self.active.load(Ordering::SeqCst) && now == self.at {
            self.stopped.store(true, Ordering::SeqCst);
            if self.after {
                write()?;
            }
            return Err(io::ErrorKind::StorageFull.into());
        }
        write()
    }

    fn end(&self) -> bool {
        self.active
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.stopped
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }
}

impl drip_server_core::Store for Stopping {
    fn read(&self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        drip_server_core::Store::read(&self.inner, path, limit)
    }
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        self.step(|| drip_server_core::Store::create(&self.inner, path, bytes))
    }
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.step(|| drip_server_core::Store::replace(&self.inner, path, bytes))
    }
    fn remove(&self, path: &str) -> io::Result<()> {
        self.step(|| drip_server_core::Store::remove(&self.inner, path))
    }
    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        drip_server_core::Store::list(&self.inner, folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<drip_server_core::Meta>> {
        drip_server_core::Store::meta(&self.inner, path)
    }
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.step(|| drip_server_core::Store::touch(&self.inner, path, bytes))
    }
}

#[test]
fn two_writers_and_a_stop_on_either_side_of_every_step() {
    for after in [false, true] {
        for step in 0..100 {
            let temp = Temp::new(&format!("stop-{step}-{after}"));
            let store = own(&temp);
            let path = "in.example/2026-12-26";
            let bytes = disk::encode(&sample(), &BTreeSet::new());
            let part = |n| format!("{path}/part-0000000000000001-{n}");
            store.create(&part(1), &bytes).unwrap();
            disk::compact(&store, path).unwrap();
            store.create(&part(2), &bytes).unwrap();
            let stopping = Stopping::new(store.clone(), step, after);
            let _ = disk::compact(&stopping, path);
            let stopped = stopping.end();
            // Lost acknowledgement. A re-created part has already been folded.
            stopping.create(&part(2), &bytes).unwrap();
            stopping.create(&part(3), &bytes).unwrap();
            std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| disk::compact(&stopping, path).unwrap());
                }
            });
            let total = disk::read(&stopping, path).unwrap();
            assert_eq!(total.rows.values().next().unwrap().n[STARTS], 12);
            assert_eq!(total.people[&(1, "main".into())].count(), 1);
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn oversized_snapshots_are_refused_by_the_store() {
    let temp = Temp::new("large-counts");
    let store = own(&temp);
    let path = "in.example/2026-12-26/snap-1";
    store.create(path, &[]).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(temp.0.join("store/own/counts").join(path))
        .unwrap();
    file.set_len((FILE_LIMIT + 1) as u64).unwrap();
    assert!(matches!(
        drip_server_core::Store::read(&store, path, FILE_LIMIT),
        Err(e) if e.kind() == io::ErrorKind::InvalidData
    ));
}

#[test]
fn a_damaged_day_keeps_nothing_else_back() {
    let temp = Temp::new("damaged-counts");
    let store = own(&temp);
    let good = disk::encode(&sample(), &BTreeSet::new());
    let put = |app: &str, day: &str, bytes: &[u8]| {
        let path = format!("{app}/{day}/part-0000000000000001-1");
        assert!(store.create(&path, bytes).unwrap());
    };
    put("in.a", "2026-12-24", b"DC5 damaged");
    put("in.a", "2026-12-25", &good);
    put("in.b", "2026-12-25", &good);
    assert!(disk::maintain(&store, date("2026-12-24").unwrap()).is_err());
    for app in ["in.a", "in.b"] {
        let folder = format!("{app}/2026-12-25");
        assert_eq!(store.list(&folder).unwrap(), ["snap-1"]);
    }
    let now = date("2026-12-26").unwrap() * DAY;
    let counts = Counts::open(store.clone(), None).unwrap();
    let look = || {
        let report = counts.report("in.a", now, now / DAY - 7).unwrap();
        assert_eq!(report.damaged, ["2026-12-24"]);
        let (rows, _) = report.view(|_| true);
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|row| row.day == "2026-12-25"));
        rows.iter().map(|row| row.starts).sum::<u64>()
    };
    assert_eq!(look(), 4);
    // The same names need no second read. A new part does.
    let snap = temp.0.join("store/own/counts/in.a/2026-12-25/snap-1");
    let kept = std::fs::read(&snap).unwrap();
    std::fs::write(&snap, b"not read").unwrap();
    assert_eq!(look(), 4);
    std::fs::write(&snap, kept).unwrap();
    let part = "in.a/2026-12-25/part-0000000000000001-2";
    assert!(store.create(part, &good).unwrap());
    assert_eq!(look(), 8);
}

#[test]
fn days_in_memory_have_a_limit() {
    let seen = SeenDays::default();
    let mut data = Day::default();
    for r in 0..256 {
        let sketch = data.people.entry((r, String::new())).or_default();
        (0..300).for_each(|i| sketch.insert(hash(&format!("{r} {i}"))));
    }
    for day in 0..40 {
        seen.day("in.a", day, &[], || Ok(data.clone())).unwrap();
        let kept = seen.0.lock().unwrap();
        assert!(kept.0 <= SEEN && !kept.1.is_empty());
        assert_eq!(kept.0, kept.1.values().map(|it| it.size).sum::<usize>());
    }
}

#[test]
#[ignore = "90 days of 5-minute parts, 9 million phone ids"]
fn measure_counts_bucket() {
    let temp = Temp::new("volume");
    let store = own(&temp);
    let mut next = 0;
    let mut uploaded = 0;
    let mut calls = 0;
    for day in 0..90 {
        let path = format!("in.example/{}", stamp(date("2026-09-01").unwrap() + day));
        for slot in 0..288 {
            let mut data = Day::default();
            let mut t = Totals::default();
            for id in slot * 100000 / 288..(slot + 1) * 100000 / 288 {
                data.people
                    .entry((1, "main".into()))
                    .or_default()
                    .insert(hash(&format!("{id:032x}")));
                t.n[STARTS] += 1;
                t.n[KEYSTORE] += 1;
                t.n[PEAK] += 1;
            }
            data.rows
                .insert((1, "0123456789abcdef".into(), "main".into()), t);
            let bytes = disk::encode(&data, &BTreeSet::new());
            next += 1;
            uploaded += bytes.len();
            assert!(
                store
                    .create(&format!("{path}/part-0000000000000001-{next}"), &bytes)
                    .unwrap()
            );
            calls += 1;
            if slot % 12 == 11 {
                disk::compact(&store, &path).unwrap();
                // One list before, twelve part reads, create, list after, twelve deletes. The old snapshot adds a read and delete.
                calls += 27 + if slot > 11 { 2 } else { 0 };
            }
        }
        assert_eq!(
            disk::read(&store, &path)
                .unwrap()
                .rows
                .values()
                .next()
                .unwrap()
                .n[STARTS],
            100000
        );
    }
    let paths = store.list_deep("in.example", 1).unwrap();
    assert_eq!(paths.len(), 90);
    let kept: usize = paths
        .iter()
        .map(|path| {
            drip_server_core::Store::read(&store, path, FILE_LIMIT)
                .unwrap()
                .unwrap()
                .len()
        })
        .sum();
    println!(
        "{next} parts, {uploaded} uploaded part bytes, {} snapshots, {kept} bytes, {calls} object operations plus hourly scans",
        paths.len()
    );
}
