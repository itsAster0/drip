use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;
use std::{env, fs, process, thread};

use super::store::Releases;
use super::*;
use crate::saved::tests::many;
use crate::saved::tests::pretend::{Pretend, Rng};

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
    List {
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
        hosts: BTreeSet::from(["vtop.vitap.ac.in".into()]),
        permissions: BTreeSet::from(["android.permission.INTERNET".into()]),
        files: vec![File {
            name: sha256(b"inside"),
            size: 6,
        }],
    }
}

/// Stands for ECDSA: only this file knows the key.
fn sign(list: &[u8]) -> Vec<u8> {
    sha256(&[b"the key", list].concat()).0.into()
}

fn verify() -> Box<Verify> {
    Box::new(|list, signature| sign(list) == signature)
}

fn signed(list: &List) -> Vec<u8> {
    let bytes = list.encode().unwrap();
    join(&sign(&bytes), &bytes)
}

/// A release for the sample build with these files.
fn release(number: u64, files: &[&str]) -> Release {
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

type Start = (Releases, Option<Release>);

fn start(disk: &Pretend, inside: List) -> Start {
    try_start(disk, inside).unwrap()
}

fn try_start(disk: &Pretend, inside: List) -> Result<Start, Error> {
    Releases::start_on(Box::new(disk.clone()), inside, verify())
}

/// Offers it, gives every file that is missing and finishes. Says how many files were missing.
fn download(releases: &mut Releases, release: &Release) -> Result<usize, Error> {
    let missing = releases.offer(&signed(&release.list))?;
    for file in &missing {
        let at = release.list.files.iter().position(|f| f == file).unwrap();
        releases.file(&release.files[at])?;
    }
    releases.finish()?;
    Ok(missing.len())
}

/// The names of everything on the disk that this release needs, and `state`.
fn files_of(release: &Release) -> BTreeSet<String> {
    let list = sha256(&release.list.encode().unwrap());
    let mut names = BTreeSet::from(["state".into(), format!("{list}.list")]);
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

    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&first));
    releases.shown().unwrap();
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
    assert_eq!(on_disk(&disk), files_of(&second));

    // A normal start writes nothing. It only makes sure that an earlier write is safe.
    let steps = disk.world().steps;
    let (mut releases, running) = start(&disk, sample());
    releases.shown().unwrap();
    assert_eq!(running, Some(second));
    assert_eq!(disk.world().steps, steps + 1);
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
fn a_release_without_a_first_screen_is_undone() {
    let disk = Pretend::new(1);
    let good = release(4, &["a", "b"]);
    let bad = release(5, &["a", "c"]);
    let (mut releases, _) = start(&disk, sample());
    download(&mut releases, &good).unwrap();
    let (mut releases, _) = start(&disk, sample());
    releases.shown().unwrap();
    download(&mut releases, &bad).unwrap();
    assert_eq!(start(&disk, sample()).1, Some(bad.clone()));

    // It never called `shown`.
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&good));
    assert_eq!(on_disk(&disk), files_of(&good));
    let list = bad.list.encode().unwrap();
    assert_eq!(releases.offer(&signed(&bad.list)), Err(Error::Failed));
    // Another valid signature doesn't make it another release.
    let any = open(&join(b"another", &list), &|_, _| true).unwrap();
    assert_eq!(any.0, sha256(&list));

    // The repaired one may come while a bad one runs, and even with the same number.
    let worse = release(6, &["a", "d"]);
    let repaired = release(6, &["a", "e"]);
    download(&mut releases, &worse).unwrap();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, Some(worse.clone()));
    download(&mut releases, &repaired).unwrap();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running.as_ref(), Some(&repaired));
    assert_eq!(releases.offer(&signed(&worse.list)), Err(Error::Failed));
    releases.shown().unwrap();
    assert_eq!(on_disk(&disk), files_of(&repaired));
}

