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
