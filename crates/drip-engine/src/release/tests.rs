use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;
use std::{env, fs, process, thread};

use super::state::State;
use super::store::Releases;
use super::*;
use crate::saved::pretend::{Pretend, Rng};
use crate::saved::promises::many;
use crate::saved::{Saved, ToyVault, Value};
use drip_code::Place;

pub fn feature(kind: Kind, name: &str) -> Feature {
    Feature {
        kind,
        name: name.into(),
    }
}

/// An app build with some of everything, and release 3 inside it.
pub fn sample() -> List {
    let named = |name: &str| Type::Named(name.into());
    let list = |ty| Type::List(Box::new(ty));
    let field = |name: &str, ty, default| Field {
        name: name.into(),
        ty,
        default,
    };
    let look = |inputs: &[(&str, Type)], result| Look {
        inputs: inputs
            .iter()
            .map(|(n, ty)| (n.to_string(), ty.clone()))
            .collect(),
        result,
    };
    let types = [
        (
            "Course",
            Shape::Record(vec![
                field("name", Type::Text, false),
                field("seen", Type::Opt(Type::Time.into()), true),
                field("standing", named("Standing"), false),
                field("needs", list(named("Course")), true),
            ]),
        ),
        ("Image", Shape::Handle),
        (
            "Link",
            Shape::Record(vec![
                field("url", named("Url"), false),
                field("back", named("Page"), false),
            ]),
        ),
        (
            "Page",
            Shape::Record(vec![
                field("body", Type::Private(Type::Text.into()), false),
                field("links", list(named("Link")), false),
            ]),
        ),
        (
            "Problem",
            Shape::Enum(vec![
                ("Offline".into(), vec![]),
                ("Failed".into(), vec![Type::Text]),
            ]),
        ),
        (
            "Standing",
            Shape::Enum(vec![
                ("Safe".into(), vec![Type::Int]),
                ("AtRisk".into(), vec![Type::Num, Type::Date]),
            ]),
        ),
        ("Url", Shape::New(Type::Text)),
    ];
    let fail = |ty: Type| Type::Fail(ty.into(), named("Problem").into());
    let form = Type::Map(Type::Text.into(), Type::Text.into());
    let tap = Type::Func(vec![Type::Int, Type::Bool], Type::Nil.into());
    let features = [
        (Kind::Code, "1", look(&[], Type::Nil)),
        (
            Kind::Effect,
            "Clock.wait",
            look(&[("time", Type::Duration)], Type::Nil),
        ),
        (
            Kind::Effect,
            "Http.get",
            look(&[("url", Type::Text)], fail(named("Page"))),
        ),
        (
            Kind::Effect,
            "Http.post",
            look(
                &[("url", named("Url")), ("form", form)],
                fail(named("Page")),
            ),
        ),
        (
            Kind::Part,
            "image",
            look(&[("from", named("Image")), ("tap", tap)], Type::Nil),
        ),
        (
            Kind::Event,
            "Push.came",
            look(&[("body", Type::Text)], Type::Nil),
        ),
    ];
    let mut list = List {
        app: "in.vitap.mate".into(),
        number: 3,
        types: types.map(|(n, shape)| (n.into(), shape)).into(),
        features: features
            .map(|(kind, n, look)| (feature(kind, n), look))
            .into(),
        saved: BTreeMap::from([
            ("app.courses".into(), list(named("Course"))),
            ("app.dark".into(), Type::Bool),
        ]),
        gone: BTreeSet::from(["app.weekly".into()]),
        hosts: BTreeSet::from(["vtop.vitap.ac.in".into()]),
        permissions: BTreeSet::from(["android.permission.INTERNET".into()]),
        files: vec![File {
            name: sha256(b"inside"),
            size: 6,
        }],
        made_at: 1_000,
        key: key(0),
        ..List::default()
    };
    list.made_for = list.short_name();
    list
}

/// The first key after so many changes. In these tests a public key is also the private one.
pub fn key(turn: u32) -> Key {
    Key {
        turn,
        public: format!("first {turn}").into(),
    }
}

pub const SECOND: &[u8] = b"second";

/// Stands for ECDSA.
fn sign(key: &[u8], list: &[u8]) -> Vec<u8> {
    sha256(&[key, list].concat()).0.into()
}

fn verify() -> Box<Verify> {
    Box::new(|key, list, signature| sign(key, list) == signature)
}

/// As the owner of the first key in the list sends it.
pub fn signed(list: &List) -> Vec<u8> {
    signed_by(&list.key.public, list)
}

pub fn signed_by(key: &[u8], list: &List) -> Vec<u8> {
    let bytes = list.encode().unwrap();
    join(&sign(key, &bytes), &bytes)
}

/// A release for the sample build with these files.
pub fn release(number: u64, files: &[&str]) -> Release {
    let mut list = sample();
    list.number = number;
    list.files = files.iter().map(|file| describe(file.as_bytes())).collect();
    Release {
        list,
        files: files.iter().map(|file| file.as_bytes().to_vec()).collect(),
    }
}

fn describe(bytes: &[u8]) -> File {
    File {
        name: sha256(bytes),
        size: bytes.len() as u32,
    }
}

pub type Start = (Releases, Option<Release>);

pub fn start(disk: &Pretend, inside: List) -> Start {
    try_start(disk, inside).unwrap()
}

fn try_start(disk: &Pretend, inside: List) -> Result<Start, Error> {
    Releases::start_on(
        Box::new(disk.clone()),
        inside,
        SECOND.into(),
        verify(),
        true,
    )
}

/// For a job.
pub fn start_unseen(disk: &Pretend) -> Start {
    let disk = Box::new(disk.clone());
    Releases::start_on(disk, sample(), SECOND.into(), verify(), false).unwrap()
}

/// Offers it, gives every file that is missing and finishes. Says how many files were missing.
pub fn download(releases: &mut Releases, release: &Release) -> Result<usize, Error> {
    download_signed(releases, release, &signed(&release.list))
}

fn download_signed(
    releases: &mut Releases,
    release: &Release,
    signed: &[u8],
) -> Result<usize, Error> {
    let missing = releases.offer(signed)?;
    for file in &missing {
        let at = release.list.files.iter().position(|f| f == file).unwrap();
        releases.file(&release.files[at])?;
    }
    releases.finish()?;
    Ok(missing.len())
}

/// A start that shows its first screen and ends well.
pub fn run(disk: &Pretend) -> (Releases, Option<Release>) {
    let (mut releases, running) = start(disk, sample());
    releases.shown().unwrap();
    releases.went_well().unwrap();
    (releases, running)
}

fn start_with(disk: &Pretend, inside: List, info: StartInfo) -> Start {
    Releases::start_on_with_info(
        Box::new(disk.clone()),
        inside,
        SECOND.into(),
        verify(),
        true,
        info,
    )
    .unwrap()
}

/// The names of everything on the disk that this release needs, plus `state` and `run`.
fn files_of(release: &Release) -> BTreeSet<String> {
    let list = sha256(&release.list.encode().unwrap());
    let mut names = BTreeSet::from(["state".into(), "run".into(), format!("{list}.list")]);
    names.extend(release.list.files.iter().map(|file| file.name.to_string()));
    names
}

fn on_disk(disk: &Pretend) -> BTreeSet<String> {
    disk.world().file_names().into_iter().collect()
}

#[test]
fn a_release_runs_from_the_next_start_on() {
    let disk = Pretend::new(1);
    let first = release(4, &["a", "b", "c", "a"]);
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, None);
    assert_eq!(releases.shown(), Ok(()));
    assert_eq!(releases.finish(), Err(Error::NotWanted));
    assert_eq!(releases.file(b"a"), Err(Error::NotWanted));
    assert_eq!(on_disk(&disk), BTreeSet::new());

    // "a" is there twice and comes once.
    let missing = releases.offer(&signed(&first.list)).unwrap();
    assert_eq!(missing.len(), 3);
    releases.file(b"a").unwrap();
    assert_eq!(releases.file(b"a"), Err(Error::NotWanted));
    assert_eq!(releases.file(b"other"), Err(Error::NotWanted));
    assert_eq!(releases.finish(), Err(Error::Missing(2)));
    releases.file(b"c").unwrap();
    releases.file(b"b").unwrap();
    releases.finish().unwrap();
    assert_eq!(releases.offer(&signed(&first.list)), Err(Error::Here));

    let (mut releases, running) = run(&disk);
    assert_eq!(running.as_ref(), Some(&first));
    // The second one shares three of its files, and only the fourth comes.
    let second = release(5, &["a", "b", "d", "c"]);
    assert_eq!(download(&mut releases, &second), Ok(1));
    // Until the second one is good, the first one stays.
    let both = &files_of(&first) | &files_of(&second);
    assert_eq!(on_disk(&disk), both);
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&second));
    assert_eq!(on_disk(&disk), both);
    releases.shown().unwrap();
    releases.went_well().unwrap();
    // The first one stays, in case the second one starts to crash. With a third one it can go.
    assert_eq!(on_disk(&disk), both);
    let third = release(6, &["e"]);
    download(&mut releases, &third).unwrap();
    assert_eq!(run(&disk).1.as_ref(), Some(&third));
    assert_eq!(on_disk(&disk), &files_of(&second) | &files_of(&third));

    // A normal start doesn't wait for the disk: it renames `run` without syncing. Later `went_well` syncs `Settled`.
    let steps = disk.world().steps;
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, Some(third));
    assert_eq!(disk.world().steps, steps + 3);
    releases.shown().unwrap();
    releases.went_well().unwrap();
    assert_eq!(disk.world().steps, steps + 9);
}

#[test]
fn a_download_goes_on_after_a_restart() {
    let disk = Pretend::new(1);
    let first = release(4, &["a", "b", "c"]);
    let (mut releases, _) = start(&disk, sample());
    releases.offer(&signed(&first.list)).unwrap();
    releases.file(b"b").unwrap();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, None);
    assert_eq!(download(&mut releases, &first), Ok(2));
    assert_eq!(start(&disk, sample()).1, Some(first));
}

#[test]
fn a_release_without_a_first_screen_is_undone_after_two_starts() {
    let disk = Pretend::new(1);
    let good = release(4, &["a", "b"]);
    let bad = release(5, &["a", "c"]);
    download(&mut start(&disk, sample()).0, &good).unwrap();
    download(&mut run(&disk).0, &bad).unwrap();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&bad));
    assert!(releases.is_new());
    // Leaving the app doesn't help a release that shows nothing.
    releases.went_well().unwrap();

    // It never called `shown`, and gets a second try. The repaired one has to wait until that is over.
    let repaired = release(5, &["a", "e"]);
    download(&mut releases, &repaired).unwrap();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&bad));
    assert!(releases.is_new());
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Here));

    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&repaired));
    let list = bad.list.encode().unwrap();
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Failed));
    // Another valid signature doesn't make it another release.
    let any = open(&join(b"another", &list), b"", b"", &|_, _, _| true).unwrap();
    assert_eq!(any.1, sha256(&list));

    // Without anything newer, the good one is back.
    let (_, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&repaired));
    let (releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&good));
    assert!(!releases.is_new());
}

