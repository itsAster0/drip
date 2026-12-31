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
                if let Some(bytes) = again.read(name, MAX_FILE as usize).unwrap() {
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
        store.read(&path(1, 2), MAX_FILE as usize).unwrap().unwrap(),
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
    let dev = developer("Ann");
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

#[test]
fn only_the_last_five_and_the_app_get_patches() {
    let temp = Temp::new("recent-patches");
    let keeper = with_releases(&temp.0, 0);
    let dev = developer("Ann");
    for number in 1..=9 {
        let parcel = dev.with_module(&state(&keeper), number, code(number as i64), |_| {}, |_| {});
        dev.send(&keeper, &parcel).unwrap();
    }
    for from in 1..9 {
        let path = path(from, 9);
        let plain = keeper.store.read(&path, MAX_FILE as usize).unwrap();
        let packed = keeper
            .store
            .read(&format!("{path}.gz"), MAX_FILE as usize)
            .unwrap();
        if (2..=3).contains(&from) {
            assert!(plain.is_none() && packed.is_none());
        } else {
            let expected = patch::make(&code(from), &code(9));
            assert_eq!(packed.unwrap(), pack::gzip(&expected).unwrap());
            assert_eq!(plain.unwrap(), expected);
        }
    }
}

#[test]
fn a_phone_gets_both_forms_of_a_patch_and_never_makes_one() {
    let temp = Temp::new("patch-http");
    let keeper = keeper(&temp.0);
    write(&*keeper.store);
    let server = Builder::new(Core { keeper }).start("127.0.0.1:0").unwrap();
    let patch = patch::make(&code(1), &code(2));
    for (path, bytes) in [
        (path(1, 2), patch.clone()),
        (format!("{}.gz", path(1, 2)), pack::gzip(&patch).unwrap()),
    ] {
        let got = super::network::request(server.address, &format!("GET /{path}"), "", b"");
        assert_eq!(got.body, bytes);
        assert!(got.head.contains("immutable"));
    }
    assert_eq!(
        super::network::request(server.address, &format!("GET /{}", path(2, 1)), "", b"").status,
        404
    );
}
