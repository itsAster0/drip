//! Tests for `drip-server prune`: pin sets across apps, folder and bucket stores,
//! hostile corruption/unrecognized-file aborts, grace windows, and concurrent release races.

use super::*;
use crate::prune::{self, GRACE, PruneOptions};
use crate::s3::{Fake, bucket, is_real};
use std::fs::OpenOptions;
use std::time::{Duration, UNIX_EPOCH};

const OTHER_APP: &str = "in.other";

fn set_folder_mtime(folder: &Path, rel: &str, at: u64) {
    let path = folder.join(rel);
    let time = UNIX_EPOCH + Duration::from_secs(at);
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn set_module_mtime(folder: &Path, name: Name, at: u64) {
    let plain = format!("files/{name}");
    if folder.join(&plain).exists() {
        set_folder_mtime(folder, &plain, at);
    }
    let gz = format!("files/{name}.gz");
    if folder.join(&gz).exists() {
        set_folder_mtime(folder, &gz, at);
    }
}

fn backdate_all_files(folder: &Path, at: u64) {
    for entry in std::fs::read_dir(folder.join("files")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        set_folder_mtime(folder, &format!("files/{name}"), at);
    }
}

fn make_for_app(
    dev: &Developer,
    app: &str,
    state: &State,
    number: u64,
    code: i64,
    made_at: u64,
    back_to: Option<BackTo>,
) -> Parcel {
    let module = module(code);
    let file = File {
        name: sha256(&module),
        size: module.len() as u32,
    };
    let mut base = can(&dev.key);
    base.app = app.into();
    base.made_for = base.short_name();
    let list = List {
        number,
        made_at,
        files: vec![file],
        ..base
    };
    let bytes = list.encode().unwrap();
    let name = sha256(&bytes);
    let mut parts = BTreeMap::from([(Part::File(file.name), module)]);
    let mut paper = |bytes: Vec<u8>| {
        let name = sha256(&bytes);
        parts.insert(Part::Paper(name), bytes);
        name
    };
    let mut slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at: made_at,
        by: dev.name.into(),
        after: state.slips.last_key_value().map(|it| it.1.0),
        back_to,
        ..Slip::default()
    };
    if number == 1 {
        slip.build = Some((1, paper(bytes), paper(b"engine\n".to_vec())));
        slip.lists.push(Listed {
            list: name,
            went: Went::Inside,
        });
    } else {
        let signed = paper((dev.sign)(&bytes));
        slip.lists.push(Listed {
            list: name,
            went: Went::Air(signed),
        });
    }
    Parcel {
        parts,
        signed: (dev.sign)(slip.encode().as_bytes()),
        list,
    }
}

fn send_for_app(keeper: &Keeper, app: &str, parcel: &Parcel) {
    for (part, bytes) in &parcel.parts {
        keeper.put(app, *part, bytes).unwrap();
    }
    keeper.take(app, &parcel.signed).unwrap();
}

#[test]
fn prune_keeps_channels_next_waiting_builds_and_window_and_never_touches_log_or_papers() {
    let temp = Temp::new("prune-pins");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    // Release 1 (build 1), release 2 (kept on `old`), release 3 (unpinned old -> pruned),
    // release 4 (kept on `beta` `.next`), release 5 (scheduled `waiting` on `sched`),
    // release 6 & 7 (newest 2 distinct codes), release 8 (rollback to 6 — same code as 6,
    // so distinct codes kept are {6, 7} and release 8 doesn't push 7 out of `--keep 2`).
    let mut hashes = BTreeMap::new();
    for number in 1..=7 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
        if number == 2 {
            // Channel `old` stays on release 2.
            ask(&keeper, "channel old").unwrap();
            ask(&keeper, "channel beta").unwrap();
            ask(&keeper, "channel sched").unwrap();
        }
    }
    // Rollback release 8 back to code 6 (same module as release 6).
    let rollback = make_for_app(
        &dev,
        APP,
        &state(&keeper),
        8,
        6,
        old_time,
        Some(BackTo::Release(6)),
    );
    send_for_app(&keeper, APP, &rollback);

    // Put release 4 on `beta` as `.next` (10%) and release 5 on `sched` as `waiting` (`--at`).
    ask(&keeper, "give beta 4 10").unwrap();
    let future = old_time + 3_600;
    ask(&keeper, &format!("give sched 5 100 | at {future}")).unwrap();

    // Also add non-file state directories (`sessions`, `counts`, `damaged`) that prune must never touch.
    keeper
        .store
        .replace("sessions/deadbeef", b"session")
        .unwrap();
    keeper
        .store
        .replace(&format!("counts/{APP}/2026-01-01/part-1-1"), b"counts")
        .unwrap();
    keeper
        .store
        .replace("damaged/old-copy", b"damaged")
        .unwrap();

    backdate_all_files(&temp.0, old_time);
    let log_before = keeper.store.list(&format!("apps/{APP}/log")).unwrap();
    let papers_before = keeper.store.list(&format!("apps/{APP}/papers")).unwrap();

    let options = PruneOptions {
        keep: 2,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    let expected_path = format!("files/{}", hashes[&3]);
    assert_eq!(plan.apps, 1);
    assert_eq!(plan.remove.len(), 1, "candidates: {:?}", plan.remove);
    assert_eq!(plan.remove[0].path, expected_path);
    assert_eq!(plan.kept_files, 6);

    let done = prune::apply(&*keeper.store, &plan, &move || now).unwrap();
    assert_eq!(done.removed, 1);
    assert_eq!(done.spared, 0);
    assert_eq!(done.freed_bytes, plan.remove_bytes());

    // Release 3 is gone; every pinned module is still there.
    assert!(keeper.store.read(&expected_path).unwrap().is_none());
    for kept in [1, 2, 4, 5, 6, 7] {
        assert!(
            keeper
                .store
                .read(&format!("files/{}", hashes[&kept]))
                .unwrap()
                .is_some(),
            "release {kept} should stay pinned"
        );
    }
    // Logs, state, papers, sessions, counts and damaged are untouched.
    assert_eq!(
        keeper.store.list(&format!("apps/{APP}/log")).unwrap(),
        log_before
    );
    assert_eq!(
        keeper.store.list(&format!("apps/{APP}/papers")).unwrap(),
        papers_before
    );
    assert!(
        keeper
            .store
            .read(&format!("apps/{APP}/state"))
            .unwrap()
            .is_some()
    );
    assert!(keeper.store.read("sessions/deadbeef").unwrap().is_some());
    assert!(
        keeper
            .store
            .read(&format!("counts/{APP}/2026-01-01/part-1-1"))
            .unwrap()
            .is_some()
    );
    assert!(keeper.store.read("damaged/old-copy").unwrap().is_some());
}

