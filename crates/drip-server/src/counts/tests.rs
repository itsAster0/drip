use super::*;

pub(super) const BODY: &str = "drip counts 1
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

#[test]
fn numbers_places_clocks_and_random_bytes() {
    let day = date("2026-12-26").unwrap();
    let parse = |s: &str| Message::parse("in.example", s.as_bytes(), day);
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
    // `bad <= starts` stays enforced even when `late_crashes` is present.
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
        let _ = Message::parse("in.example", &bytes, day);
        bytes.extend_from_slice(&sha256(&bytes).0);
        assert!(Message::parse("in.example", &bytes, day).is_none());
    }
}

#[test]
fn distinct_phones_and_unions() {
    let mut all = Sketch::default();
    let mut halves = [Sketch::default(), Sketch::default()];
    for i in 1..=1_000_000u64 {
        let hash = hash(&format!("{i:032x}"));
        all.insert(hash);
        halves[i as usize % 2].insert(hash);
        if [100, 256, 1000, 100_000, 1_000_000].contains(&i) {
            let mut together = halves[0].clone();
            together.join(&halves[1]);
            together.join(&halves[0]);
            assert_eq!(together.count(), all.count());
            let n = all.count();
            println!("{i} ids: {n}");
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
    let parse = |s: &str| Message::parse("in.example", s.as_bytes(), date("2026-12-26").unwrap());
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
            let msg = Message::parse("in.example", body.as_bytes(), day).unwrap();
            assert_eq!(
                live.take("in.example", msg),
                if i == 12 { Err(429) } else { Ok(()) }
            );
        }
    }
    let d = &live.days[&("in.example".into(), day)];
    assert_eq!(d.rows.values().next().unwrap().n[STARTS], 48);
    assert_eq!(d.undone[&2], 12);
    assert_eq!(d.people[&1].count(), 1);
}

fn sample() -> Day {
    let mut live = Live::default();
    live.take(
        "in.example",
        Message::parse("in.example", BODY.as_bytes(), date("2026-12-26").unwrap()).unwrap(),
    )
    .unwrap();
    live.days.pop_first().unwrap().1
}

#[test]
fn aggregate_codec_never_accepts_a_cut_file_or_bad_place() {
    let mut data = sample();
    for i in 0..999 {
        data.people
            .entry(1)
            .or_default()
            .insert(hash(&format!("{i}")))
    }
    let bytes = disk::encode(&data, &BTreeSet::new());
    let (copy, _) = disk::decode(&bytes).unwrap();
    assert_eq!(copy.people[&1].count(), data.people[&1].count());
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
    assert_eq!(data.bad_people[&1].count(), 1);
    assert_eq!(data.bad_people[&2].count(), 1);
    data.rows.values_mut().next().unwrap().n[LATE_CRASH] = 3;
    let bytes = disk::encode(&data, &BTreeSet::new());
    let (copy, _) = disk::decode(&bytes).unwrap();
    assert_eq!(copy.rows.values().next().unwrap().n[LATE_CRASH], 3);
    // Older `DC1` and `DC2` headers are not accepted.
    for old_tag in [b'1', b'2'] {
        let mut stale = bytes.clone();
        stale.truncate(stale.len() - 32);
        stale[2] = old_tag;
        stale.extend(sha256(&stale).0);
        assert!(disk::decode(&stale).is_none());
    }
}