#[test]
fn a_release_can_be_good_at_its_second_try() {
    let disk = Pretend::new(1);
    let one = release(4, &["a"]);
    download(&mut start(&disk, sample()).0, &one).unwrap();
    assert!(start(&disk, sample()).0.is_new());
    let (mut releases, _) = start(&disk, sample());
    releases.shown().unwrap();
    assert!(!releases.is_new());
    releases.went_well().unwrap();
    for _ in 0..5 {
        let (releases, running) = run(&disk);
        assert_eq!(running.as_ref(), Some(&one));
        assert!(!releases.is_new());
    }
}

/// Without the note that it was started, a bad release would be started for ever.
#[test]
fn no_try_without_a_note_on_the_disk() {
    let disk = Pretend::new(1);
    let (good, new) = (release(4, &["a"]), release(5, &["b"]));
    download(&mut start(&disk, sample()).0, &good).unwrap();
    download(&mut run(&disk).0, &new).unwrap();
    for _ in 0..2 {
        for _ in 0..4 {
            disk.world().space = 0;
            let (mut releases, running) = start(&disk, sample());
            assert_eq!(running.as_ref(), Some(&good));
            assert!(!releases.is_new());
            assert!(releases.trouble().is_some());
            // This is the first screen of the good one.
            let _ = releases.shown();
            let _ = releases.went_well();
            disk.world().restart();
        }
        assert_eq!(start(&disk, sample()).1.as_ref(), Some(&new));
    }
    assert_eq!(start(&disk, sample()).1, Some(good));
}

#[test]
fn a_release_that_keeps_crashing_is_undone_after_three_starts() {
    let disk = Pretend::new(1);
    let (older, good, bad) = (release(4, &["a"]), release(5, &["b"]), release(6, &["c"]));
    download(&mut start(&disk, sample()).0, &older).unwrap();
    download(&mut run(&disk).0, &good).unwrap();
    download(&mut run(&disk).0, &bad).unwrap();
    let crash = |expected: &Release| {
        let (mut releases, running) = start(&disk, sample());
        assert_eq!(running.as_ref(), Some(expected));
        releases.shown().unwrap();
        releases
    };
    // Two crashes, and a start that ended well: the count begins anew.
    crash(&bad);
    crash(&bad);
    crash(&bad).went_well().unwrap();
    crash(&bad);
    crash(&bad);
    crash(&bad);
    let mut releases = crash(&good);
    assert!(!releases.is_new());
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Failed));
    let older_again = releases.offer(&signed(&older.list));
    assert_eq!(older_again, Err(Error::Older { offered: 4, has: 6 }));
    // A good one that never comes to its first screen again counts too. Only one older release is kept.
    start(&disk, sample());
    start(&disk, sample());
    assert_eq!(start(&disk, sample()).1, None);
    assert_eq!(on_disk(&disk), BTreeSet::from(["state".into()]));
    // What is inside the app has nothing to go back to.
    for _ in 0..5 {
        assert_eq!(start(&disk, sample()).1, None);
    }
    let repaired = release(6, &["d"]);
    download(&mut start(&disk, sample()).0, &repaired).unwrap();
    assert_eq!(run(&disk).1, Some(repaired));
}

#[test]
fn work_that_nobody_sees_says_nothing_about_a_release() {
    let disk = Pretend::new(1);
    let (good, new) = (release(4, &["a"]), release(5, &["b"]));
    assert_eq!(start_unseen(&disk).1, None);
    download(&mut start(&disk, sample()).0, &good).unwrap();
    let is = |running: Option<Release>, expected: &Release| {
        assert_eq!(running.as_ref(), Some(expected));
    };
    // The new one waits for the user, however many jobs crash.
    for _ in 0..5 {
        assert_eq!(start_unseen(&disk).1, None);
    }
    is(run(&disk).1, &good);
    for _ in 0..5 {
        let (releases, running) = start_unseen(&disk);
        assert!(!releases.is_new());
        is(running, &good);
    }
    download(&mut run(&disk).0, &new).unwrap();
    // Its first try showed nothing. Jobs stay with the good one, and don't take its second try.
    is(start(&disk, sample()).1, &new);
    for _ in 0..5 {
        is(start_unseen(&disk).1, &good);
    }
    is(run(&disk).1, &new);
    is(start_unseen(&disk).1, &new);
}

#[test]
fn the_app_opens_while_a_job_runs() {
    let disk = Pretend::new(1);
    let bad = release(4, &["a"]);
    download(&mut start(&disk, sample()).0, &bad).unwrap();
    run(&disk);
    for _ in 0..3 {
        let (mut releases, running) = start_unseen(&disk);
        assert_eq!(running.as_ref(), Some(&bad));
        releases.opens();
        releases.shown().unwrap();
    }
    // It crashed in front of the user each time.
    assert_eq!(start_unseen(&disk).1, None);
    assert_eq!(start(&disk, sample()).1, None);
}

#[test]
fn leaving_the_app_before_a_late_first_screen_ends_well() {
    let disk = Pretend::new(1);
    let one = release(4, &["a"]);
    download(&mut start(&disk, sample()).0, &one).unwrap();
    let (mut releases, _) = start(&disk, sample());
    releases.went_well().unwrap();
    releases.shown().unwrap();
    for _ in 0..2 {
        start(&disk, sample()).0.shown().unwrap();
    }
    assert_eq!(start(&disk, sample()).1, Some(one));
}

#[test]
fn many_failed_releases_are_never_tried_again() {
    let disk = Pretend::new(1);
    let bad: Vec<Release> = (4..80)
        .map(|number| release(number, &[&format!("bad {number}")]))
        .collect();
    let (mut releases, _) = start(&disk, sample());
    for one in &bad {
        download(&mut releases, one).unwrap();
        for _ in 0..2 {
            assert_eq!(start(&disk, sample()).1.as_ref(), Some(one));
        }
        releases = start(&disk, sample()).0;
        for old in bad
            .iter()
            .take_while(|old| old.list.number <= one.list.number)
        {
            assert!(releases.offer(&signed(&old.list)).is_err());
        }
    }
    let good = release(80, &["good"]);
    download(&mut releases, &good).unwrap();
    assert_eq!(start(&disk, sample()).1, Some(good));
}

#[test]
fn wrong_releases_are_refused() {
    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());
    let mut offer = |change: &dyn Fn(&mut List)| {
        let mut one = release(9, &["a"]).list;
        change(&mut one);
        releases.offer(&signed(&one)).map(|missing| missing.len())
    };
    assert_eq!(offer(&|_| ()), Ok(1));
    assert_eq!(
        offer(&|l| l.app = "com.other".into()),
        Err(Error::OtherApp("com.other".into()))
    );
    for number in [0, 2, 3] {
        assert_eq!(
            offer(&|l| l.number = number),
            Err(Error::Older {
                offered: number,
                has: 3
            })
        );
    }
    let scan = feature(Kind::Effect, "Camera.scan");
    let look = Look {
        inputs: vec![],
        result: Type::Text,
    };
    assert_eq!(
        offer(&|l| _ = l.features.insert(scan.clone(), look.clone())),
        Err(Error::Lacks(vec![Lack::Missing(scan.clone())]))
    );
    let camera = "android.permission.CAMERA";
    assert_eq!(
        offer(&|l| _ = l.permissions.insert(camera.into())),
        Err(Error::Lacks(vec![Lack::Permission(camera.into())]))
    );
    assert_eq!(
        offer(&|l| _ = l.saved.insert("app.dark".into(), Type::Int)),
        Err(Error::Saved(vec!["app.dark: it has another type".into()]))
    );
    assert_eq!(
        offer(&|l| _ = l.hosts.insert("new.example.com".into())),
        Ok(1)
    );

    let other = "0123456789abcdef";
    assert_eq!(
        offer(&|l| l.made_for = other.into()),
        Err(Error::OtherBuild(other.into()))
    );
    assert_eq!(offer(&|l| l.key.turn = 1), Err(Error::Key));

    // Right by its signature, and still too large.
    let large = vec![0; MAX_LIST + 1];
    let sign = |list: &[u8]| sign(&key(0).public, list);
    assert_eq!(
        releases.offer(&join(&sign(&large), &large)),
        Err(Error::List("it's too large"))
    );
    assert_eq!(
        releases.offer(&join(&sign(b"DREL"), b"DREL")),
        Err(Error::List("it ends too early"))
    );
    assert!(on_disk(&disk).is_subset(&BTreeSet::from(["state".into()])));
}

#[test]
fn the_newest_list_has_an_age_and_an_old_one_is_fine() {
    let disk = Pretend::new(1);
    let dated = |number, made_at| {
        let mut one = release(number, &["a"]);
        one.list.made_at = made_at;
        one
    };
    let (mut releases, _) = start(&disk, sample());
    // The build itself was made at 1,000.
    assert_eq!(releases.age(1_500), 500);
    assert_eq!(releases.age(10), 0);
    releases.offer(&signed(&dated(4, 5_000).list)).unwrap();
    assert_eq!(releases.age(5_100), 100);
    let mut other = dated(5, 9_000).list;
    other.made_for = "0123456789abcdef".into();
    assert!(releases.offer(&signed(&other)).is_err());

    // It's known after a restart too. An older date is no reason to refuse a release, and changes nothing.
    let (mut releases, _) = start(&disk, sample());
    assert_eq!(releases.age(5_100), 100);
    let old = dated(5, 3);
    download(&mut releases, &old).unwrap();
    let (releases, running) = run(&disk);
    assert_eq!(running, Some(old));
    assert_eq!(releases.age(5_100), 100);
}

/// Somebody has the first key: they made release 7 the good one and used up all the numbers.
fn stolen(disk: &Pretend) -> (Releases, Release) {
    download(&mut start(disk, sample()).0, &release(4, &["a"])).unwrap();
    let mut thief = release(u64::MAX, &["thief"]);
    // So that no other release fits to what is saved.
    thief.list.saved.insert("app.dark".into(), Type::Int);
    thief.list.saved.remove("app.courses");
    thief.list.made_at = u64::MAX;
    // It was good for `app.dark` to be gone for a while. The phone only compares with what runs.
    let mut between = release(5, &["between"]);
    between.list.saved.clear();
    download(&mut run(disk).0, &between).unwrap();
    download(&mut run(disk).0, &thief).unwrap();
    let (releases, running) = run(disk);
    assert_eq!(running.as_ref(), Some(&thief));
    (releases, thief)
}

fn with_key(mut release: Release, turn: u32) -> Release {
    release.list.key = key(turn);
    release
}