#[test]
fn prune_respects_shared_files_across_two_apps_and_aborts_on_damaged_app() {
    let temp = Temp::new("prune-shared");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    keeper
        .add_app(OTHER_APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    // `in.example`: release 1 (build), release 2 (code 42, shared with in.other),
    // release 3 (code 99, unpinned), release 4 (code 100, newest on main).
    let mut app_hashes = BTreeMap::new();
    for (number, code) in [(1, 1), (2, 42), (3, 99), (4, 100)] {
        let state = keeper.book(APP).unwrap().state;
        let parcel = make_for_app(&dev, APP, &state, number, code, old_time, None);
        app_hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }
    // `in.other`: release 1 (build, code 10), release 2 (code 42 -> SAME module hash as in.example release 2!).
    for (number, code) in [(1, 10), (2, 42)] {
        let state = keeper.book(OTHER_APP).unwrap().state;
        let parcel = make_for_app(&dev, OTHER_APP, &state, number, code, old_time, None);
        send_for_app(&keeper, OTHER_APP, &parcel);
    }
    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    assert_eq!(plan.apps, 2);
    // Shared file (code 42) is kept because `in.other` needs it; only code 99 is removable!
    assert_eq!(plan.remove.len(), 1);
    assert_eq!(plan.remove[0].path, format!("files/{}", app_hashes[&3]));

    // Now damage `in.other`'s state file: prune MUST abort before deleting anything, and MUST NOT mend/write!
    let other_state = temp.0.join(format!("apps/{OTHER_APP}/state"));
    std::fs::write(&other_state, b"corrupt state").unwrap();
    let why = prune::plan(&*keeper.store, options, now).unwrap_err();
    assert!(why.contains("damaged"), "{why}");
    // Nothing was deleted and nothing was written/mended.
    assert_eq!(std::fs::read(&other_state).unwrap(), b"corrupt state");
    assert!(
        keeper
            .store
            .read(&format!("files/{}", app_hashes[&3]))
            .unwrap()
            .is_some()
    );
    assert!(!temp.0.join("damaged").exists());
}

#[test]
fn prune_spares_recent_unreferenced_uploads_inside_grace_window() {
    let temp = Temp::new("prune-grace");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let p1 = make_for_app(&dev, APP, &state(&keeper), 1, 1, old_time, None);
    send_for_app(&keeper, APP, &p1);
    backdate_all_files(&temp.0, old_time);

    // Three unreferenced uploads (not in any slip yet):
    // 1. 30 minutes old (inside 1h grace) -> MUST be spared even if older_than were 0.
    let fresh = module(701);
    let fresh_name = sha256(&fresh);
    keeper.put(APP, Part::File(fresh_name), &fresh).unwrap();
    set_module_mtime(&temp.0, fresh_name, now - 1_800);

    // 2. Future timestamp (clock skew) -> MUST be spared.
    let skewed = module(702);
    let skewed_name = sha256(&skewed);
    keeper.put(APP, Part::File(skewed_name), &skewed).unwrap();
    set_module_mtime(&temp.0, skewed_name, now + 300);

    // 3. 2 hours old -> spared when older_than = 1d, removed when older_than = 1h (GRACE).
    let two_hours = module(703);
    let two_hours_name = sha256(&two_hours);
    keeper
        .put(APP, Part::File(two_hours_name), &two_hours)
        .unwrap();
    set_module_mtime(&temp.0, two_hours_name, now - 7_200);

    let plan_day = prune::plan(
        &*keeper.store,
        PruneOptions {
            keep: 1,
            older_than: 86_400,
        },
        now,
    )
    .unwrap();
    assert!(plan_day.remove.is_empty());
    assert_eq!(plan_day.recent_files, 3);

    // Even with older_than = 0 (direct library call), the 1h GRACE floor protects fresh & skewed.
    let plan_grace = prune::plan(
        &*keeper.store,
        PruneOptions {
            keep: 1,
            older_than: 0,
        },
        now,
    )
    .unwrap();
    assert_eq!(plan_grace.grace, GRACE);
    assert_eq!(plan_grace.recent_files, 2);
    assert_eq!(plan_grace.remove.len(), 1);
    assert_eq!(plan_grace.remove[0].path, format!("files/{two_hours_name}"));
}

#[test]
fn prune_spares_an_old_file_that_a_release_needs_again() {
    // Test on BOTH a Folder store and a Bucket store (fake S3):
    // 1. Old unpinned file M2 is selected by `prune::plan`.
    // 2. Before `prune::apply`, a concurrent release calls `lacks` (which refreshes M2's date).
    // 3. `prune::apply` re-checks M2's date right before deleting and SPARES M2.
    // 4. Release lands cleanly and M2 is still readable.
    // Also test Order 4: if `prune` deletes M2 between `lacks` and `take`, `take` refuses before
    // writing any log entry, and re-uploading M2 lets the release succeed.
    let temp = Temp::new("prune-race");
    let now = clock();
    let old_time = now - 60 * 86_400;

    // --- Folder ---
    let folder_dir = temp.0.join("folder");
    let folder_clock = Arc::new(AtomicU64::new(old_time));
    let fc = folder_clock.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&folder_dir).unwrap()),
        now: Box::new(move || fc.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let mut hashes = BTreeMap::new();
    for number in 1..=4 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }
    backdate_all_files(&folder_dir, old_time);
    folder_clock.store(now, Ordering::SeqCst);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    // Both release 2 and release 3 are old and unpinned.
    assert_eq!(plan.remove.len(), 2);

    // Release 5 starts and needs release 2's old module again: `lacks` finds it already on disk
    // and updates its modification time in place.
    let p5 = make_for_app(&dev, APP, &state(&keeper), 5, 2, now, None);
    let wanted: BTreeSet<Part> = p5.parts.keys().copied().collect();
    let missing = keeper.lacks(APP, &wanted).unwrap();
    assert!(!missing.contains(&Part::File(hashes[&2])));

    // Now `prune::apply` runs with the stale plan: M2 is spared, M3 is deleted.
    let done = prune::apply(&*keeper.store, &plan, &clock).unwrap();
    assert_eq!(done.spared, 1);
    assert_eq!(done.removed, 1);
    assert!(
        keeper
            .store
            .read(&format!("files/{}", hashes[&2]))
            .unwrap()
            .is_some()
    );
    assert!(
        keeper
            .store
            .read(&format!("files/{}", hashes[&3]))
            .unwrap()
            .is_none()
    );

    // Release 5 uploads only its missing papers and lands cleanly.
    for part in missing {
        keeper.put(APP, part, &p5.parts[&part]).unwrap();
    }
    keeper.take(APP, &p5.signed).unwrap();
    assert_eq!(main_has(&keeper), Some(5));

    // Order 4 (hostile): release 6 needs M3's bytes (say M3 was deleted after `lacks` saw it,
    // before `take` runs). `take` MUST refuse cleanly without writing a log entry.
    let p6 = make_for_app(&dev, APP, &state(&keeper), 6, 3, now, None);
    for (part, bytes) in &p6.parts {
        if matches!(part, Part::Paper(_)) {
            keeper.put(APP, *part, bytes).unwrap();
        }
    }
    let before_count = keeper.book(APP).unwrap().count();
    let refused = keeper.take(APP, &p6.signed).unwrap_err();
    assert!(matches!(refused, Trouble::Refused(_)), "{refused}");
    assert_eq!(keeper.book(APP).unwrap().count(), before_count);
    // Retrying after uploading M3 succeeds.
    for (part, bytes) in &p6.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper.take(APP, &p6.signed).unwrap();
    assert_eq!(main_has(&keeper), Some(6));

    // --- Bucket (Fake S3) ---
    if is_real() {
        return;
    }
    let fake = Fake::new();
    fake.clock.store(old_time, Ordering::SeqCst);
    let home = temp.0.join("bucket-race");
    let lines = bucket(&fake, &home, "prune-race");
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    let settings = Settings::read(&home).unwrap();
    let bstore = Bucket::new(settings.bucket.as_ref().unwrap(), &settings).unwrap();
    let bucket_clock = Arc::new(AtomicU64::new(old_time));
    let bc = bucket_clock.clone();
    let bkeeper = Keeper {
        store: Box::new(bstore),
        now: Box::new(move || bc.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    bkeeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let mut bhashes = BTreeMap::new();
    for number in 1..=4 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&bkeeper),
            number,
            number as i64,
            old_time,
            None,
        );
        bhashes.insert(number, parcel.list.files[0].name);
        send_for_app(&bkeeper, APP, &parcel);
    }

    // Advance the bucket's and keeper's clocks to `now`.
    fake.clock.store(now, Ordering::SeqCst);
    bucket_clock.store(now, Ordering::SeqCst);
    let bplan = prune::plan(&*bkeeper.store, options, now).unwrap();
    assert_eq!(bplan.remove.len(), 2);

    // Concurrent release 5 calls `lacks` needing M2: Bucket::touch re-PUTs M2 with fresh LastModified.
    let bp5 = make_for_app(&dev, APP, &state(&bkeeper), 5, 2, now, None);
    let bwanted: BTreeSet<Part> = bp5.parts.keys().copied().collect();
    let bmissing = bkeeper.lacks(APP, &bwanted).unwrap();
    assert!(!bmissing.contains(&Part::File(bhashes[&2])));

    // `prune::apply` re-checks LastModified via `Bucket::meta`: M2 is spared, M3 is deleted!
    let bdone = prune::apply(&*bkeeper.store, &bplan, &move || now).unwrap();
    assert_eq!(bdone.spared, 1);
    assert_eq!(bdone.removed, 1);
    assert!(
        bkeeper
            .store
            .read(&format!("files/{}", bhashes[&2]))
            .unwrap()
            .is_some()
    );
    assert!(
        bkeeper
            .store
            .read(&format!("files/{}", bhashes[&3]))
            .unwrap()
            .is_none()
    );
    for part in bmissing {
        bkeeper.put(APP, part, &bp5.parts[&part]).unwrap();
    }
    bkeeper.take(APP, &bp5.signed).unwrap();
    assert_eq!(main_has(&bkeeper), Some(5));
}