#[test]
fn two_writers_and_a_stop_on_either_side_of_every_step() {
    use crate::store::{Folder, Store, tests::Temp};
    let temp = Temp::new("fold");
    for after in [false, true] {
        for step in 0..100 {
            let store = Folder::new(&temp.0.join(format!("{step}-{after}"))).unwrap();
            let path = "counts/in.example/2026-12-26";
            let bytes = disk::encode(&sample(), &BTreeSet::new());
            let part = |n| format!("{path}/part-0000000000000001-{n}");
            store.create(&part(1), &bytes).unwrap();
            disk::compact(&store, path).unwrap();
            store.create(&part(2), &bytes).unwrap();
            store.stops.at(step, after);
            let _ = disk::compact(&store, path);
            let (stopped, _) = store.stops.end();
            // Lost acknowledgement. A re-created part has already been folded.
            store.create(&part(2), &bytes).unwrap();
            store.create(&part(3), &bytes).unwrap();
            std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| disk::compact(&store, path).unwrap());
                }
            });
            let total = disk::read(&store, path).unwrap();
            assert_eq!(total.rows.values().next().unwrap().n[STARTS], 12);
            assert_eq!(total.people[&1].count(), 1);
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn oversized_snapshots_are_refused_by_the_store() {
    use crate::store::{Folder, Store, tests::Temp};
    let temp = Temp::new("large-counts");
    let store = Folder::new(&temp.0).unwrap();
    let path = "counts/in.example/2026-12-26/snap-1";
    store.create(path, &[]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(temp.0.join(path))
        .unwrap()
        .set_len((8 << 20) + 1)
        .unwrap();
    assert!(matches!(store.read(path), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
}

#[test]
fn keep_only_retained_days() {
    use crate::store::{Folder, Store, tests::Temp};
    let temp = Temp::new("expiry");
    let store = Folder::new(&temp.0).unwrap();
    for day in ["2026-12-25", "2026-12-26"] {
        store
            .create(
                &format!("counts/in.example/{day}/part-0000000000000001-1"),
                &disk::encode(&sample(), &BTreeSet::new()),
            )
            .unwrap();
    }
    disk::maintain(&store, date("2026-12-26").unwrap()).unwrap();
    assert_eq!(store.list_deep("counts", 2).unwrap().len(), 1);
    assert!(
        store
            .list("counts/in.example/2026-12-25")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_damaged_day_keeps_nothing_else_back() {
    use crate::store::{Folder, Store, tests::Temp};
    let temp = Temp::new("damaged-counts");
    let store = Folder::new(&temp.0).unwrap();
    let good = disk::encode(&sample(), &BTreeSet::new());
    let put = |app: &str, day: &str, bytes: &[u8]| {
        let path = format!("counts/{app}/{day}/part-0000000000000001-1");
        assert!(store.create(&path, bytes).unwrap());
    };
    put("in.a", "2026-12-24", b"DC1 damaged");
    put("in.a", "2026-12-25", &good);
    put("in.b", "2026-12-25", &good);
    assert!(disk::maintain(&store, date("2026-12-24").unwrap()).is_err());
    for app in ["in.a", "in.b"] {
        let folder = format!("counts/{app}/2026-12-25");
        assert_eq!(store.list(&folder).unwrap(), ["snap-1"]);
    }
    let now = date("2026-12-26").unwrap() * DAY;
    let keeper = Keeper {
        store: Box::new(store),
        now: Box::new(move || now),
        verify: std::sync::Arc::new(|_, _, _| false),
        tell: Box::new(|_| {}),
        seen: Default::default(),
    };
    let counts = Counts::default();
    let look = || {
        let report = counts.report(&keeper, "in.a", now / DAY - 7).unwrap();
        assert!(report.text().contains("left out: 2026-12-24."));
        assert_eq!(report.days.len(), 1);
        report.days["2026-12-25"].starts
    };
    assert_eq!(look(), 4);
    // The same names need no second read. A new part does.
    let snap = temp.0.join("counts/in.a/2026-12-25/snap-1");
    let kept = std::fs::read(&snap).unwrap();
    std::fs::write(&snap, b"not read").unwrap();
    assert_eq!(look(), 4);
    std::fs::write(&snap, kept).unwrap();
    let part = "counts/in.a/2026-12-25/part-0000000000000001-2";
    assert!(keeper.store.create(part, &good).unwrap());
    assert_eq!(look(), 8);
}

#[test]
fn days_in_memory_have_a_limit() {
    let seen = SeenDays::default();
    let mut data = Day::default();
    for r in 0..256 {
        let sketch = data.people.entry(r).or_default();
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
fn report_bounds_release_details_and_keeps_period_totals() {
    let mut report = Report::default();
    for batch in (0..5).rev() {
        let mut day = Day::default();
        for i in 0..256 {
            let mut t = Totals::default();
            t.n[STARTS] = 1;
            day.rows
                .insert((batch * 256 + i, String::new(), String::new()), t);
        }
        day.undone.insert(7, 1);
        report.add(&format!("2026-12-2{batch}"), &day);
    }
    assert_eq!(report.rows().count(), 1024);
    assert_eq!(report.rows().last().unwrap().0, 256);
    assert_eq!(report.months["2026-12"].starts, 1280);
    assert!(report.text().contains("newest 1,024 releases"));
}

#[test]
fn report_joins_days_and_releases_and_compares_rates() {
    let mut report = Report::default();
    let mut day = sample();
    report.add("2026-12-26", &day);
    let mut before = Totals::default();
    before.n[STARTS] = 1000;
    day.rows.insert((0, String::new(), String::new()), before);
    day.rows.values_mut().last().unwrap().n[STARTS] = 1000;
    day.rows.values_mut().last().unwrap().n[WARN] = 50;
    report.add("2026-12-27", &day);
    let text = report.text();
    assert!(text.contains("2026-12: 1 phone"));
    assert!(text.contains("51 of 1,004 starts over the warning, 2 stopped"));
    assert!(text.contains("drip bug release/sent/1-1f0c2a9b4e8d7c6a.lines \"Memory 3:7 0:2\""));
    assert!(text.starts_with("Warning"));
    assert_eq!(report.days.len(), 2);
    assert_eq!(report.months.len(), 1);
}

#[test]
#[ignore = "90 days of 5-minute parts, 9 million phone ids"]
fn measure_counts_bucket() {
    use crate::store::{Folder, Store, tests::Temp};
    let temp = Temp::new("volume");
    let store = Folder::new(&temp.0).unwrap();
    let mut next = 0;
    let mut uploaded = 0;
    let mut calls = 0;
    for day in 0..90 {
        let path = format!(
            "counts/in.example/{}",
            stamp(date("2026-09-01").unwrap() + day)
        );
        for slot in 0..288 {
            let mut data = Day::default();
            let mut t = Totals::default();
            for id in slot * 100000 / 288..(slot + 1) * 100000 / 288 {
                data.people
                    .entry(1)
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
    let paths = store.list_deep("counts", 2).unwrap();
    assert_eq!(paths.len(), 90);
    let kept: usize = paths
        .iter()
        .map(|path| store.read(path).unwrap().unwrap().len())
        .sum();
    println!(
        "{next} parts, {uploaded} uploaded part bytes, {} snapshots, {kept} bytes, {calls} object operations plus hourly scans",
        paths.len()
    );
}
