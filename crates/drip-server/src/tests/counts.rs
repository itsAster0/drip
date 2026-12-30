use super::*;

#[test]
fn anonymous_writes_are_bounded_and_reading_needs_permission() {
    let r = real("counts", |_| {});
    let post = |body: &[u8]| r.ask("POST /in.example/counts", "", body).0;
    let body=b"drip counts 1\nmsg 0000000000000000\napp in.example\nrelease 1\nday 2020-01-01\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n";
    assert_eq!(post(body), 404);
    r.add();
    assert_eq!(post(body), 404);
    assert_eq!(r.send(&r.dev.release(&r.state(), 1, 1)).0, 200);
    assert_eq!(post(body), 200);
    assert_eq!(post(body), 200);
    assert_eq!(post(&[0; 4097]), 413);
    assert_eq!(post(b"bad"), 400);
    assert_eq!(r.ask("GET /api/in.example/counts", "", b"").0, 401);
    for auth in [r.key(), r.owner()] {
        let (status, text) = r.text("GET /api/in.example/counts", &auth, b"");
        assert_eq!(status, 200);
        assert!(text.contains("1 starts"));
        assert!(!text.contains("0000000000000000"));
    }
}

#[test]
#[ignore = "100 seconds of real loopback HTTP, on Linux"]
fn measure_counts_http() {
    let r = real("load-counts", |s| s.log = Log::Off);
    r.add();
    assert_eq!(r.send(&r.dev.release(&r.state(), 1, 1)).0, 200);
    let memory = || {
        for line in std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
        {
            if line.starts_with("VmRSS:") || line.starts_with("VmHWM:") {
                println!("{line}")
            }
        }
    };
    let ticks = || {
        std::fs::read_to_string("/proc/self/stat")
            .unwrap()
            .split_whitespace()
            .skip(13)
            .take(2)
            .map(|n| n.parse::<u64>().unwrap())
            .sum::<u64>()
    };
    let mut micros = Vec::with_capacity(100_000);
    let day = &when(clock())[..10];
    memory();
    let cpu = ticks();
    let start = Instant::now();
    for id in 0..100_000 {
        let due = Duration::from_millis(id);
        if let Some(wait) = due.checked_sub(start.elapsed()) {
            thread::sleep(wait)
        }
        let body = format!(
            "drip counts 1\nmsg {id:016x}\napp in.example\nrelease 1\nchannel main\nday {day}\nid {id:032x}\nid_source keystore\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\nmem_peak 32 1\n"
        );
        let then = Instant::now();
        assert_eq!(r.ask("POST /in.example/counts", "", body.as_bytes()).0, 200);
        micros.push(then.elapsed().as_micros());
    }
    println!(
        "100,000 posts in {:?}, {} CPU ticks",
        start.elapsed(),
        ticks() - cpu
    );
    memory();
    micros.sort_unstable();
    println!(
        "round trip us: median {}, p95 {}, p99 {}",
        micros[50000], micros[95000], micros[99000]
    );
    let (code, text) = r.text("GET /api/in.example/counts", &r.owner(), b"");
    assert_eq!(code, 200);
    assert!(text.contains("100,000 starts"));
    println!("{}", text.lines().nth(1).unwrap());
    r.running.stop();
    let store = Folder::new(&r._temp.0.join("home/store")).unwrap();
    assert_eq!(store.list_deep("counts", 2).unwrap().len(), 1);
}

/// Phones `from..to` say how often they started this release today, and how often that went wrong.
fn told(
    keeper: &Keeper,
    counts: &crate::counts::Counts,
    release: u64,
    phones: std::ops::Range<u64>,
    starts: u64,
    bad: u64,
) {
    let day = &when((keeper.now)())[..10];
    for id in phones {
        let msg = release << 32 | id;
        let body = format!(
            "drip counts 1\nmsg {msg:016x}\napp {APP}\nrelease {release}\nday {day}\nid {id:032x}\nid_source random\nstarts {starts}\nbad {bad}\nbug_starts {bad}\ncrashes 0\n"
        );
        counts.take(keeper, APP, body.as_bytes()).unwrap();
    }
}