#[test]
fn prune_on_bucket_handles_pagination_and_exact_sizes() {
    if is_real() {
        return;
    }
    let temp = Temp::new("prune-bucket-pages");
    let fake = Fake::new();
    let now = clock();
    let old_time = now - 60 * 86_400;
    fake.clock.store(old_time, Ordering::SeqCst);
    let home = temp.0.join("bucket");
    let lines = bucket(&fake, &home, "prune-pages");
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    let settings = Settings::read(&home).unwrap();
    let bstore = Bucket::new(settings.bucket.as_ref().unwrap(), &settings).unwrap();
    let keeper = Keeper {
        store: Box::new(bstore),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    // 8 distinct releases (> 5 so Fake S3 paginates `list_meta`).
    let mut hashes = BTreeMap::new();
    for number in 1..=8 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }

    let options = PruneOptions {
        keep: 2,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    // Build 1 + newest 2 (7, 8) = 3 kept; releases 2, 3, 4, 5, 6 = 5 removed.
    assert_eq!(plan.kept_files, 3);
    assert_eq!(plan.remove.len(), 5);
    assert!(plan.remove_bytes() > 0);

    let done = prune::apply(&*keeper.store, &plan, &move || now).unwrap();
    assert_eq!(done.removed, 5);
    assert_eq!(done.freed_bytes, plan.remove_bytes());
    for number in 2..=6 {
        assert!(
            keeper
                .store
                .read(&format!("files/{}", hashes[&number]))
                .unwrap()
                .is_none()
        );
    }
    for number in [1, 7, 8] {
        assert!(
            keeper
                .store
                .read(&format!("files/{}", hashes[&number]))
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn prune_aborts_on_unrecognized_file_or_missing_paper_and_deletes_nothing() {
    let temp = Temp::new("prune-hostile");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    for number in 1..=3 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        send_for_app(&keeper, APP, &parcel);
    }
    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };

    // 1. Unrecognized file inside `files/`.
    keeper.store.replace("files/not-a-hash", b"stray").unwrap();
    let why = prune::plan(&*keeper.store, options, now).unwrap_err();
    assert!(why.contains("Unrecognized file"), "{why}");
    keeper.store.remove("files/not-a-hash").unwrap();

    // 2. Unrecognized directory inside `apps/`.
    keeper.store.replace("apps/notanapp/log/1", b"x").unwrap();
    let why = prune::plan(&*keeper.store, options, now).unwrap_err();
    assert!(why.contains("Unrecognized entry"), "{why}");
    std::fs::remove_dir_all(temp.0.join("apps/notanapp")).unwrap();

    // 3. Missing pinned paper (from release 3, which is live on `main`) -> aborts cleanly.
    let paper = *state(&keeper).live_papers().iter().next().unwrap();
    let paper_path = format!("apps/{APP}/papers/{paper}");
    let saved = keeper.store.read(&paper_path).unwrap().unwrap();
    keeper.store.remove(&paper_path).unwrap();
    let why = prune::plan(&*keeper.store, options, now).unwrap_err();
    assert!(why.contains("missing"), "{why}");
    // Damaged pinned paper -> aborts cleanly.
    keeper.store.replace(&paper_path, b"corrupt").unwrap();
    let why = prune::plan(&*keeper.store, options, now).unwrap_err();
    assert!(why.contains("damaged"), "{why}");
    keeper.store.replace(&paper_path, &saved).unwrap();

    // After restoring all three, plan succeeds cleanly.
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    assert_eq!(plan.remove.len(), 1);
}

#[test]
fn bucket_release_touches_only_when_older_than_twelve_hours() {
    if is_real() {
        return;
    }
    let temp = Temp::new("prune-12h");
    let fake = Fake::new();
    let start_time = clock() - 24 * 3_600;
    fake.clock.store(start_time, Ordering::SeqCst);
    let home = temp.0.join("bucket");
    let lines = bucket(&fake, &home, "prune-12h");
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    let settings = Settings::read(&home).unwrap();
    let bstore = Bucket::new(settings.bucket.as_ref().unwrap(), &settings).unwrap();
    let current = Arc::new(AtomicU64::new(start_time));
    let clock_ref = current.clone();
    let keeper = Keeper {
        store: Box::new(bstore),
        now: Box::new(move || clock_ref.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    // Release 1 puts module M1 at `start_time`.
    let p1 = make_for_app(&dev, APP, &state(&keeper), 1, 1, start_time, None);
    let m1 = p1.list.files[0].name;
    send_for_app(&keeper, APP, &p1);
    let m1_put = format!("/files/{m1}");
    let m1_gz_put = format!("/files/{m1}.gz");

    // Release 2 right after (10s later) reuses M1: must NOT PUT M1 again in either `lacks` or `take`.
    let soon = start_time + 10;
    fake.clock.store(soon, Ordering::SeqCst);
    current.store(soon, Ordering::SeqCst);
    fake.asked.lock().unwrap().clear();

    let p2 = make_for_app(&dev, APP, &state(&keeper), 2, 1, soon, None);
    let wanted2: BTreeSet<Part> = p2.parts.keys().copied().collect();
    let missing2 = keeper.lacks(APP, &wanted2).unwrap();
    assert!(!missing2.contains(&Part::File(m1)));
    for part in missing2 {
        keeper.put(APP, part, &p2.parts[&part]).unwrap();
    }
    keeper.take(APP, &p2.signed).unwrap();
    let asked_soon: Vec<String> = fake.asked.lock().unwrap().clone();
    let puts_soon = asked_soon
        .iter()
        .filter(|req| req.starts_with("PUT ") && req.ends_with(&m1_put))
        .count();
    let gz_puts_soon = asked_soon
        .iter()
        .filter(|req| req.starts_with("PUT ") && req.ends_with(&m1_gz_put))
        .count();
    let lists_soon = asked_soon
        .iter()
        .filter(|req| req.contains("list-type=2") && req.contains(&m1.to_string()))
        .count();
    assert_eq!(puts_soon, 0, "fresh module was put again: {asked_soon:?}");
    assert_eq!(gz_puts_soon, 0, "fresh .gz was put again: {asked_soon:?}");
    assert_eq!(
        lists_soon, 0,
        "date should come from GET Last-Modified, not extra list calls: {asked_soon:?}"
    );

    // Release 3 at +13 hours reuses M1: M1 is put again ONCE (in `lacks`, not a second time in `take`).
    let later = start_time + 13 * 3_600;
    fake.clock.store(later, Ordering::SeqCst);
    current.store(later, Ordering::SeqCst);
    fake.asked.lock().unwrap().clear();

    let p3 = make_for_app(&dev, APP, &state(&keeper), 3, 1, later, None);
    let wanted3: BTreeSet<Part> = p3.parts.keys().copied().collect();
    let missing3 = keeper.lacks(APP, &wanted3).unwrap();
    assert!(!missing3.contains(&Part::File(m1)));
    for part in missing3 {
        keeper.put(APP, part, &p3.parts[&part]).unwrap();
    }
    keeper.take(APP, &p3.signed).unwrap();
    let asked_later: Vec<String> = fake.asked.lock().unwrap().clone();
    let puts_later = asked_later
        .iter()
        .filter(|req| req.starts_with("PUT ") && req.ends_with(&m1_put))
        .count();
    let gz_puts_later = asked_later
        .iter()
        .filter(|req| req.starts_with("PUT ") && req.ends_with(&m1_gz_put))
        .count();
    let lists_later = asked_later
        .iter()
        .filter(|req| req.contains("list-type=2") && req.contains(&m1.to_string()))
        .count();
    assert_eq!(
        puts_later, 1,
        "13h-old module must be put again once: {asked_later:?}"
    );
    assert_eq!(
        gz_puts_later, 1,
        "13h-old .gz must be put again once together with plain: {asked_later:?}"
    );
    assert_eq!(
        lists_later, 0,
        "date should come from GET Last-Modified, not extra list calls: {asked_later:?}"
    );
}

struct FailingTouch(Folder);

impl Store for FailingTouch {
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        self.0.read(path)
    }
    fn read_dated(&self, path: &str) -> io::Result<Option<Dated>> {
        self.0.read_dated(path)
    }
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        self.0.create(path, bytes)
    }
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.replace(path, bytes)
    }
    fn remove(&self, path: &str) -> io::Result<()> {
        self.0.remove(path)
    }
    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        self.0.list(folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<Meta>> {
        self.0.meta(path)
    }
    fn touch(&self, _path: &str, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cannot update file timestamp",
        ))
    }
}