#[test]
fn the_second_key_replaces_a_stolen_first_key() {
    let disk = Pretend::new(1);
    let (mut releases, thief) = stolen(&disk);
    let normal = release(8, &["a", "b"]);
    let normal = releases.offer(&signed(&normal.list));
    assert!(normal.is_err());
    // The thief can't sign for a new key.
    let theirs = with_key(release(8, &["theirs"]), 1);
    let by_first = signed_by(&key(0).public, &theirs.list);
    assert_eq!(releases.offer(&by_first), Err(Error::Key));
    let by_new = signed_by(&key(1).public, &theirs.list);
    assert_eq!(releases.offer(&by_new), Err(Error::Signature));
    // The second key only replaces the first one. It doesn't sign usual releases.
    let same = signed_by(SECOND, &release(8, &["a"]).list);
    assert_eq!(releases.offer(&same), Err(Error::Key));

    let rescue = with_key(release(8, &["a", "b"]), 1);
    let by_second = signed_by(SECOND, &rescue.list);
    releases.offer(&by_second).unwrap();
    // Until all of it is here, everything stays as it was.
    let (mut releases, running) = run(&disk);
    assert_eq!(running.as_ref(), Some(&thief));
    download_signed(&mut releases, &rescue, &by_second).unwrap();
    // From now on, nothing from the thief counts.
    let mut last = thief.clone();
    last.list.files.clear();
    assert_eq!(releases.offer(&signed(&last.list)), Err(Error::Signature));
    let (mut releases, running) = run(&disk);
    assert_eq!(running.as_ref(), Some(&rescue));
    assert_eq!(on_disk(&disk), files_of(&rescue));
    assert_eq!(releases.age(1_234), 234);
    for one in [&thief, &last, &release(9, &["a"])] {
        assert_eq!(releases.offer(&signed(&one.list)), Err(Error::Signature));
    }
    // The same one again changes nothing, and the new key signs usual releases.
    assert_eq!(releases.offer(&by_second), Err(Error::Key));
    let next = with_key(release(9, &["c"]), 1);
    download(&mut releases, &next).unwrap();
    let (mut releases, running) = run(&disk);
    assert_eq!(running.as_ref(), Some(&next));

    // A later turn may skip one, and an earlier one never comes back.
    let third = with_key(release(4, &["d"]), 3);
    download_signed(&mut releases, &third, &signed_by(SECOND, &third.list)).unwrap();
    let (mut releases, running) = run(&disk);
    assert_eq!(running, Some(third));
    let again = with_key(release(10, &["e"]), 2);
    let again = releases.offer(&signed_by(SECOND, &again.list));
    assert_eq!(again, Err(Error::Key));
}

/// Going back would mean running what the thief made.
#[test]
fn a_bad_release_with_a_new_key_goes_back_to_what_is_inside() {
    let disk = Pretend::new(1);
    let (mut releases, _) = stolen(&disk);
    let rescue = with_key(release(8, &["b"]), 1);
    download_signed(&mut releases, &rescue, &signed_by(SECOND, &rescue.list)).unwrap();
    for _ in 0..2 {
        assert_eq!(start(&disk, sample()).1.as_ref(), Some(&rescue));
    }
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, None);
    // The new key stays.
    let old = releases.offer(&signed(&release(9, &["a"]).list));
    assert_eq!(old, Err(Error::Signature));
    let repaired = with_key(release(9, &["c"]), 1);
    download(&mut releases, &repaired).unwrap();
    assert_eq!(run(&disk).1, Some(repaired));
}

#[test]
fn a_new_app_build_brings_the_new_key_too() {
    let disk = Pretend::new(1);
    stolen(&disk);
    let mut build = sample();
    build.number = 8;
    build.key = key(2);
    let (mut releases, running) = start(&disk, build.clone());
    assert_eq!(running, None);
    assert_eq!(on_disk(&disk), BTreeSet::from(["state".into()]));
    let next = with_key(release(9, &["c"]), 2);
    download(&mut releases, &next).unwrap();
    assert_eq!(start(&disk, build.clone()).1.as_ref(), Some(&next));
    // An app build with an older key doesn't bring that back.
    let mut older = build.clone();
    older.key = key(1);
    assert_eq!(start(&disk, older).1, Some(next));
}

#[test]
fn an_old_release_can_not_come_back() {
    let disk = Pretend::new(1);
    let old = release(4, &["old"]);
    let new = release(7, &["new"]);
    let (mut releases, _) = start(&disk, sample());
    for one in [&old, &new] {
        download(&mut releases, one).unwrap();
        releases = run(&disk).0;
    }
    let between = signed(&release(5, &["between"]).list);
    let older = Err(Error::Older { offered: 5, has: 7 });
    assert_eq!(releases.offer(&between), older);
    assert!(releases.offer(&signed(&old.list)).is_err());

    // Also not when both were lost, and the app is back at what is inside it.
    let clear = |file: &[u8]| disk.world().bytes(&sha256(file).to_string()).clear();
    clear(b"new");
    assert_eq!(start(&disk, sample()).1.as_ref(), Some(&old));
    clear(b"old");
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, None);
    assert_eq!(releases.offer(&between), older);
    let older = Err(Error::Older { offered: 4, has: 7 });
    assert_eq!(releases.offer(&signed(&old.list)), older);
    assert_eq!(download(&mut releases, &new), Ok(1));
    assert_eq!(start(&disk, sample()).1, Some(new));
}

/// The store replaces the app while a release from the network is there.
#[test]
fn a_new_app_build_takes_over() {
    let disk = Pretend::new(1);
    let old = release(5, &["a"]);
    let (mut releases, _) = start(&disk, sample());
    download(&mut releases, &old).unwrap();
    start(&disk, sample()).0.shown().unwrap();

    let mut build = sample();
    build.number = 4;
    build.features.insert(
        feature(Kind::Effect, "Camera.scan"),
        Look {
            inputs: vec![],
            result: Type::Text,
        },
    );
    build.made_for = build.short_name();
    // It wasn't made for this build, but it was checked when it came, and what is inside the app is older.
    let (mut releases, running) = start(&disk, build.clone());
    assert_eq!(running.as_ref(), Some(&old));
    let another = release(6, &["a"]).list;
    assert_eq!(
        releases.offer(&signed(&another)),
        Err(Error::OtherBuild(sample().short_name()))
    );
    // The same release again, made for the new build.
    let mut fitting = release(5, &["a", "with the camera"]);
    fitting.list.made_for = build.short_name();
    assert_eq!(download(&mut releases, &fitting), Ok(1));
    let (mut releases, running) = start(&disk, build.clone());
    assert_eq!(running, Some(fitting));
    releases.shown().unwrap();

    // What is inside is as new, or the build lost something that the release uses.
    build.number = 5;
    assert_eq!(start(&disk, build.clone()).1, None);
    assert_eq!(on_disk(&disk), BTreeSet::from(["state".into()]));

    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());
    download(&mut releases, &old).unwrap();
    let mut build = sample();
    build.permissions.clear();
    assert_eq!(start(&disk, build).1, None);
}

/// An app that starts, downloads and stops, next to the little that has to be true of it.
struct App {
    disk: Pretend,
    all: Vec<Release>,
    releases: Releases,
    /// The number of what runs. 0 is what is inside the app.
    running: u64,
    /// The last one that said that it's good, when that was saved and it wasn't undone.
    good: u64,
    /// Everything that was ever good.
    was_good: BTreeSet<u64>,
    /// The same, but the saving went wrong, so nobody knows.
    maybe_good: BTreeSet<u64>,
    /// Starts of one that has never shown a screen.
    tries: BTreeMap<u64, usize>,
    /// At most so many starts in a row didn't end well.
    bad_starts: BTreeMap<u64, usize>,
    /// Undone for certain.
    gone: BTreeSet<u64>,
    /// Was started without a first screen.
    trying: Option<u64>,
    /// The note of a try may be on the disk, although it didn't run.
    maybe_tried: BTreeSet<u64>,
    /// Finished, so it has to run as soon as nothing is being tried.
    next: Option<u64>,
}

type Step = Result<(), Error>;

impl App {
    fn new(seed: u64, all: Vec<Release>) -> Self {
        let disk = Pretend::new(seed);
        App {
            releases: start(&disk, sample()).0,
            disk,
            all,
            running: 0,
            good: 0,
            was_good: BTreeSet::from([0]),
            maybe_good: BTreeSet::new(),
            tries: BTreeMap::new(),
            bad_starts: BTreeMap::new(),
            gone: BTreeSet::new(),
            trying: None,
            maybe_tried: BTreeSet::new(),
            next: None,
        }
    }

    fn start(&mut self) -> Step {
        let running;
        (self.releases, running) = start(&self.disk, sample());
        let number = running.as_ref().map_or(0, |release| release.list.number);
        if let Some(running) = &running {
            assert!(self.all.contains(running), "{number} isn't whole");
        }
        assert!(!self.gone.contains(&number), "{number} runs again");
        let certain = self.releases.trouble().is_none();
        let undone = self.trying.filter(|trying| self.tries[trying] == 2);
        if let Some(undone) = undone {
            assert_ne!(number, undone);
            self.trying = None;
            if certain {
                self.gone.insert(undone);
            }
        }

        let known = self.was_good.contains(&number) || self.maybe_good.contains(&number);
        if !known {
            assert!(self.releases.is_new());
            let tries = self.tries.entry(number).or_default();
            *tries += 1;
            assert!(*tries <= 2, "{number} is tried a third time");
        }
        if number < self.good {
            assert!(known, "{number} was never good");
            assert!(self.bad_starts[&self.good] >= 3, "{} is gone", self.good);
            if certain {
                self.gone.insert(self.good);
            }
            self.good = number;
        }
        *self.bad_starts.entry(number).or_default() += 1;
        self.running = number;

        let world = self.disk.world();
        let expected = self.trying.or(self.next);
        if world.stopped {
            // The note that it was started may be there, and that counts as a try.
            self.maybe_tried.extend(expected);
            (self.trying, self.next) = (None, None);
            return Err(Error::Disk(ErrorKind::Other));
        }
        if expected == Some(number) {
            if self.trying.is_none() {
                self.next = None;
            }
        } else if let Some(expected) = expected {
            // Without a note on the disk that it was started, it waits for another start.
            assert!(
                world.bad_sync > 0
                    || world.space < usize::MAX
                    || self.maybe_tried.contains(&expected),
                "{expected} didn't run"
            );
            // The note may be there all the same when only its last sync failed. Then it counts as a try.
            if !certain || self.maybe_tried.contains(&expected) {
                self.maybe_tried.insert(expected);
                (self.trying, self.next) = (None, None);
            }
        }
        if !known {
            self.trying = Some(number);
        }
        Ok(())
    }

    fn shown(&mut self) -> Step {
        let result = self.releases.shown();
        let new = self.trying == Some(self.running);
        if new {
            self.trying = None;
        }
        if result.is_ok() {
            self.good = self.running;
            self.was_good.insert(self.running);
            if new {
                self.bad_starts.insert(self.running, 1);
            }
        } else {
            self.maybe_good.insert(self.running);
            if new {
                // It may still have its second try before that one.
                self.next = None;
            }
        }
        result
    }

    fn went_well(&mut self) -> Step {
        self.releases.went_well()?;
        // Before the first screen of a new one this only counts once that is there too.
        if self.trying != Some(self.running) {
            self.bad_starts.insert(self.running, 0);
        }
        Ok(())
    }

    fn release(&self, number: u64) -> Release {
        let mut all = self.all.iter();
        all.find(|one| one.list.number == number).unwrap().clone()
    }

    fn finish(&mut self, number: u64) -> Step {
        let result = self.releases.finish();
        if result.is_err() {
            // Only a disk error can leave `state.next` unsure; `Missing`/`NotWanted` return before touching disk.
            if !matches!(result, Err(Error::Missing(_) | Error::NotWanted)) {
                self.maybe_tried.extend(self.next.take());
                self.maybe_tried.insert(number);
            }
        } else {
            self.next = Some(number);
        }
        result
    }

    /// Says whether it brought a new first key, which only the second key can do.
    fn download(&mut self, number: u64) -> Result<bool, Error> {
        let release = self.release(number);
        let mut missing = self.releases.offer(&signed(&release.list));
        let new_key = missing == Err(Error::Signature);
        if new_key {
            missing = self.releases.offer(&signed_by(SECOND, &release.list));
        }
        for file in missing? {
            let at = release.list.files.iter().position(|f| *f == file).unwrap();
            self.releases.file(&release.files[at])?;
        }
        self.finish(number)?;
        if new_key {
            // Everything older is gone with its key.
            (self.good, self.trying) = (0, None);
            self.was_good = BTreeSet::from([0]);
            self.maybe_good.clear();
        }
        Ok(new_key)
    }

