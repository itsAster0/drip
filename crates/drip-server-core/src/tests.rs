mod api;
mod network;
mod patches;
mod prune;
mod way_back;
use super::*;
use crate::keeper::{Done, Keeper};
use crate::state::{Book, Change, read_preview_ttl};
use crate::store::tests::Temp;
use drip_code::{Module, encode};
use drip_engine::release::{
    Feature, File, Key, Kind, List, Look, MAX_FILE, Name, Rule, Type, decode_next, sha256,
};
use drip_release::{BackTo, Keys, Listed, Slip, Went, unsigned};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
const APP: &str = "in.example";
const NOW: u64 = 1_800_000_000;
const PLAN: &str = "the plan";

// A fresh set of local signing keys per test. The second and replacement
// keys each have their own project so all three use the same signing path.
thread_local! {
    static PROJECTS: (Temp, Vec<Keys>) = {
        let folder=Temp::new(&format!("sign-{:?}",thread::current().id()));
        let keys=(0..4).map(|at|{
            let keys=Keys::new(&folder.0.join(at.to_string()));
            keys.make_unprotected().unwrap();
            keys
        }).collect();
        (folder,keys)
    };
}
fn signing_key(number: usize) -> Keys {
    PROJECTS.with(|(_, keys)| keys[number].clone())
}
fn sign(number: usize, bytes: &[u8]) -> Vec<u8> {
    signing_key(number).signed(None, bytes).unwrap()
}
fn public(number: usize) -> Vec<u8> {
    signing_key(number).first_public().unwrap()
}

impl Keeper {
    fn take(&self, app: &str, signed: &[u8]) -> Result<Done, Trouble> {
        self.take_with(app, signed, None)
    }
    fn take_with(
        &self,
        app: &str,
        signed: &[u8],
        rollout: Option<Rollout>,
    ) -> Result<Done, Trouble> {
        self.take_release(self.book(app)?, signed, rollout, None, "Ann")
    }
    fn take_preview(&self, app: &str, signed: &[u8], ttl: u64) -> Result<Done, Trouble> {
        self.take_release(self.book(app)?, signed, None, Some(ttl), "Ann")
    }
    fn ask(&self, app: &str, seen: u64, change: &Change, by: &str) -> Result<Done, Trouble> {
        if matches!(
            change,
            Change::App { .. }
                | Change::Release(_)
                | Change::Begin(_)
                | Change::Step(_)
                | Change::Forget(_)
        ) {
            return Err(Trouble::Refused("Nobody can ask for that".into()));
        }
        let book = self.book(app)?;
        if book.count() != seen {
            return Err(Trouble::Changed("Look again".into()));
        }
        self.commit(book, change.clone(), by, "", (self.now)())
            .map(|book| self.done(book))
    }
    fn tick(&self) -> Result<(), Trouble> {
        for app in self.apps()? {
            self.repair(&app)?;
            for name in self.book(&app)?.state.channels.keys() {
                let book = self.book(&app)?;
                let now = (self.now)();
                if let Some(change) = book.state.channels[name].advance(name, now) {
                    self.done(self.commit(book, change, PLAN, "", now)?);
                }
            }
        }
        Ok(())
    }
}
type Sign = Box<dyn Fn(&[u8]) -> Vec<u8> + Sync>;

/// A developer's computer, without a compiler.
struct Developer {
    sign: Sign,
    key: Key,
    second: Vec<u8>,
    name: &'static str,
}

/// All that is sent of one release.
#[derive(Clone)]
struct Parcel {
    parts: BTreeMap<Part, Vec<u8>>,
    signed: Vec<u8>,
    list: List,
}

fn developer(name: &'static str) -> Developer {
    Developer {
        sign: Box::new(|it| sign(1, it)),
        key: Key {
            turn: 0,
            public: public(1),
        },
        second: public(2),
        name,
    }
}

fn module(number: i64) -> Vec<u8> {
    encode(&Module {
        ints: vec![number],
        ..Module::default()
    })
}

/// What build 1 can do.
fn can(key: &Key) -> List {
    let feature = Feature {
        kind: Kind::Effect,
        name: "Http.get".into(),
    };
    let look = Look {
        inputs: vec![],
        result: Type::Text,
    };
    let mut list = List {
        app: APP.into(),
        number: 1,
        key: key.clone(),
        features: BTreeMap::from([(feature, look)]),
        ..List::default()
    };
    list.made_for = list.short_name();
    list
}

impl Developer {
    /// Release `number` after what the state says. The first one is build 1 for the store, and all others go to it over the air.
    fn release(&self, state: &State, number: u64, code: i64) -> Parcel {
        self.changed(state, number, code, |_| {}, |_| {})
    }

    fn changed(
        &self,
        state: &State,
        number: u64,
        code: i64,
        list_too: impl FnOnce(&mut List),
        slip_too: impl FnOnce(&mut Slip),
    ) -> Parcel {
        self.with_module(state, number, module(code), list_too, slip_too)
    }

    fn with_module(
        &self,
        state: &State,
        number: u64,
        module: Vec<u8>,
        list_too: impl FnOnce(&mut List),
        slip_too: impl FnOnce(&mut Slip),
    ) -> Parcel {
        let file = File {
            name: sha256(&module),
            size: module.len() as u32,
        };
        let mut list = List {
            number,
            made_at: NOW,
            files: vec![file],
            ..can(&self.key)
        };
        list_too(&mut list);
        let bytes = list.encode().unwrap();
        let name = sha256(&bytes);
        let mut parts = BTreeMap::from([(Part::File(file.name), module)]);
        let mut paper = |bytes: Vec<u8>| {
            let name = sha256(&bytes);
            parts.insert(Part::Paper(name), bytes);
            name
        };
        let mut slip = Slip {
            app: APP.into(),
            number,
            version: format!("1.{}", number - 1),
            at: NOW,
            by: self.name.into(),
            after: state.slips.last_key_value().map(|it| it.1.0),
            ..Slip::default()
        };
        if number == 1 {
            slip.build = Some((1, paper(bytes), paper(b"engine\n".to_vec())));
            slip.lists.push(Listed {
                list: name,
                went: Went::Inside,
            });
        } else {
            let signed = paper((self.sign)(&bytes));
            slip.lists.push(Listed {
                list: name,
                went: Went::Air(signed),
            });
        }
        slip_too(&mut slip);
        Parcel {
            parts,
            signed: (self.sign)(slip.encode().as_bytes()),
            list,
        }
    }

    fn send(&self, keeper: &Keeper, parcel: &Parcel) -> Result<Done, Trouble> {
        for (part, bytes) in &parcel.parts {
            keeper.put(APP, *part, bytes)?;
        }
        keeper.take(APP, &parcel.signed)
    }
}

fn keeper(folder: &Path) -> Keeper {
    Keeper {
        store: Box::new(Folder::new(folder).unwrap()),
        now: Box::new(|| NOW),
        seen: Mutex::default(),
    }
}

fn state(keeper: &Keeper) -> State {
    keeper.book(APP).unwrap().state
}

/// An app with releases 1 to `last`, each with another module.
fn with_releases(folder: &Path, last: u64) -> Keeper {
    let keeper = keeper(folder);
    let dev = developer("Ann");
    let made = keeper.add_app(APP, dev.key.clone(), dev.second.clone(), "owner");
    made.unwrap();
    for number in 1..=last {
        let parcel = dev.release(&state(&keeper), number, number as i64);
        let done = dev.send(&keeper, &parcel).unwrap();
        assert_eq!(done.late, None);
    }
    keeper
}

fn ask(keeper: &Keeper, change: &str) -> Result<Done, Trouble> {
    let change = Change::decode(&format!("{change}\n")).unwrap();
    keeper.ask(APP, keeper.book(APP).unwrap().count(), &change, "owner")
}