#[test]
fn a_bad_release_stops_by_itself_until_somebody_gives_it_again() {
    let temp = Temp::new("guard");
    let mut k = with_releases(&temp.0, 2);
    let counts = crate::counts::Counts::default();
    let oldest = NOW / 86_400 - 30;
    let look = |k: &Keeper| counts.stop_bad(k, APP, oldest).unwrap();
    ask(&k, "new main 10, 100 after 2d").unwrap();
    ask(&k, "guard main 2% 2x from 200").unwrap();
    let dev = quick_dev("Ann");
    dev.send(&k, &dev.release(&state(&k), 3, 3)).unwrap();
    assert_eq!(shown(&k, "main", "next"), Some((3, Some(10))));

    // 1 of 100 is bad with the one before, and at first with this one too.
    told(&k, &counts, 2, 0..99, 10, 0);
    told(&k, &counts, 2, 99..100, 10, 10);
    told(&k, &counts, 3, 0..99, 4, 0);
    told(&k, &counts, 3, 99..100, 4, 4);
    k.now = Box::new(|| NOW + 86_400);
    let before = k.book(APP).unwrap().count();
    look(&k);
    assert_eq!(k.book(APP).unwrap().count(), before);

    // Then four more phones have trouble. It's the same whether the counts are still in memory or in files.
    told(&k, &counts, 3, 100..104, 4, 3);
    counts.flush(&k).unwrap();
    look(&k);
    assert_eq!(shown(&k, "main", "next"), None);
    assert_eq!(main_has(&k), Some(2));
    let book = k.book(APP).unwrap();
    assert_eq!(book.count(), before + 1);
    let last = crate::words::told(&book).pop().unwrap();
    assert_eq!(last.by, crate::COUNTS);
    assert_eq!(
        last.what,
        "stopped release 3, version 1.2 in `main`: 16 of 416 starts were bad, and 10 of 1000 with the one before"
    );

    // Whoever gives it again has decided.
    ask(&k, "give main 3 50").unwrap();
    look(&k);
    assert_eq!(shown(&k, "main", "next"), Some((3, Some(50))));

    // Nobody can say it from outside, and it's off when somebody says so.
    assert!(ask(&k, "bad main 3 200 200 0 0").is_err());
    dev.send(&k, &dev.release(&state(&k), 4, 4)).unwrap();
    told(&k, &counts, 4, 0..60, 4, 4);
    ask(&k, "guard main off").unwrap();
    look(&k);
    assert_eq!(shown(&k, "main", "next"), Some((4, Some(10))));
    ask(&k, "guard main 2% 2x from 200").unwrap();
    // One for all phones only a person takes back.
    ask(&k, "share main 100").unwrap();
    look(&k);
    assert_eq!(main_has(&k), Some(4));
}

#[test]
fn a_guard_holds_while_a_plan_goes_on() {
    let temp = Temp::new("guard-plan");
    let mut k = with_releases(&temp.0, 2);
    let counts = crate::counts::Counts::default();
    ask(&k, "new main 10, 100 after 1d").unwrap();
    ask(&k, "guard main 2% 2x from 200").unwrap();
    let dev = quick_dev("Ann");
    dev.send(&k, &dev.release(&state(&k), 3, 3)).unwrap();
    told(&k, &counts, 3, 0..50, 4, 4);
    k.now = Box::new(|| NOW + 3_600);
    counts.stop_bad(&k, APP, NOW / 86_400 - 30).unwrap();
    k.now = Box::new(|| NOW + 2 * 86_400);
    k.tick().unwrap();
    assert_eq!((main_has(&k), shown(&k, "main", "next")), (Some(2), None));
}

#[test]
fn late_crashes_trip_stop_bad_and_respect_per_id_limit() {
    let temp = Temp::new("guard-late");
    let mut keeper = with_releases(&temp.0, 2);
    let counts = crate::counts::Counts::default();
    let oldest = NOW / 86_400 - 30;
    ask(&keeper, "new main 10, 100 after 2d").unwrap();
    ask(&keeper, "guard main 2% 2x from 200").unwrap();
    let dev = quick_dev("Ann");
    dev.send(&keeper, &dev.release(&state(&keeper), 3, 3))
        .unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Baseline healthy starts for release 2 and release 3.
    told(&keeper, &counts, 2, 0..100, 10, 0);
    told(&keeper, &counts, 3, 0..100, 4, 0);

    let day = when((keeper.now)())[..10].to_string();
    let send_late = |keeper: &Keeper, phone_id: u64, seq: u64, late: u64| {
        let msg = (3u64 << 32) | (seq << 16) | phone_id;
        let body = format!(
            "drip counts 1\nmsg {msg:016x}\napp {APP}\nrelease 3\nday {day}\nid {phone_id:032x}\nid_source random\nstarts 0\nbad 0\nbug_starts 0\ncrashes 0\nlate_crashes {late}\n"
        );
        counts.take(keeper, APP, body.as_bytes())
    };

    // Hostile: `starts 0, bad 1` is still rejected (`bad <= starts`).
    let bad_without_start = format!(
        "drip counts 1\nmsg ffffffffffffffff\napp {APP}\nrelease 3\nday {day}\nid {:032x}\nid_source random\nstarts 0\nbad 1\nbug_starts 0\ncrashes 1\n",
        1u64
    );
    assert_eq!(
        counts.take(&keeper, APP, bad_without_start.as_bytes()),
        Err(400)
    );

    // Hostile: phone 0 already sent 14 starts today (10 on release 2, 4 on release 3); it can send
    // at most 36 late crashes today, gets HTTP 429 past 50, and alone cannot trip `--stop-bad` (needs 5 distinct phones).
    assert_eq!(send_late(&keeper, 0, 1, 36), Ok(()));
    assert_eq!(send_late(&keeper, 0, 2, 1), Err(429));
    keeper.now = Box::new(|| NOW + 86_400);
    counts.stop_bad(&keeper, APP, oldest).unwrap();
    assert_eq!(
        shown(&keeper, "main", "next"),
        Some((3, Some(10))),
        "one phone must not stop a release"
    );

    // Four more distinct phones report late crashes (5 phones total) -> `--stop-bad` pauses `.next` only.
    for phone_id in 1..5 {
        assert_eq!(send_late(&keeper, phone_id, 1, 5), Ok(()));
    }
    counts.flush(&keeper).unwrap();
    counts.stop_bad(&keeper, APP, oldest).unwrap();
    assert_eq!(shown(&keeper, "main", "next"), None);
    assert_eq!(main_has(&keeper), Some(2));

    let report = counts.report(&keeper, APP, oldest).unwrap();
    let text = report.text();
    assert!(text.contains("56 late crashes"), "{text}");
}