    fn crash(&mut self, power: bool) {
        let mut world = self.disk.world();
        if power {
            world.lose_power();
        }
        world.restart();
    }

    /// Whatever happened, the last release still gets there, and nothing else stays on the disk but the one before it.
    fn recover(&mut self) {
        let last = self.all.last().unwrap().list.number;
        self.start().unwrap();
        self.shown().unwrap();
        self.went_well().unwrap();
        let before = self.running;
        let new_key = self.download(last).unwrap();
        self.start().unwrap();
        assert_eq!(self.running, last);
        self.shown().unwrap();
        self.went_well().unwrap();
        let mut files = files_of(&self.release(last));
        if before > 0 && !new_key {
            files.extend(files_of(&self.release(before)));
        }
        assert_eq!(on_disk(&self.disk), files);
    }
}

/// A good release, one that never shows a screen, one that crashes later, and a new first key.
fn story(app: &mut App) -> Step {
    app.shown()?;
    app.went_well()?;
    app.download(4)?;
    app.start()?;
    app.shown()?;
    app.went_well()?;
    app.download(5)?;
    app.start()?;
    app.start()?;
    assert_eq!(app.running, 5);
    app.start()?;
    assert_eq!(app.running, 4);
    app.download(6)?;
    for _ in 0..3 {
        app.start()?;
        assert_eq!(app.running, 6);
        app.shown()?;
    }
    app.start()?;
    assert_eq!(app.running, 4);
    app.shown()?;
    app.went_well()?;
    app.download(7)?;
    app.start()?;
    assert_eq!(app.running, 7);
    app.shown()?;
    app.went_well()
}

#[test]
fn stopping_at_every_step() {
    let new = |seed| {
        let files: [&[&str]; 5] = [
            &["a", "b", "c"],
            &["a", "b", "d"],
            &["a", "e"],
            &["a", "c"],
            &["b", "e"],
        ];
        let all = (4..).zip(files).map(|(number, files)| {
            let release = release(number, files);
            with_key(release, u32::from(number >= 7))
        });
        App::new(seed, all.collect())
    };
    let mut app = new(0);
    story(&mut app).unwrap();
    let steps = app.disk.world().steps;
    assert!(steps > 100);
    app.recover();
    thread::scope(|scope| {
        for part in [0, 50, 100] {
            scope.spawn(move || {
                for left in 0..steps {
                    // First only the app crashes. Then the power goes, each time with another part of what wasn't synced.
                    for seed in 0..12 {
                        let mut app = new(seed);
                        app.disk.world().left = left;
                        app.disk.world().part = part;
                        // It says nothing about files that it couldn't remove.
                        let _ = story(&mut app);
                        assert!(app.disk.world().stopped);
                        app.crash(seed > 0);
                        app.recover();
                    }
                }
            });
        }
    });
}

/// One start of an app that saves the number of its release, on the same disk. Gives what ran and what it found.
fn start_and_save(disk: &Pretend, shows: bool, promised: &mut u64) -> (u64, u64) {
    let (mut releases, running) = start(&disk.folder("releases/"), sample());
    let number = running.map_or(0, |release| release.list.number);
    let mut saved = Saved::open_on(disk.places(), ToyVault::default()).unwrap();
    let read = |saved: &Saved| {
        let bytes = saved.get(b"by");
        bytes.map_or(0, |bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
    };
    let found = read(&saved);
    if releases.is_new() {
        // A good one also has to wait when the disk can't say whether that is safe.
        let stopped = disk.world().stopped;
        assert!(stopped || found < number, "{number} is new and has saved");
        saved.hold();
    }
    let value = Value {
        bytes: number.to_le_bytes()[..].into(),
        place: Place::Files,
        private: false,
    };
    let change = [(b"by"[..].into(), Some(value))];
    saved.write(change.into(), false).unwrap();
    assert_eq!(read(&saved), number);
    if shows && releases.shown().is_ok() {
        saved.let_go();
        if saved.flush().is_ok() {
            *promised = number;
        }
        let _ = releases.went_well();
    }
    for next in 4..=5 {
        if shows && number == [0, 4][next as usize - 4] {
            let _ = download(&mut releases, &release(next, &[&format!("module {next}")]));
        }
    }
    (number, found)
}

/// Wherever it stops, a release never finds what a later one saved that was undone.
#[test]
fn going_back_finds_only_values_from_before() {
    let story = |disk: &Pretend| {
        let mut promised = 0;
        let shows = [true, false, true, false, false, true];
        let all = shows.map(|shows| {
            if disk.world().stopped {
                return (0, 0);
            }
            start_and_save(disk, shows, &mut promised)
        });
        (all, promised)
    };
    let disk = Pretend::new(0);
    let (all, _) = story(&disk);
    assert_eq!(all, [(0, 0), (4, 0), (4, 0), (5, 4), (5, 4), (4, 4)]);
    let steps = disk.world().steps;
    assert!(steps > 50);
    thread::scope(|scope| {
        for part in [0, 50, 100] {
            scope.spawn(move || {
                for left in 0..steps {
                    for seed in 0..12 {
                        let disk = Pretend::new(seed);
                        disk.world().left = left;
                        disk.world().part = part;
                        let (_, mut promised) = story(&disk);
                        if seed > 0 {
                            disk.world().lose_power();
                        }
                        disk.world().restart();
                        let last = promised;
                        let (number, found) = start_and_save(&disk, true, &mut promised);
                        assert!(found <= number, "{number} found what {found} saved");
                        assert!(found >= last, "{last} was saved, and it found {found}");
                    }
                }
            });
        }
    });
}

/// The app crashes at any step, starts again and saves, and then the power goes. What said that the release is good may be
/// lost, but not when something that it saved is still there.
#[test]
fn a_loss_of_power_after_a_crash_keeps_the_order() {
    let story = |disk: &Pretend| {
        for _ in 0..3 {
            if !disk.world().stopped {
                start_and_save(disk, true, &mut 0);
            }
        }
    };
    let disk = Pretend::new(0);
    story(&disk);
    let steps = disk.world().steps;
    thread::scope(|scope| {
        for part in [0, 100] {
            scope.spawn(move || {
                for left in 0..steps {
                    for seed in 0..20 {
                        let disk = Pretend::new(seed);
                        disk.world().left = left;
                        disk.world().part = part;
                        story(&disk);
                        disk.world().restart();
                        start_and_save(&disk, false, &mut 0);
                        disk.world().lose_power();
                        start_and_save(&disk, false, &mut 0);
                    }
                }
            });
        }
    });
}

/// A release that was good has saved values already. They stay, and the older one sees all of them.
#[test]
fn values_stay_when_a_release_keeps_crashing() {
    let disk = Pretend::new(1);
    let mut promised = 0;
    for _ in 0..3 {
        start_and_save(&disk, true, &mut promised);
    }
    assert_eq!(promised, 5);
    for _ in 0..3 {
        let (mut releases, _) = start(&disk.folder("releases/"), sample());
        releases.shown().unwrap();
    }
    assert_eq!(start_and_save(&disk, false, &mut promised), (4, 5));
}

fn random_case(seed: u64) {
    let mut rng = Rng(seed);
    let contents = ["a", "bb", "ccc", "dddd", "eeeee", "ffffff"];
    let all = (4..16).map(|number| {
        let count = rng.below(5);
        let files: Vec<&str> = (0..count).map(|_| contents[rng.below(6)]).collect();
        // This model counts different trials by number. Exercise identical code
        // separately in the refresh tests, including power cuts during a try.
        let mut one = release(number, &files);
        one.list.hosts.insert(format!("release{number}.example"));
        one
    });
    let mut app = App::new(seed, all.collect());
    let mut offered = None;
    for _ in 0..rng.below(60) {
        if rng.percent(10) {
            let mut world = app.disk.world();
            world.left = rng.below(30);
            world.part = rng.below(101);
            world.bad_sync = [0, 0, 10, 50][rng.below(4)];
            // One list alone takes about 700 bytes.
            world.space = [usize::MAX, usize::MAX, 500, 2_000][rng.below(4)];
        }
        // What goes wrong only shows in what the app does next.
        let _ = match rng.below(8) {
            0 | 1 => {
                offered = None;
                app.start()
            }
            2 => app.shown(),
            7 => app.went_well(),
            3 | 4 => {
                // The last one is kept for the end.
                let number = 4 + rng.below(11) as u64;
                let missing = app.releases.offer(&signed(&app.release(number).list));
                if missing.is_ok() {
                    offered = Some(number);
                }
                missing.map(|_| ())
            }
            5 => {
                let mut give = || {
                    contents
                        .iter()
                        .try_for_each(|file| match app.releases.file(file.as_bytes()) {
                            Err(Error::NotWanted) => Ok(()),
                            other => other,
                        })
                };
                give()
            }
            _ => match offered {
                Some(number) => {
                    let result = app.finish(number);
                    if result.is_ok() {
                        offered = None;
                    }
                    result
                }
                None => Ok(()),
            },
        };
        if app.disk.world().stopped || rng.percent(5) {
            app.crash(rng.percent(50));
            offered = None;
            app.start().unwrap();
        }
    }
    app.crash(rng.percent(50));
    app.recover();
}

#[test]
fn random_downloads_and_crashes() {
    many(8_000, random_case);
}

/// One changed byte in any file, or a file that ends anywhere, gives a whole release or what is inside the app.
#[test]
fn damage_on_the_disk_is_never_run() {
    let (good, next) = (release(4, &["a", "bcd"]), release(5, &["a", "efg"]));
    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());
    download(&mut releases, &good).unwrap();
    let (mut releases, _) = start(&disk, sample());
    releases.shown().unwrap();
    download(&mut releases, &next).unwrap();
    let names = disk.world().file_names();
    let files = names
        .iter()
        .map(|name| (name.clone(), disk.world().bytes(name).clone()));
    let files: Vec<(String, Vec<u8>)> = files.collect();
    let check = |damaged: usize, bytes: Option<&[u8]>, go_on: bool| {
        let disk = Pretend::new(1);
        for (at, (name, whole)) in files.iter().enumerate() {
            if at != damaged {
                disk.world().put(name, whole);
            } else if let Some(bytes) = bytes {
                disk.world().put(name, bytes);
            }
        }
        let (mut releases, running) = start(&disk, sample());
        let name = &files[damaged].0;
        let expected = if name == "run" {
            Some(&next)
        } else if name == "state" || files_of(&good).is_superset(&[name.clone()].into()) {
            // A shared file takes both with it, and one of only the good one doesn't matter yet.
            let shared = name == "state" || files_of(&next).contains(name);
            if shared { None } else { Some(&next) }
        } else {
            Some(&good)
        };
        assert_eq!(running.as_ref(), expected, "{name}");
        if !go_on {
            return;
        }
        releases.shown().unwrap();
        let more = release(6, &["a", "bcd", "efg"]);
        download(&mut releases, &more).unwrap();
        assert_eq!(start(&disk, sample()).1, Some(more));
    };
    let check = &check;
    thread::scope(|scope| {
        for (damaged, (_, whole)) in files.iter().enumerate() {
            scope.spawn(move || {
                check(damaged, None, true);
                check(damaged, Some(&[&whole[..], &[0]].concat()), true);
                for at in 0..whole.len() {
                    // Going on from there takes longest, and doesn't depend much on the place.
                    check(damaged, Some(&whole[..at]), at % 16 == 0);
                    for bits in [1, 0x80, 0xff] {
                        let mut bytes = whole.clone();
                        bytes[at] ^= bits;
                        check(damaged, Some(&bytes), at % 16 == 0);
                    }
                }
            });
        }
    });
}