/// The number of the release that a file for phones has, and its share.
fn shown(keeper: &Keeper, channel: &str, ending: &str) -> Option<(u64, Option<u8>)> {
    let short = can(&developer("").key).short_name();
    let path = format!("{APP}/{channel}/{short}/0.{ending}");
    let bytes = keeper.store.read(&path, MAX_FILE as usize).unwrap()?;
    let (share, signed) = match ending {
        "next" => {
            let (share, _, signed) = decode_next(&bytes)?;
            (Some(share), signed)
        }
        _ => (None, &bytes[..]),
    };
    let list = List::decode(unsigned(signed).unwrap()).unwrap();
    Some((list.number, share))
}

fn main_has(keeper: &Keeper) -> Option<u64> {
    shown(keeper, "main", "list").map(|it| it.0)
}

/// Copies all of a store, so that each try begins with the same.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// Every file with what is in it, without halves and what was put aside.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn add(folder: &Path, name: &str, all: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{name}/{}", entry.file_name().to_str().unwrap());
            if name == "/tmp" || name == "/damaged" {
                continue;
            }
            if entry.path().is_dir() {
                add(&entry.path(), &name, all);
            } else {
                all.insert(name, std::fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut all = BTreeMap::new();
    add(folder, "", &mut all);
    all
}

/// Names only the files that differ, because their bytes would fill the screen.
#[track_caller]
fn same(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>, when: &str) {
    let names = a.keys().chain(b.keys());
    let other: BTreeSet<&String> = names.filter(|it| a.get(*it) != b.get(*it)).collect();
    assert!(other.is_empty(), "{when}: {other:?}");
}

/// The heart of it: a stop at each step of each kind of change, before it and right after it. The next start has either all of the change or
/// nothing, never says that something else happened, and doing it again leads to the very same files.
#[test]
fn a_stop_at_any_step_loses_nothing() {
    let temp = Temp::new("every-step");
    let begin = temp.0.join("begin");
    let dev = developer("Ann");
    let two = with_releases(&begin, 2);
    let three = dev.release(&state(&two), 3, 3);
    dev.send(&two, &dev.with_way(three, 2, 2)).unwrap();
    drop(two);
    let parcel = dev.release(&state(&keeper(&begin)), 4, 4);
    type Do<'a> = &'a dyn Fn(&Keeper) -> Result<Done, Trouble>;
    let give = |keeper: &Keeper| {
        let all = keeper.book(APP)?;
        let change = Change::decode("channel beta\n").unwrap();
        // Who didn't hear the answer asks with the same number again.
        if all.count() == 4 {
            keeper.ask(APP, 4, &change, "owner")
        } else {
            Ok(Done {
                book: all,
                late: None,
            })
        }
    };
    let stop = |keeper: &Keeper| {
        let all = keeper.book(APP)?;
        if all.count() == 4 {
            keeper.ask(APP, 4, &Change::Stop("main".into()), "owner")
        } else {
            Ok(Done {
                book: all,
                late: None,
            })
        }
    };
    let revert = |keeper: &Keeper| {
        let all = keeper.book(APP)?;
        let change = Change::decode("revert main 3\n").unwrap();
        if all.count() == 4 {
            keeper.ask(APP, 4, &change, "owner")
        } else {
            Ok(Done {
                book: all,
                late: None,
            })
        }
    };
    let all: [(&str, Do); 4] = [
        ("send", &|keeper| dev.send(keeper, &parcel)),
        ("channel", &give),
        ("stop", &stop),
        ("revert", &revert),
    ];
    let mut steps = 0;
    for (name, act) in all {
        let good = temp.0.join(format!("{name}-good"));
        copy(&begin, &good);
        act(&keeper(&good)).unwrap();
        let (before, after) = (files(&begin), files(&good));
        assert_ne!(before, after);
        for stop_after in [false, true] {
            for step in 0.. {
                let path = temp.0.join(format!("{name}-{stop_after}-{step}"));
                copy(&begin, &path);
                let folder = Arc::new(Folder::new(&path).unwrap());
                let broken = Keeper {
                    store: Box::new(Shared(folder.clone())),
                    ..keeper(&path)
                };
                folder.stops.at(step, stop_after);
                let heard = act(&broken);
                let (stopped, _) = folder.stops.end();
                steps += 1;

                // It starts again, on what is there.
                let again = keeper(&path);
                again.tick().unwrap();
                let book = again.book(APP).unwrap();
                assert!([4, 5].contains(&book.count()), "{name} {step}");
                if let Ok(done) = &heard {
                    // Whoever heard yes can rely on it.
                    assert_eq!(done.book.count(), book.count(), "{name} {step}");
                    assert!(done.late.is_some() || !stopped);
                }
                // Phones have what fits the state, whichever it is.
                let expected = if book.count() == 4 { &before } else { &after };
                let phones = |all: &BTreeMap<String, Vec<u8>>| {
                    let mut all = all.clone();
                    all.retain(|it, _| it.starts_with("/in.example/"));
                    all
                };
                let when = format!("{name}, step {step}");
                same(&phones(&files(&path)), &phones(expected), &when);
                act(&again).unwrap();
                same(&files(&path), &after, &when);
                std::fs::remove_dir_all(&path).unwrap();
                if !stopped {
                    break;
                }
            }
        }
    }
    assert!(steps > 100, "{steps}");
}

struct Shared(Arc<Folder>);

impl Store for Shared {
    fn read(&self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        self.0.read(path, limit)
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
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.0.touch(path, bytes)
    }
}

#[test]
fn only_one_of_two_with_the_same_number_wins() {
    let temp = Temp::new("two");
    let first = with_releases(&temp.0, 2);
    let (ann, ben) = (developer("Ann"), developer("Ben"));
    let both = [
        ann.release(&state(&first), 3, 30),
        ben.release(&state(&first), 3, 31),
    ];
    // Two programs, each with one of them, many times at once.
    for round in 0..20 {
        let path = temp.0.join(format!("round-{round}"));
        copy(&temp.0.join("apps"), &path.join("apps"));
        let heard = thread::scope(|scope| {
            let all = [(&ann, &both[0]), (&ben, &both[1])].map(|(dev, parcel)| {
                let keeper = keeper(&path);
                // `Sign` can't go to another thread, and sending signs nothing.
                let _ = dev;
                scope.spawn(move || {
                    for (part, bytes) in &parcel.parts {
                        keeper.put(APP, *part, bytes).unwrap();
                    }
                    // What the releases before brought isn't in this copy.
                    for number in 1..=2 {
                        let bytes = module(number);
                        keeper.put(APP, Part::File(sha256(&bytes)), &bytes).unwrap();
                    }
                    keeper.take(APP, &parcel.signed).map(|it| it.book)
                })
            });
            all.map(|it| it.join().unwrap())
        });
        let good = heard.iter().position(Result::is_ok).unwrap();
        let why = heard[1 - good].as_ref().unwrap_err();
        let name = ["Ann", "Ben"][good];
        assert!(matches!(why, Trouble::Changed(_)));
        let keeper = keeper(&path);
        assert_eq!(state(&keeper).slips[&3].1.by, name);
        assert_eq!(main_has(&keeper), Some(3));
        // Sending the one that was taken again says yes, and changes nothing.
        let count = keeper.book(APP).unwrap().count();
        assert_eq!(
            keeper.take(APP, &both[good].signed).unwrap().book.count(),
            count
        );
    }
}

#[test]
fn many_changes_at_once_all_count() {
    let temp = Temp::new("many-changes");
    drop(with_releases(&temp.0, 2));
    thread::scope(|scope| {
        for who in 0..6 {
            let keeper = keeper(&temp.0);
            scope.spawn(move || {
                for at in 0..8 {
                    let change = Change::Channel(format!("c-{who}-{at}"));
                    while let Err(why) =
                        keeper.ask(APP, keeper.book(APP).unwrap().count(), &change, "owner")
                    {
                        assert!(matches!(why, Trouble::Changed(_)), "{why}");
                    }
                }
            });
        }
    });
    let keeper = keeper(&temp.0);
    assert_eq!(state(&keeper).channels.len(), 1 + 48);
    // And phones of each of them have what they should.
    for who in 0..6 {
        assert_eq!(
            shown(&keeper, &format!("c-{who}-7"), "list"),
            Some((2, None))
        );
    }
}

/// What a person or a broken disk does to the files.
#[test]
fn damaged_and_missing_files_are_found_and_mended() {
    let temp = Temp::new("damaged");
    let begin = temp.0.join("begin");
    drop(with_releases(&begin, 3));
    let whole = files(&begin);
    let last = format!("apps/{APP}/log/4");
    let first = format!("apps/{APP}/log/2");
    let state_file = format!("apps/{APP}/state");
    let edit = |bytes: &[u8]| {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        text.replace("by Ann", "by Eve").into_bytes()
    };
    let cut = |bytes: &[u8]| bytes[..bytes.len() / 2].to_vec();
    let empty = |_: &[u8]| vec![];
    let zeros = |bytes: &[u8]| vec![0; bytes.len()];
    type Way<'a> = &'a dyn Fn(&[u8]) -> Vec<u8>;
    let ways: [Way; 4] = [&edit, &cut, &empty, &zeros];
    let path = temp.0.join("try");
    let begin_again = || {
        let _ = std::fs::remove_dir_all(&path);
        copy(&begin, &path);
    };
    // One of them, in each way, and gone. Everything comes back as it was, and what was found there is kept.
    for name in [&last, &first, &state_file] {
        for way in ways {
            begin_again();
            let was = way(&std::fs::read(path.join(name)).unwrap());
            std::fs::write(path.join(name), &was).unwrap();
            keeper(&path).begin().unwrap();
            same(&files(&path), &whole, name);
            let aside = std::fs::read_dir(path.join("damaged")).unwrap();
            let aside: Vec<Vec<u8>> = aside
                .map(|it| std::fs::read(it.unwrap().path()).unwrap())
                .collect();
            assert_eq!(aside, [was]);
        }
        begin_again();
        std::fs::remove_file(path.join(name)).unwrap();
        keeper(&path).begin().unwrap();
        same(&files(&path), &whole, name);
    }
    // An older change is damaged while the server runs. Nobody needs it, until `state` is gone too: then nothing is guessed either.
    begin_again();
    std::fs::write(path.join(&first), "x").unwrap();
    keeper(&path).tick().unwrap();
    std::fs::remove_file(path.join(&state_file)).unwrap();
    let why = keeper(&path).book(APP).unwrap_err().to_string();
    assert!(
        why.contains(&format!("{first} on the server is damaged")),
        "{why}"
    );
    assert_eq!(main_has(&keeper(&path)), Some(3));
    // Both at once. Nothing is guessed: no change goes through, phones keep what they have, and all of it stays as it is.
    begin_again();
    std::fs::write(path.join(&state_file), "x").unwrap();
    std::fs::write(path.join(&last), "x").unwrap();
    let before = files(&path);
    let broken = keeper(&path);
    let dev = developer("Ann");
    let parcel = dev.release(&state(&keeper(&begin)), 4, 4);
    let why = broken.take(APP, &parcel.signed).unwrap_err();
    assert!(matches!(why, Trouble::Damaged(_)), "{why}");
    assert!(broken.tick().is_err());
    same(&files(&path), &before, "both damaged");
    assert_eq!(main_has(&broken), Some(3));

    // A `state` that somebody wrote with all its sums right, and another last change than the log has. The log decides.
    begin_again();
    let texts = keeper(&path).book(APP).unwrap().texts().to_vec();
    let mut forged = Book::new(&texts[0]).unwrap();
    for text in &texts[1..3] {
        forged.add(text).unwrap();
    }
    let text = forged.next(Change::Stop("main".into()), "Eve", "", NOW);
    forged.add(&text).unwrap();
    assert_eq!(forged.count(), texts.len() as u64);
    assert_eq!(Book::read(&forged.bytes()).as_ref(), Some(&forged));
    std::fs::write(path.join(&state_file), forged.bytes()).unwrap();
    keeper(&path).tick().unwrap();
    same(&files(&path), &whole, "forged");

    // Files for phones, and one that nothing here wrote.
    begin_again();
    let short = can(&dev.key).short_name();
    let list = path.join(format!("{APP}/main/{short}/0.list"));
    std::fs::write(&list, "x").unwrap();
    std::fs::write(list.with_file_name("9.list"), "x").unwrap();
    keeper(&path).tick().unwrap();
    same(&files(&path), &whole, "mended");
}

#[test]
fn a_damaged_part_is_never_given_out_and_can_be_sent_again() {
    let temp = Temp::new("part");
    let keeper = with_releases(&temp.0, 2);
    let name = sha256(&module(2));
    std::fs::write(temp.0.join(format!("files/{name}")), "x").unwrap();
    assert!(matches!(
        keeper.part(APP, Part::File(name)),
        Err(Trouble::Damaged(_))
    ));
    let asked = BTreeSet::from([Part::File(name), Part::File(sha256(&module(1)))]);
    assert_eq!(keeper.lacks(APP, &asked).unwrap(), [Part::File(name)]);
    assert!(keeper.put(APP, Part::File(name), b"other").is_err());
    keeper.put(APP, Part::File(name), &module(2)).unwrap();
    assert_eq!(keeper.part(APP, Part::File(name)).unwrap(), module(2));
}

#[test]
fn only_what_a_phone_would_take_is_taken() {
    let temp = Temp::new("refused");
    let keeper = with_releases(&temp.0, 2);
    let dev = developer("Ann");
    let now = state(&keeper);
    let before = files(&temp.0);
    let refused = |parcel: &Parcel| {
        for (part, bytes) in &parcel.parts {
            keeper.put(APP, *part, bytes).unwrap();
        }
        let why = keeper.take(APP, &parcel.signed).unwrap_err();
        assert_eq!(keeper.book(APP).unwrap().count(), 3);
        why
    };
    // Another key signed it, or nobody.
    let mut thief = developer("Eve");
    thief.sign = Box::new(|it| sign(0, it));
    let why = refused(&thief.release(&now, 3, 3));
    assert!(matches!(why, Trouble::Signature), "{why}");
    for bytes in [
        &b""[..],
        b"\0\0\0\0",
        b"\xff\xff\xff\xffx",
        &[1, 0, 0, 0, 1],
    ] {
        let why = keeper.take(APP, bytes).unwrap_err();
        assert!(!matches!(why, Trouble::Disk(_)), "{why}");
    }
    // The slip is good, and the list in it is from the thief.
    let mut parcel = dev.release(&now, 3, 3);
    let (part, signed) = parcel.parts.iter().next_back().unwrap();
    let forged = sign(0, unsigned(signed).unwrap());
    assert!(matches!(part, Part::Paper(_)));
    let name = sha256(&forged);
    parcel.parts.insert(Part::Paper(name), forged);
    let text = Slip::decode(unsigned(&parcel.signed).unwrap()).unwrap();
    let text = Slip {
        lists: vec![Listed {
            went: Went::Air(name),
            ..text.lists[0]
        }],
        ..text
    };
    parcel.signed = sign(1, text.encode().as_bytes());
    assert_eq!(refused(&parcel).to_string(), "the signature is wrong");

    let feature = |name: &str| Feature {
        kind: Kind::Effect,
        name: name.into(),
    };
    let look = Look {
        inputs: vec![],
        result: Type::Text,
    };
    let camera = |it: &mut List| {
        it.features.insert(feature("Camera.scan"), look.clone());
    };
    let nothing = |_: &mut Slip| {};
    for (parcel, why) in [
        (
            dev.changed(&now, 3, 3, camera, nothing),
            "Build 1 would refuse it: this app build can't run it: the effect Camera.scan is missing",
        ),
        (
            dev.changed(&now, 3, 3, |it| it.app = "in.other".into(), nothing),
            "is of another release",
        ),
        (
            dev.changed(&now, 3, 3, |it| it.number = 4, nothing),
            "is of another release",
        ),
        (
            dev.changed(&now, 3, 3, |it| it.made_for = "0".repeat(16), nothing),
            "No build has the short name 0000000000000000",
        ),
        (
            dev.changed(&now, 3, 3, |it| it.files[0].size += 1, nothing),
            "is damaged",
        ),
        (
            dev.changed(&now, 3, 3, |it| it.key.turn = 1, nothing),
            "A list names another first key than the one that counts",
        ),
        (
            dev.changed(&now, 3, 3, |_| {}, |it| it.lists.clear()),
            "Nothing is in this release",
        ),
        (
            dev.changed(&now, 3, 3, |_| {}, |it| it.app = "in.other".into()),
            "This is a release of in.other",
        ),
        (
            dev.changed(&now, 3, 3, |_| {}, |it| it.after = None),
            "Release 2 is there already. Ann made it on",
        ),
        (
            dev.release(&now, 2, 5),
            "Release 2 is there already. Ann made it on",
        ),
    ] {
        let said = refused(&parcel).to_string();
        assert!(said.contains(why), "{said}");
    }
    // A file that isn't a module, and one that never came.
    let mut parcel = dev.changed(
        &now,
        3,
        3,
        |it| {
            it.files[0] = File {
                name: sha256(b"no module"),
                size: 9,
            }
        },
        nothing,
    );
    assert!(refused(&parcel).to_string().contains("isn't here"));
    parcel
        .parts
        .insert(Part::File(sha256(b"no module")), b"no module".to_vec());
    assert!(refused(&parcel).to_string().contains("The file "));

    // Saved values: a release that would change a type.
    let saved = |ty: Type| {
        move |it: &mut List| {
            it.saved.insert("app.a".into(), ty);
        }
    };
    let good = dev.changed(&now, 3, 3, saved(Type::Int), nothing);
    dev.send(&keeper, &good).unwrap();
    let bad = dev.changed(&state(&keeper), 4, 4, saved(Type::Text), nothing);
    let why = dev.send(&keeper, &bad).unwrap_err().to_string();
    assert!(
        why.contains("saved app.a") && why.contains("unlike in release 3"),
        "{why}"
    );
    assert_ne!(files(&temp.0), before);
    assert_eq!(good.list.number, 3);
}

/// The second key puts a new first one in place. Phones with the old one find the release that brings it, and later ones are for the new key.
#[test]
fn a_new_first_key_comes_with_the_second_one_only() {
    let temp = Temp::new("new-key");
    let keeper = with_releases(&temp.0, 2);
    let short = can(&developer("").key).short_name();
    let mut dev = developer("Ann");
    dev.key = Key {
        turn: 1,
        public: public(3),
    };
    // The old first key can't name another one, and neither can the new one itself.
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Refused(_))));
    dev.sign = Box::new(|it| sign(3, it));
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Signature)));
    // No turn is left out.
    dev.sign = Box::new(|it| sign(2, it));
    dev.key.turn = 2;
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Refused(_))));
    dev.key.turn = 1;
    dev.send(&keeper, &dev.release(&state(&keeper), 3, 3))
        .unwrap();
    dev.sign = Box::new(|it| sign(3, it));
    dev.send(&keeper, &dev.release(&state(&keeper), 4, 4))
        .unwrap();
    let list = |turn: u32| {
        let path = format!("{APP}/main/{short}/{turn}.list");
        let bytes = keeper
            .store
            .read(&path, MAX_FILE as usize)
            .unwrap()
            .unwrap();
        List::decode(unsigned(&bytes).unwrap()).unwrap().number
    };
    assert_eq!((list(0), list(1)), (3, 4));
    // The old key is worth nothing any more.
    let old = developer("Eve");
    let why = old.send(&keeper, &old.release(&state(&keeper), 5, 5));
    assert!(matches!(why, Err(Trouble::Signature)));
}