#[test]
fn many_failed_releases_are_never_tried_again() {
    let disk = Pretend::new(1);
    let bad: Vec<Release> = (4..80).map(|number| release(number, &["bad"])).collect();
    let (mut releases, _) = start(&disk, sample());
    for one in &bad {
        download(&mut releases, one).unwrap();
        assert_eq!(start(&disk, sample()).1.as_ref(), Some(one));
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

    // Right by its signature, and still too large.
    let large = vec![0; MAX_LIST + 1];
    assert_eq!(
        releases.offer(&join(&sign(&large), &large)),
        Err(Error::List("it's too large"))
    );
    assert_eq!(
        releases.offer(&join(&sign(b"DREL"), b"DREL")),
        Err(Error::List("it ends too early"))
    );
    assert_eq!(on_disk(&disk), BTreeSet::new());
}

#[test]
fn an_old_release_can_not_come_back() {
    let disk = Pretend::new(1);
    let old = release(4, &["old"]);
    let new = release(7, &["new"]);
    let (mut releases, _) = start(&disk, sample());
    for one in [&old, &new] {
        download(&mut releases, one).unwrap();
        releases = start(&disk, sample()).0;
        releases.shown().unwrap();
    }
    let older = Err(Error::Older { offered: 4, has: 7 });
    assert_eq!(releases.offer(&signed(&old.list)), older);

    // Also not when the new one was lost, and the app is back at what is inside it.
    let name = sha256(b"new").to_string();
    disk.world().bytes(&name).clear();
    let (mut releases, running) = start(&disk, sample());
    assert_eq!(running, None);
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
    assert_eq!(start(&disk, build.clone()).1, Some(old.clone()));
    // The same release again, made for the new build.
    let fitting = release(5, &["a", "with the camera"]);
    let (mut releases, _) = start(&disk, build.clone());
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
    /// It said that it's good, and that was saved.
    good: u64,
    /// The same, but the saving went wrong, so nobody knows.
    maybe_good: BTreeSet<u64>,
    /// Started, and never good.
    burnt: BTreeSet<u64>,
    /// Finished, so the next start has to run it.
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
            maybe_good: BTreeSet::new(),
            burnt: BTreeSet::new(),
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
        assert!(!self.burnt.contains(&number), "{number} runs again");
        assert!(number >= self.good, "{number} is older than {}", self.good);
        let next = self.next.take();
        let world = self.disk.world();
        if world.stopped {
            return Err(Error::Disk(ErrorKind::Other));
        }
        if let Some(next) = next
            && number != next
        {
            // Without a note on the disk that it was started, it waits for another start.
            assert!(
                world.bad_sync > 0 || world.space < usize::MAX,
                "{next} didn't run"
            );
            // The note may be there all the same when only its last sync failed. Then the release counts as failed.
            self.next = self.releases.trouble().is_none().then_some(next);
        }
        drop(world);
        self.running = number;
        if number > self.good && !self.maybe_good.contains(&number) {
            self.burnt.insert(number);
        }
        Ok(())
    }

    fn shown(&mut self) -> Step {
        self.burnt.remove(&self.running);
        let result = self.releases.shown();
        if result.is_ok() {
            self.good = self.running;
        } else {
            self.maybe_good.insert(self.running);
        }
        result
    }

    fn release(&self, number: u64) -> Release {
        let mut all = self.all.iter();
        all.find(|one| one.list.number == number).unwrap().clone()
    }

    fn finish(&mut self, number: u64) -> Step {
        self.next = None;
        self.releases.finish()?;
        self.next = Some(number);
        Ok(())
    }

    fn download(&mut self, number: u64) -> Step {
        let release = self.release(number);
        for file in self.releases.offer(&signed(&release.list))? {
            let at = release.list.files.iter().position(|f| *f == file).unwrap();
            self.releases.file(&release.files[at])?;
        }
        self.finish(number)
    }

    fn crash(&mut self, power: bool) {
        let mut world = self.disk.world();
        if power {
            world.lose_power();
        }
        world.restart();
    }

    /// Whatever happened, the last release still gets there, and nothing else stays on the disk.
    fn recover(&mut self) {
        let last = self.all.last().unwrap().list.number;
        self.start().unwrap();
        self.shown().unwrap();
        self.download(last).unwrap();
        self.start().unwrap();
        assert_eq!(self.running, last);
        self.shown().unwrap();
        assert_eq!(on_disk(&self.disk), files_of(&self.release(last)));
    }
}

/// A good release, a bad one that is undone, and a good one again.
fn story(app: &mut App) -> Step {
    app.shown()?;
    app.download(4)?;
    app.start()?;
    app.shown()?;
    app.download(5)?;
    app.start()?;
    app.start()?;
    assert_eq!(app.running, 4);
    app.download(6)?;
    app.start()?;
    app.shown()
}

#[test]
fn stopping_at_every_step() {
    let new = |seed| {
        let files: [&[&str]; 4] = [&["a", "b", "c"], &["a", "b", "d"], &["a", "e"], &["a", "c"]];
        let all = (4..)
            .zip(files)
            .map(|(number, files)| release(number, files));
        App::new(seed, all.collect())
    };
    let mut app = new(0);
    story(&mut app).unwrap();
    let steps = app.disk.world().steps;
    assert!(steps > 50);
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

fn random_case(seed: u64) {
    let mut rng = Rng(seed);
    let contents = ["a", "bb", "ccc", "dddd", "eeeee", "ffffff"];
    let all = (4..16).map(|number| {
        let count = rng.below(5);
        let files: Vec<&str> = (0..count).map(|_| contents[rng.below(6)]).collect();
        release(number, &files)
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
        let _ = match rng.below(7) {
            0 | 1 => {
                offered = None;
                app.start()
            }
            2 => app.shown(),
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
        let expected = if name == "state" || files_of(&good).is_superset(&[name.clone()].into()) {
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
    let start = || Releases::start(&folder, sample(), verify()).unwrap();
    let (mut releases, _) = start();
    let begun = Instant::now();
    download(&mut releases, &big).unwrap();
    println!("taking 50 files of 20 KB: {:?}", begun.elapsed());
    let begun = Instant::now();
    let (mut releases, _) = start();
    println!("the first start with it: {:?}", begun.elapsed());
    releases.shown().unwrap();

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