#[test]
fn touch_failure_stops_lacks_put_and_take_with_error() {
    let temp = Temp::new("prune-touch-fail");
    let now = clock();
    let old_time = now - 20 * 3_600;
    let current = Arc::new(AtomicU64::new(old_time));
    let clock_ref = current.clone();
    let keeper = Keeper {
        store: Box::new(FailingTouch(Folder::new(&temp.0).unwrap())),
        now: Box::new(move || clock_ref.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let p1 = make_for_app(&dev, APP, &state(&keeper), 1, 1, old_time, None);
    let m1 = p1.list.files[0].name;
    let m1_bytes = p1.parts[&Part::File(m1)].clone();
    // Initial upload creates new files (`touch` is not called while fresh).
    send_for_app(&keeper, APP, &p1);
    backdate_all_files(&temp.0, old_time);
    current.store(now, Ordering::SeqCst);

    // 1. `lacks` fails with a clear error when `touch` fails.
    let err = keeper
        .lacks(APP, &BTreeSet::from([Part::File(m1)]))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("could not refresh module date before release"),
        "{err}"
    );

    // 2. `put` fails with a clear error when `touch` fails on an existing stale file.
    let err = keeper
        .put(APP, Part::File(m1), &m1_bytes)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("could not refresh module date before release"),
        "{err}"
    );

    // 3. `take` fails with a clear error and writes NO log entry when `touch` fails.
    let p2 = make_for_app(&dev, APP, &state(&keeper), 2, 1, now, None);
    for (part, bytes) in &p2.parts {
        if matches!(part, Part::Paper(_)) {
            keeper.put(APP, *part, bytes).unwrap();
        }
    }
    let before = keeper.book(APP).unwrap().count();
    let err = keeper.take(APP, &p2.signed).unwrap_err().to_string();
    assert!(
        err.contains("could not refresh module date before release"),
        "{err}"
    );
    assert_eq!(keeper.book(APP).unwrap().count(), before);
}