/// Every bit of what the network brings.
#[test]
fn damage_on_the_way_is_never_taken() {
    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());
    let bytes = signed(&release(4, &["a"]).list);
    for at in 0..bytes.len() {
        assert_eq!(releases.offer(&bytes[..at]), Err(Error::Signature));
        for bit in 0..8 {
            let mut bad = bytes.clone();
            bad[at] ^= 1 << bit;
            assert_eq!(releases.offer(&bad), Err(Error::Signature));
        }
    }
    releases.offer(&bytes).unwrap();
    assert_eq!(releases.file(b"b"), Err(Error::NotWanted));
    // A list that is wrong about the size of a file never gets it.
    let mut wrong = release(5, &["a"]).list;
    wrong.files[0].size = 2;
    releases.offer(&signed(&wrong)).unwrap();
    assert_eq!(releases.file(b"a"), Err(Error::NotWanted));
}

/// `cargo test --release -p drip-engine release::tests::measure -- --ignored --nocapture`
#[test]
#[ignore = "it only measures"]
fn measure() {
    let mut rng = Rng(1);
    let files = (0..50).map(|_| (0..20_000).map(|_| rng.bits() as u8).collect::<Vec<u8>>());
    let files: Vec<Vec<u8>> = files.collect();
    let mut list = sample();
    list.number = 4;
    list.files = files.iter().map(|file| describe(file)).collect();
    let big = Release { list, files };

    let folder = env::temp_dir().join(format!("drip-release-{}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    let start = || Releases::start(&folder, sample(), SECOND.into(), verify()).unwrap();
    let (mut releases, _) = start();
    let begun = Instant::now();
    download(&mut releases, &big).unwrap();
    drop(releases);
    println!("taking 50 files of 20 KB: {:?}", begun.elapsed());
    let begun = Instant::now();
    let (mut releases, _) = start();
    println!("the first start with it: {:?}", begun.elapsed());
    releases.shown().unwrap();
    drop(releases);

    let median = |mut run: Box<dyn FnMut() + '_>| {
        let mut times: Vec<_> = (0..300)
            .map(|_| {
                let begun = Instant::now();
                run();
                begun.elapsed()
            })
            .collect();
        times.sort();
        (times[150], times[297])
    };
    let bytes = big.files.concat();
    println!(
        "every other start, median and 99%: {:?}",
        median(Box::new(|| assert!(start().1.is_some())))
    );
    println!(
        "only reading the files: {:?}",
        median(Box::new(|| {
            for file in &big.list.files {
                assert_eq!(
                    fs::read(folder.join(file.name.to_string())).unwrap().len(),
                    20_000
                );
            }
        }))
    );
    println!(
        "only SHA-256 of 1 MB: {:?}",
        median(Box::new(|| assert!(sha256(&bytes) != sha256(b""))))
    );
    fs::remove_dir_all(&folder).unwrap();
}

/// A value leaves the phone only when nothing here can read it any more: not the good release before, not the one inside the app, and not one
/// that waits for the next start.
#[test]
fn what_is_gone_leaves_when_no_release_here_has_it() {
    let disk = Pretend::new(1);
    let inside = List {
        gone: BTreeSet::new(),
        ..sample()
    };
    let with = |number, saved: &[&str], gone: &[&str]| {
        let mut release = release(number, &[&format!("module {number}")]);
        release.list.saved = saved
            .iter()
            .map(|it| (it.to_string(), Type::Bool))
            .collect();
        release.list.gone = gone.iter().map(ToString::to_string).collect();
        release
    };
    let runs = |release: &Release| {
        let (mut releases, _) = start(&disk, inside.clone());
        download(&mut releases, release).unwrap();
        let (mut releases, running) = start(&disk, inside.clone());
        assert_eq!(running.as_ref(), Some(release));
        // It can still be undone.
        assert_eq!(releases.gone(), BTreeSet::new());
        releases.shown().unwrap();
        releases.went_well().unwrap();
        releases
    };
    let names =
        |all: &[&str]| -> BTreeSet<String> { all.iter().map(ToString::to_string).collect() };
    runs(&with(4, &["app.dark", "app.a", "app.b"], &[]));
    // `app.dark` is in the release inside the app too.
    let all = ["app.a", "app.dark"];
    assert_eq!(runs(&with(5, &["app.b"], &all)).gone(), names(&[]));
    assert_eq!(runs(&with(6, &["app.b"], &all)).gone(), names(&["app.a"]));
    let mut releases = runs(&with(7, &[], &["app.a", "app.b", "app.dark"]));
    assert_eq!(releases.gone(), names(&["app.a"]));
    // The next one brings it back.
    download(&mut releases, &with(8, &["app.a"], &["app.b", "app.dark"])).unwrap();
    assert_eq!(releases.gone(), names(&[]));
}

#[test]
fn two_processes_can_not_use_the_same_releases_folder() {
    let folder = env::temp_dir().join(format!("drip-release-lock-{}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    let (releases, _) = Releases::start(&folder, sample(), SECOND.into(), verify()).unwrap();
    let again = Releases::start(&folder, sample(), SECOND.into(), verify());
    assert_eq!(again.err(), Some(Error::Disk(ErrorKind::WouldBlock)));
    let child = process::Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "release::tests::second_process_releases_helper",
        ])
        .env("DRIP_TEST_RELEASES_FOLDER", &folder)
        .status()
        .unwrap();
    assert!(
        child.success(),
        "second process must be refused with WouldBlock"
    );
    drop(releases);
    let (releases, _) = Releases::start(&folder, sample(), SECOND.into(), verify()).unwrap();
    drop(releases);
    let names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(names.iter().all(|name| !name.contains("lock")), "{names:?}");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[ignore = "child process helper for two_processes_can_not_use_the_same_releases_folder"]
fn second_process_releases_helper() {
    let folder = PathBuf::from(env::var_os("DRIP_TEST_RELEASES_FOLDER").unwrap());
    let again = Releases::start(&folder, sample(), SECOND.into(), verify());
    assert_eq!(again.err(), Some(Error::Disk(ErrorKind::WouldBlock)));
}

#[test]
fn duplicate_enum_cases_and_malformed_state_are_refused() {
    let mut list = sample();
    list.types.insert(
        "Dup".into(),
        Shape::Enum(vec![("Same".into(), vec![]), ("Same".into(), vec![])]),
    );
    assert!(list.encode().is_err());

    // `State::decode` must reject non-boolean `is_some` flags and an empty public key even with a valid SHA-256.
    let state = State::new(key(0));
    let mut bad_flag = state.encode();
    let body_len = bad_flag.len() - 32;
    // The four optional `Id`s (4 * 73 bytes) come before the count of `failed`, when no release was bad.
    bad_flag[body_len - 1 - 4 * 73] = 2;
    let sum = sha256(&bad_flag[..body_len]);
    bad_flag[body_len..].copy_from_slice(&sum.0);
    assert_eq!(State::decode(&bad_flag), None);

    let mut empty_key = State::new(Key {
        turn: 0,
        public: vec![],
    })
    .encode();
    let body_len = empty_key.len() - 32;
    let sum = sha256(&empty_key[..body_len]);
    empty_key[body_len..].copy_from_slice(&sum.0);
    assert_eq!(State::decode(&empty_key), None);
}

#[test]
fn hostile_signed_list_lying_lengths_and_keys() {
    let verify = verify();
    let first = key(0).public;
    // Lying signature lengths in `open()`, including `u32::MAX` and `MAX_SIGNATURE + 1`.
    for length in [u32::MAX, (MAX_SIGNATURE + 1) as u32, 10] {
        let mut bytes = length.to_le_bytes().to_vec();
        bytes.extend([0u8; 4]);
        assert_eq!(
            open(&bytes, &first, SECOND, &*verify),
            Err(Error::Signature)
        );
    }
    // Lying `u32::MAX` counts in every list of `List::decode` must fail cleanly without allocating.
    let base = sample().encode().unwrap();
    for at in 0..base.len().saturating_sub(4) {
        let mut bad = base.clone();
        bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = List::decode(&bad);
    }
    // Truncated at every byte after valid signature prefix.
    let good = signed(&release(4, &["a"]).list);
    for cut in 0..good.len() {
        assert_eq!(
            open(&good[..cut], &first, SECOND, &*verify),
            Err(Error::Signature)
        );
    }

    // Wrong keys, illegal turn changes, wrong build, and old releases sent again.
    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());
    let next = release(4, &["a"]);
    assert_eq!(
        releases.offer(&signed_by(b"stranger", &next.list)),
        Err(Error::Signature)
    );
    // First key cannot bump `key.turn`.
    let mut bump = next.clone();
    bump.list.key = key(1);
    assert_eq!(
        releases.offer(&signed_by(&first, &bump.list)),
        Err(Error::Key)
    );
    // Second key cannot sign a release with `turn <= current`.
    assert_eq!(
        releases.offer(&signed_by(SECOND, &next.list)),
        Err(Error::Key)
    );
    // Wrong build short name.
    let mut other_build = next.clone();
    other_build.list.made_for = "0000000000000000".into();
    assert_eq!(
        releases.offer(&signed(&other_build.list)),
        Err(Error::OtherBuild("0000000000000000".into()))
    );
    // Equal or older than the release inside the app.
    let same_number = release(sample().number, &["a"]);
    assert_eq!(
        releases.offer(&signed(&same_number.list)),
        Err(Error::Older {
            offered: sample().number,
            has: sample().number
        })
    );

    // Hostile `Run` bytes: truncated, oversized, bad magic/version/phase/flags.
    let good_run = Run {
        pid: 42,
        started_at: 1_700_000_000_000,
        release_name: sha256(b"list"),
        phase: Phase::Settled,
        engine_fatal: false,
        clean_end: true,
    };
    let encoded = good_run.encode();
    assert_eq!(Run::decode(&encoded), Some(good_run));
    for cut in 0..RUN_LEN {
        assert_eq!(Run::decode(&encoded[..cut]), None);
    }
    let mut longer = encoded.to_vec();
    longer.push(0);
    assert_eq!(Run::decode(&longer), None);
    for (at, value) in [(0, b'X'), (4, 1), (49, 3), (50, 2), (51, 2)] {
        let mut bad = encoded;
        bad[at] = value;
        assert_eq!(Run::decode(&bad), None, "byte {at} = {value}");
    }
}

fn info(pid: u32, last_exit: LastExit) -> StartInfo {
    StartInfo {
        pid,
        started_at: 1_700_000_000_000 + u64::from(pid) * 1_000,
        last_exit,
    }
}

#[test]
fn clean_exit_before_first_screen_does_not_fail_release() {
    let disk = Pretend::new(1);
    let good = release(4, &["good"]);
    let candidate = release(5, &["candidate"]);
    download(&mut start(&disk, sample()).0, &good).unwrap();
    download(&mut run(&disk).0, &candidate).unwrap();

    // User force-closes or swipes away 5 times before the first frame (more than TRIES = 2).
    for pid in 10..15 {
        let (releases, running) = start_with(&disk, sample(), info(pid, LastExit::Clean));
        assert_eq!(running.as_ref(), Some(&candidate));
        assert!(releases.is_new());
    }
    // Sixth start reaches its first screen and promotes the release.
    let (mut releases, running) = start_with(&disk, sample(), info(15, LastExit::Clean));
    assert_eq!(running.as_ref(), Some(&candidate));
    releases.shown().unwrap();
    assert!(!releases.is_new());
    releases.went_well().unwrap();
    assert_eq!(
        start_with(&disk, sample(), info(16, LastExit::Clean)).1,
        Some(candidate)
    );
}

#[test]
fn repeated_unconfirmed_clean_exits_hit_safety_cap() {
    let disk = Pretend::new(1);
    let good = release(4, &["good"]);
    let hostile = release(5, &["exits-self-before-paint"]);
    download(&mut start(&disk, sample()).0, &good).unwrap();
    download(&mut run(&disk).0, &hostile).unwrap();

    // A release that calls `exit(0)` before paint can run at most 8 times before rolling back.
    for pid in 100..108 {
        let (releases, running) = start_with(&disk, sample(), info(pid, LastExit::Clean));
        assert_eq!(running.as_ref(), Some(&hostile), "try {}", pid - 99);
        assert!(releases.is_new());
    }
    let (mut releases, running) = start_with(&disk, sample(), info(108, LastExit::Clean));
    assert_eq!(running.as_ref(), Some(&good));
    assert!(!releases.is_new());
    assert_eq!(releases.offer(&signed(&hostile.list)), Err(Error::Failed));
}

#[test]
fn crash_after_ten_seconds_rolls_back_after_five_in_a_row() {
    let disk = Pretend::new(1);
    let older = release(4, &["older"]);
    let bad = release(5, &["late-crasher"]);
    download(&mut start(&disk, sample()).0, &older).unwrap();
    download(&mut run(&disk).0, &bad).unwrap();
    // Promote `bad` and settle it cleanly once.
    let (mut releases, running) = start_with(&disk, sample(), info(1, LastExit::Clean));
    assert_eq!(running.as_ref(), Some(&bad));
    releases.shown().unwrap();
    releases.went_well().unwrap();

    // Four crashes after settling (`phase == Settled`) keep `bad` running (streak = 1..=4).
    for pid in 2..6 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running.as_ref(), Some(&bad), "start {pid}");
        releases.shown().unwrap();
        releases.went_well().unwrap();
    }
    // Fifth crash after settling rolls `bad` back to `older`.
    let (mut releases, running) = start_with(&disk, sample(), info(6, LastExit::Crash));
    assert_eq!(running.as_ref(), Some(&older));
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Failed));
}