#[test]
fn channels_shares_and_stops_do_what_they_say() {
    let temp = Temp::new("channels");
    let keeper = with_releases(&temp.0, 3);
    let dev = developer("Ann");
    assert_eq!(main_has(&keeper), Some(3));
    ask(&keeper, "channel beta").unwrap();
    assert_eq!(shown(&keeper, "beta", "list"), Some((3, None)));

    // New ones go to beta first, and main gets one later, to a tenth of the phones.
    ask(&keeper, "new beta 100").unwrap();
    dev.send(&keeper, &dev.release(&state(&keeper), 4, 4))
        .unwrap();
    assert_eq!(shown(&keeper, "beta", "list"), Some((4, None)));
    assert_eq!(main_has(&keeper), Some(3));
    ask(&keeper, "give main 4 10").unwrap();
    assert_eq!(main_has(&keeper), Some(3));
    assert_eq!(shown(&keeper, "main", "next"), Some((4, Some(10))));
    ask(&keeper, "share main 50").unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((4, Some(50))));
    // It's the same signed list everywhere.
    let short = can(&dev.key).short_name();
    let read = |path: &str| {
        let path = format!("{APP}/{path}");
        keeper
            .store
            .read(&path.replace('S', &short), MAX_FILE as usize)
            .unwrap()
    };
    assert_eq!(
        decode_next(&read("main/S/0.next").unwrap()).unwrap().2,
        read("beta/S/0.list").unwrap()
    );

    // Stopping it before all have it: nobody else gets it.
    ask(&keeper, "stop main").unwrap();
    assert_eq!((main_has(&keeper), read("main/S/0.next")), (Some(3), None));
    ask(&keeper, "give main 4 100").unwrap();
    assert_eq!(main_has(&keeper), Some(4));
    // And after that: the one before is back.
    ask(&keeper, "stop main").unwrap();
    assert_eq!(main_has(&keeper), Some(3));
    assert_eq!(shown(&keeper, "beta", "list"), Some((4, None)));

    for (change, why) in [
        (
            "give main 3 100",
            "has release 3 for all phones, and they take no older one",
        ),
        ("give main 9 100", "There is no release 9 here"),
        ("give gamma 4 100", "There is no channel `gamma`"),
        ("share main 50", "has release 3 for all phones already"),
        ("channel beta", "There is a channel `beta` already"),
        ("channel ../x", "can't be a channel"),
    ] {
        let count = keeper.book(APP).unwrap().count();
        let said = ask(&keeper, change).unwrap_err().to_string();
        assert!(said.contains(why), "{said}");
        assert_eq!(keeper.book(APP).unwrap().count(), count);
    }
    // Going back is for each channel where phones may have the bad one, also the stopped one, and for all of them at once.
    ask(&keeper, "new beta 10").unwrap();
    let back = dev.changed(
        &state(&keeper),
        5,
        3,
        |_| {},
        |it| it.back_to = Some(BackTo::Release(3)),
    );
    dev.send(&keeper, &back).unwrap();
    assert_eq!(
        (main_has(&keeper), shown(&keeper, "beta", "list")),
        (Some(5), Some((5, None)))
    );
    // The next one is only for beta again.
    dev.send(&keeper, &dev.release(&state(&keeper), 6, 6))
        .unwrap();
    assert_eq!(shown(&keeper, "beta", "next"), Some((6, Some(10))));
    let back = dev.changed(
        &state(&keeper),
        7,
        3,
        |_| {},
        |it| it.back_to = Some(BackTo::Release(3)),
    );
    dev.send(&keeper, &back).unwrap();
    // `main` has the old code already.
    assert_eq!(
        (main_has(&keeper), shown(&keeper, "beta", "list")),
        (Some(5), Some((7, None)))
    );

    // Stopping goes on until nothing is left, and then a phone finds nothing.
    for left in [Some(3), Some(2), None] {
        ask(&keeper, "stop main").unwrap();
        assert_eq!(main_has(&keeper), left);
    }
    // Release 1 was only in the app for the store.
    ask(&keeper, "stop main").unwrap();
    assert!(ask(&keeper, "stop main").is_err());
}