#[test]
fn public_file_request_and_unauthenticated_api_never_touch_or_write() {
    if is_real() {
        return;
    }
    let fake = Fake::new();
    let old_time = clock() - 24 * 3_600;
    fake.clock.store(old_time, Ordering::SeqCst);
    let real = real("prune-auth", |settings| {
        let lines = bucket(&fake, &settings.home, "prune-auth");
        std::fs::write(settings.home.join("settings"), lines).unwrap();
        let read = Settings::read(&settings.home).unwrap();
        settings.bucket = read.bucket;
    });
    real.add();
    let p1 = real.dev.release(&real.state(), 1, 1);
    let m1 = p1.list.files[0].name;
    assert_eq!(real.send(&p1), (200, String::new()));

    // Move bucket clock forward past 12 hours.
    fake.clock.store(clock(), Ordering::SeqCst);
    fake.asked.lock().unwrap().clear();

    // Unauthenticated GET /files/<sha> succeeds and never writes/touches the bucket.
    let (status, _) = real.ask(&format!("GET /files/{m1}"), "", b"");
    assert_eq!(status, 200);

    // Unauthenticated `lacks`, `put`, and forged `releases` are refused with 401 and never touch.
    assert_eq!(
        real.ask(
            &format!("POST /api/{APP}/lacks"),
            "",
            format!("file {m1}\n").as_bytes()
        )
        .0,
        401
    );
    assert_eq!(
        real.ask(
            &format!("PUT /api/{APP}/files/{m1}"),
            "",
            &p1.parts[&Part::File(m1)]
        )
        .0,
        401
    );
    let p2 = real.dev.release(&real.state(), 2, 1);
    let mut forged = p2.signed.clone();
    forged[4] ^= 0xff;
    assert_eq!(
        real.ask(&format!("POST /api/{APP}/releases"), "", &forged)
            .0,
        401
    );

    let asked = fake.asked.lock().unwrap();
    let writes: Vec<&String> = asked
        .iter()
        .filter(|req| req.starts_with("PUT ") || req.starts_with("DELETE "))
        .collect();
    assert!(
        writes.is_empty(),
        "stranger caused bucket writes: {writes:?}"
    );
}

