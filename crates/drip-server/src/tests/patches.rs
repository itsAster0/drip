use super::*;
use crate::patches::Bases;
use drip_engine::release::{file_path, patch};

fn code(number: i64) -> Vec<u8> {
    encode(&Module {
        ints: std::iter::once(-number).chain(0..1024).collect(),
        ..Module::default()
    })
}

fn path(from: i64, to: i64) -> String {
    patch::path(sha256(&code(from)), sha256(&code(to)))
}

#[test]
fn the_server_builds_and_serves_immutable_patches_for_the_last_five_and_the_app() {
    let real = real("five-patches", |_| {});
    real.add();
    for number in 1..=9 {
        let parcel =
            real.dev
                .with_module(&real.state(), number, code(number as i64), |_| {}, |_| {});
        assert_eq!(real.send(&parcel), (200, String::new()));
    }
    for from in 1..9 {
        let path = path(from, 9);
        let (status, body) = real.ask(&format!("GET /{path}"), "", &[]);
        if (2..=3).contains(&from) {
            assert_eq!(status, 404);
            assert_eq!(real.ask(&format!("GET /{path}.gz"), "", &[]).0, 404);
            continue;
        }
        assert_eq!(status, 200);
        assert_eq!(body, patch::make(&code(from), &code(9)));
        let packed = pack::gzip(&body).unwrap();
        assert_eq!(
            real.ask(&format!("GET /{path}.gz"), "", &[]),
            (200, packed.clone())
        );
        assert_eq!(
            real.ask(&format!("GET /{path}"), "Accept-Encoding: gzip\r\n", &[]),
            (200, packed.clone())
        );
        let mut stream = TcpStream::connect(real.running.address).unwrap();
        write!(stream, "HEAD /{path}.gz HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.contains("Cache-Control: public, max-age=31536000, immutable\r\n"));
        assert!(answer.contains(&format!("Content-Length: {}\r\n", packed.len())));
        assert!(!answer.contains("Content-Encoding:") && answer.ends_with("\r\n\r\n"));
    }
    for path in [
        "patches/no/no",
        &format!("patches/{}/no.gz", sha256(b"")),
        &format!("patches/no/{}", sha256(b"")),
    ] {
        assert_eq!(real.ask(&format!("GET /{path}"), "", &[]).0, 404);
    }
    assert!(
        !real
            .said
            .lock()
            .unwrap()
            .iter()
            .any(|it| it.contains("patches/"))
    );
}

fn write(store: &dyn Store) {
    let mut bases = Bases::default();
    bases.add(sha256(&code(1)), false, true);
    bases.write(
        store,
        sha256(&code(2)),
        |name| {
            Some(if name == sha256(&code(2)) {
                code(2)
            } else {
                code(1)
            })
        },
        None,
    );
}

#[test]
fn a_stop_at_each_write_leaves_a_whole_patch_or_none() {
    let plain = patch::make(&code(1), &code(2));
    let packed = pack::gzip(&plain).unwrap();
    let path = path(1, 2);
    for after in [false, true] {
        for step in 0..50 {
            let temp = Temp::new("patch-stop");
            let store = Folder::new(&temp.0).unwrap();
            store.stops.at(step, after);
            write(&store);
            let (stopped, _) = store.stops.end();
            let again = Folder::new(&temp.0).unwrap();
            for (name, expected) in [(&path, &plain), (&format!("{path}.gz"), &packed)] {
                if let Some(bytes) = again.read(name).unwrap() {
                    assert_eq!(&bytes, expected);
                } else {
                    assert!(stopped);
                }
            }
            if !stopped {
                break;
            }
            assert!(step < 49);
        }
    }
}

#[test]
fn a_bucket_publishes_whole_patches_once_and_requests_make_nothing() {
    use crate::s3::{Fake, bucket, is_real};
    if is_real() {
        return;
    }
    let fake = Fake::new();
    let real = real("patch-bucket", |settings| {
        let lines = bucket(&fake, &settings.home, "patches");
        std::fs::write(settings.home.join("settings"), lines).unwrap();
        settings.bucket = Settings::read(&settings.home).unwrap().bucket;
    });
    real.add();
    for number in 1..=2 {
        let parcel =
            real.dev
                .with_module(&real.state(), number, code(number as i64), |_| {}, |_| {});
        assert_eq!(real.send(&parcel), (200, String::new()));
    }
    for suffix in ["", ".gz"] {
        let path = format!("{}{suffix}", path(1, 2));
        let headers = fake.put_headers.lock().unwrap();
        let (key, values) = headers
            .iter()
            .find(|(key, _)| key.ends_with(&path))
            .unwrap();
        assert_eq!(
            values["cache-control"],
            "public, max-age=31536000, immutable"
        );
        assert!(!values.contains_key("content-encoding"));
        let key = key.clone();
        drop(headers);
        assert_eq!(real.ask(&format!("GET /{path}"), "", &[]).0, 200);
        fake.files.lock().unwrap().remove(&key);
        assert_eq!(real.ask(&format!("GET /{path}"), "", &[]).0, 404);
        assert!(!fake.files.lock().unwrap().contains_key(&key));
    }
}

#[test]
fn simultaneous_writers_never_replace_a_patch() {
    let temp = Temp::new("two-patches");
    let store = Folder::new(&temp.0).unwrap();
    thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| write(&store));
        }
    });
    let mut bases = Bases::default();
    bases.add(sha256(&code(1)), false, true);
    bases.write(&store, sha256(&code(2)), |_| panic!("already made"), None);
    assert_eq!(
        store.read(&path(1, 2)).unwrap().unwrap(),
        patch::make(&code(1), &code(2))
    );
}