#[test]
fn nobody_changes_what_they_have_not_seen() {
    let temp = Temp::new("seen");
    let keeper = with_releases(&temp.0, 3);
    let seen = keeper.book(APP).unwrap().count();
    let dev = developer("Ann");
    dev.send(&keeper, &dev.release(&state(&keeper), 4, 4))
        .unwrap();
    // They wanted to stop release 3, and not the repair that came meanwhile.
    let why = keeper
        .ask(APP, seen, &Change::Stop("main".into()), "owner")
        .unwrap_err();
    assert!(matches!(why, Trouble::Changed(_)));
    assert_eq!(main_has(&keeper), Some(4));
    for change in [
        Change::Step("main".into()),
        Change::App {
            app: APP.into(),
            key: dev.key.clone(),
            second: vec![5],
        },
    ] {
        assert!(keeper.ask(APP, seen + 1, &change, "owner").is_err());
    }
}

#[test]
fn a_plan_goes_on_by_itself_and_never_two_steps_at_once() {
    let temp = Temp::new("plan");
    drop(with_releases(&temp.0, 2));
    let time = Arc::new(AtomicU64::new(NOW));
    let clocked = || {
        let time = time.clone();
        Keeper {
            now: Box::new(move || time.load(Ordering::SeqCst)),
            ..keeper(&temp.0)
        }
    };
    // Two programs do the steps of the same plan.
    let both = [clocked(), clocked()];
    let dev = developer("Ann");
    ask(&both[0], "new main 10, 50 after 6h, 100 after 1d").unwrap();
    dev.send(&both[0], &dev.release(&state(&both[0]), 3, 3))
        .unwrap();
    let share = || shown(&both[1], "main", "next").and_then(|it| it.1);
    let at = |hours: u64| {
        time.store(NOW + hours * 3600, Ordering::SeqCst);
        both.iter().for_each(|it| it.tick().unwrap());
    };
    at(5);
    assert_eq!(share(), Some(10));
    at(6);
    assert_eq!(share(), Some(50));
    at(29);
    assert_eq!((share(), main_has(&both[0])), (Some(50), Some(2)));
    at(30);
    assert_eq!((share(), main_has(&both[0])), (None, Some(3)));
    let book = both[0].book(APP).unwrap();
    let steps = book.entries().filter(|it| it.by == PLAN);
    assert_eq!(steps.count(), 2);

    // It was away for a week. The step that is late is done, and the next one still waits a day.
    dev.send(&both[0], &dev.release(&state(&both[0]), 4, 4))
        .unwrap();
    at(30 + 7 * 24);
    assert_eq!(share(), Some(50));
    at(30 + 7 * 24 + 23);
    assert_eq!(share(), Some(50));
    at(30 + 8 * 24);
    assert_eq!((share(), main_has(&both[0])), (None, Some(4)));

    // A stop ends the plan too.
    dev.send(&both[0], &dev.release(&state(&both[0]), 5, 5))
        .unwrap();
    ask(&both[0], "stop main").unwrap();
    at(3000);
    assert_eq!((share(), main_has(&both[0])), (None, Some(4)));
}