#[test]
fn bucket_meta_distinguishes_prefix_names() {
    if is_real() {
        return;
    }
    let temp = Temp::new("prune-prefix-meta");
    let fake = Fake::new();
    let home = temp.0.join("bucket");
    let lines = bucket(&fake, &home, "prune-prefix");
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    let settings = Settings::read(&home).unwrap();
    let bstore = Bucket::new(settings.bucket.as_ref().unwrap(), &settings).unwrap();

    let bytes = module(123);
    let hash = sha256(&bytes);
    let plain_path = format!("files/{hash}");
    let gz_path = format!("files/{hash}.gz");
    let plain_time = 1_750_000_000;
    let gz_time = 1_760_000_000;

    fake.clock.store(plain_time, Ordering::SeqCst);
    bstore.replace(&plain_path, &bytes).unwrap();
    fake.clock.store(gz_time, Ordering::SeqCst);
    bstore.replace(&gz_path, b"packed").unwrap();

    assert_eq!(
        bstore.meta(&plain_path).unwrap(),
        Some(Meta {
            size: bytes.len() as u64,
            modified: plain_time,
        })
    );
    assert_eq!(
        bstore.meta(&gz_path).unwrap(),
        Some(Meta {
            size: 6,
            modified: gz_time,
        })
    );

    // When `files/<sha>` is absent and only `files/<sha>.gz` exists, `meta("files/<sha>")` must be `None`.
    bstore.remove(&plain_path).unwrap();
    assert_eq!(bstore.meta(&plain_path).unwrap(), None);
    assert_eq!(
        bstore.meta(&gz_path).unwrap(),
        Some(Meta {
            size: 6,
            modified: gz_time,
        })
    );
}

/// Injects a release into the app's log right between `meta` and `remove` (race #5).
struct RaceStore {
    inner: Folder,
    target: String,
    inject: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Store for RaceStore {
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        self.inner.read(path)
    }
    fn read_dated(&self, path: &str) -> io::Result<Option<Dated>> {
        self.inner.read_dated(path)
    }
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        self.inner.create(path, bytes)
    }
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.replace(path, bytes)
    }
    fn remove(&self, path: &str) -> io::Result<()> {
        if path == self.target
            && let Some(action) = self.inject.lock().unwrap().take()
        {
            action();
        }
        self.inner.remove(path)
    }
    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        self.inner.list(folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<Meta>> {
        self.inner.meta(path)
    }
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.touch(path, bytes)
    }
}

#[test]
fn prune_detects_release_landing_between_date_check_and_removal() {
    let temp = Temp::new("prune-race-5");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    let mut hashes = BTreeMap::new();
    for number in 1..=3 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }
    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    let m2 = hashes[&2];
    assert_eq!(plan.remove.len(), 1);
    assert_eq!(plan.remove[0].path, format!("files/{m2}"));

    // Prepare release 4 (reusing M2), to be committed right after `prune` checked M2's old date
    // and right before `remove("files/<m2>")` runs!
    let p4 = make_for_app(&dev, APP, &state(&keeper), 4, 2, now, None);
    let path_copy = temp.0.clone();
    let inject = move || {
        let live_keeper = Keeper {
            store: Box::new(Folder::new(&path_copy).unwrap()),
            now: Box::new(move || now),
            seen: Mutex::default(),
            verify: quick(),
            tell: Box::new(|_| {}),
        };
        send_for_app(&live_keeper, APP, &p4);
    };
    let racing = RaceStore {
        inner: Folder::new(&temp.0).unwrap(),
        target: format!("files/{m2}"),
        inject: Mutex::new(Some(Box::new(inject))),
    };

    let err = prune::apply(&racing, &plan, &move || now).unwrap_err();
    assert!(err.contains(&format!("files/{m2}")), "{err}");
    assert!(err.contains(APP), "{err}");
    assert!(err.contains("release 4"), "{err}");
    assert!(err.contains("drip sync"), "{err}");
}