#[test]
fn clean_exit_resets_late_crash_streak() {
    let disk = Pretend::new(1);
    let older = release(4, &["older"]);
    let good = release(5, &["good"]);
    download(&mut start(&disk, sample()).0, &older).unwrap();
    download(&mut run(&disk).0, &good).unwrap();
    let (mut releases, _) = start_with(&disk, sample(), info(1, LastExit::Clean));
    releases.shown().unwrap();
    releases.went_well().unwrap();

    // Four late crashes in a row (`late_crashes = 4`), then dead battery (`Unknown`, stays 4), then clean resets to 0.
    for pid in 2..6 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running.as_ref(), Some(&good));
        releases.went_well().unwrap();
    }
    // Dead battery (`Unknown` in `Settled`): neither rolls back nor resets the streak of 4.
    let (mut releases, running) = start_with(&disk, sample(), info(6, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    // Clean exit resets the streak.
    let (mut releases, running) = start_with(&disk, sample(), info(7, LastExit::Clean));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    // Four more crashes after the reset still keep `good` running.
    for pid in 8..12 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running.as_ref(), Some(&good), "crash {pid}");
        releases.went_well().unwrap();
    }
    // A 5th consecutive crash after the reset (even in-process via `failed()`) rolls back.
    let (mut releases, running) = start_with(&disk, sample(), info(11, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    releases.failed();
    let (_, running) = start_with(&disk, sample(), info(11, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&older));
}

#[test]
fn unknown_exit_counts_as_failure_in_trying_and_early() {
    let disk = Pretend::new(1);
    let good = release(4, &["good"]);
    let bad_new = release(5, &["bad-new"]);
    let bad_early = release(6, &["bad-early"]);
    download(&mut start(&disk, sample()).0, &good).unwrap();
    download(&mut run(&disk).0, &bad_new).unwrap();

    // Trying phase (any Android, including 11+ when exit record arrives late or clock moved back):
    // two Unknown exits fail the new release at TRIES = 2.
    assert_eq!(
        start_with(&disk, sample(), info(1, LastExit::Unknown)).1,
        Some(bad_new)
    );
    assert_eq!(
        start_with(&disk, sample(), info(2, LastExit::Unknown))
            .1
            .map(|it| it.list.number),
        Some(5)
    );
    let (mut releases, running) = start_with(&disk, sample(), info(3, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();

    // Early phase (any Android): three Unknown exits before `went_well` undo `bad_early`.
    download(&mut releases, &bad_early).unwrap();
    for pid in 4..7 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Unknown));
        assert_eq!(running.as_ref(), Some(&bad_early));
        releases.shown().unwrap();
    }
    let (_, running) = start_with(&disk, sample(), info(7, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
}

#[test]
fn unseen_job_between_crashes_counts_once_and_keeps_crash_when_save_fails() {
    let disk = Pretend::new(1);
    let older = release(4, &["older"]);
    let bad = release(5, &["bad"]);
    download(&mut start(&disk, sample()).0, &older).unwrap();
    download(&mut run(&disk).0, &bad).unwrap();
    run(&disk);

    // Crash 1 in `Early` (`early_crashes` should become 1).
    start_with(&disk, sample(), info(10, LastExit::Clean));
    // Multiple unseen jobs run between crashes: only the first counts crash 1, never twice.
    for _ in 0..4 {
        let (_, running) = start_unseen(&disk);
        assert_eq!(running.as_ref(), Some(&bad));
    }
    // Power loss after the jobs must not resurrect `run` to count crash 1 again.
    disk.world().lose_power();
    disk.world().restart();
    assert_eq!(start_unseen(&disk).1.as_ref(), Some(&bad));

    // Crash 2 in `Early`, then an unseen job whose `save()` fails (no space): `run` stays on disk
    // so crash 2 is not lost when space returns.
    start_with(&disk, sample(), info(11, LastExit::Clean));
    disk.world().space = 0;
    let (job, running) = start_unseen(&disk);
    assert_eq!(running.as_ref(), Some(&bad));
    assert!(job.trouble().is_some());
    disk.world().restart();
    // Next unseen job saves crash 2 (`early_crashes == 2`), still keeps `bad`.
    assert_eq!(start_unseen(&disk).1.as_ref(), Some(&bad));

    // Crash 3 in `Early` -> next start rolls `bad` back to `older`.
    start_with(&disk, sample(), info(12, LastExit::Clean));
    assert_eq!(start_unseen(&disk).1.as_ref(), Some(&older));
}

#[test]
fn in_process_clean_restart_never_counts_as_failure() {
    let disk = Pretend::new(1);
    let older = release(4, &["older"]);
    let good = release(5, &["good"]);
    download(&mut start(&disk, sample()).0, &older).unwrap();
    download(&mut run(&disk).0, &good).unwrap();
    run(&disk);

    // Repeated same-process restarts (such as language change or applying an update) pass
    // `LastExit::Unknown` because the process never exited; `ended_cleanly()` must prevent failures.
    for _ in 0..10 {
        let (mut releases, running) = start_with(&disk, sample(), info(77, LastExit::Unknown));
        assert_eq!(running.as_ref(), Some(&good));
        releases.ended_cleanly();
    }
    // Settle `good`, then take 4 real late crashes (`late_crashes = 4`).
    let (mut releases, running) = start_with(&disk, sample(), info(77, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    for pid in 20..24 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running.as_ref(), Some(&good));
        releases.went_well().unwrap();
    }
    // Clean in-process shutdown + same-process restart (`Unknown`, `clean_end = true`) resets `late_crashes = 0`.
    let (mut releases, running) = start_with(&disk, sample(), info(77, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    releases.ended_cleanly();
    let (mut releases, running) = start_with(&disk, sample(), info(77, LastExit::Unknown));
    assert_eq!(running.as_ref(), Some(&good));
    releases.went_well().unwrap();
    // Four more crashes after the reset still keep `good` running.
    for pid in 30..34 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running.as_ref(), Some(&good));
        releases.went_well().unwrap();
    }
    assert_eq!(
        start_with(&disk, sample(), info(77, LastExit::Unknown)).1,
        Some(good)
    );
}

#[test]
fn power_loss_around_run_marker_never_loops() {
    let good = release(4, &["good"]);
    let bad = release(5, &["bad"]);
    let run_story = |disk: &Pretend| {
        download(&mut start(disk, sample()).0, &good).unwrap();
        download(&mut run(disk).0, &bad).unwrap();
        // Start `bad` once, cut off at every disk step around `state` and `run`.
        let _ = start_with(disk, sample(), info(1, LastExit::Unknown));
    };
    let probe = Pretend::new(0);
    run_story(&probe);
    let steps = probe.world().steps;
    for left in 0..steps {
        for seed in 0..6 {
            let disk = Pretend::new(seed);
            disk.world().left = left;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_story(&disk)));
            disk.world().lose_power();
            disk.world().restart();
            // After power loss at any step, repeated clean exits always terminate within
            // MAX_UNCONFIRMED starts (never boot-loop).
            let mut bad_runs = 0;
            for pid in 10..25 {
                let (_, running) = start_with(&disk, sample(), info(pid, LastExit::Clean));
                if running.as_ref().map(|it| it.list.number) == Some(5) {
                    bad_runs += 1;
                } else {
                    break;
                }
            }
            assert!(bad_runs <= 8, "left={left} seed={seed} bad_runs={bad_runs}");
        }
    }
}

/// A `to_app` release for the sample build (runs the module inside the app, zero files).
fn to_app_release(number: u64) -> Release {
    let mut list = sample();
    list.number = number;
    list.to_app = true;
    list.files.clear();
    list.gone.clear();
    Release {
        list,
        files: vec![],
    }
}

#[test]
fn to_app_list_runs_inside_module_with_zero_downloads_and_advances_least() {
    let disk = Pretend::new(1);
    let four = release(4, &["four"]);
    download(&mut start(&disk, sample()).0, &four).unwrap();
    let (mut releases, running) = run(&disk);
    assert_eq!(running, Some(four.clone()));

    let five = to_app_release(5);
    assert_eq!(download(&mut releases, &five), Ok(0));
    assert_eq!(releases.ready().map(|it| it.number), Some(5));

    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, Some(five.clone()));
    assert!(releases.is_new());
    releases.shown().unwrap();
    assert!(!releases.is_new());
    releases.went_well().unwrap();
    assert_eq!(releases.gone(), BTreeSet::new());

    // `least` is now 5: `four` is still `before` (`Here`), any other release 4 is `Older`,
    // replayed 5 is `Here`, and release 6 goes forward.
    assert_eq!(releases.offer(&signed(&four.list)), Err(Error::Here));
    assert_eq!(
        releases.offer(&signed(&release(4, &["other"]).list)),
        Err(Error::Older { offered: 4, has: 5 })
    );
    assert_eq!(releases.offer(&signed(&five.list)), Err(Error::Here));

    let six = release(6, &["six"]);
    assert_eq!(download(&mut releases, &six), Ok(1));
    let (_, running) = run(&disk);
    assert_eq!(running, Some(six));
}