#[test]
fn prune_counts_both_forms_and_removes_a_patch_with_either_end() {
    let temp = Temp::new("prune-patches");
    let store = Folder::new(&temp.0).unwrap();
    let now = clock() + 100 * 86400;
    for number in 1..=3 {
        let bytes = code(number);
        store.create(&file_path(sha256(&bytes)), &bytes).unwrap();
    }
    for (from, to) in [(1, 2), (2, 3), (1, 3)] {
        for suffix in ["", ".gz"] {
            store
                .create(&format!("{}{suffix}", path(from, to)), b"patch")
                .unwrap();
        }
    }
    for number in [1, 3] {
        let file = file_path(sha256(&code(number)));
        std::fs::File::open(temp.0.join(file))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(now))
            .unwrap();
    }
    let plan = crate::prune::plan(&store, PruneOptions::default(), now).unwrap();
    assert_eq!(plan.remove.len(), 3);
    assert_eq!(plan.remove_bytes(), code(2).len() as u64 + 20);
    let done = crate::prune::apply(&store, &plan, &|| now).unwrap();
    assert_eq!((done.removed, done.freed_bytes), (3, plan.remove_bytes()));
    assert_eq!(
        store.list_deep("patches", 1).unwrap(),
        [path(1, 3), format!("{}.gz", path(1, 3))]
    );
}

#[test]
fn two_releases_at_once_make_patches_only_for_the_one_in_the_log() {
    let temp = Temp::new("patch-race");
    let server = with_releases(&temp.0, 0);
    let dev = quick_dev("Ann");
    let first = dev.with_module(&state(&server), 1, code(1), |_| {}, |_| {});
    dev.send(&server, &first).unwrap();
    let both =
        [2, 3].map(|number| dev.with_module(&state(&server), 2, code(number), |_| {}, |_| {}));
    let answers = thread::scope(|scope| {
        let tasks = both.each_ref().map(|parcel| {
            let other = keeper(&temp.0);
            scope.spawn(move || {
                for (part, bytes) in &parcel.parts {
                    other.put(APP, *part, bytes).unwrap();
                }
                other.take(APP, &parcel.signed).is_ok()
            })
        });
        tasks.map(|task| task.join().unwrap())
    });
    assert_ne!(answers[0], answers[1]);
    for (won, number) in answers.into_iter().zip([2, 3]) {
        assert_eq!(server.store.meta(&path(1, number)).unwrap().is_some(), won);
    }
}

#[test]
fn patches_that_save_too_little_or_have_a_bad_base_stay_out() {
    let temp = Temp::new("patch-limits");
    let store = Folder::new(&temp.0).unwrap();
    let base = vec![0; 1024];
    let mut target = base.clone();
    target[0] = 1;
    let from = sha256(&base);
    let to = sha256(&target);
    let mut bases = Bases::default();
    bases.add(from, true, false);
    bases.write(
        &store,
        to,
        |name| {
            Some(if name == to {
                target.clone()
            } else {
                base.clone()
            })
        },
        None,
    );
    let mut bases = Bases::default();
    bases.add(from, true, false);
    bases.write(&store, sha256(&code(2)), |_| Some(code(2)), None);
    assert!(store.list("patches").unwrap().is_empty());
}