#[test]
fn prune_handles_back_to_app_without_consuming_keep_slot_and_keeps_build_inside() {
    let temp = Temp::new("prune-to-app");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    // Release 1 (build 1, pinned forever), release 2 (old unpinned -> pruned),
    // release 3 & 4 (newest 2 distinct code releases kept by `--keep 2`),
    // release 5 (`back to app`, 0 files — must not consume a `--keep 2` slot!).
    let mut hashes = BTreeMap::new();
    for number in 1..=4 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }

    let mut to_app_list = List {
        number: 5,
        made_at: old_time,
        to_app: true,
        files: vec![],
        gone: BTreeSet::new(),
        ..can(&dev.key)
    };
    to_app_list.made_for = to_app_list.short_name();
    let to_app_bytes = to_app_list.encode().unwrap();
    let to_app_name = sha256(&to_app_bytes);
    let to_app_signed = (dev.sign)(&to_app_bytes);
    let to_app_signed_name = sha256(&to_app_signed);
    let slip5 = Slip {
        app: APP.into(),
        number: 5,
        version: "1.4".into(),
        at: old_time,
        by: dev.name.into(),
        after: state(&keeper).slips.last_key_value().map(|it| it.1.0),
        back_to: Some(BackTo::App),
        preview: None,
        refresh_of: None,
        lists: vec![Listed {
            list: to_app_name,
            went: Went::Air(to_app_signed_name),
        }],
        build: None,
        ways_back: vec![],
    };
    let parcel5 = Parcel {
        parts: BTreeMap::from([(Part::Paper(to_app_signed_name), to_app_signed)]),
        signed: (dev.sign)(slip5.encode().as_bytes()),
        list: to_app_list,
    };
    send_for_app(&keeper, APP, &parcel5);
    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 2,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    // Only release 2's module is removed; build 1's inside + releases 3 & 4 stay pinned.
    assert_eq!(plan.remove.len(), 1, "{:?}", plan.remove);
    assert_eq!(plan.remove[0].path, format!("files/{}", hashes[&2]));
    assert_eq!(plan.kept_files, 3);
    let done = prune::apply(&*keeper.store, &plan, &move || now).unwrap();
    assert_eq!(done.removed, 1);
    assert!(
        keeper
            .store
            .read(&format!("files/{}", hashes[&1]))
            .unwrap()
            .is_some()
    );
}

#[test]
fn prune_keeps_active_preview_and_prunes_ended_preview() {
    let temp = Temp::new("prune-preview");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), dev.name)
        .unwrap();
    let r1 = dev.release(&state(&keeper), 1, 1);
    for (part, bytes) in &r1.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper.take(APP, &r1.signed).unwrap();

    // Active preview release 2 with its own module.
    let p2 = dev.preview_release(&state(&keeper), 2, 200, "old-preview");
    for (part, bytes) in &p2.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper.take_preview(APP, &p2.signed, 7 * 86_400).unwrap();
    let preview_file = p2.list.files[0].name;

    backdate_all_files(&temp.0, NOW - 40 * 86_400);

    // While the preview is still active (before expiry), prune MUST keep its module.
    let plan_live = prune::plan(
        &*keeper.store,
        PruneOptions {
            keep: 1,
            older_than: 86_400,
        },
        NOW + 2 * 86_400,
    )
    .unwrap();
    assert!(
        plan_live.remove.iter().all(|c| c.name != preview_file),
        "active preview file must be pinned"
    );

    // Expire the preview via tick.
    now.store(NOW + 8 * 86_400, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert!(!state(&keeper).channels.contains_key("preview/old-preview"));

    // Now prune MUST remove the ended preview's module while keeping r1.
    let at_prune = NOW + 40 * 86_400;
    let plan_ended = prune::plan(
        &*keeper.store,
        PruneOptions {
            keep: 10,
            older_than: 86_400,
        },
        at_prune,
    )
    .unwrap();
    assert!(
        plan_ended.remove.iter().any(|c| c.name == preview_file),
        "ended preview file should be pruned: {:?}",
        plan_ended.remove
    );
    let done = prune::apply(&*keeper.store, &plan_ended, &|| at_prune).unwrap();
    assert_eq!(done.removed, 1);
    assert!(
        keeper
            .store
            .read(&format!("files/{preview_file}"))
            .unwrap()
            .is_none()
    );
    assert!(
        keeper
            .store
            .read(&format!("files/{}", r1.list.files[0].name))
            .unwrap()
            .is_some()
    );
}