#[test]
fn shares_and_times_are_read_as_they_are_written() {
    for text in [
        "100",
        "0",
        "10, 50 after 6h, 100 after 1d",
        "1, 2 after 90s",
    ] {
        assert_eq!(Shares::read(text).unwrap().to_string(), text);
    }
    for bad in [
        "",
        "101",
        "-1",
        "+5",
        "ten",
        "10 after 5m",
        "10, 5 after 1h",
        "10, 10 after 1h",
        "10, 20",
        "10, 20 after 5",
        "10, 20 after 1s",
        "10, 20 after 91d",
        "10,, 20 after 1h",
        "10, 20 after 99999999999999999999d",
    ] {
        assert!(Shares::read(bad).is_err(), "{bad}");
    }
}

/// Whatever a file holds, reading it never panics, and what is read is written the same way again.
#[test]
fn random_changes_of_the_files_are_no_panic() {
    let temp = Temp::new("random");
    let keeper = with_releases(&temp.0, 3);
    let good = keeper.book(APP).unwrap().bytes();
    let slip = state(&keeper).slips[&3].1.encode();
    for seed in 0..20_000 {
        let bytes = drip_fuzz::damage(&good, seed);
        if let Some(book) = Book::read(&bytes) {
            assert_eq!(book.bytes(), bytes);
        }
        let bytes = drip_fuzz::damage(slip.as_bytes(), seed);
        if let Some(slip) = Slip::decode(&bytes) {
            assert_eq!(slip.encode().as_bytes(), bytes);
        }
    }
}
#[test]
fn a_rule_at_100_stays_in_next_until_widened_or_rolled_back() {
    let temp = Temp::new("rule-100");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
    };
    let dev = developer("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    for number in 1..=3 {
        let parcel = dev.release(&state(&keeper), number, number as i64);
        dev.send(&keeper, &parcel).unwrap();
    }
    // Release 4 goes to 100% with `android 12..` via `take_with`: stays in `.next`, `.list` stays at 3!
    let r12 = Rule::parse("android 12..").unwrap();
    let p4 = dev.release(&state(&keeper), 4, 4);
    for (part, bytes) in &p4.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper
        .take_with(
            APP,
            &p4.signed,
            Some(Rollout {
                shares: Shares::all(),
                rule: r12.clone(),
                hours: None,
                at: None,
            }),
        )
        .unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((3, None)));
    assert_eq!(shown(&keeper, "main", "next"), Some((4, Some(100))));
    let st = state(&keeper);
    assert_eq!(st.channels["main"].at(), 3);
    assert_eq!(st.channels["main"].newest(), 4);
    let p5 = dev.release(&state(&keeper), 5, 5);
    for (part, bytes) in &p5.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    let acme = Rule::parse("maker acme").unwrap();
    // 15 days later, send release 5 with `maker acme`: behind_since must NOT reset!
    now.store(NOW + 15 * 86_400, Ordering::SeqCst);
    keeper
        .take_with(
            APP,
            &p5.signed,
            Some(Rollout {
                shares: Shares::all(),
                rule: acme.clone(),
                hours: None,
                at: None,
            }),
        )
        .unwrap();
    let st = state(&keeper);
    assert_eq!(shown(&keeper, "main", "list"), Some((3, None)));
    assert_eq!(shown(&keeper, "main", "next"), Some((5, Some(100))));
    assert_eq!(st.channels["main"].behind_since, Some(NOW));
    assert_eq!(
        st.channels["main"].behind_days(NOW + 29 * 86_400, None),
        None
    );
    assert_eq!(
        st.channels["main"].behind_days(NOW + 35 * 86_400, None),
        Some(35)
    );
    // phones outside the old rule still haven't gotten a full release on `.list`!
    let p5b = dev.release(&state(&keeper), 6, 6);
    for (part, bytes) in &p5b.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    now.store(NOW + 20 * 86_400, Ordering::SeqCst);
    keeper
        .take_with(
            APP,
            &p5b.signed,
            Some(Rollout {
                shares: Shares::read("10").unwrap(),
                rule: Rule::all(),
                hours: None,
                at: None,
            }),
        )
        .unwrap();
    let st = state(&keeper);
    assert_eq!(shown(&keeper, "main", "list"), Some((3, None)));
    assert_eq!(shown(&keeper, "main", "next"), Some((6, Some(10))));
    assert_eq!(st.channels["main"].behind_since, Some(NOW));
    // Widening release 6 to all phones (100% without a rule) promotes it to `.list` and clears `.next` and reminder.
    let widen = Change::Share {
        channel: "main".into(),
        shares: Shares::all(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &widen, "owner")
        .unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((6, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);
    let st = state(&keeper);
    assert_eq!(st.channels["main"].behind_since, None);

    // Set default rule on `main`, then send a rollback: rollback ignores default rule and refuses custom rollout!
    let set_new = Change::New {
        channel: "main".into(),
        shares: Shares::read("10").unwrap(),
        rule: r12.clone(),
        hours: None,
    };
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &set_new, "owner")
        .unwrap();
    let p7 = dev.changed(
        &state(&keeper),
        7,
        3,
        |_| {},
        |slip| slip.back_to = Some(BackTo::Release(3)),
    );
    for (part, bytes) in &p7.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    let refused = keeper.take_with(
        APP,
        &p7.signed,
        Some(Rollout {
            shares: Shares::all(),
            rule: r12,
            hours: None,
            at: None,
        }),
    );
    assert!(refused.is_err());
    keeper.take(APP, &p7.signed).unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((7, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);
}
#[test]
fn start_moment_cancel_and_stop_holds_with_controlled_clock() {
    let temp = Temp::new("at-stop");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
    };
    let dev = developer("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    for number in 1..=2 {
        let parcel = dev.release(&state(&keeper), number, number as i64);
        dev.send(&keeper, &parcel).unwrap();
    }

    // Schedule release 3 for +2h: phones still see only release 2, no `.next`, and `newest()` stays 2.
    let p3 = dev.release(&state(&keeper), 3, 3);
    for (part, bytes) in &p3.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    let start_at = NOW + 7200;
    keeper
        .take_with(
            APP,
            &p3.signed,
            Some(Rollout {
                shares: Shares::read("10, 100 after 6h").unwrap(),
                rule: Rule::all(),
                hours: None,
                at: Some(start_at),
            }),
        )
        .unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((2, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);
    assert_eq!(state(&keeper).channels["main"].newest(), 2);

    // Nobody may ask for `Begin` directly.
    assert!(
        keeper
            .ask(
                APP,
                keeper.book(APP).unwrap().count(),
                &Change::Begin("main".into()),
                "owner"
            )
            .is_err()
    );
    // Stopping when only a waiting release exists refuses and points to `--cancel`.
    let err = keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Stop("main".into()),
            "owner",
        )
        .unwrap_err();
    assert!(err.to_string().contains("--cancel"), "{err}");

    // Taking it back leaves nothing in `stopped` and does not begin at `start_at`.
    keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Cancel("main".into()),
            "owner",
        )
        .unwrap();
    assert!(state(&keeper).channels["main"].stopped.is_empty());
    now.store(start_at + 60, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((2, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);

    // Give release 3 at 10% now, and schedule a share increase to 50% for release 3 at +2h.
    let give3 = Change::Give {
        channel: "main".into(),
        release: 3,
        shares: Shares::read("10").unwrap(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &give3, "owner")
        .unwrap();
    let sched_at = now.load(Ordering::SeqCst) + 7200;
    let sched3 = Change::Share {
        channel: "main".into(),
        shares: Shares::read("50, 100 after 6h").unwrap(),
        rule: Rule::all(),
        hours: None,
        at: Some(sched_at),
    };
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &sched3, "owner")
        .unwrap();
    assert!(state(&keeper).channels["main"].waiting.is_some());

    keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Stop("main".into()),
            "owner",
        )
        .unwrap();
    assert!(state(&keeper).channels["main"].waiting.is_none());
    // Clock passes 9:00 (`sched_at`): stopped release 3 does NOT come back!
    now.store(sched_at + 3600, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((2, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);

    // Review point 1b: release 3 is live at 10% and a DIFFERENT newer release 4 is waiting for `--at`.
    // Stopping release 3 keeps release 4 waiting, warns before "Do it?" naming `--cancel`, and release 4 begins at its moment.
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &give3, "owner")
        .unwrap();
    let p4 = dev.release(&state(&keeper), 4, 4);
    for (part, bytes) in &p4.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    let at4 = now.load(Ordering::SeqCst) + 7200;
    keeper
        .take_with(
            APP,
            &p4.signed,
            Some(Rollout {
                shares: Shares::all(),
                rule: Rule::all(),
                hours: None,
                at: Some(at4),
            }),
        )
        .unwrap();
    keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Stop("main".into()),
            "owner",
        )
        .unwrap();
    assert_eq!(shown(&keeper, "main", "next"), None);
    assert_eq!(
        state(&keeper).channels["main"]
            .waiting
            .as_ref()
            .map(|w| w.release),
        Some(4)
    );
    // Stopping in a hurry: when 2 is live for all, 4 is waiting, and nothing is in `.next`,
    // `--stop` refuses and gives BOTH steps: first `--cancel` 4, then `--stop` stops 2.
    let err = keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Stop("main".into()),
            "owner",
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("--cancel") && err.contains("stop release 2") && err.contains("--stop"),
        "{err}"
    );
    now.store(at4, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((4, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);
}

#[test]
fn steps_hours_respect_weekends_after_hours_recovery_and_always_allow_stop_and_at() {
    let temp = Temp::new("steps-hours");
    // Friday 2026-12-25 14:00 +05:30 = 08:30 UTC.
    let fri_14_ist = 1798187400;
    let now = Arc::new(AtomicU64::new(fri_14_ist));
    let clock = now.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
    };
    let dev = developer("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();
    for number in 1..=2 {
        let parcel = dev.release(&state(&keeper), number, number as i64);
        dev.send(&keeper, &parcel).unwrap();
    }
    let hours = Hours::read("mon-fri 9-17 +05:30", 0).unwrap();
    let set_new = Change::New {
        channel: "main".into(),
        shares: Shares::read("10, 50 after 6h, 100 after 1d").unwrap(),
        rule: Rule::all(),
        hours,
    };
    keeper
        .ask(APP, keeper.book(APP).unwrap().count(), &set_new, "owner")
        .unwrap();
    let p3 = dev.release(&state(&keeper), 3, 3);
    dev.send(&keeper, &p3).unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Friday 20:00 +05:30 (6h later) is outside 9-17 -> does NOT step.
    now.store(fri_14_ist + 6 * 3600, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Server was down across Monday morning and returns Monday 18:00 +05:30 (12:30 UTC, outside 9-17).
    // Must NOT step outside working hours!
    let mon_18_ist = 1798461000;
    now.store(mon_18_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Tuesday 09:00 +05:30 (03:30 UTC): now inside hours -> steps to 50%!
    let tue_09_ist = 1798515000;
    now.store(tue_09_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(50))));

    // Next step waits 1d FROM Tuesday 09:00 -> Tuesday 16:00 is still 50%, Wednesday 09:00 steps to 100%!
    now.store(tue_09_ist + 7 * 3600, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(50))));
    let wed_09_ist = 1798601400;
    now.store(wed_09_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((3, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);

    // `--at` begins on Sunday even with `mon-fri 9-17`, and `--stop` works at any hour (Sunday 03:00).
    let sun_02_ist = 1798921800; // Sun 2027-01-03 02:00 +05:30
    let p4 = dev.release(&state(&keeper), 4, 4);
    for (part, bytes) in &p4.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper
        .take_with(
            APP,
            &p4.signed,
            Some(Rollout {
                shares: Shares::read("10, 100 after 6h").unwrap(),
                rule: Rule::all(),
                hours,
                at: Some(sun_02_ist),
            }),
        )
        .unwrap();
    now.store(sun_02_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((4, Some(10))));
    // Stop works immediately on Sunday night!
    keeper
        .ask(
            APP,
            keeper.book(APP).unwrap().count(),
            &Change::Stop("main".into()),
            "owner",
        )
        .unwrap();
    assert_eq!(shown(&keeper, "main", "next"), None);
}

/// A server is newer than some of its apps. What an older `drip` made can still be sent, and gone back to.
#[test]
fn an_app_made_with_an_older_drip_still_gets_releases() {
    let temp = Temp::new("older");
    let keeper = with_releases(&temp.0, 2);
    let dev = developer("Ann");
    let with_version = |version: u32| {
        let mut bytes = module(3);
        bytes[4..8].copy_from_slice(&version.to_le_bytes());
        let file = File {
            name: sha256(&bytes),
            size: bytes.len() as u32,
        };
        let now = state(&keeper);
        let mut parcel = dev.changed(&now, 3, 3, |it| it.files[0] = file, |_| {});
        parcel.parts.insert(Part::File(file.name), bytes);
        dev.send(&keeper, &parcel)
    };
    let why = with_version(drip_code::FORMAT + 1).unwrap_err();
    assert!(why.to_string().contains("the version is unknown"), "{why}");
    with_version(drip_code::FORMAT - 1).unwrap();
    assert_eq!(main_has(&keeper), Some(3));
}

#[test]
fn the_server_keeps_the_list_for_each_drip() {
    let temp = Temp::new("each-drip");
    let keeper = keeper(&temp.0);
    let dev = developer("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
        .unwrap();

    // 1. Build 1 + release 2 of a Drip with module format 17.
    let old_mod = |n: i64| {
        let mut bytes = module(n);
        bytes[4..8].copy_from_slice(&17u32.to_le_bytes());
        bytes
    };
    let mut b1_list = List {
        app: APP.into(),
        number: 1,
        made_at: NOW,
        key: dev.key.clone(),
        features: BTreeMap::from([
            (
                Feature {
                    kind: Kind::Code,
                    name: "17".into(),
                },
                Look::empty(),
            ),
            (
                Feature {
                    kind: Kind::Effect,
                    name: "Http.get".into(),
                },
                Look::plain(vec![], Type::Text),
            ),
        ]),
        ..List::default()
    };
    let old_short = b1_list.short_name();
    b1_list.made_for = old_short.clone();
    let m1 = old_mod(1);
    let f1 = File {
        name: sha256(&m1),
        size: m1.len() as u32,
    };
    b1_list.files = vec![f1];
    let b1_bytes = b1_list.encode().unwrap();
    let b1_name = sha256(&b1_bytes);
    let nat1 =
        b"engine 0000000000000000000000000000000000000000000000000000000000000000\n".to_vec();
    let nat1_name = sha256(&nat1);
    let slip1 = Slip {
        app: APP.into(),
        number: 1,
        version: "1.0".into(),
        at: NOW,
        by: "Ann".into(),
        lists: vec![Listed {
            list: b1_name,
            went: Went::Inside,
        }],
        build: Some((1, b1_name, nat1_name)),
        ..Slip::default()
    };
    keeper.put(APP, Part::File(f1.name), &m1).unwrap();
    keeper.put(APP, Part::Paper(b1_name), &b1_bytes).unwrap();
    keeper.put(APP, Part::Paper(nat1_name), &nat1).unwrap();
    keeper
        .take(APP, &(dev.sign)(slip1.encode().as_bytes()))
        .unwrap();

    // Release 2: over the air to build 1.
    let m2 = old_mod(2);
    let f2 = File {
        name: sha256(&m2),
        size: m2.len() as u32,
    };
    let mut r2_list = b1_list.clone();
    r2_list.number = 2;
    r2_list.files = vec![f2];
    let r2_bytes = r2_list.encode().unwrap();
    let r2_signed = (dev.sign)(&r2_bytes);
    let r2_name = sha256(&r2_bytes);
    let r2_signed_name = sha256(&r2_signed);
    let after1 = state(&keeper).slips.last_key_value().unwrap().1.0;
    let slip2 = Slip {
        app: APP.into(),
        number: 2,
        version: "1.1".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(after1),
        lists: vec![Listed {
            list: r2_name,
            went: Went::Air(r2_signed_name),
        }],
        ..Slip::default()
    };
    keeper.put(APP, Part::File(f2.name), &m2).unwrap();
    keeper
        .put(APP, Part::Paper(r2_signed_name), &r2_signed)
        .unwrap();
    keeper
        .take(APP, &(dev.sign)(slip2.encode().as_bytes()))
        .unwrap();

    // 2. Build 2 + release 4 of today's Drip.
    let m3 = module(3);
    let f3 = File {
        name: sha256(&m3),
        size: m3.len() as u32,
    };
    let mut b2_list = List {
        app: APP.into(),
        number: 3,
        made_at: NOW,
        key: dev.key.clone(),
        features: BTreeMap::from([
            (
                Feature {
                    kind: Kind::Code,
                    name: drip_code::FORMAT.to_string(),
                },
                Look::empty(),
            ),
            (
                Feature {
                    kind: Kind::Engine,
                    name: "look pad".into(),
                },
                Look::empty(),
            ),
            (
                Feature {
                    kind: Kind::Effect,
                    name: "Http.get".into(),
                },
                Look::plain(vec![], Type::Text),
            ),
        ]),
        files: vec![f3],
        ..List::default()
    };
    let new_short = b2_list.short_name();
    assert_ne!(old_short, new_short);
    b2_list.made_for = new_short.clone();
    let b2_bytes = b2_list.encode().unwrap();
    let b2_name = sha256(&b2_bytes);
    let nat2 =
        b"engine 1111111111111111111111111111111111111111111111111111111111111111\n".to_vec();
    let nat2_name = sha256(&nat2);
    let after2 = state(&keeper).slips.last_key_value().unwrap().1.0;
    let slip3 = Slip {
        app: APP.into(),
        number: 3,
        version: "2.0".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(after2),
        lists: vec![Listed {
            list: b2_name,
            went: Went::Inside,
        }],
        build: Some((2, b2_name, nat2_name)),
        ..Slip::default()
    };
    keeper.put(APP, Part::File(f3.name), &m3).unwrap();
    keeper.put(APP, Part::Paper(b2_name), &b2_bytes).unwrap();
    keeper.put(APP, Part::Paper(nat2_name), &nat2).unwrap();
    keeper
        .take(APP, &(dev.sign)(slip3.encode().as_bytes()))
        .unwrap();

    // Release 4: over the air to build 2.
    let m4 = module(4);
    let f4 = File {
        name: sha256(&m4),
        size: m4.len() as u32,
    };
    let mut r4_list = b2_list.clone();
    r4_list.number = 4;
    r4_list.files = vec![f4];
    let r4_bytes = r4_list.encode().unwrap();
    let r4_signed = (dev.sign)(&r4_bytes);
    let r4_name = sha256(&r4_bytes);
    let r4_signed_name = sha256(&r4_signed);
    let after3 = state(&keeper).slips.last_key_value().unwrap().1.0;
    let slip4 = Slip {
        app: APP.into(),
        number: 4,
        version: "2.1".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(after3),
        lists: vec![Listed {
            list: r4_name,
            went: Went::Air(r4_signed_name),
        }],
        ..Slip::default()
    };
    keeper.put(APP, Part::File(f4.name), &m4).unwrap();
    keeper
        .put(APP, Part::Paper(r4_signed_name), &r4_signed)
        .unwrap();
    keeper
        .take(APP, &(dev.sign)(slip4.encode().as_bytes()))
        .unwrap();

    // 3. Each gets its own.
    let old_served = keeper
        .store
        .read(&format!("{APP}/main/{old_short}/0.list"), MAX_FILE as usize)
        .unwrap()
        .expect("the older one still has its list");
    assert_eq!(old_served, r2_signed);
    assert_eq!(
        List::decode(unsigned(&old_served).unwrap()).unwrap().number,
        2
    );

    let new_served = keeper
        .store
        .read(&format!("{APP}/main/{new_short}/0.list"), MAX_FILE as usize)
        .unwrap()
        .expect("the newer one has its list");
    assert_eq!(new_served, r4_signed);
    assert_eq!(
        List::for_phone(unsigned(&new_served).unwrap())
            .unwrap()
            .number,
        4
    );
}

impl Developer {
    pub(crate) fn preview_release(
        &self,
        state: &State,
        number: u64,
        change: i64,
        slug: &str,
    ) -> Parcel {
        self.preview_release_for(APP, state, number, change, slug)
    }

    pub(crate) fn preview_release_for(
        &self,
        app: &str,
        state: &State,
        number: u64,
        change: i64,
        slug: &str,
    ) -> Parcel {
        let module = module(change);
        let file = File {
            name: sha256(&module),
            size: module.len() as u32,
        };
        let mut list = List {
            app: app.into(),
            number,
            made_at: NOW,
            key: self.key.clone(),
            files: vec![file],
            preview: Some(slug.into()),
            ..can(&self.key)
        };
        list.app = app.into();
        list.made_for = list.short_name();
        let bytes = list.encode().unwrap();
        let name = sha256(&bytes);
        let mut parts = BTreeMap::from([(Part::File(file.name), module)]);
        let signed = (self.sign)(&bytes);
        let signed_name = sha256(&signed);
        parts.insert(Part::Paper(signed_name), signed);
        let slip = Slip {
            app: app.into(),
            number,
            version: format!("1.{}", number - 1),
            at: NOW,
            by: self.name.into(),
            after: state.slips.last_key_value().map(|it| it.1.0),
            back_to: None,
            preview: Some(slug.into()),
            refresh_of: None,
            lists: vec![Listed {
                list: name,
                went: Went::Air(signed_name),
            }],
            build: None,
            ways_back: vec![],
        };
        Parcel {
            parts,
            signed: (self.sign)(slip.encode().as_bytes()),
            list,
        }
    }
}
#[test]
fn preview_isolation_rollback_skip_and_limit_of_50() {
    let temp = Temp::new("preview-rules");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
    };
    let dev = developer("Ann");
    keeper
        .add_app(APP, dev.key.clone(), dev.second.clone(), dev.name)
        .unwrap();
    let put_all = |parcel: &Parcel| {
        for (part, bytes) in &parcel.parts {
            keeper.put(APP, *part, bytes).unwrap();
        }
    };
    let r1 = dev.release(&state(&keeper), 1, 1);
    put_all(&r1);
    keeper.take(APP, &r1.signed).unwrap();
    let r2 = dev.release(&state(&keeper), 2, 2);
    put_all(&r2);
    keeper.take(APP, &r2.signed).unwrap();

    // Preview release 3 lands ONLY in `preview/feat`, never in `main`.
    let p3 = dev.preview_release(&state(&keeper), 3, 3, "feat");
    put_all(&p3);
    keeper.take_preview(APP, &p3.signed, 7 * 86_400).unwrap();
    assert_eq!(state(&keeper).channels["main"].at(), 2);
    assert_eq!(state(&keeper).channels["preview/feat"].at(), 3);

    // Refused: giving preview release 3 to `main` or another preview channel.
    let seen = keeper.book(APP).unwrap().count();
    let give_main = Change::Give {
        channel: "main".into(),
        release: 3,
        shares: Shares::all(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    assert!(keeper.ask(APP, seen, &give_main, "Ann").is_err());

    // Add another preview channel `preview/other` and check cross-preview and normal-into-preview refusals.
    let add_other = Change::Preview {
        channel: "preview/other".into(),
        ttl: 3600,
    };
    keeper.ask(APP, seen, &add_other, "Ann").unwrap();
    let seen = keeper.book(APP).unwrap().count();
    let give_other = Change::Give {
        channel: "preview/other".into(),
        release: 3,
        shares: Shares::all(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    assert!(keeper.ask(APP, seen, &give_other, "Ann").is_err());
    let give_normal_to_preview = Change::Give {
        channel: "preview/other".into(),
        release: 2,
        shares: Shares::all(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    assert!(
        keeper
            .ask(APP, seen, &give_normal_to_preview, "Ann")
            .is_err()
    );
    // Refused: setting default new-release channel to a preview channel or creating regular channel `preview`.
    assert!(
        keeper
            .ask(
                APP,
                seen,
                &Change::New {
                    channel: "preview/feat".into(),
                    shares: Shares::all(),
                    rule: Rule::all(),
                    hours: None,
                },
                "Ann"
            )
            .is_err()
    );
    assert!(
        keeper
            .ask(APP, seen, &Change::Channel("preview".into()), "Ann")
            .is_err()
    );

    // Rollback release 4 (back to 1) goes to `main` and NEVER into `preview/feat` or `preview/other`.
    let r4 = dev.changed(
        &state(&keeper),
        4,
        1,
        |_| {},
        |slip| slip.back_to = Some(BackTo::Release(1)),
    );
    put_all(&r4);
    keeper.take(APP, &r4.signed).unwrap();
    assert_eq!(state(&keeper).channels["main"].at(), 4);
    assert_eq!(state(&keeper).channels["preview/feat"].at(), 3);
    assert_eq!(state(&keeper).channels["preview/other"].at(), 0);

    // `lists_up_to` for `main` must NOT contain preview release 3 even though 3 <= 4.
    let main_list = state(&keeper).lists_up_to("main", 3);
    let r2_signed_name = state(&keeper).air[&2][0].signed;
    assert_eq!(main_list.values().next(), Some(&r2_signed_name));

    // TTL bounds: < 1h and > 90d are refused.
    assert!(read_preview_ttl("59m").is_err());
    assert!(read_preview_ttl("91d").is_err());
    assert_eq!(read_preview_ttl("1h"), Ok(3_600));
    assert_eq!(read_preview_ttl("90d"), Ok(90 * 86_400));

    // Limit of 50 active previews per app: we already have 2 (`feat`, `other`), add 48 more -> 50 ok, 51st refused.
    for i in 3..=50 {
        let seen = keeper.book(APP).unwrap().count();
        let ch = format!("preview/p-{i}");
        keeper
            .ask(
                APP,
                seen,
                &Change::Preview {
                    channel: ch,
                    ttl: 3600,
                },
                "Ann",
            )
            .unwrap();
    }
    let seen = keeper.book(APP).unwrap().count();
    let over = keeper
        .ask(
            APP,
            seen,
            &Change::Preview {
                channel: "preview/p-51".into(),
                ttl: 3600,
            },
            "Ann",
        )
        .unwrap_err();
    assert!(over.to_string().contains("50 active previews"), "{over}");
}
mod access;

#[test]
fn inspection_finds_an_older_damaged_entry_without_repairing_it() {
    let temp = Temp::new("inspect");
    drop(with_releases(&temp.0, 2));
    let store = Folder::new(&temp.0).unwrap();
    assert_eq!(inspect(&store, APP).unwrap().slips.len(), 2);
    let core =
        Arc::new(Core::open_with_clock(Box::new(Folder::new(&temp.0).unwrap()), || NOW).unwrap());
    let running = Builder::new(core.clone()).start("127.0.0.1:0").unwrap();
    let reader = core
        .context("reader", &[APP], &[MAIN], &[Action::State])
        .unwrap();
    assert!(matches!(
        reader.state(Query::Channel(APP, MAIN)),
        Ok(View::Channel { now: NOW, .. })
    ));
    running.stop();
    let first = format!("apps/{APP}/log/1");
    store.replace(&first, b"bad").unwrap();
    assert!(inspect(&store, APP).unwrap_err().contains(&first));
    assert_eq!(store.read(&first, 3).unwrap().unwrap(), b"bad");
}
