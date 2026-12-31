//! Releases with signatures by `openssl`, two servers on one store, stops at every step, and requests over a real connection.

mod bucket;
mod counts;
mod counts_phone;
mod dashboard;
mod patches;
mod prune;
mod switches;
mod way_back;

use super::*;
use crate::keeper::Keeper;
use crate::state::{Change, Shares};
use crate::store::{Folder, Store, tests::Temp};
use drip_code::{Module, encode};
use drip_engine::release::{
    Channels, Download, Facts, Feature, File, Kind, List, Look, Next, Releases, Rule, Type,
    decode_next, is_in, join, sha256,
};
use drip_release::{BackTo, Keys, Listed, Slip, Went};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicU64;

const APP: &str = "in.example";
const NOW: u64 = 1_800_000_000;

/// Checks no signature: the tests of stops do thousands of steps, and each would start `openssl`. The first byte says who signed.
fn quick() -> Arc<Check> {
    Arc::new(|key, _, signature| signature.first() == key.first())
}

fn quick_sign(key: u8, bytes: &[u8]) -> Vec<u8> {
    join(&[key, 7, 7], bytes)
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

fn quick_dev(name: &'static str) -> Developer {
    Developer {
        sign: Box::new(|it| quick_sign(1, it)),
        key: Key {
            turn: 0,
            public: vec![1, 0, 0],
        },
        second: vec![2, 0, 0],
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
        verify: quick(),
        tell: Box::new(|_| {}),
    }
}

fn state(keeper: &Keeper) -> State {
    keeper.book(APP).unwrap().state
}

/// An app with releases 1 to `last`, each with another module.
fn with_releases(folder: &Path, last: u64) -> Keeper {
    let keeper = keeper(folder);
    let dev = quick_dev("Ann");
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
    let short = can(&quick_dev("").key).short_name();
    let path = format!("{APP}/{channel}/{short}/0.{ending}");
    let bytes = keeper.store.read(&path).unwrap()?;
    let (share, signed) = match ending {
        "next" => {
            let (share, _, signed) = decode_next(&bytes)?;
            (Some(share), signed)
        }
        _ => (None, &bytes[..]),
    };
    let list = List::decode(&signed[4 + 3..]).unwrap();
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
    let dev = quick_dev("Ann");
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
    fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        self.0.read(path)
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
fn of_two_with_the_same_number_the_second_hears_whose_it_is() {
    let temp = Temp::new("two");
    let first = with_releases(&temp.0, 2);
    let (ann, ben) = (quick_dev("Ann"), quick_dev("Ben"));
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
        assert_eq!(
            why.to_string(),
            format!("Release 3 is there already. {name} made it on 2027-01-15 08:00 UTC")
        );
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
    let dev = quick_dev("Ann");
    let parcel = dev.release(&state(&keeper(&begin)), 4, 4);
    let why = broken.take(APP, &parcel.signed).unwrap_err();
    assert!(matches!(why, Trouble::Damaged(_)), "{why}");
    broken.tick().unwrap();
    same(&files(&path), &before, "both damaged");
    assert_eq!(main_has(&broken), Some(3));

    // A `state` that somebody wrote with all its sums right, and another last change than the log has. The log decides.
    begin_again();
    let texts = keeper(&path).book(APP).unwrap().texts().to_vec();
    let mut forged = Book::new(&texts[0]).unwrap();
    for text in &texts[1..3] {
        forged.add(text).unwrap();
    }
    let text = forged.next(Change::Stop("main".into()), "Eve", NOW);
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
    let dev = quick_dev("Ann");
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
    let mut thief = quick_dev("Eve");
    thief.sign = Box::new(|it| quick_sign(9, it));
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
    let forged = join(&[9, 7, 7], &signed[7..]);
    assert!(matches!(part, Part::Paper(_)));
    let name = sha256(&forged);
    parcel.parts.insert(Part::Paper(name), forged);
    let text = Slip::decode(&parcel.signed[7..]).unwrap();
    let text = Slip {
        lists: vec![Listed {
            went: Went::Air(name),
            ..text.lists[0]
        }],
        ..text
    };
    parcel.signed = quick_sign(1, text.encode().as_bytes());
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
    let short = can(&quick_dev("").key).short_name();
    let mut dev = quick_dev("Ann");
    dev.key = Key {
        turn: 1,
        public: vec![3, 0, 0],
    };
    // The old first key can't name another one, and neither can the new one itself.
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Refused(_))));
    dev.sign = Box::new(|it| quick_sign(3, it));
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Signature)));
    // No turn is left out.
    dev.sign = Box::new(|it| quick_sign(2, it));
    dev.key.turn = 2;
    let why = dev.send(&keeper, &dev.release(&state(&keeper), 3, 3));
    assert!(matches!(why, Err(Trouble::Refused(_))));
    dev.key.turn = 1;
    dev.send(&keeper, &dev.release(&state(&keeper), 3, 3))
        .unwrap();
    dev.sign = Box::new(|it| quick_sign(3, it));
    dev.send(&keeper, &dev.release(&state(&keeper), 4, 4))
        .unwrap();
    let list = |turn: u32| {
        let path = format!("{APP}/main/{short}/{turn}.list");
        let bytes = keeper.store.read(&path).unwrap().unwrap();
        List::decode(&bytes[7..]).unwrap().number
    };
    assert_eq!((list(0), list(1)), (3, 4));
    // The old key is worth nothing any more.
    let old = quick_dev("Eve");
    let why = old.send(&keeper, &old.release(&state(&keeper), 5, 5));
    assert!(matches!(why, Err(Trouble::Signature)));
}