#[test]
fn to_app_list_still_checks_saved_types() {
    let disk = Pretend::new(1);
    let mut four = release(4, &["four"]);
    // Drop a field without a default on `Course`, which is allowed going forward.
    if let Some(Shape::Record(fields)) = four.list.types.get_mut("Course") {
        fields.remove(0);
    }
    download(&mut start(&disk, sample()).0, &four).unwrap();
    let (mut releases, _) = run(&disk);

    // A `to_app` list that still claims `app.courses` with the missing field is refused on the phone.
    let five = to_app_release(5);
    assert!(matches!(
        releases.offer(&signed(&five.list)),
        Err(Error::Saved(_))
    ));
}

#[test]
fn to_app_list_with_files_is_refused() {
    let disk = Pretend::new(1);
    let (mut releases, _) = start(&disk, sample());

    // Hostile: raw `DREL` list with `to_app = 1` and a file, validly signed.
    let mut with_files = sample();
    with_files.number = 4;
    with_files.gone.clear();
    let mut raw_files = with_files.encode().unwrap();
    *raw_files.last_mut().unwrap() = 1;
    let signed_files = join(&sign(&with_files.key.public, &raw_files), &raw_files);
    assert!(matches!(releases.offer(&signed_files), Err(Error::List(_))));

    // Hostile: raw `DREL` list with `to_app = 1` and `gone`, validly signed.
    let mut with_gone = sample();
    with_gone.number = 4;
    with_gone.files.clear();
    let mut raw_gone = with_gone.encode().unwrap();
    *raw_gone.last_mut().unwrap() = 1;
    let signed_gone = join(&sign(&with_gone.key.public, &raw_gone), &raw_gone);
    assert!(matches!(releases.offer(&signed_gone), Err(Error::List(_))));

    // Hostile: tampered byte, wrong app, wrong build, and old replay.
    let five = to_app_release(5);
    let mut tampered = signed(&five.list);
    *tampered.last_mut().unwrap() ^= 1;
    assert_eq!(releases.offer(&tampered), Err(Error::Signature));

    let mut other_app = to_app_release(5);
    other_app.list.app = "in.other".into();
    assert_eq!(
        releases.offer(&signed(&other_app.list)),
        Err(Error::OtherApp("in.other".into()))
    );

    let mut other_build = to_app_release(5);
    other_build.list.made_for = "0000000000000000".into();
    assert_eq!(
        releases.offer(&signed(&other_build.list)),
        Err(Error::OtherBuild("0000000000000000".into()))
    );

    let old = to_app_release(3);
    assert_eq!(
        releases.offer(&signed(&old.list)),
        Err(Error::Older { offered: 3, has: 3 })
    );
}

#[test]
fn to_app_new_store_build_wins_or_loses_like_any_release() {
    let disk = Pretend::new(1);
    let four = release(4, &["four"]);
    let five = to_app_release(5);
    download(&mut start(&disk, sample()).0, &four).unwrap();
    download(&mut run(&disk).0, &five).unwrap();
    assert_eq!(run(&disk).1, Some(five.clone()));

    // A newer store build whose inside release is 5 or 6 wins over release 5.
    for newer_number in [5, 6] {
        let mut newer = sample();
        newer.number = newer_number;
        assert_eq!(start(&disk, newer).1, None);
    }

    // Re-install 5 on a fresh disk to test the remaining store build cases.
    let disk = Pretend::new(2);
    download(&mut start(&disk, sample()).0, &five).unwrap();
    assert_eq!(run(&disk).1, Some(five.clone()));

    // A store build that lacks a permission/feature of release 5 wins too.
    let mut weaker = sample();
    weaker.number = 4;
    weaker.permissions.clear();
    assert_eq!(start(&disk, weaker).1, None);

    // A store build with an older inside release (4 < 5) that can still run release 5 loses:
    // release 5 keeps running (with `running.number == 5`), and a release 5 for the new build's
    // short name is accepted because `id.number == has`.
    let disk = Pretend::new(3);
    download(&mut start(&disk, sample()).0, &five).unwrap();
    assert_eq!(run(&disk).1, Some(five.clone()));
    let mut compatible = sample();
    compatible.number = 4;
    compatible
        .permissions
        .insert("android.permission.CAMERA".into());
    compatible.made_for = compatible.short_name();
    let (mut releases, running) = start(&disk, compatible.clone());
    assert_eq!(running, Some(five));
    releases.shown().unwrap();
    releases.went_well().unwrap();

    let mut five_for_new_build = to_app_release(5);
    five_for_new_build.list.made_for = compatible.short_name();
    assert_eq!(download(&mut releases, &five_for_new_build), Ok(0));
    assert_eq!(start(&disk, compatible).1, Some(five_for_new_build));
}

#[test]
fn to_app_crashes_follow_item_one_and_never_ping_pong_with_bad_before() {
    // Part 1: trying `to_app` follows item 1 (clean kills keep trying; 2 real crashes roll back
    // to `good`, and if `good` also crashes 3 early times it falls back to `before`).
    let disk = Pretend::new(1);
    let four = release(4, &["good-old"]);
    let five = release(5, &["bad"]);
    let six = to_app_release(6);
    download(&mut start(&disk, sample()).0, &four).unwrap();
    download(&mut run(&disk).0, &five).unwrap();
    download(&mut run(&disk).0, &six).unwrap();

    // 3 clean kills before paint do not throw away `to_app`.
    for pid in 1..=3 {
        let (releases, running) = start_with(&disk, sample(), info(pid, LastExit::Clean));
        assert_eq!(running, Some(six.clone()));
        assert!(releases.is_new());
    }
    // 2 real crashes before paint fail `six` and fall back to `five`.
    assert_eq!(
        start_with(&disk, sample(), info(4, LastExit::Clean)).1,
        Some(six.clone())
    );
    assert_eq!(
        start_with(&disk, sample(), info(5, LastExit::Crash)).1,
        Some(six.clone())
    );
    let (mut releases, running) = start_with(&disk, sample(), info(6, LastExit::Crash));
    assert_eq!(running, Some(five.clone()));
    assert!(!releases.is_new());
    assert_eq!(releases.offer(&signed(&six.list)), Err(Error::Failed));

    // If `five` (the bad release) also takes 3 early crashes, it fails to `four` (`before`).
    for pid in 7..=8 {
        assert_eq!(
            start_with(&disk, sample(), info(pid, LastExit::Crash)).1,
            Some(five.clone())
        );
    }
    let (mut releases, running) = start_with(&disk, sample(), info(9, LastExit::Crash));
    assert_eq!(running, Some(four));
    assert_eq!(releases.offer(&signed(&six.list)), Err(Error::Failed));
    assert_eq!(releases.offer(&signed(&five.list)), Err(Error::Failed));

    // Part 2: `to_app` becomes good (`good = 5, before = 4`, where 4 is the bad release),
    // then crashes 5 times after settling -> falls back to 4, never back to 5; if 4 also
    // crashes 3 early times -> falls back to `inside` (`None`), never ping-ponging between 4 and 5.
    let disk = Pretend::new(2);
    let bad = release(4, &["bad"]);
    let back = to_app_release(5);
    download(&mut start(&disk, sample()).0, &bad).unwrap();
    download(&mut run(&disk).0, &back).unwrap();
    let (mut releases, running) = start_with(&disk, sample(), info(10, LastExit::Unknown));
    assert_eq!(running, Some(back.clone()));
    releases.shown().unwrap();
    releases.went_well().unwrap();

    // 4 late crashes keep `back` running; 5th late crash rolls back to `before` (`bad`).
    for pid in 11..=14 {
        let (mut releases, running) = start_with(&disk, sample(), info(pid, LastExit::Crash));
        assert_eq!(running, Some(back.clone()));
        releases.went_well().unwrap();
    }
    let (mut releases, running) = start_with(&disk, sample(), info(15, LastExit::Crash));
    assert_eq!(running, Some(bad.clone()));
    assert_eq!(releases.undone(), vec![5]);
    // Server still offering `back` (5) is refused — never goes back and forth!
    assert_eq!(releases.offer(&signed(&back.list)), Err(Error::Failed));
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Here));

    // If `bad` also crashes 3 early times, it fails to `None` (`inside`), with both 4 and 5 undone.
    for pid in 16..=17 {
        assert_eq!(
            start_with(&disk, sample(), info(pid, LastExit::Crash)).1,
            Some(bad.clone())
        );
    }
    let (mut releases, running) = start_with(&disk, sample(), info(18, LastExit::Crash));
    assert_eq!(running, None);
    assert_eq!(releases.undone(), vec![4, 5]);
    assert_eq!(releases.offer(&signed(&back.list)), Err(Error::Failed));
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Failed));

    // A newer release 6 still moves forward cleanly.
    let fix = release(6, &["fix"]);
    assert_eq!(download(&mut releases, &fix), Ok(1));
    assert_eq!(run(&disk).1, Some(fix));
}

#[test]
fn to_app_power_loss_at_every_step() {
    let new = |seed| {
        let all = vec![
            release(4, &["a", "b"]),
            to_app_release(5),
            release(6, &["c"]),
        ];
        App::new(seed, all)
    };
    let story = |app: &mut App| -> Step {
        app.shown()?;
        app.went_well()?;
        app.download(4)?;
        app.start()?;
        app.shown()?;
        app.went_well()?;
        app.download(5)?;
        app.start()?;
        assert_eq!(app.running, 5);
        app.shown()?;
        app.went_well()?;
        Ok(())
    };
    let mut app = new(0);
    story(&mut app).unwrap();
    let steps = app.disk.world().steps;
    assert!(steps > 30);
    app.recover();
    thread::scope(|scope| {
        for part in [0, 50, 100] {
            scope.spawn(move || {
                for left in 0..steps {
                    for seed in 0..10 {
                        let mut app = new(seed);
                        app.disk.world().left = left;
                        app.disk.world().part = part;
                        let _ = story(&mut app);
                        assert!(app.disk.world().stopped);
                        app.crash(seed > 0);
                        app.recover();
                    }
                }
            });
        }
    });
}