#[test]
fn prune_keeps_removes_and_refreshes_gz_together_with_plain() {
    let temp = Temp::new("prune-gz");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    let mut hashes = BTreeMap::new();
    for number in 1..=3 {
        let parcel = make_for_app(
            &dev,
            APP,
            &state(&keeper),
            number,
            number as i64,
            old_time,
            None,
        );
        hashes.insert(number, parcel.list.files[0].name);
        send_for_app(&keeper, APP, &parcel);
    }
    // Every module has both plain and `.gz` on disk.
    for hash in hashes.values() {
        assert!(
            keeper
                .store
                .read(&format!("files/{hash}"))
                .unwrap()
                .is_some()
        );
        assert!(
            keeper
                .store
                .read(&format!("files/{hash}.gz"))
                .unwrap()
                .is_some()
        );
    }
    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };

    // Unrecognized `.gz` name still aborts prune.
    keeper
        .store
        .replace("files/not-a-hash.gz", b"stray")
        .unwrap();
    assert!(
        prune::plan(&*keeper.store, options, now)
            .unwrap_err()
            .contains("Unrecognized file")
    );
    keeper.store.remove("files/not-a-hash.gz").unwrap();

    // If `.gz` is fresh while plain is old (or vice versa), BOTH are spared together.
    let m2 = hashes[&2];
    set_folder_mtime(&temp.0, &format!("files/{m2}.gz"), now - 100);
    let plan_spared = prune::plan(&*keeper.store, options, now).unwrap();
    assert!(plan_spared.remove.is_empty());
    assert_eq!(plan_spared.recent_files, 1);

    // Backdate `.gz` too -> both plain and `.gz` of release 2 are removed together; pinned releases 1 and 3 keep both.
    set_folder_mtime(&temp.0, &format!("files/{m2}.gz"), old_time);
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    assert_eq!(plan.remove.len(), 1);
    assert_eq!(plan.remove[0].path, format!("files/{m2}"));
    assert_eq!(
        plan.remove[0].packed.as_deref(),
        Some(format!("files/{m2}.gz").as_str())
    );
    let done = prune::apply(&*keeper.store, &plan, &move || now).unwrap();
    assert_eq!(done.removed, 1);
    assert_eq!(done.freed_bytes, plan.remove_bytes());
    assert!(keeper.store.read(&format!("files/{m2}")).unwrap().is_none());
    assert!(
        keeper
            .store
            .read(&format!("files/{m2}.gz"))
            .unwrap()
            .is_none()
    );
    for kept in [1, 3] {
        let h = hashes[&kept];
        assert!(keeper.store.read(&format!("files/{h}")).unwrap().is_some());
        assert!(
            keeper
                .store
                .read(&format!("files/{h}.gz"))
                .unwrap()
                .is_some()
        );
    }

    // A `.gz` alone and a plain file alone are NOT errors (kept if pinned, pruned if unpinned & old).
    let solo_gz_hash = sha256(b"solo gz payload");
    keeper
        .store
        .replace(&format!("files/{solo_gz_hash}.gz"), b"packed")
        .unwrap();
    set_folder_mtime(&temp.0, &format!("files/{solo_gz_hash}.gz"), old_time);
    let solo_plain_hash = sha256(b"solo plain payload");
    keeper
        .store
        .replace(&format!("files/{solo_plain_hash}"), b"solo plain payload")
        .unwrap();
    set_folder_mtime(&temp.0, &format!("files/{solo_plain_hash}"), old_time);
    // Also remove `.gz` from pinned release 3 so pinned plain-alone is tested.
    keeper
        .store
        .remove(&format!("files/{}.gz", hashes[&3]))
        .unwrap();
    let plan_solo = prune::plan(&*keeper.store, options, now).unwrap();
    assert_eq!(plan_solo.remove.len(), 2);
    let done_solo = prune::apply(&*keeper.store, &plan_solo, &move || now).unwrap();
    assert_eq!(done_solo.removed, 2);
    assert!(
        keeper
            .store
            .read(&format!("files/{solo_gz_hash}.gz"))
            .unwrap()
            .is_none()
    );
    assert!(
        keeper
            .store
            .read(&format!("files/{solo_plain_hash}"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn prune_pins_air_assets_of_kept_releases_and_frees_old_ones() {
    let temp = Temp::new("prune-air-assets");
    let now = clock();
    let old_time = now - 60 * 86_400;
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || old_time),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    let mut picture_hashes = BTreeMap::new();
    for number in 1u64..=3 {
        let current = state(&keeper);
        let mut parcel = make_for_app(
            &dev,
            APP,
            &current,
            number,
            number as i64,
            old_time + number,
            None,
        );
        let picture = format!("air picture payload for release {number}").into_bytes();
        let picture_hash = sha256(&picture);
        picture_hashes.insert(number, picture_hash);

        let mut list = parcel.list.clone();
        list.air_assets.insert(
            "pictures/hero.png".into(),
            drip_engine::release::AirAsset {
                name: picture_hash,
                size: picture.len() as u32,
                width: 64,
                height: 32,
            },
        );
        let bytes = list.encode().unwrap();
        let list_name = sha256(&bytes);
        parcel.parts.insert(Part::File(picture_hash), picture);
        let mut slip = Slip {
            app: APP.into(),
            number,
            version: format!("1.{}", number - 1),
            at: old_time + number,
            by: dev.name.into(),
            after: current.slips.last_key_value().map(|it| it.1.0),
            ..Slip::default()
        };
        if number == 1 {
            let list_paper = sha256(&bytes);
            parcel.parts.insert(Part::Paper(list_paper), bytes);
            let engine = b"engine\n".to_vec();
            let engine_paper = sha256(&engine);
            parcel.parts.insert(Part::Paper(engine_paper), engine);
            slip.build = Some((1, list_paper, engine_paper));
            slip.lists.push(Listed {
                list: list_name,
                went: Went::Inside,
            });
        } else {
            let signed = (dev.sign)(&bytes);
            let signed_paper = sha256(&signed);
            parcel.parts.insert(Part::Paper(signed_paper), signed);
            slip.lists.push(Listed {
                list: list_name,
                went: Went::Air(signed_paper),
            });
        }
        parcel.signed = (dev.sign)(slip.encode().as_bytes());
        parcel.list = list;
        send_for_app(&keeper, APP, &parcel);
    }

    backdate_all_files(&temp.0, old_time);

    let options = PruneOptions {
        keep: 1,
        older_than: 30 * 86_400,
    };
    let plan = prune::plan(&*keeper.store, options, now).unwrap();
    let removed_paths: Vec<&str> = plan.remove.iter().map(|it| it.path.as_str()).collect();
    assert!(
        removed_paths.contains(&format!("files/{}", picture_hashes[&2]).as_str()),
        "release 2 picture should be pruned: {removed_paths:?}"
    );
    assert!(
        !removed_paths.contains(&format!("files/{}", picture_hashes[&1]).as_str()),
        "build 1 inside picture must stay pinned"
    );
    assert!(
        !removed_paths.contains(&format!("files/{}", picture_hashes[&3]).as_str()),
        "live release 3 picture must stay pinned"
    );

    let done = prune::apply(&*keeper.store, &plan, &move || now).unwrap();
    assert_eq!(done.removed, plan.remove.len());
    assert!(
        keeper
            .store
            .read(&format!("files/{}", picture_hashes[&1]))
            .unwrap()
            .is_some()
    );
    assert!(
        keeper
            .store
            .read(&format!("files/{}", picture_hashes[&2]))
            .unwrap()
            .is_none()
    );
    assert!(
        keeper
            .store
            .read(&format!("files/{}", picture_hashes[&3]))
            .unwrap()
            .is_some()
    );
}