#[test]
fn channels_shares_and_stops_do_what_they_say() {
    let temp = Temp::new("channels");
    let keeper = with_releases(&temp.0, 3);
    let dev = quick_dev("Ann");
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
        keeper.store.read(&path.replace('S', &short)).unwrap()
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
        (
            "give gamma 4 100",
            "There is no channel `gamma`, only beta, main",
        ),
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
    let dev = quick_dev("Ann");
    dev.send(&keeper, &dev.release(&state(&keeper), 4, 4))
        .unwrap();
    // They wanted to stop release 3, and not the repair that came meanwhile.
    let why = keeper
        .ask(APP, seen, &Change::Stop("main".into()), "owner")
        .unwrap_err();
    assert_eq!(
        why.to_string(),
        "Meanwhile Ann has changed something else. Nothing was done. Look again"
    );
    assert_eq!(main_has(&keeper), Some(4));
    for change in [
        Change::Step("main".into()),
        new_app(APP, dev.key.clone(), vec![5]),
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
    let dev = quick_dev("Ann");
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

// From here on over a real connection, with real keys.

struct Real {
    _temp: Temp,
    keys: Keys,
    dev: Developer,
    running: Running,
    login: String,
    said: Arc<Mutex<Vec<String>>>,
}

fn real(name: &str, change: impl FnOnce(&mut Settings)) -> Real {
    let temp = Temp::new(name);
    let keys = Keys::new(&temp.0);
    keys.make_unprotected().unwrap();
    let signs = Keys::new(&temp.0);
    let dev = Developer {
        sign: Box::new(move |it| signs.signed(None, it).unwrap()),
        key: Key {
            turn: 0,
            public: keys.first_public().unwrap(),
        },
        second: keys.second_public().unwrap(),
        name: "Ann",
    };
    let home = temp.0.join("home");
    new(&home).unwrap();
    assert!(new(&home).is_err());
    let login = Logins::new(&home).add("owner").unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = SocketAddr::from(([127, 0, 0, 1], 0));
    settings.log = Log::All;
    change(&mut settings);
    let said = Arc::new(Mutex::new(vec![]));
    let tells = said.clone();
    let keeper = Keeper {
        tell: Box::new(move |line| tells.lock().unwrap().push(line.into())),
        ..open(&settings).unwrap()
    };
    let running = start(keeper, Logins::new(&home), settings).unwrap();
    Real {
        _temp: temp,
        keys,
        dev,
        running,
        login,
        said,
    }
}

impl Real {
    /// Sends these bytes, and gives the status and the body.
    fn raw(&self, bytes: &[u8]) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(self.running.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let _ = stream.write_all(bytes);
        let mut all = vec![];
        let _ = stream.read_to_end(&mut all);
        let Some(end) = all.windows(4).position(|it| it == b"\r\n\r\n") else {
            return (0, all);
        };
        let status = str::from_utf8(&all[9..12]).unwrap().parse().unwrap();
        (status, all[end + 4..].to_vec())
    }

    fn ask(&self, what: &str, permission: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let head = format!(
            "{what} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n{permission}\r\n",
            body.len()
        );
        self.raw(&[head.as_bytes(), body].concat())
    }

    fn text(&self, what: &str, permission: &str, body: &[u8]) -> (u16, String) {
        let (status, body) = self.ask(what, permission, body);
        (status, String::from_utf8(body).unwrap())
    }

    fn owner(&self) -> String {
        format!("Authorization: Drip-Login {}\r\n", self.login)
    }

    /// As somebody with the key.
    fn key_for(&self, app: &str, until: u64) -> String {
        let text = permission(app, until);
        let signed = self.keys.signed(None, text.as_bytes()).unwrap();
        let signature = &signed[4..signed.len() - text.len()];
        format!("Authorization: Drip-Key {until}.{}\r\n", hex(signature))
    }

    fn key(&self) -> String {
        self.key_for(APP, clock() + 60)
    }

    fn add(&self) {
        let change = new_app(APP, self.dev.key.clone(), self.dev.second.clone()).encode();
        let what = format!("POST /api/{APP}");
        assert_eq!(
            self.text(&what, &self.owner(), change.as_bytes()),
            (200, String::new())
        );
    }

    fn book_of(&self, app: &str) -> Book {
        let (status, body) = self.ask(&format!("GET /api/{app}"), &self.owner(), b"");
        assert_eq!(status, 200);
        Book::read(&body).unwrap()
    }

    fn book(&self) -> Book {
        let (status, body) = self.ask(&format!("GET /api/{APP}"), &self.key(), b"");
        assert_eq!(status, 200);
        Book::read(&body).unwrap()
    }

    fn state(&self) -> State {
        self.book().state
    }

    fn send(&self, parcel: &Parcel) -> (u16, String) {
        let parts: Vec<Part> = parcel.parts.keys().copied().collect();
        let what = format!("POST /api/{APP}/lacks");
        let (status, lacks) = self.ask(&what, &self.key(), shown_parts(&parts).as_bytes());
        assert_eq!(status, 200);
        for part in read_parts(&lacks).unwrap() {
            let (kind, name) = match part {
                Part::File(name) => ("files", name),
                Part::Paper(name) => ("papers", name),
            };
            let what = format!("PUT /api/{APP}/{kind}/{name}");
            let sent = self.text(&what, &self.key(), &parcel.parts[&part]);
            assert_eq!(sent, (200, String::new()));
        }
        self.text(&format!("POST /api/{APP}/releases"), "", &parcel.signed)
    }
}

/// A phone whose app build asks for `main`. `chance` is its own number.
struct Phone {
    releases: Releases,
    channels: Channels,
}

impl Phone {
    fn new(real: &Real, name: &str) -> Phone {
        let inside = List {
            files: vec![],
            ..can(&real.dev.key)
        };
        let (folder, second) = (real._temp.0.join(name), real.dev.second.clone());
        let verify = Box::new(drip_release::verify);
        let (releases, runs) = Releases::start(&folder, inside, second, verify).unwrap();
        assert!(runs.is_none());
        Phone {
            releases,
            channels: Channels {
                own: "main".into(),
                joined: None,
                chance: name.into(),
                facts: Facts::default(),
            },
        }
    }

    /// Looks for an update, also when the network ends in the middle of each file. Gives the number of what waits then.
    fn looks(&mut self, real: &Real) -> Option<u64> {
        let releases = &mut self.releases;
        let (mut download, mut want) = Download::new(releases, Some(&self.channels));
        loop {
            let path = format!("GET /{}", want.path);
            let (status, all) = real.ask(&path, "", b"");
            let next = if status == 404 {
                assert!(
                    !want.path.starts_with("files/") || want.path.ends_with(".gz"),
                    "unexpected 404 for {}",
                    want.path
                );
                download.missing(releases)
            } else {
                assert_eq!(status, 200);
                if let Some(plain_path) = want.path.strip_suffix(".gz") {
                    // Pre-packed `.gz` comes raw (unpacked here) and is smaller than the plain file.
                    let plain = unpacked(&all);
                    assert!(all.len() < plain.len());
                    let plain_get = format!("GET /{plain_path}");
                    let (status, plain_server) = real.ask(&plain_get, "", b"");
                    assert_eq!((status, &plain_server), (200, &plain));
                    let half = plain.len() / 2;
                    // The first half, and then the rest with `Range` on the plain path.
                    download.piece(releases, 0, &plain[..half]).unwrap();
                    let range = format!("Range: bytes={half}-\r\n");
                    let (status, rest) = real.ask(&plain_get, &range, b"");
                    assert_eq!((status, &rest[..]), (206, &plain[half..]));
                    let gzip = "Accept-Encoding: gzip\r\n";
                    let (status, packed) = real.ask(&plain_get, gzip, b"");
                    assert_eq!((status, unpacked(&packed)), (200, plain.clone()));
                    assert!(packed.len() < plain.len());
                    // The rest of a file is never packed, whatever somebody takes.
                    let (status, rest) = real.ask(&plain_get, &format!("{gzip}{range}"), b"");
                    assert_eq!((status, &rest[..]), (206, &plain[half..]));
                    download.piece(releases, half as u64, &rest).unwrap();
                } else {
                    download.piece(releases, 0, &all).unwrap();
                }
                download.ended(releases, None)
            };
            match next.unwrap() {
                Next::Get(next) => want = next,
                _ => return releases.ready().map(|it| it.number),
            }
        }
    }
}

fn unpacked(packed: &[u8]) -> Vec<u8> {
    let mut child = std::process::Command::new("gzip")
        .args(["-d", "-c"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(packed).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    out.stdout
}

/// With the address of the server and its channel, as `docs/server.md` says.
#[test]
fn a_phone_takes_what_the_server_has() {
    let real = real("phone", |_| {});
    real.add();
    let release = |number| {
        let parcel = real.dev.release(&real.state(), number, number as i64);
        assert_eq!(real.send(&parcel), (200, String::new()));
    };
    let ask = |change: Change| {
        let asked = shown_ask(real.book().count(), &change);
        let what = format!("POST /api/{APP}/changes");
        assert_eq!(real.text(&what, &real.owner(), asked.as_bytes()).0, 200);
    };
    (1..=3).for_each(release);
    let mut phones: Vec<Phone> = (0..20)
        .map(|at| Phone::new(&real, &format!("phone {at}")))
        .collect();
    let mut all = |wanted: &dyn Fn(&[u8]) -> u64| {
        for phone in &mut phones {
            assert_eq!(phone.looks(&real), Some(wanted(&phone.channels.chance)));
        }
    };
    all(&|_| 3);

    // The next one goes to a part of them. Whoever has it already keeps it when that part gets smaller.
    ask(Change::New {
        channel: "main".into(),
        shares: Shares::read("0, 100 after 7d").unwrap(),
        rule: Rule::all(),
        hours: None,
    });
    release(4);
    all(&|_| 3);
    let share = |share: &str| {
        ask(Change::Share {
            channel: "main".into(),
            shares: Shares::read(share).unwrap(),
            rule: Rule::all(),
            hours: None,
            at: None,
        });
    };
    let to = |most: u8| move |it: &[u8]| if is_in(it, 4, most) { 4 } else { 3 };
    share("10");
    all(&to(10));
    share("50");
    all(&to(50));
    share("10");
    all(&to(50));
    ask(Change::Stop("main".into()));
    all(&to(50));
    release(5);
    all(&to(50));
    share("100");
    all(&|_| 5);

    // `beta` has a newer one, and a channel that isn't there changes nothing.
    ask(Change::Channel("beta".into()));
    ask(Change::New {
        channel: "beta".into(),
        shares: Shares::read("100").unwrap(),
        rule: Rule::all(),
        hours: None,
    });
    release(6);
    all(&|_| 5);
    for (joined, has) in [("nobody", 5), ("beta", 6), ("main", 6)] {
        phones[0].channels.joined = Some(joined.into());
        assert_eq!(phones[0].looks(&real), Some(has), "{joined}");
    }
}

/// The table "Who can do what" in `docs/server.md`, line by line.
#[test]
fn who_can_do_what() {
    let real = real("who", |_| {});
    let change = new_app(APP, real.dev.key.clone(), real.dev.second.clone()).encode();
    let app = format!("/api/{APP}");
    let add = |permission: &str| {
        real.text(&format!("POST {app}"), permission, change.as_bytes())
            .0
    };
    assert_eq!(add(""), 401);
    assert_eq!(add(&real.key()), 401);
    assert_eq!(add(&real.owner()), 200);
    // The same again changes nothing, and other keys never take their place.
    assert_eq!(add(&real.owner()), 200);
    let other = new_app(APP, real.dev.key.clone(), real.dev.key.public.clone()).encode();
    let said = real.text(&format!("POST {app}"), &real.owner(), other.as_bytes());
    assert_eq!(
        said,
        (422, "in.example is here already, with other keys\n".into())
    );

    let first = real.dev.release(&real.state(), 1, 1);
    let (file, bytes) = first.parts.iter().next().unwrap();
    let Part::File(file) = file else { panic!() };
    let put = format!("PUT {app}/files/{file}");
    assert_eq!(real.text(&put, "", bytes).0, 401);
    assert_eq!(real.send(&first), (200, String::new()));
    let second = real.dev.release(&real.state(), 2, 2);
    assert_eq!(real.send(&second), (200, String::new()));
    let stop = shown_ask(3, &Change::Stop("main".into()));
    let paper = second.parts.keys().last().unwrap();
    let Part::Paper(paper) = paper else { panic!() };
    let short = can(&real.dev.key).short_name();

    let everybody = String::new();
    let (with_key, with_login) = (real.key(), real.owner());
    // Everybody, the key, the login.
    for (what, body, wanted) in [
        (format!("GET /files/{file}"), "", [200, 200, 200]),
        (
            format!("GET /{APP}/main/{short}/0.list"),
            "",
            [200, 200, 200],
        ),
        (format!("GET {app}"), "", [401, 200, 200]),
        (format!("GET {app}/papers/{paper}"), "", [401, 200, 200]),
        (format!("POST {app}/lacks"), "", [401, 200, 200]),
        (format!("POST {app}/releases"), "x", [401, 401, 401]),
        // The key alone changes no channel.
        (format!("POST {app}/changes"), &stop, [401, 401, 200]),
    ] {
        let had: Vec<u16> = [&everybody, &with_key, &with_login]
            .map(|it| real.ask(&what, it, body.as_bytes()).0)
            .to_vec();
        assert_eq!(had, wanted, "{what}");
    }

    // The key of another app, one that isn't valid any more or for too long, and the signature of something else.
    let get = format!("GET {app}");
    let now = clock();
    for bad in [
        real.key_for("in.other", now + 60),
        real.key_for(APP, now - 1),
        real.key_for(APP, now + 3600),
        "Authorization: Drip-Key 1.2\r\n".into(),
        "Authorization: Drip-Key\r\n".into(),
        "Authorization: Basic b3duZXI6eA==\r\n".into(),
    ] {
        assert_eq!(real.ask(&get, &bad, b"").0, 401, "{bad}");
    }

    // A wrong name and a wrong secret hear the same, to the letter.
    let (name, secret) = real.login.split_once(':').unwrap();
    let whole = |login: &str| {
        let mut stream = TcpStream::connect(real.running.address).unwrap();
        let head = format!("{get} HTTP/1.1\r\nAuthorization: Drip-Login {login}\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let mut all = String::new();
        stream.read_to_string(&mut all).unwrap();
        all
    };
    let wrong = whole(&format!("{name}:{}", "0".repeat(64)));
    assert!(wrong.starts_with("HTTP/1.1 401 "));
    for login in [
        format!("nobody:{secret}"),
        format!("nobody:{}", "0".repeat(64)),
        format!(":{secret}"),
        secret.into(),
        name.into(),
        String::new(),
    ] {
        assert_eq!(whole(&login), wrong, "{login}");
    }
    // One that was taken away counts no more, without a new start.
    let logins = Logins::new(&real._temp.0.join("home"));
    logins.remove("owner").unwrap();
    assert_eq!(real.ask(&get, &with_login, b"").0, 401);

    // Nothing secret is in what it wrote down, in what it keeps, or in a file that everybody can read.
    let said = real.said.lock().unwrap().join("\n");
    assert!(
        said.contains("release 2 1.1 by Ann") && said.contains("stop main by owner"),
        "{said}"
    );
    let key = with_key.trim().rsplit('.').next().unwrap().to_string();
    for hidden in [secret, &key, "Authorization", "Drip-"] {
        assert!(!said.contains(hidden), "{said}");
    }
    let again = logins.add("owner").unwrap();
    let path = real._temp.0.join("home/logins");
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains(again.split_once(':').unwrap().1)
    );
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_request_has_limits() {
    let real = real("limits", |it| {
        it.head = Duration::from_secs(1);
        it.body = Duration::from_secs(1);
        it.connections = 16;
    });
    real.add();
    let key = real.key();
    let put = format!("PUT /api/{APP}/files/{} HTTP/1.1\r\n", sha256(b"x"));
    // It's refused by what it says, before any of it comes.
    let large = format!("{put}{key}Content-Length: 5000000\r\n\r\n");
    assert_eq!(real.raw(large.as_bytes()).0, 413);
    // One without a permission doesn't get that far.
    let large = format!("{put}Content-Length: 5000000\r\n\r\n");
    assert_eq!(real.raw(large.as_bytes()).0, 401);
    let long = format!("GET /a HTTP/1.1\r\nA: {}\r\n\r\n", "a".repeat(20_000));
    assert_eq!(real.raw(long.as_bytes()).0, 431);
    assert_eq!(real.raw(b"\x16\x03\x01\r\n\r\n").0, 400);
    // A second request behind the first one is never looked at.
    let two = format!("{put}{key}Content-Length: 1\r\n\r\nxGET /api/{APP} HTTP/1.1\r\n\r\n");
    assert_eq!(real.raw(two.as_bytes()).0, 400);

    // Some that send a byte now and then, or say that more comes. They take all places, and then the places are free again.
    let begin = Instant::now();
    let full = Arc::new(AtomicBool::new(false));
    let slow = |first: String| {
        let (address, full) = (real.running.address, full.clone());
        thread::spawn(move || {
            // The question below can take the last place, and then this one comes again.
            while !full.load(Ordering::SeqCst) {
                let mut stream = TcpStream::connect(address).unwrap();
                let mut open = stream.write_all(first.as_bytes()).is_ok();
                while open {
                    thread::sleep(Duration::from_millis(50));
                    open = stream.write_all(b"a").is_ok();
                }
            }
        })
    };
    let all: Vec<_> = (0..16)
        .map(|at| match at % 2 {
            0 => slow("GET /".into()),
            _ => slow(format!("{put}{key}Content-Length: 1000\r\n\r\n")),
        })
        .collect();
    // Once all of them are here, others are turned away. That answer can get lost, when a question comes after the door was closed.
    while real.ask("GET /a", "", b"").0 == 404 {
        assert!(
            begin.elapsed() < Duration::from_secs(15),
            "nobody was turned away"
        );
    }
    full.store(true, Ordering::SeqCst);
    while real.ask("GET /a", "", b"").0 != 404 {
        assert!(
            begin.elapsed() < Duration::from_secs(25),
            "no place got free"
        );
        thread::sleep(Duration::from_millis(50));
    }
    all.into_iter().for_each(|it| it.join().unwrap());

    // Paths that lead somewhere else.
    std::fs::write(real._temp.0.join("home/store/secret"), "secret").unwrap();
    for path in [
        "/../logins",
        "/files/../../logins",
        "/files/..%2f..%2flogins",
        "/secret",
        "/files/secret",
        "/apps/in.example/state",
        "//etc/passwd",
        "/in.example/main/../../apps/in.example/state",
        "/tmp",
        "/files/",
        "/in.example/main/x/0.list",
        "/api/../apps",
        "/api/in.example/papers/../state",
        "/in.example/apps/0000000000000000/0.list",
    ] {
        let (status, body) = real.ask(&format!("GET {path}"), &key, b"");
        assert!(
            matches!(status, 400 | 404),
            "{path}: {status} {}",
            String::from_utf8_lossy(&body)
        );
    }
}

/// Whoever can't be checked hears that, and not that something is wrong with them.
#[test]
fn only_so_many_signatures_are_checked_at_once() {
    let gate = Gate::new(2, QUEUE);
    let first = gate.enter().unwrap();
    let second = gate.enter().unwrap();
    thread::scope(|scope| {
        let third = scope.spawn(|| gate.enter().is_some());
        thread::sleep(Duration::from_millis(50));
        assert!(!third.is_finished());
        drop(first);
        assert!(third.join().unwrap());
    });
    let _third = gate.enter().unwrap();
    assert!(gate.enter().is_none());
    drop(second);
    assert!(gate.enter().is_some());
}

#[test]
fn settings_are_read_or_say_what_is_wrong() {
    let temp = Temp::new("settings");
    let home = temp.0.join("home");
    let why = Settings::read(&home).unwrap_err();
    assert!(
        why.contains("isn't the folder of a server\n  Fix: `drip-server new "),
        "{why}"
    );
    new(&home).unwrap();
    // The comments in the new file say what counts without it.
    let first = std::fs::read_to_string(home.join("settings")).unwrap();
    let written: String = first
        .lines()
        .skip(1)
        .map(|it| format!("{}\n", &it[2..]))
        .collect();
    let plain = format!("{:?}", Settings::read(&home).unwrap());
    std::fs::write(home.join("settings"), written).unwrap();
    assert_eq!(format!("{:?}", Settings::read(&home).unwrap()), plain);
    // And so does the table in the document.
    let table = include_str!("../../../docs/server.md");
    for line in first.lines().skip(1) {
        let (name, value) = line[2..].split_once(' ').unwrap();
        assert!(
            table.contains(&format!("| `{name}` | `{value}` |")),
            "{line}"
        );
    }
    // Without HTTPS only where nobody else gets.
    for (listen, good) in [("127.0.0.1:80", true), ("0.0.0.0:80", false)] {
        let text = format!("https off\nlisten {listen}\n");
        std::fs::write(home.join("settings"), text).unwrap();
        assert_eq!(Settings::read(&home).is_ok(), good, "{listen}");
    }
    for bad in [
        "listen",
        "listen 80",
        "connections 0",
        "connections x",
        "head 5",
        "log yes",
        "color red",
        "dashboard yes",
        "https no",
        "session 91d",
        "store",
    ] {
        std::fs::write(home.join("settings"), format!("\n{bad}\n")).unwrap();
        let why = Settings::read(&home).unwrap_err();
        assert!(why.contains("settings:2: "), "{bad}: {why}");
    }
}

/// Server and phone agree on every single rule in the shared table.
#[test]
fn shared_table_of_rules_on_server_and_phone() {
    let real = real("rules-table", |_| {});
    real.add();
    let release = |number| {
        let parcel = real.dev.release(&real.state(), number, number as i64);
        assert_eq!(real.send(&parcel), (200, String::new()));
    };
    (1..=3).for_each(release);
    let table = include_str!("../../drip-engine/src/release/rule_cases.txt");
    let mut current: Option<Rule> = None;
    let mut next_release = 4u64;
    let mut checked = 0usize;
    for (line_no, raw) in table.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("rule ") {
            let (input, canonical) = rest.split_once('|').unwrap();
            let (input, canonical) = (input.trim(), canonical.trim());
            let parsed = Rule::parse(input)
                .unwrap_or_else(|e| panic!("line {}: `{input}` failed: {e}", line_no + 1));
            assert_eq!(parsed.to_string(), canonical, "line {}", line_no + 1);
            if !parsed.is_empty() {
                // Server accepts the rule in a Change, round-trips through log encoding, and writes `.next`.
                let change = Change::Give {
                    channel: "main".into(),
                    release: 3,
                    shares: Shares::all(),
                    rule: parsed.clone(),
                    hours: None,
                    at: None,
                };
                assert_eq!(Change::decode(&change.encode()), Some(change.clone()));
                if next_release == 4 {
                    release(next_release);
                    next_release += 1;
                }
                let give = Change::Give {
                    channel: "main".into(),
                    release: 4,
                    shares: Shares::all(),
                    rule: parsed.clone(),
                    hours: None,
                    at: None,
                };
                // Put release 3 in `had` and release 4 in `.next` with this rule at 100%.
                let book = real.book();
                if book.state.channels["main"].at() == 4 {
                    let stop = Change::Stop("main".into());
                    let asked = shown_ask(book.count(), &stop);
                    assert_eq!(
                        real.text(
                            &format!("POST /api/{APP}/changes"),
                            &real.owner(),
                            asked.as_bytes()
                        )
                        .0,
                        200
                    );
                }
                let asked = shown_ask(real.book().count(), &give);
                assert_eq!(
                    real.text(
                        &format!("POST /api/{APP}/changes"),
                        &real.owner(),
                        asked.as_bytes()
                    )
                    .0,
                    200
                );
            }
            current = Some(parsed);
        } else if let Some(rest) = line
            .strip_prefix("bad ")
            .or_else(|| line.strip_prefix("unknown "))
        {
            assert!(
                Rule::parse(rest).is_err(),
                "line {}: server must refuse `{rest}`",
                line_no + 1
            );
            checked += 1;
        } else {
            let (want, rest) = line.split_once(' ').unwrap();
            let parts: Vec<&str> = rest.split(';').collect();
            let facts = Facts {
                android: parts[0].parse().unwrap(),
                language: parts[1].into(),
                cpu: parts[2].into(),
                maker: parts[3].into(),
                model: parts[4].into(),
                group: parts.get(5).copied().unwrap_or("").into(),
            };
            let rule = current.as_ref().unwrap();
            if !rule.is_empty() {
                let mut phone = Phone::new(&real, &format!("p-{checked}"));
                phone.channels.facts = facts;
                let expected = if want == "yes" { 4 } else { 3 };
                assert_eq!(
                    phone.looks(&real),
                    Some(expected),
                    "line {}: rule `{rule}` on server",
                    line_no + 1
                );
            }
            checked += 1;
        }
    }
    assert!(checked >= 50);
}

#[test]
fn rule_at_100_stays_in_next_warns_on_replace_reminds_and_rollback_clears() {
    let temp = Temp::new("rule-100");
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
    assert!(words::has(&st, &st.channels["main"]).contains("all phones with Android 12 or later"));
    assert!(words::behind_warning(&st, "main", &st.channels["main"], NOW + 29 * 86_400).is_none());

    // Replacing release 4 with release 5 for `maker acme` warns about phones of the old rule staying on release 3.
    let p5 = dev.release(&state(&keeper), 5, 5);
    for (part, bytes) in &p5.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    let acme = Rule::parse("maker acme").unwrap();
    let warn = words::replaced_warning(&st, "main", 5, false).unwrap();
    assert!(warn.contains("Android 12 or later"), "{warn}");
    assert!(warn.contains("release 4"), "{warn}");
    assert!(warn.contains("release 3"), "{warn}");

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
    // At day 30 from the FIRST ruled release (4), the reminder fires!
    let warn = words::behind_warning(&st, "main", &st.channels["main"], NOW + 30 * 86_400).unwrap();
    assert!(
        warn.contains("30 days") && warn.contains("release 3"),
        "{warn}"
    );

    // Replacing a ruled release with an unruled release at 10% must NOT clear the reminder:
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
    let warn = words::behind_warning(&st, "main", &st.channels["main"], NOW + 30 * 86_400).unwrap();
    assert!(
        warn.contains("30 days") && warn.contains("release 3"),
        "{warn}"
    );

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
    assert!(words::behind_warning(&st, "main", &st.channels["main"], NOW + 60 * 86_400).is_none());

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
fn sending_with_rollout_over_http_needs_login_and_is_atomic() {
    let real = real("send-with", |_| {});
    real.add();
    for number in 1..=2 {
        let parcel = real.dev.release(&real.state(), number, number as i64);
        assert_eq!(real.send(&parcel), (200, String::new()));
    }
    let p3 = real.dev.release(&real.state(), 3, 3);
    for (part, bytes) in &p3.parts {
        let path = match part {
            Part::File(n) => format!("PUT /api/{APP}/files/{n}"),
            Part::Paper(n) => format!("PUT /api/{APP}/papers/{n}"),
        };
        assert_eq!(real.text(&path, &real.owner(), bytes).0, 200);
    }
    let rollout = Rollout {
        shares: Shares::read("100").unwrap(),
        rule: Rule::parse("android 12.., maker acme").unwrap(),
        hours: None,
        at: None,
    };
    let body = encode_release_with(&rollout, &p3.signed);
    // Without login it is refused.
    assert_eq!(
        real.text(&format!("POST /api/{APP}/releases/with"), "", &body)
            .0,
        401
    );
    // With login it lands in one change.
    let before = real.book().count();
    assert_eq!(
        real.text(
            &format!("POST /api/{APP}/releases/with"),
            &real.owner(),
            &body
        ),
        (200, String::new())
    );
    assert_eq!(real.book().count(), before + 1);
    let mut matching = Phone::new(&real, "fit");
    matching.channels.facts = Facts {
        android: 13,
        maker: "Acme".into(),
        ..Facts::default()
    };
    let mut other = Phone::new(&real, "nope");
    other.channels.facts = Facts {
        android: 11,
        maker: "Acme".into(),
        ..Facts::default()
    };
    assert_eq!(matching.looks(&real), Some(3));
    assert_eq!(other.looks(&real), Some(2));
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
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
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

    // Review point 2 & 3 (second review):
    // - `--cancel` on a waiting share change for an already-going release must NOT claim "no phone has it".
    // - A second `--at` (via Give or Share) names the waiting release and moment it replaces.
    // - `--stop` when nothing is in `.next` and a release is waiting names both `--cancel` and stopping the live release.
    let mut after_cancel = state(&keeper);
    let before_cancel = after_cancel.clone();
    after_cancel
        .apply(&Change::Cancel("main".into()), now.load(Ordering::SeqCst))
        .unwrap();
    let cancel_will = words::will(
        &before_cancel,
        &after_cancel,
        "main",
        &Change::Cancel("main".into()),
    );
    let cancel_phones = words::phones(
        &before_cancel,
        &after_cancel,
        "main",
        &Change::Cancel("main".into()),
    );
    assert!(
        cancel_will.contains("takes back the scheduled change for release 3")
            && cancel_will.contains("phones that already have it keep it")
            && !cancel_will.contains("no phone has it"),
        "{cancel_will}"
    );
    assert!(
        cancel_phones.contains("scheduled change for release 3 hasn't begun yet"),
        "{cancel_phones}"
    );
    let replace_at = Change::Share {
        channel: "main".into(),
        shares: Shares::read("80").unwrap(),
        rule: Rule::all(),
        hours: None,
        at: Some(sched_at + 1800),
    };
    let mut after_replace = before_cancel.clone();
    after_replace
        .apply(&replace_at, now.load(Ordering::SeqCst))
        .unwrap();
    let replace_will = words::will(&before_cancel, &after_replace, "main", &replace_at);
    assert!(
        replace_will.contains("replaces waiting release 3")
            && replace_will.contains("was going to begin on"),
        "{replace_will}"
    );

    // Review point 1: stopping release 3 MUST also clear the waiting share/plan for release 3!
    let before_stop = state(&keeper);
    let mut after_stop = before_stop.clone();
    after_stop
        .apply(&Change::Stop("main".into()), now.load(Ordering::SeqCst))
        .unwrap();
    let said = words::will(
        &before_stop,
        &after_stop,
        "main",
        &Change::Stop("main".into()),
    );
    assert!(
        said.contains("takes back the scheduled change for release 3"),
        "{said}"
    );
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
    let before_stop = state(&keeper);
    let mut after_stop = before_stop.clone();
    after_stop
        .apply(&Change::Stop("main".into()), now.load(Ordering::SeqCst))
        .unwrap();
    let said = words::will(
        &before_stop,
        &after_stop,
        "main",
        &Change::Stop("main".into()),
    );
    assert!(
        said.contains("Release 4 still begins on") && said.contains("--cancel"),
        "{said}"
    );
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
    use crate::time::civil_to_unix;
    let temp = Temp::new("steps-hours");
    // Friday 2026-12-25 14:00 +05:30 = 08:30 UTC.
    let fri_14_ist = civil_to_unix(2026, 12, 25, 8, 30).unwrap();
    let now = Arc::new(AtomicU64::new(fri_14_ist));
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
    // Always shows the offset in defaults too (Review point 4).
    assert!(
        words::new_ones(&state(&keeper)).contains("steps mon-fri 9-17 +05:30"),
        "{}",
        words::new_ones(&state(&keeper))
    );
    let p3 = dev.release(&state(&keeper), 3, 3);
    dev.send(&keeper, &p3).unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Friday 20:00 +05:30 (6h later) is outside 9-17 -> does NOT step.
    now.store(fri_14_ist + 6 * 3600, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Server was down across Monday morning and returns Monday 18:00 +05:30 (12:30 UTC, outside 9-17).
    // Must NOT step outside working hours!
    let mon_18_ist = civil_to_unix(2026, 12, 28, 12, 30).unwrap();
    now.store(mon_18_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(10))));

    // Tuesday 09:00 +05:30 (03:30 UTC): now inside hours -> steps to 50%!
    let tue_09_ist = civil_to_unix(2026, 12, 29, 3, 30).unwrap();
    now.store(tue_09_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(50))));

    // Next step waits 1d FROM Tuesday 09:00 -> Tuesday 16:00 is still 50%, Wednesday 09:00 steps to 100%!
    now.store(tue_09_ist + 7 * 3600, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "next"), Some((3, Some(50))));
    let wed_09_ist = civil_to_unix(2026, 12, 30, 3, 30).unwrap();
    now.store(wed_09_ist, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert_eq!(shown(&keeper, "main", "list"), Some((3, None)));
    assert_eq!(shown(&keeper, "main", "next"), None);

    // `--at` begins on Sunday even with `mon-fri 9-17`, and `--stop` works at any hour (Sunday 03:00).
    let sun_02_ist = civil_to_unix(2027, 1, 2, 20, 30).unwrap(); // Sun 2027-01-03 02:00 +05:30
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
    let dev = quick_dev("Ann");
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
    let dev = quick_dev("Ann");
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
        .read(&format!("{APP}/main/{old_short}/0.list"))
        .unwrap()
        .expect("the older one still has its list");
    assert_eq!(old_served, r2_signed);
    assert_eq!(List::decode(&old_served[4 + 3..]).unwrap().number, 2);

    let new_served = keeper
        .store
        .read(&format!("{APP}/main/{new_short}/0.list"))
        .unwrap()
        .expect("the newer one has its list");
    assert_eq!(new_served, r4_signed);
    assert_eq!(List::for_phone(&new_served[4 + 3..]).unwrap().number, 4);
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

impl Real {
    pub(crate) fn send_preview(&self, parcel: &Parcel, ttl: u64) -> (u16, String) {
        self.send_preview_for(APP, parcel, ttl)
    }

    pub(crate) fn send_preview_for(&self, app: &str, parcel: &Parcel, ttl: u64) -> (u16, String) {
        for (part, bytes) in &parcel.parts {
            let path = match part {
                Part::File(name) => format!("PUT /api/{app}/files/{name}"),
                Part::Paper(name) => format!("PUT /api/{app}/papers/{name}"),
            };
            assert_eq!(self.text(&path, &self.owner(), bytes), (200, String::new()));
        }
        let body = encode_release_preview(ttl, &parcel.signed);
        self.text(
            &format!("POST /api/{app}/releases/preview"),
            &self.owner(),
            &body,
        )
    }
}

#[test]
fn preview_channel_expires_at_ttl_and_returns_410() {
    let temp = Temp::new("preview-ttl-410");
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

    let p2 = dev.preview_release(&state(&keeper), 2, 2, "login-fix");
    for (part, bytes) in &p2.parts {
        keeper.put(APP, *part, bytes).unwrap();
    }
    keeper.take_preview(APP, &p2.signed, 7 * 86_400).unwrap();

    let short = p2.list.made_for.clone();
    let home = temp.0.join("home");
    new(&home).unwrap();
    let logins = Logins::new(&home);
    let mut settings = Settings::new(&home);
    settings.listen = "127.0.0.1:0".parse().unwrap();
    settings.store = temp.0.clone();
    settings.https = false;
    let clock = now.clone();
    let server_keeper = Keeper {
        store: Box::new(Folder::new(&temp.0).unwrap()),
        now: Box::new(move || clock.load(Ordering::SeqCst)),
        seen: Mutex::default(),
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let running = start(server_keeper, logins, settings).unwrap();
    let addr = running.address;

    let get_with = |path: &str, extra: &str| {
        let mut stream = TcpStream::connect(addr).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let status: u16 = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, head.to_string(), body.to_string())
    };
    let get = |path: &str| get_with(path, "");

    // Active preview serves 200 with ETag on `.list` and 200 on landing page.
    let list_url = format!("/{APP}/preview/login-fix/{short}/0.list");
    let (list_status, list_head, _) = get(&list_url);
    assert_eq!(list_status, 200);
    let etag = list_head
        .lines()
        .find_map(|line| line.strip_prefix("ETag: "))
        .expect("preview .list must include ETag")
        .to_string();
    assert_eq!(
        get_with(&list_url, &format!("If-None-Match: {etag}\r\n")).0,
        304
    );
    let (status, head, body) = get(&format!("/{APP}/preview/login-fix"));
    assert_eq!(status, 200);
    assert!(head.contains("Cache-Control: no-store"), "{head}");
    assert!(
        head.contains("Content-Security-Policy: default-src 'none'"),
        "{head}"
    );
    assert!(!body.contains("<script"), "{body}");
    assert!(body.contains("in.example://preview/login-fix"), "{body}");
    assert!(body.contains("Ends on "), "{body}");

    // Unknown slug returns 404 on both `.list` and landing page.
    assert_eq!(
        get(&format!("/{APP}/preview/never-was/{short}/0.list")).0,
        404
    );
    let missing_page = get(&format!("/{APP}/preview/never-was"));
    assert_eq!(missing_page.0, 404);

    // Advance past TTL and run tick -> channel expires, files removed, `.list` returns 410 Gone
    // even when a phone sends its cached `If-None-Match`.
    now.store(NOW + 7 * 86_400 + 1, Ordering::SeqCst);
    keeper.tick().unwrap();
    assert!(!state(&keeper).channels.contains_key("preview/login-fix"));
    assert_eq!(get(&list_url).0, 410);
    assert_eq!(
        get_with(&list_url, &format!("If-None-Match: {etag}\r\n")).0,
        410
    );
    // Landing page for expired slug returns the EXACT same 404 body as a never-existed slug.
    let expired_page = get(&format!("/{APP}/preview/login-fix"));
    assert_eq!(expired_page.0, 404);
    assert_eq!(expired_page.2, missing_page.2);

    // Non-preview channel missing list returns 404, never 410.
    assert_eq!(get(&format!("/{APP}/main/{short}/99.list")).0, 404);
    running.stop();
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
        verify: quick(),
        tell: Box::new(|_| {}),
    };
    let dev = quick_dev("Ann");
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

#[test]
fn preview_channel_refuses_path_traversal_and_nested_slashes_and_handles_underscore_app() {
    let real = real("preview-hostile", |_| {});
    let under_app = "in.my_app";
    let add_under = new_app(under_app, real.dev.key.clone(), real.dev.second.clone()).encode();
    assert_eq!(
        real.text(
            &format!("POST /api/{under_app}"),
            &real.owner(),
            add_under.as_bytes()
        ),
        (200, String::new())
    );
    let r1 = {
        let module = module(1);
        let file = File {
            name: sha256(&module),
            size: module.len() as u32,
        };
        let mut list = List {
            app: under_app.into(),
            number: 1,
            made_at: NOW,
            key: real.dev.key.clone(),
            files: vec![file],
            ..can(&real.dev.key)
        };
        list.app = under_app.into();
        list.made_for = list.short_name();
        let bytes = list.encode().unwrap();
        let name = sha256(&bytes);
        let native = b"engine\n".to_vec();
        let native_name = sha256(&native);
        let slip = Slip {
            app: under_app.into(),
            number: 1,
            version: "1.0".into(),
            at: NOW,
            by: "Ann".into(),
            lists: vec![Listed {
                list: name,
                went: Went::Inside,
            }],
            build: Some((1, name, native_name)),
            ..Slip::default()
        };
        Parcel {
            parts: BTreeMap::from([
                (Part::File(file.name), module),
                (Part::Paper(name), bytes),
                (Part::Paper(native_name), native),
            ]),
            signed: (real.dev.sign)(slip.encode().as_bytes()),
            list,
        }
    };
    for (part, bytes) in &r1.parts {
        let path = match part {
            Part::File(n) => format!("PUT /api/{under_app}/files/{n}"),
            Part::Paper(n) => format!("PUT /api/{under_app}/papers/{n}"),
        };
        assert_eq!(real.text(&path, &real.owner(), bytes), (200, String::new()));
    }
    assert_eq!(
        real.text(&format!("POST /api/{under_app}/releases"), "", &r1.signed),
        (200, String::new())
    );
    let p2 = real
        .dev
        .preview_release_for(under_app, &real.book_of(under_app).state, 2, 2, "fix");
    assert_eq!(
        real.send_preview_for(under_app, &p2, 3600),
        (200, String::new())
    );

    // Landing page for app with `_` must NOT render a `<scheme>://` link, only the name to type.
    let (status, body) = real.text(&format!("GET /{under_app}/preview/fix"), "", &[]);
    assert_eq!(status, 200);
    assert!(!body.contains("://preview/"), "{body}");
    assert!(body.contains("preview/fix"), "{body}");

    // Hostile paths on HTTP must all return 400 or 404.
    let short = p2.list.made_for.clone();
    for bad in [
        format!("GET /{under_app}/preview//{short}/0.list"),
        format!("GET /{under_app}/preview/../{short}/0.list"),
        format!("GET /{under_app}/preview/x/y/{short}/0.list"),
        format!("GET /{under_app}/Preview/fix/{short}/0.list"),
        format!("GET /{under_app}/preview/{}/{short}/0.list", "a".repeat(31)),
        format!("GET /{under_app}/preview/a%20b/{short}/0.list"),
        format!("GET /{under_app}/preview/"),
        format!("GET /{under_app}/preview/Preview"),
        format!("GET /{under_app}/preview/{}", "a".repeat(31)),
    ] {
        let (code, _) = real.text(&bad, "", &[]);
        assert!(matches!(code, 400 | 404), "{bad} -> {code}");
    }

    // Counts accepts valid `preview/fix` channel and rejects bad preview channels.
    let good_counts = format!(
        "drip counts 1\nmsg 0123456789abcdef\napp {under_app}\nrelease 2\nchannel preview/fix\nday 2026-12-26\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
    );
    assert_eq!(
        real.text(
            &format!("POST /{under_app}/counts"),
            "",
            good_counts.as_bytes()
        )
        .0,
        200
    );
    for bad_ch in [
        "preview/",
        "preview//x",
        "preview/../x",
        "preview/x/y",
        "Preview/x",
        &format!("preview/{}", "a".repeat(31)),
        "preview/a%20b",
    ] {
        let bad_counts = format!(
            "drip counts 1\nmsg fedcba9876543210\napp {under_app}\nrelease 2\nchannel {bad_ch}\nday 2026-12-26\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
        );
        assert_eq!(
            real.text(
                &format!("POST /{under_app}/counts"),
                "",
                bad_counts.as_bytes()
            )
            .0,
            400,
            "counts must reject channel {bad_ch}"
        );
    }
}

#[test]
fn put_writes_prepacked_gz_with_immutable_cache_in_bucket() {
    use crate::s3::{Fake, bucket, is_real};
    if is_real() {
        return;
    }
    let fake = Fake::new();
    let real = real("prepacked-bucket", |settings| {
        let lines = bucket(&fake, &settings.home, "prepacked");
        std::fs::write(settings.home.join("settings"), lines).unwrap();
        let read = Settings::read(&settings.home).unwrap();
        settings.bucket = read.bucket;
    });
    real.add();
    let parcel = real.dev.release(&real.state(), 1, 1);
    let file = parcel.list.files[0].name;
    let plain = parcel.parts[&Part::File(file)].clone();
    assert_eq!(real.send(&parcel), (200, String::new()));

    // Bucket holds both plain `files/<sha>` and pre-packed `files/<sha>.gz` with immutable cache and no Content-Encoding.
    let (gz_key, gz_headers) = {
        let headers = fake.put_headers.lock().unwrap();
        let key = headers
            .keys()
            .find(|key| key.ends_with(&format!("/files/{file}.gz")))
            .expect("bucket must receive files/<sha>.gz")
            .clone();
        (key.clone(), headers[&key].clone())
    };
    assert_eq!(
        gz_headers.get("cache-control").map(String::as_str),
        Some("public, max-age=31536000, immutable")
    );
    assert_eq!(
        gz_headers.get("content-type").map(String::as_str),
        Some("application/octet-stream")
    );
    assert!(
        !gz_headers.contains_key("content-encoding"),
        "S3/CDNs must not get Content-Encoding on .gz: {gz_headers:?}"
    );
    let stored_gz = fake.files.lock().unwrap()[&gz_key].0.clone();
    assert!(stored_gz.len() < plain.len());
    assert_eq!(unpacked(&stored_gz), plain);

    // Serving `GET /files/<sha>.gz` returns raw `.gz` with immutable cache and NO `Content-Encoding: gzip`.
    let req =
        format!("GET /files/{file}.gz HTTP/1.1\r\nHost: x\r\nAccept-Encoding: identity\r\n\r\n");
    let mut stream = TcpStream::connect(real.running.address).unwrap();
    stream.write_all(req.as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head_text = std::str::from_utf8(&response[..split]).unwrap();
    let body = &response[split + 4..];
    assert!(head_text.starts_with("HTTP/1.1 200 OK\r\n"), "{head_text}");
    assert!(
        head_text.contains("Cache-Control: public, max-age=31536000, immutable\r\n"),
        "{head_text}"
    );
    assert!(
        !head_text.to_ascii_lowercase().contains("content-encoding:"),
        "must not emit Content-Encoding on .gz URL: {head_text}"
    );
    assert_eq!(body, stored_gz.as_slice());

    // Removing `.gz` from the store causes `GET /files/<sha>.gz` to return 404 (never packs on the fly)
    // and `GET /files/<sha>` with `Accept-Encoding: gzip` to fall back to plain without packing on the fly.
    fake.files.lock().unwrap().remove(&gz_key);
    assert_eq!(real.ask(&format!("GET /files/{file}.gz"), "", b"").0, 404);
    let (status, got_plain) = real.ask(
        &format!("GET /files/{file}"),
        "Accept-Encoding: gzip\r\n",
        b"",
    );
    assert_eq!((status, got_plain), (200, plain));
    assert!(
        !fake.files.lock().unwrap().contains_key(&gz_key),
        "request must never pack or write .gz on the fly"
    );
}

#[test]
fn etag_and_if_none_match_return_304_for_a_list_only() {
    let real = real("etag-304", |_| {});
    real.add();
    let p1 = real.dev.release(&real.state(), 1, 1);
    assert_eq!(real.send(&p1), (200, String::new()));
    let p2 = real.dev.release(&real.state(), 2, 2);
    assert_eq!(real.send(&p2), (200, String::new()));

    // Put release 3 on `.next` at 10% so `.next` exists alongside `.list`.
    let ask = |change: Change| {
        let asked = shown_ask(real.book().count(), &change);
        let what = format!("POST /api/{APP}/changes");
        assert_eq!(real.text(&what, &real.owner(), asked.as_bytes()).0, 200);
    };
    ask(Change::New {
        channel: "main".into(),
        shares: Shares::read("10").unwrap(),
        rule: Rule::all(),
        hours: None,
    });
    let p3 = real.dev.release(&real.state(), 3, 3);
    assert_eq!(real.send(&p3), (200, String::new()));

    let short = can(&real.dev.key).short_name();
    let raw_get = |path: &str, extra: &str| -> (u16, String, Vec<u8>) {
        let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n");
        let mut stream = TcpStream::connect(real.running.address).unwrap();
        stream.write_all(req.as_bytes()).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let split = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&response[..split]).unwrap().to_string();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head, response[split + 4..].to_vec())
    };

    // 1. `.list` returns 200 with quoted SHA-256 ETag.
    let list_path = format!("/{APP}/main/{short}/0.list");
    let (status, head, body) = raw_get(&list_path, "");
    let expected_etag = format!("\"{}\"", sha256(&body));
    assert_eq!(status, 200);
    assert!(
        head.contains(&format!("ETag: {expected_etag}\r\n")),
        "{head}"
    );

    // 2. Matching `If-None-Match` (strong or weak `W/`) returns 304 Not Modified with empty body.
    for inm in [expected_etag.clone(), format!("W/{expected_etag}")] {
        let (status, head, body) = raw_get(&list_path, &format!("If-None-Match: {inm}\r\n"));
        assert_eq!(status, 304, "{head}");
        assert!(body.is_empty(), "304 must have empty body");
        assert!(
            head.lines()
                .any(|line| line == format!("ETag: {expected_etag}")),
            "{head}"
        );
        assert!(
            head.lines().any(|line| line == "Cache-Control: no-cache"),
            "{head}"
        );
    }

    // 3. Stale `If-None-Match` returns 200 with full body.
    let stale = format!("\"{}\"", "0".repeat(64));
    let (status, _, body2) = raw_get(&list_path, &format!("If-None-Match: {stale}\r\n"));
    assert_eq!((status, body2), (200, body.clone()));

    // 4. `.next` NEVER emits an ETag and NEVER returns 304, even with matching SHA-256.
    let next_path = format!("/{APP}/main/{short}/0.next");
    let (status, head, next_body) = raw_get(&next_path, "");
    assert_eq!(status, 200);
    assert!(!head.to_ascii_lowercase().contains("etag:"), "{head}");
    let next_etag = format!("\"{}\"", sha256(&next_body));
    let (status, head, next_body2) =
        raw_get(&next_path, &format!("If-None-Match: {next_etag}\r\n"));
    assert_eq!((status, next_body2), (200, next_body));
    assert!(!head.to_ascii_lowercase().contains("etag:"), "{head}");

    // 5. `/<app>/switches` NEVER emits an ETag and NEVER returns 304.
    let sw_path = format!("/{APP}/switches");
    let (status, head, sw_body) = raw_get(&sw_path, "");
    assert_eq!(status, 200);
    assert!(!head.to_ascii_lowercase().contains("etag:"), "{head}");
    let sw_etag = format!("\"{}\"", sha256(&sw_body));
    let (status, _, sw_body2) = raw_get(&sw_path, &format!("If-None-Match: {sw_etag}\r\n"));
    assert_eq!((status, sw_body2), (200, sw_body));

    // 6. When release 3 promotes to 100% on `.list`, the old ETag gets 200 with the new list!
    ask(Change::Share {
        channel: "main".into(),
        shares: Shares::read("100").unwrap(),
        rule: Rule::all(),
        hours: None,
        at: None,
    });
    let (status, head, new_body) =
        raw_get(&list_path, &format!("If-None-Match: {expected_etag}\r\n"));
    assert_eq!(status, 200);
    assert_ne!(new_body, body);
    let new_etag = format!("\"{}\"", sha256(&new_body));
    assert!(head.contains(&format!("ETag: {new_etag}\r\n")), "{head}");
}

#[test]
fn malformed_or_duplicate_if_none_match_is_refused() {
    let real = real("bad-inm", |_| {});
    real.add();
    let p1 = real.dev.release(&real.state(), 1, 1);
    assert_eq!(real.send(&p1), (200, String::new()));
    let p2 = real.dev.release(&real.state(), 2, 2);
    assert_eq!(real.send(&p2), (200, String::new()));
    let short = can(&real.dev.key).short_name();
    let list_path = format!("/{APP}/main/{short}/0.list");

    let too_long = format!("If-None-Match: \"{}\"\r\n", "a".repeat(260));
    for bad in [
        "If-None-Match: \"a\"\r\nIf-None-Match: \"b\"\r\n",
        "If-None-Match:\r\n",
        "If-None-Match: not-quoted\r\n",
        "If-None-Match: \"bad\x01tag\"\r\n",
        &too_long,
    ] {
        let req = format!("GET {list_path} HTTP/1.1\r\nHost: x\r\n{bad}\r\n");
        assert_eq!(real.raw(req.as_bytes()).0, 400, "{bad}");
    }
}