#[test]
fn cold_start_never_reads_or_hashes_air_assets() {
    let disk = Pretend::new(1);
    let mut inside = sample();
    inside
        .features
        .insert(feature(Kind::Engine, "air_assets"), Look::empty());
    inside.air_assets.insert(
        "pictures/inside.webp".into(),
        AirAsset {
            name: sha256(b"inside-pic"),
            size: 10,
            width: 320,
            height: 240,
        },
    );
    inside.made_for = inside.short_name();

    let mut r4 = release(4, &["mod4"]);
    r4.list
        .features
        .insert(feature(Kind::Engine, "air_assets"), Look::empty());
    r4.list.made_for = inside.short_name();
    let hero4 = sha256(b"hero4-bytes");
    r4.list.air_assets.insert(
        "pictures/hero.webp".into(),
        AirAsset {
            name: hero4,
            size: 11,
            width: 800,
            height: 600,
        },
    );

    let (mut releases, running) = start(&disk, inside.clone());
    assert_eq!(running, None);
    // Offering r4 asks ONLY for its module, never for its air_assets.
    let missing = releases.offer(&signed(&r4.list)).unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].name, sha256(b"mod4"));
    releases.file(b"mod4").unwrap();
    releases.finish().unwrap();

    // Cold start succeeds even though `hero4` is NOT on disk in `releases/`.
    let (mut releases, running) = start(&disk, inside.clone());
    assert_eq!(running.as_ref(), Some(&r4));
    assert!(!on_disk(&disk).contains(&hero4.to_string()));
    releases.shown().unwrap();
    releases.went_well().unwrap();

    // Cold start does the exact same disk work with air_assets as without them.
    let steps_before = disk.world().steps;
    let (mut releases, running) = start(&disk, inside.clone());
    assert_eq!(running.as_ref(), Some(&r4));
    let steps_with_air = disk.world().steps - steps_before;
    assert_eq!(steps_with_air, 3, "only writes `run` on normal cold start");

    // `needed_air_assets` covers `inside`, `good`, `before`, `tried` and `next`.
    let mut r5 = release(5, &["mod5"]);
    r5.list
        .features
        .insert(feature(Kind::Engine, "air_assets"), Look::empty());
    r5.list.made_for = inside.short_name();
    let hero5 = sha256(b"hero5-bytes");
    r5.list.air_assets.insert(
        "pictures/hero.webp".into(),
        AirAsset {
            name: hero5,
            size: 11,
            width: 800,
            height: 600,
        },
    );
    download(&mut releases, &r5).unwrap();
    let needed = releases.needed_air_assets().unwrap();
    assert!(needed.contains(&sha256(b"inside-pic")));
    assert!(needed.contains(&hero4));
    assert!(needed.contains(&hero5));
    assert_eq!(needed.len(), 3);
}

fn refreshed(base: &Release, number: u64, made_at: u64) -> Release {
    let mut next = base.clone();
    next.list.number = number;
    next.list.made_at = made_at;
    next
}

#[test]
fn a_refresh_or_rollback_cannot_retry_a_failure_but_repairs_can() {
    for broken in [release(4, &["broken"]), to_app_release(4)] {
        let disk = Pretend::new(1);
        download(&mut run(&disk).0, &broken).unwrap();
        for _ in 0..2 {
            assert_eq!(start(&disk, sample()).1.as_ref(), Some(&broken));
        }
        let (mut phone, running) = start(&disk, sample());
        assert_eq!(running, None);
        assert_eq!(phone.undone(), vec![4]);
        let mut again = refreshed(&broken, 5, 2000);
        again.list.important_at = 5;
        again.list.data = "42".into();
        assert_eq!(phone.offer(&signed(&again.list)), Err(Error::Failed));
        for repair in ["hosts", "saved"] {
            let mut fixed = again.clone();
            if repair == "hosts" {
                fixed.list.hosts.insert("new.example".into());
            } else {
                fixed.list.saved.insert("app.fixed".into(), Type::Bool);
            }
            assert!(phone.offer(&signed(&fixed.list)).is_ok());
        }
        let good = release(6, &["works"]);
        download(&mut phone, &good).unwrap();
        let (mut phone, _) = run(&disk);
        assert_eq!(
            phone.offer(&signed(&refreshed(&broken, 7, 3000).list)),
            Err(Error::Failed)
        );
    }
}

#[test]
fn a_refresh_during_a_try_keeps_both_limits_and_the_previous_release() {
    for exit in [LastExit::Clean, LastExit::Crash] {
        let disk = Pretend::new(1);
        let good = release(4, &["good"]);
        let broken = release(5, &["broken"]);
        download(&mut run(&disk).0, &good).unwrap();
        download(&mut run(&disk).0, &broken).unwrap();
        let limit = if exit == LastExit::Clean { 8 } else { 2 };
        for attempt in 0..limit {
            let (mut phone, running) = start_with(&disk, sample(), info(attempt, exit));
            assert_eq!(running.unwrap().list.number, 5 + u64::from(attempt));
            let next = refreshed(&broken, 6 + u64::from(attempt), 2000 + u64::from(attempt));
            assert_eq!(download(&mut phone, &next), Ok(0));
            assert!(phone.is_new());
            assert_eq!(phone.ready(), None);
        }
        let (mut phone, running) = start_with(&disk, sample(), info(10, exit));
        assert_eq!(running, Some(good));
        assert_eq!(
            phone.offer(&signed(&refreshed(&broken, 20, 5000).list)),
            Err(Error::Failed)
        );
    }
}

#[test]
fn in_place_refresh_updates_date_and_number_without_restart_or_clearing_crashes_or_before() {
    let disk = Pretend::new(1);
    let r4 = release(4, &["v4-fallback"]);
    let r5 = release(5, &["v5-current"]);
    let r6_refresh = refreshed(&r5, 6, 9_999);

    // Install r4 (good), then r5 (good) so `before = r4` and `good = r5`.
    let (mut rel, _) = run(&disk);
    assert_eq!(download(&mut rel, &r4), Ok(1));
    let (mut rel, _) = run(&disk);
    rel.shown().unwrap();
    rel.went_well().unwrap();
    assert_eq!(download(&mut rel, &r5), Ok(1));
    let (mut rel, _) = run(&disk);
    rel.shown().unwrap();
    rel.went_well().unwrap();

    // Crash r5 TWICE early (BAD_STARTS is 3, so one more early crash must roll back to r4!).
    let (rel, running) = start(&disk, sample());
    assert_eq!(running, Some(r5.clone()));
    drop(rel);
    let (rel, running) = start(&disk, sample());
    assert_eq!(running, Some(r5.clone()));
    drop(rel);

    // Third start of r5 (early_crashes is now 2): receive refresh r6 via `Download`!
    let (mut rel, running) = start(&disk, sample());
    assert_eq!(running, Some(r5.clone()));
    let signed_r6 = signed(&r6_refresh.list);
    let etag_r6 = sha256(&signed_r6).to_string();
    let (mut dl, want) = Download::new(&rel, None);
    assert_eq!(want.path, list_path(&r5.list.made_for, 0));
    dl.piece(&mut rel, 0, &signed_r6).unwrap();
    // In-place refresh: 0 files downloaded, returns `Next::Nothing`, no ready update, no Trying!
    assert_eq!(dl.ended(&mut rel, Some(&etag_r6)), Ok(Next::Nothing));
    assert_eq!(rel.ready(), None);
    assert!(!rel.is_new());
    // Date updated to 9_999!
    assert_eq!(rel.age(10_000), 1);

    // Next look sends `If-None-Match` and gets `304 Not Modified` cleanly.
    let (mut dl2, want2) = Download::new(&rel, None);
    assert_eq!(want2.etag.as_deref(), Some(etag_r6.as_str()));
    assert_eq!(dl2.unchanged(&mut rel), Ok(Next::Nothing));

    // Now this third early start crashes WITHOUT calling `went_well()`:
    // Because refresh did NOT clear `early_crashes` (was 2 -> now 3) and updated `run.release_name`
    // and kept `before = r4`, the next start MUST roll back to `r4` and mark r5/r6's code failed!
    drop(rel);
    let (mut rel, running) = start(&disk, sample());
    assert_eq!(running, Some(r4));
    // Neither r6 nor a further refresh r7 of the same crashed code may be tried again.
    assert_eq!(rel.offer(&signed(&r6_refresh.list)), Err(Error::Failed));
    let r7_refresh = refreshed(&r5, 7, 12_000);
    assert_eq!(rel.offer(&signed(&r7_refresh.list)), Err(Error::Failed));

    // Behind phone (running only inside) takes r6_refresh as an ordinary release.
    let behind_disk = Pretend::new(9);
    let (mut behind, _) = run(&behind_disk);
    let (mut dl, _) = Download::new(&behind, None);
    dl.piece(&mut behind, 0, &signed_r6).unwrap();
    let want_file = match dl.ended(&mut behind, None).unwrap() {
        Next::Get(w) => w,
        other => panic!("expected file download, got {other:?}"),
    };
    assert!(want_file.path.starts_with("files/"));
    let want_plain = match dl.missing(&mut behind).unwrap() {
        Next::Get(w) => w,
        other => panic!("expected plain fallback, got {other:?}"),
    };
    assert_eq!(want_plain.path, file_path(r6_refresh.list.files[0].name));
    dl.piece(&mut behind, 0, &r6_refresh.files[0]).unwrap();
    assert_eq!(dl.ended(&mut behind, None), Ok(Next::Ready));
    assert_eq!(behind.ready().map(|r| r.number), Some(6));
}

#[test]
fn losing_power_at_any_step_of_a_refresh_keeps_the_try_or_crash_and_fallback() {
    let good = release(4, &["fallback"]);
    let bad = release(5, &["broken"]);
    let newer = refreshed(&bad, 6, 5000);
    for trying in [false, true] {
        let prepare = |seed| {
            let disk = Pretend::new(seed);
            download(&mut run(&disk).0, &good).unwrap();
            download(&mut run(&disk).0, &bad).unwrap();
            if !trying {
                run(&disk);
                // Two early crashes. This start and its crash must still be counted.
                start(&disk, sample());
                start(&disk, sample());
            } else {
                // The refresh happens during the last allowed try.
                start(&disk, sample());
            }
            let (mut phone, running) = start(&disk, sample());
            assert_eq!(running.as_ref(), Some(&bad));
            phone.failed();
            (disk, phone)
        };
        let (probe, mut phone) = prepare(0);
        let before = probe.world().steps;
        assert_eq!(download(&mut phone, &newer), Ok(0));
        let steps = probe.world().steps - before;
        assert!(steps > 5);
        for left in 0..=steps {
            for seed in 0..5 {
                let (disk, mut phone) = prepare(seed);
                disk.world().left = left;
                let _ = download(&mut phone, &newer);
                disk.world().lose_power();
                disk.world().restart();
                let (mut phone, running) = start(&disk, sample());
                assert_eq!(running.as_ref(), Some(&good), "step {left}, seed {seed}");
                assert!(!phone.is_new());
                assert_eq!(phone.ready(), None);
                assert_eq!(
                    phone.offer(&signed(&refreshed(&bad, 7, 6000).list)),
                    Err(Error::Failed)
                );
            }
        }
    }
}

#[test]
fn a_refresh_of_the_bundled_module_survives_a_restart_without_a_download() {
    let disk = Pretend::new(1);
    let mut next = release(4, &["inside"]);
    next.list.features.clear();
    next.list.permissions.clear();
    next.list.data = "42".into();
    let (mut phone, _) = run(&disk);
    assert_eq!(download(&mut phone, &next), Ok(0));
    assert_eq!(phone.ready(), None);
    let (phone, running) = start(&disk, sample());
    assert!(!phone.is_new());
    let running = running.unwrap();
    assert!(running.files.is_empty());
    assert_eq!(running.list, next.list);
}

#[test]
fn a_refresh_during_a_try_can_still_be_shown() {
    let disk = Pretend::new(1);
    let first = release(4, &["one"]);
    let next = refreshed(&first, 5, 7000);
    download(&mut run(&disk).0, &first).unwrap();
    let (mut phone, _) = start(&disk, sample());
    assert_eq!(download(&mut phone, &next), Ok(0));
    phone.shown().unwrap();
    let (phone, running) = start(&disk, sample());
    assert!(!phone.is_new());
    assert_eq!(running, Some(next));
    assert_eq!(phone.age(7001), 1);
}
