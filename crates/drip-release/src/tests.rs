use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use drip_code::{Module, encode};
use drip_engine::release::{Error, Feature, Field, Key, Kind, Look, Releases, Shape, Type};
use drip_fuzz::Rng;

use super::*;

#[path = "way_back_tests.rs"]
mod way_back_tests;

/// A folder that goes away at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("drip-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A module that holds only this number.
fn module(number: i64) -> Vec<u8> {
    encode(&Module {
        ints: vec![number],
        ..Module::default()
    })
}

fn effect(name: &str) -> Feature {
    Feature {
        kind: Kind::Effect,
        name: name.into(),
    }
}

fn gives(result: Type) -> Look {
    Look {
        inputs: vec![],
        result,
    }
}

/// Every plan in these tests is made at the same time.
const NOW: u64 = 1_800_000_000;

fn plan(
    builds: &[Build],
    now: &App,
    past: &[List],
    make: impl FnMut(&List) -> Result<Made, String>,
) -> Result<Plan, Vec<String>> {
    let mut make = make;
    super::plan(
        builds,
        now,
        past,
        &History::default(),
        NOW,
        &About::default(),
        |can, _| make(can),
    )
}

fn key(turn: u32, public: &[u8]) -> Key {
    Key {
        turn,
        public: public.into(),
    }
}

/// How many bytes this many modules have here.
fn weigh(modules: usize) -> usize {
    modules * module(1).len()
}

/// An app with HTTP. What is inside it is release `number`.
fn http(number: u64) -> App {
    let modules = [module(1), module(2)];
    let files = modules.iter().map(|bytes| File {
        name: sha256(bytes),
        size: bytes.len() as u32,
    });
    App {
        list: List {
            app: "in.vitap.mate".into(),
            number,
            key: key(0, b"first"),
            features: BTreeMap::from([(effect("http.Http.get"), gives(Type::Text))]),
            saved: BTreeMap::from([("app.dark".into(), Type::Bool)]),
            hosts: BTreeSet::from(["vtop.vitap.ac.in".into()]),
            permissions: BTreeSet::from(["INTERNET".into()]),
            files: files.collect(),
            ..List::default()
        },
        native: BTreeMap::from([
            ("engine".into(), sha256(b"engine")),
            ("http".into(), sha256(b"http")),
        ]),
    }
}

fn with_camera(mut app: App) -> App {
    app.list
        .features
        .insert(effect("camera.Camera.scan"), gives(Type::Text));
    app.list.permissions.insert("CAMERA".into());
    app.native.insert("camera".into(), sha256(b"camera"));
    app
}

fn build(number: u32, app: App) -> Build {
    Build {
        number,
        app,
        insides: vec![],
    }
}

/// Stands for the compiler: `if has camera.Camera.scan { .. } else { .. }` in the second of three modules.
fn scanner(can: &List) -> Result<Made, String> {
    let mut list = http(0).list;
    let has = can.features.contains_key(&effect("camera.Camera.scan"));
    if has {
        list.features
            .insert(effect("camera.Camera.scan"), gives(Type::Text));
        list.permissions.insert("CAMERA".into());
    }
    Ok(Made {
        list,
        modules: vec![module(1), module(if has { 10 } else { 11 }), module(3)],
        ..Made::default()
    })
}

/// The scripts that are inside `http` already.
fn unchanged(_: &List) -> Result<Made, String> {
    Ok(Made {
        list: http(0).list,
        modules: vec![module(1), module(2)],
        ..Made::default()
    })
}

fn sent(plan: &Plan) -> Vec<List> {
    let groups = plan.groups.iter().filter_map(|group| match &group.way {
        Way::Air(release) => Some(release.list.clone()),
        _ => None,
    });
    groups.collect()
}

#[test]
fn each_build_gets_the_release_that_fits() {
    let builds = [
        build(40, http(1)),
        build(41, http(2)),
        build(42, with_camera(http(3))),
    ];
    let now = with_camera(http(0));
    let mut compiled = 0;
    let plan = plan(&builds, &now, &[], |can| {
        compiled += 1;
        scanner(can)
    });
    let plan = plan.unwrap();
    // 40 and 41 can do the same and share one.
    assert_eq!(compiled, 2);
    assert_eq!(
        plan.to_string(),
        format!(
            "Release 4, version 42.1\n\
         Over the air to builds 40, 41: 3 files, {three} bytes\n\
         Over the air to build 42: 3 files, {three} bytes\n\
         No new web addresses\n",
            three = weigh(3)
        )
    );
    // The release for 42 is refused by 41, and the other one has no trace of the camera.
    let [Way::Air(small), Way::Air(large)] = [&plan.groups[0].way, &plan.groups[1].way] else {
        panic!("{plan}");
    };
    let old = &builds[1].app.list;
    let take = |list| accept(old, old, &old.key, Signer::First, list);
    assert_eq!(take(&small.list), Ok(()));
    assert!(matches!(take(&large.list), Err(Error::Lacks(lacks)) if lacks.len() == 2));
    // And the one for 41 by 42, although it could run it.
    let new = &builds[2].app.list;
    let other = accept(new, new, &new.key, Signer::First, &small.list);
    assert_eq!(other, Err(Error::OtherBuild(old.short_name())));
    assert_eq!(small.list.made_at, NOW);
    assert!(!small.list.permissions.contains("CAMERA"));

    // Once that is sent, nothing is left to do.
    let past = sent(&plan);
    let again = self::plan(&builds, &now, &past, scanner).unwrap();
    assert_eq!(
        again.to_string(),
        "Nothing has changed since the last release\n"
    );
    // A new build with the camera, which holds the last release, changes nothing for the older ones.
    let mut newest = with_camera(http(4));
    newest.list.files.clone_from(&large.list.files);
    let builds = [&builds[..], &[build(43, newest)]].concat();
    let again = self::plan(&builds, &now, &past, scanner).unwrap();
    assert!(again.groups.iter().all(|group| group.way == Way::Nothing));
}

#[test]
fn the_store_is_only_for_what_needs_it() {
    let builds = [build(40, http(1)), build(41, http(2))];
    let message = |now: &App, make: fn(&List) -> Result<Made, String>| {
        plan(&builds, now, &[], make).unwrap().to_string()
    };
    // Only scripts.
    assert_eq!(
        message(&http(0), scanner),
        format!(
            "Release 3, version 41.1\n\
         Over the air to builds 40, 41: 3 files, {three} bytes\n\
         No new web addresses\n",
            three = weigh(3)
        )
    );
    assert_eq!(
        message(&http(0), unchanged),
        "Nothing has changed since the last release\n"
    );
    // A repair inside a native half.
    let mut repaired = http(0);
    repaired
        .native
        .insert("http".into(), sha256(b"http, repaired"));
    assert_eq!(
        message(&repaired, unchanged),
        "Release 3, version 42.0\n\
         Nothing new for builds 40, 41\n\
         The store needs build 42:\n  \
           the native half of http changed\n\
         No new web addresses\n"
    );
    let mut engine = http(0);
    engine.native.insert("engine".into(), sha256(b"newer"));
    let engine_only = plan(&builds, &engine, &[], unchanged).unwrap();
    assert!(engine_only.store.is_none());
    assert!(engine_only.newer_engine);
    assert_eq!(
        engine_only.to_string(),
        "Nothing has changed since the last release\n\
         A new app for the store would bring the newer engine\n"
    );
    let engine_ota = plan(&builds, &engine, &[], scanner).unwrap();
    assert!(engine_ota.store.is_none());
    assert!(engine_ota.newer_engine);
    assert_eq!(
        engine_ota.to_string(),
        format!(
            "Release 3, version 41.1\n\
         Over the air to builds 40, 41: 3 files, {three} bytes\n\
         No new web addresses\n\
         A new app for the store would bring the newer engine\n",
            three = weigh(3)
        )
    );
    // An engine with a new look field still ships over the air when the app does not use it,
    // and requires a store build when the app does use it.
    let mut newer_engine = http(0);
    newer_engine.list.features.insert(
        Feature {
            kind: Kind::Engine,
            name: "look blur".into(),
        },
        Look::empty(),
    );
    let unused = plan(&builds, &newer_engine, &[], scanner).unwrap();
    assert!(unused.store.is_none());
    assert!(unused.newer_engine);
    let uses_blur = |can: &List| {
        let mut made = scanner(can)?;
        made.list.features.insert(
            Feature {
                kind: Kind::Engine,
                name: "look blur".into(),
            },
            Look::empty(),
        );
        Ok(made)
    };
    let used = plan(&builds, &newer_engine, &[], uses_blur).unwrap();
    assert!(used.store.is_some());
    assert!(!used.newer_engine);
    assert!(used.to_string().contains("the look `blur` is missing"));
    // Both at once.
    assert_eq!(
        message(&with_camera(http(0)), scanner),
        format!(
            "Release 3, version 42.0\n\
         Over the air to builds 40, 41: 3 files, {three} bytes\n\
         The store needs build 42:\n  \
           the native half of camera is new\n  \
           the effect camera.Camera.scan is new\n  \
           the permission CAMERA is new\n\
         No new web addresses\n",
            three = weigh(3)
        )
    );
    // A native function with another look, and one that is gone.
    let mut changed = http(0);
    changed
        .list
        .features
        .insert(effect("http.Http.get"), gives(Type::Int));
    changed.list.permissions.clear();
    let why = differences(&http(0), &changed, &BTreeMap::new());
    let gone = "the permission INTERNET is gone";
    assert_eq!(why, ["the effect http.Http.get looks different", gone]);
    // The first build of all.
    let first = plan(&[], &http(0), &[], unchanged).unwrap();
    assert_eq!(
        first.to_string(),
        "Release 1, version 1.0\n\
         The store needs build 1:\n  \
           no build is in the store yet\n\
         New web addresses that the app may ask:\n  \
           vtop.vitap.ac.in\n"
    );
}

#[test]
fn a_new_permission_never_goes_over_the_air() {
    let builds = [build(41, http(2))];
    let make = |_: &List| {
        let mut made = scanner(&http(0).list)?;
        made.list.permissions.insert("CONTACTS".into());
        Ok(made)
    };
    let mut now = http(0);
    now.list.permissions.insert("CONTACTS".into());
    let plan = plan(&builds, &now, &[], make).unwrap();
    assert_eq!(
        plan.to_string(),
        "Release 3, version 42.0\n\
         Only with an app from the store for build 41:\n  \
           the permission CONTACTS is missing\n\
         The store needs build 42:\n  \
           the permission CONTACTS is new\n\
         No new web addresses\n"
    );
    // Scripts that need it, in an app that doesn't ask for it.
    let refused = self::plan(&builds, &http(0), &[], make).unwrap();
    assert!(refused.store.is_none());
    assert!(matches!(refused.groups[0].way, Way::Store(_)));
    let mut engine = http(0);
    engine.native.clear();
    assert_eq!(
        self::plan(&builds, &engine, &[], make),
        Err(vec![
            "in the new build the permission CONTACTS is missing".into()
        ])
    );
}

#[test]
fn new_web_addresses_are_always_named() {
    let builds = [build(40, http(1)), build(42, with_camera(http(3)))];
    let make = |can: &List| {
        let mut made = scanner(can)?;
        made.list.hosts.insert("a.example.com".into());
        if can.permissions.contains("CAMERA") {
            made.list.hosts.insert("b.example.com".into());
        }
        Ok(made)
    };
    let now = with_camera(http(0));
    let first = plan(&builds, &now, &[], make).unwrap();
    assert!(
        first.to_string().ends_with(
            "New web addresses that the app may ask:\n  a.example.com\n  b.example.com\n"
        )
    );
    // They are known now, but a new kind of build that hears of them for the first time names them again.
    let past = sent(&first);
    assert!(
        plan(&builds, &now, &past, make)
            .unwrap()
            .new_hosts
            .is_empty()
    );
    let mut other = http(1);
    other.list.features.clear();
    let builds = [&builds[..], &[build(39, other)]].concat();
    let make = |can: &List| {
        let mut made = make(can)?;
        made.list
            .features
            .retain(|feature, _| can.features.contains_key(feature));
        Ok(made)
    };
    let hosts = plan(&builds, &now, &past, make).unwrap().new_hosts;
    assert_eq!(hosts, BTreeSet::from(["a.example.com".into()]));
}

#[test]
fn a_wrong_change_of_a_saved_type_stops_everything() {
    let builds = [build(41, http(2))];
    let saves = |ty: Option<Type>| {
        move |can: &List| {
            let mut made = scanner(can)?;
            made.list.saved.clear();
            made.list
                .saved
                .extend(ty.clone().map(|ty| ("app.dark".into(), ty)));
            Ok(made)
        }
    };
    let why = "saved app.dark: it has another type, unlike in release 2. Give the new value a new name, and make it from the old one: `was dark: bool => ..`";
    let wrong = plan(&builds, &http(0), &[], saves(Some(Type::Int)));
    assert_eq!(wrong, Err(vec![why.into()]));
    assert!(plan(&builds, &http(0), &[], saves(Some(Type::Bool))).is_ok());

    // It was gone for a while. The phone may still have the old value.
    let gone = plan(&builds, &http(0), &[], saves(None)).unwrap();
    let back = plan(&builds, &http(0), &sent(&gone), saves(Some(Type::Int)));
    assert_eq!(back, Err(vec![why.into()]));
}

#[test]
fn a_bad_module_is_not_sent() {
    let builds = [build(41, http(2))];
    let with = |bytes: Vec<u8>| {
        let make = |can: &List| {
            let mut made = scanner(can)?;
            made.modules.push(bytes.clone());
            Ok(made)
        };
        plan(&builds, &http(0), &[], make).unwrap_err()
    };
    assert_eq!(
        with(vec![]),
        ["module 3 can't be sent: the bytes end too early"]
    );
    let large = vec![0; MAX_FILE as usize + 1];
    assert_eq!(with(large), ["module 3 can't be sent: it's too large"]);
    let failed = plan(&builds, &http(0), &[], |_| Err("line 3 is wrong".into()));
    assert_eq!(failed, Err(vec!["line 3 is wrong".into()]));
    let mut other = http(0);
    other.list.app = "com.other".into();
    assert!(plan(&builds, &other, &[], scanner).is_err());
}

/// Few names and few types, so that lists often have something in common.
fn random_list(rng: &mut Rng) -> List {
    let mut list = List {
        app: "in.vitap.mate".into(),
        key: key(0, b"first"),
        ..List::default()
    };
    // Half of what follows is always the same, or else two lists would never fit.
    let odd = |rng: &mut Rng| rng.percent(12);
    let field = |name: &str, ty, default| Field {
        name: name.into(),
        ty,
        default,
    };
    let named = |name: &str| Type::Named(name.into());
    let ty = if odd(rng) { Type::Int } else { Type::Text };
    let mut fields = vec![
        field("url", ty, false),
        field("next", named("Page"), odd(rng)),
    ];
    if odd(rng) {
        fields.reverse();
    }
    list.types.insert("Page".into(), Shape::Record(fields));
    let mut fields = Vec::new();
    for name in ["name", "seen", "count"] {
        if !odd(rng) {
            let ty = if odd(rng) { Type::Int } else { Type::Text };
            fields.push(field(name, ty, !odd(rng)));
        }
    }
    list.types.insert("Course".into(), Shape::Record(fields));
    let cases = if odd(rng) {
        vec![]
    } else {
        vec![("Safe".into(), vec![Type::Num])]
    };
    list.types.insert("Standing".into(), Shape::Enum(cases));
    for name in [
        "http.Http.get",
        "http.Http.post",
        "camera.Camera.scan",
        "Clock.wait",
    ] {
        if rng.percent(60) {
            let result = if odd(rng) { Type::Nil } else { named("Page") };
            list.features.insert(effect(name), gives(result));
        }
    }
    for permission in ["INTERNET", "CAMERA"] {
        if rng.percent(60) {
            list.permissions.insert(permission.into());
        }
    }
    for (name, ty) in [
        ("app.course", Type::List(named("Course").into())),
        ("app.standing", named("Standing")),
        ("app.dark", Type::Bool),
    ] {
        if rng.percent(60) {
            let ty = if odd(rng) { Type::Opt(ty.into()) } else { ty };
            list.saved.insert(name.into(), ty);
        }
    }
    if odd(rng) {
        list.hosts.insert("a.example.com".into());
    }
    list
}

/// A build with everything that `random_list` can ask for, or nearly.
fn random_build(rng: &mut Rng) -> App {
    let mut list = random_list(rng);
    for _ in 0..rng.below(4) {
        let more = random_list(rng);
        list.features.extend(more.features);
        list.permissions.extend(more.permissions);
    }
    list.number = 1;
    let native = BTreeMap::new();
    App { list, native }
}

/// Only in tests: the signature is a sum that anyone can make.
fn pretend_sign(list: &[u8]) -> Vec<u8> {
    sha256(list).0.into()
}

fn on_phone(folder: &Folder, inside: &List) -> Releases {
    let verify = |key: &[u8], list: &[u8], signature: &[u8]| {
        key == b"first" && pretend_sign(list) == signature
    };
    Releases::start(&folder.0, inside.clone(), vec![], Box::new(verify))
        .unwrap()
        .0
}

fn offer(phone: &mut Releases, release: &Release) -> Result<(), Error> {
    let list = release.list.encode().unwrap();
    let missing = phone.offer(&join(&pretend_sign(&list), &list))?;
    for file in missing {
        phone.file(&release.modules[&file.name])?;
    }
    Ok(())
}

/// What the computer calls fine, the phone takes, and what the computer refuses, the phone refuses.
#[test]
fn computer_and_phone_agree() {
    let (fine, refused, only_computer) = (
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    );
    let case = |seed: u64| {
        let mut rng = Rng::new(seed);
        let app = random_build(&mut rng);
        let builds = [build(1, app.clone())];
        let make = |rng: &mut Rng, number| Made {
            list: random_list(rng),
            modules: vec![module(number)],
            ..Made::default()
        };
        let agree = |past: &[List], running: &List, made: Made, phone: Option<&mut Releases>| {
            let number = past.last().map_or(1, |list| list.number) + 1;
            let about = List {
                app: app.list.app.clone(),
                number,
                made_for: app.list.short_name(),
                made_at: NOW,
                key: app.list.key.clone(),
                ..List::default()
            };
            let release = Release::new(made.clone(), about).unwrap();
            let plan = plan(&builds, &app, past, |_| Ok(made.clone()));
            let computer =
                matches!(&plan, Ok(plan) if plan.groups[0].way == Way::Air(release.clone().into()));
            let answer = match phone {
                Some(phone) => offer(phone, &release),
                None => accept(
                    &app.list,
                    running,
                    &app.list.key,
                    Signer::First,
                    &release.list,
                ),
            };
            if computer {
                assert_eq!(answer, Ok(()), "{plan:?}");
                fine.fetch_add(1, Ordering::Relaxed);
            } else if answer.is_err() {
                refused.fetch_add(1, Ordering::Relaxed);
            } else {
                // The computer knows every release there ever was, and the phone only the one that runs.
                assert!(
                    !saved_changes(&app.list, &release.list).is_empty(),
                    "{plan:?}"
                );
                assert!(saved_changes(running, &release.list).is_empty());
                only_computer.fetch_add(1, Ordering::Relaxed);
            }
            computer.then_some(release)
        };
        // The first ones go through the whole phone, with real files.
        let folder = (seed < 400).then(|| Folder::new(&format!("agree-{seed}")));
        let mut phone = folder.as_ref().map(|folder| on_phone(folder, &app.list));
        let first = make(&mut rng, 5);
        let Some(first) = agree(&[], &app.list, first, phone.as_mut()) else {
            return;
        };
        if let Some(folder) = &folder {
            phone.take().unwrap().finish().unwrap();
            phone = Some(on_phone(folder, &app.list));
            phone.as_mut().unwrap().shown().unwrap();
        }
        let past = [first.list.clone()];
        agree(&past, &first.list, make(&mut rng, 6), phone.as_mut());
    };
    thread::scope(|scope| {
        for part in 0..4 {
            let case = &case;
            scope.spawn(move || (0..20_000).skip(part).step_by(4).for_each(case));
        }
    });
    let counts = [fine, refused, only_computer].map(AtomicUsize::into_inner);
    println!("fine, refused, refused by the computer only: {counts:?}");
    assert!(counts.iter().all(|count| *count > 100), "{counts:?}");
}

/// The same app as it would be with this first key.
fn signed_with(mut app: App, turn: u32, keys: &Keys) -> App {
    app.list.key = key(turn, &keys.first_public().unwrap());
    app
}

#[test]
fn a_signature_by_openssl_is_right_and_one_changed_bit_is_not() {
    let project = Folder::new("sign");
    let keys = Keys::new(&project.0);
    assert!(keys.first_public().is_err());
    keys.make_unprotected().unwrap();
    let builds = [
        build(40, signed_with(http(1), 0, &keys)),
        build(42, signed_with(with_camera(http(3)), 0, &keys)),
    ];
    let now = signed_with(with_camera(http(0)), 0, &keys);
    let plan = plan(&builds, &now, &[], scanner).unwrap();
    let signed = plan.sign(&keys, &builds).unwrap();
    assert_eq!(signed.len(), 2);
    let phone = Folder::new("phone");
    let inside = builds[0].app.list.clone();
    let second = keys.second_public().unwrap();
    let started = Releases::start(&phone.0, inside, second.clone(), Box::new(sign::verify));
    let (mut releases, _) = started.unwrap();
    // Of its three files, none is on the phone yet: those inside the app don't count.
    assert_eq!(releases.offer(&signed[0].bytes).unwrap().len(), 3);
    assert!(matches!(
        releases.offer(&signed[1].bytes),
        Err(Error::Lacks(_))
    ));

    // Every bit of the signature, and one in each byte of the list.
    let bytes = &signed[0].bytes;
    let list = 4 + bytes[0] as usize;
    let bits: Vec<usize> = (0..list * 8)
        .chain((list..bytes.len()).map(|at| at * 8 + at % 8))
        .collect();
    let first = keys.first_public().unwrap();
    thread::scope(|scope| {
        for bits in bits.chunks(bits.len().div_ceil(4)) {
            let (first, second) = (&first, &second);
            scope.spawn(move || {
                assert!(open(bytes, first, second, &sign::verify).is_ok());
                for bit in bits {
                    let mut bad = bytes.clone();
                    bad[bit / 8] ^= 1 << (bit % 8);
                    let read = open(&bad, first, second, &sign::verify);
                    assert_eq!(read, Err(Error::Signature), "bit {bit}");
                }
            });
        }
    });

    // Signed with a key that the apps in the store don't have.
    let other = Folder::new("other");
    let others = Keys::new(&other.0);
    others.make_unprotected().unwrap();
    let wrong = plan.sign(&others, &builds);
    assert!(wrong.unwrap_err().contains("doesn't match the public key"));
}

#[test]
fn making_keys_replaces_none_and_sends_the_second_one_away() {
    let project = Folder::new("keys");
    let keys = Keys::new(&project.0);
    let said = keys.make_unprotected().unwrap();
    let file = |name: &str| project.0.join(".keys").join(name);
    assert!(said.contains(&format!("{} is for", file("second.pem").display())));
    assert!(said.contains("away from this computer"));
    let second = keys.second_public().unwrap();
    assert_ne!(keys.first_public().unwrap(), second);
    assert!(keys.make_unprotected().is_err());
    assert!(keys.make_first_unprotected().is_err());

    // Once the second one is away, the rest still works, and `make` still replaces nothing.
    fs::rename(file("second.pem"), project.0.join("stick")).unwrap();
    assert_eq!(keys.second_public(), Ok(second));
    fs::remove_file(file("release.pem")).unwrap();
    assert!(keys.make_unprotected().is_err());
    keys.make_first_unprotected().unwrap();
}

/// From the theft to the first usual release with the new key, with real signatures and a phone.
#[test]
fn a_new_first_key_goes_over_the_air() {
    let project = Folder::new("new-key");
    let keys = Keys::new(&project.0);
    keys.make_unprotected().unwrap();
    let stick = project.0.join("stick");
    fs::rename(project.0.join(".keys/second.pem"), &stick).unwrap();
    let mut builds = vec![build(40, signed_with(http(1), 0, &keys))];
    let phone = Folder::new("new-key-phone");
    let start = |inside: &List| {
        let second = keys.second_public().unwrap();
        let verify = Box::new(sign::verify);
        let (mut releases, running) =
            Releases::start(&phone.0, inside.clone(), second, verify).unwrap();
        releases.shown().unwrap();
        (releases, running.map(|release| release.list.number))
    };
    let take = |inside: &List, signed: &Signed, plan: &Plan| {
        let mut releases = start(inside).0;
        let Way::Air(release) = &plan.groups[0].way else {
            panic!("{plan}");
        };
        for file in releases.offer(&signed.bytes)? {
            releases.file(&release.modules[&file.name])?;
        }
        releases.finish()
    };

    // The first key is lost. Nothing in the scripts changed, but the new one has to get to the phones.
    fs::remove_file(project.0.join(".keys/release.pem")).unwrap();
    keys.make_first_unprotected().unwrap();
    let now = signed_with(http(0), 1, &keys);
    let first = plan(&builds, &now, &[], unchanged).unwrap();
    assert!(first.to_string().contains("Over the air to build 40"));
    assert!(first.to_string().contains("  the first key is new\n"));
    let inside = builds[0].app.list.clone();
    let usual = first.sign(&keys, &builds).unwrap();
    assert_eq!(
        take(&inside, &usual[0], &first),
        Err(Error::Signature),
        "nobody told the phone about the new key"
    );
    let signed = first.sign_new_key(&keys, Some(&stick), &builds).unwrap();
    take(&inside, &signed[0], &first).unwrap();
    assert_eq!(start(&inside).1, Some(2));

    // It went out, so nothing is left to do. The next release needs only the first key.
    let past = sent(&first);
    let again = plan(&builds, &now, &past, unchanged).unwrap();
    assert_eq!(again.groups[0].way, Way::Nothing);
    let next = plan(&builds, &now, &past, scanner).unwrap();
    let signed = next.sign(&keys, &builds).unwrap();
    take(&inside, &signed[0], &next).unwrap();
    assert_eq!(start(&inside).1, Some(3));

    // Any other key can't stand in for the second one, and a build that came with the new key needs none of this.
    let wrong = next.sign_new_key(&keys, Some(&project.0.join(".keys/release.pem")), &builds);
    assert!(wrong.unwrap_err().contains("don't belong together"));
    builds[0].app = now;
    builds[0].app.list.number = 2;
    assert!(
        next.sign_new_key(&keys, Some(&stick), &builds)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn sha256_is_the_same_as_that_of_openssl() {
    let folder = Folder::new("sha256");
    let mut rng = Rng::new(1);
    let names: Vec<String> = (0..300).map(|length| length.to_string()).collect();
    let mut expected = String::new();
    for (length, name) in names.iter().enumerate() {
        let bytes: Vec<u8> = (0..length).map(|_| rng.bits() as u8).collect();
        fs::write(folder.0.join(name), &bytes).unwrap();
        expected += &format!("{} *{name}\n", sha256(&bytes));
    }
    let mut openssl = Command::new("openssl");
    openssl
        .args(["dgst", "-sha256", "-r"])
        .args(&names)
        .current_dir(&folder.0);
    let output = openssl.output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}

#[test]
fn every_build_hears_the_weight_of_skipped_releases_and_the_newest_note() {
    let builds = [build(40, http(1)), build(41, with_camera(http(2)))];
    let now = with_camera(http(0));
    let plan = |past: &[List], about: &About, n| {
        let make = |_: &List, _: &str| {
            Ok(Made {
                list: http(0).list,
                modules: vec![module(n)],
                ..Made::default()
            })
        };
        super::plan(&builds, &now, past, &History::default(), NOW, about, make)
    };
    let about = |weight, notes: &[(&str, &str)]| About {
        weight,
        notes: notes
            .iter()
            .map(|(lang, note)| (lang.to_string(), note.to_string()))
            .collect(),
        ..About::default()
    };

    let notes = [("en", "Fixes sign-in"), ("hi", "साइन-इन ठीक किया")];
    let urgent = about(Weight::Urgent, &notes);
    let third = plan(&[], &urgent, 3).unwrap();
    let said = third.to_string();
    for line in [
        "Weight: Urgent\n",
        "Note (en): Fixes sign-in\n",
        "Note (hi): साइन-इन ठीक किया\n",
    ] {
        assert!(said.contains(line), "{said}");
    }
    let mut past = sent(&third);
    assert_eq!(past.len(), 2);
    for list in &past {
        assert_eq!((list.important_at, list.urgent_at), (3, 3));
        assert_eq!(list.notes, urgent.notes);
    }

    let important = about(Weight::Important, &[("en", "Better layout")]);
    past.extend(sent(&plan(&past, &important, 4).unwrap()));
    // One that says nothing still knows of both.
    let fifth = sent(&plan(&past, &About::default(), 5).unwrap());
    assert_eq!(fifth.len(), 2);
    for list in &fifth {
        let weights = [2, 3, 4].map(|running| list.weight_since(running));
        assert_eq!(weights, [Weight::Urgent, Weight::Important, Weight::Usual]);
        assert!(list.notes.is_empty());
    }

    // The same scripts again are no release, so nobody hears of the weight.
    past.extend(fifth);
    let again = plan(&past, &important, 5).unwrap().to_string();
    assert!(again.contains("nothing goes out with this weight"));

    let too_long = about(Weight::Usual, &[("hi", &"क".repeat(301))]);
    let why = plan(&past, &too_long, 6).unwrap_err();
    assert!(why[0].contains("301 characters"), "{why:?}");
}

/// Releases with these numbers. Each pair went back to the second one.
fn history(last: u64, backs: &[(u64, u64)]) -> History {
    let all = (1..=last).map(|number| {
        let back = backs.iter().find(|it| it.0 == number);
        let sent = Sent {
            version: format!("1.{}", number - 1),
            back_to: back.map(|it| BackTo::Release(it.1)),
            preview: None,
            refresh_of: None,
        };
        (number, sent)
    });
    History::new(all.collect())
}

#[test]
fn an_undone_release_does_not_count_when_going_back() {
    let good = |history: &History| {
        let all = (0..).map_while(|back| history.find(&format!("@-{back}")).ok());
        all.collect::<Vec<_>>()
    };
    assert_eq!(good(&history(3, &[])), [3, 2, 1]);
    assert_eq!(history(3, &[]).find("@"), Ok(3));
    // The example of `docs/release.md`.
    let back = history(9, &[(9, 7)]);
    assert_eq!(good(&back), [9, 6, 5, 4, 3, 2, 1]);
    assert_eq!((back.code_of(9), back.code_of(8)), (7, 8));
    // Once more, from there and after a new one.
    assert_eq!(good(&history(10, &[(9, 7), (10, 6)])), [10, 5, 4, 3, 2, 1]);
    assert_eq!(
        good(&history(11, &[(9, 7), (11, 7)])),
        [11, 6, 5, 4, 3, 2, 1]
    );
    // To the one that was undone: before it comes what it replaced.
    let forth = history(10, &[(9, 7), (10, 8)]);
    assert_eq!(good(&forth), [10, 9, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn a_release_has_a_name() {
    let all = history(4, &[(4, 2)]);
    assert_eq!(all.find("1.2"), Ok(3));
    let newest = "The newest are 1.3 (`@`), 1.2 (undone), 1.1 (undone), 1.0 (`@-1`)";
    assert_eq!(
        all.find("4").unwrap_err(),
        format!("There is no release `4`. {newest}")
    );
    assert_eq!(
        all.find("@-2").unwrap_err(),
        "`@-2` is before the first release. The newest are 1.3 (`@`), 1.0 (`@-1`)"
    );
    assert_eq!(
        all.find("beta@-1").unwrap_err(),
        "There are no channels yet, so `beta@-1` is nothing. `@-1` is without one"
    );
    for wrong in [
        "@1",
        "@-",
        "@-x",
        "@-+1",
        "@--1",
        "@-99999999999999999999999",
    ] {
        assert!(
            all.find(wrong).unwrap_err().contains("is no release"),
            "{wrong}"
        );
    }
    let none = History::new(BTreeMap::new());
    assert_eq!(none.find("@").unwrap_err(), "Nothing was released here yet");
}

/// A release as `drip release` keeps it, with one module.
fn kept(number: u64, can: &App, change: impl FnOnce(&mut List)) -> List {
    let bytes = module(number as i64);
    let mut list = can.list.clone();
    list.number = number;
    list.made_for = can.list.short_name();
    list.files = vec![File {
        name: sha256(&bytes),
        size: bytes.len() as u32,
    }];
    change(&mut list);
    list
}

fn go_back(
    builds: &[Build],
    past: &[List],
    history: &History,
    to: u64,
) -> Result<Back, Vec<String>> {
    let moved = BTreeMap::from([(
        "app.dark".to_string(),
        BTreeMap::from([("app.night".to_string(), 3)]),
    )]);
    let before = Before {
        past,
        history,
        moved: &moved,
    };
    let file = |name| {
        let mut all = (0..20).map(module);
        let found = all.find(|it| sha256(it) == name);
        found.ok_or_else(|| "There is no such file".to_string())
    };
    back(
        builds,
        &key(0, b"first"),
        &before,
        to,
        NOW,
        &About::default(),
        file,
    )
}

fn the_list(back: &Back) -> &List {
    match &back.plan.groups[..] {
        [
            Group {
                way: Way::Air(it), ..
            },
        ] => &it.list,
        other => panic!("{other:?}"),
    }
}

/// What a phone that runs any of the older releases says to this one.
fn every_phone_takes(build: &Build, past: &[List], back: &Back) {
    let inside = &build.app.list;
    for running in past.iter().chain([inside]) {
        let taken = accept(inside, running, &inside.key, Signer::First, the_list(back));
        assert_eq!(taken, Ok(()), "with release {}", running.number);
    }
}

fn profile(fields: &[(&str, Type, bool)]) -> Shape {
    let fields = fields.iter().map(|(name, ty, default)| Field {
        name: (*name).into(),
        ty: ty.clone(),
        default: *default,
    });
    Shape::Record(fields.collect())
}

fn named(name: &str) -> Type {
    Type::Named(name.into())
}

#[test]
fn going_back_is_a_new_release_with_the_old_code() {
    let app = http(1);
    let builds = [build(1, app.clone())];
    let past = [
        kept(1, &app, |_| ()),
        kept(2, &app, |it| {
            it.gone = BTreeSet::from(["app.old".into(), "app.size".into()])
        }),
        kept(3, &app, |it| {
            it.hosts = BTreeSet::from(["b.com".into()]);
            it.saved.insert("app.size".into(), Type::Int);
            it.features.clear();
        }),
    ];
    let done = go_back(&builds, &past, &history(3, &[]), 2).unwrap();
    let list = the_list(&done);
    assert_eq!((list.number, list.made_at), (4, NOW));
    assert_eq!(list.files, past[1].files);
    // Release 3 has `size` again, so the phone has to keep it.
    assert_eq!(list.gone, BTreeSet::from(["app.old".into()]));
    every_phone_takes(&builds[0], &past, &done);
    assert_eq!(done.plan.version, "1.3");
    assert_eq!(
        done.to_string(),
        format!(
            "Over the air to build 1: 1 file, {one} bytes\n  \
           again with the effect http.Http.get\n  \
           again with the web address vtop.vitap.ac.in\n  \
           without the web address b.com\n\
         What people have saved:\n  \
           `app.size` came with release 3. It stays on the phone, and a later release finds it\n",
            one = weigh(1)
        )
    );
    // From there, the same code once more is no release.
    let past = [&past[..], std::slice::from_ref(list)].concat();
    let after = history(4, &[(4, 2)]);
    let again = go_back(&builds, &past, &after, 4).unwrap();
    assert_eq!(again.plan.groups[0].way, Way::Nothing);
    // A file that isn't there, and a damaged one.
    let far = [
        kept(1, &app, |it| it.files[0].name = sha256(b"away")),
        past[2].clone(),
    ];
    let why = go_back(&builds, &far, &history(3, &[]), 1).unwrap_err();
    assert_eq!(why, ["There is no such file"]);
    let bad = [kept(1, &app, |it| it.files[0].size += 1), past[2].clone()];
    let why = go_back(&builds, &bad, &history(3, &[]), 1).unwrap_err();
    assert!(
        why[0].ends_with("is damaged: its SHA-256 is another one than its name"),
        "{why:?}"
    );
}

#[test]
fn a_build_that_cannot_run_the_old_code_says_why() {
    let (old, new) = (http(1), with_camera(http(3)));
    let past = [
        kept(1, &old, |_| ()),
        kept(2, &old, |_| ()),
        kept(3, &new, |_| ()),
        kept(4, &new, |_| ()),
        kept(4, &old, |_| ()),
    ];
    let all = history(4, &[]);
    // The newer build never had release 2. It can run what the older one got.
    let builds = [build(1, old.clone()), build(2, new.clone())];
    let done = go_back(&builds, &past, &all, 2).unwrap();
    let files = done.plan.groups.iter().map(|group| match &group.way {
        Way::Air(it) => (it.list.made_for.clone(), it.list.files.clone()),
        other => panic!("{other:?}"),
    });
    let same = [&old, &new].map(|it| (it.list.short_name(), past[1].files.clone()));
    assert_eq!(files.collect::<Vec<_>>(), same);
    // The older one ran release 2 when 3 was new, and goes back to that.
    let done = go_back(&builds, &past, &all, 3).unwrap();
    let text = done.to_string();
    assert!(
        text.contains(&format!(
            "to build 1: 1 file, {one} bytes\n  These had release 2 when release 3 was new\n",
            one = weigh(1)
        )),
        "{text}"
    );
    // One without the web.
    let mut without = with_camera(http(3));
    without.list.features.remove(&effect("http.Http.get"));
    let done = go_back(&[build(2, without)], &past, &all, 2).unwrap();
    assert_eq!(
        done.to_string(),
        "Not for build 2, which can't run it and keeps what it has:\n  the effect http.Http.get is missing\n"
    );
}

/// Each is said by name, and the phone takes the release all the same.
#[test]
fn going_back_says_what_happens_to_saved_values() {
    let app = http(1);
    let builds = [build(1, app.clone())];
    let said = |old: &dyn Fn(&mut List), new: &dyn Fn(&mut List)| {
        let past = [
            kept(1, &app, |_| ()),
            kept(2, &app, old),
            kept(3, &app, new),
        ];
        let done = go_back(&builds, &past, &history(3, &[]), 2);
        done.map(|it| {
            every_phone_takes(&builds[0], &past, &it);
            (it.saved.clone(), the_list(&it).saved.clone())
        })
    };
    let me = |shape: Shape| {
        move |it: &mut List| {
            it.types.insert("app.Profile".into(), shape.clone());
            it.saved
                .insert("app.me".into(), Type::Opt(named("app.Profile").into()));
        }
    };
    let name = ("name", Type::Text, false);
    let both = me(profile(&[name.clone(), ("pinned", Type::Bool, true)]));

    // A field without a default is gone.
    let (lines, saved) = said(&both, &me(profile(&[("pinned", Type::Bool, true)]))).unwrap();
    assert_eq!(
        lines,
        [
            "`app.me` begins with its first value where release 3 saved it, because that is without `Profile.name`. What is there stays on the phone until the app sets `app.me`, and is lost then"
        ]
    );
    assert!(!saved.contains_key("app.me"));
    // One with a default comes back with that, so nothing is hidden.
    let (lines, saved) = said(&both, &me(profile(std::slice::from_ref(&name)))).unwrap();
    assert!(
        lines.is_empty() && saved.contains_key("app.me"),
        "{lines:?}"
    );
    // One got a default. The old code reads it, but a phone compares the lists.
    let (lines, saved) = said(
        &both,
        &me(profile(&[
            ("name", Type::Text, true),
            ("pinned", Type::Bool, true),
        ])),
    )
    .unwrap();
    assert!(
        lines.is_empty() && !saved.contains_key("app.me"),
        "{lines:?}"
    );
    // A new one.
    let (lines, _) = said(&me(profile(std::slice::from_ref(&name))), &both).unwrap();
    assert_eq!(
        lines,
        [
            "`app.me` has `Profile.pinned` since release 3. That is lost once the app changes the value"
        ]
    );
    // Private since then.
    let hidden = ("name", Type::Private(Type::Text.into()), false);
    let (lines, _) = said(
        &me(profile(std::slice::from_ref(&name))),
        &me(profile(&[hidden])),
    )
    .unwrap();
    assert_eq!(
        lines,
        [
            "`app.me` is private since release 3. What the app saves there from now on can be read in its files"
        ]
    );

    // A new name, also with another type, of which the phone has the old one under another name.
    let (lines, saved) = said(&both, &|it| {
        it.types.insert(
            "app.Old".into(),
            profile(&[name.clone(), ("pinned", Type::Bool, true)]),
        );
        it.saved
            .insert("app.me".into(), Type::Opt(named("app.Old").into()));
        it.saved.insert("app.night".into(), Type::Bool);
        it.gone = BTreeSet::from(["app.dark".into(), "app.me".into()]);
    })
    .unwrap();
    assert_eq!(
        lines,
        [
            "`app.dark` is `app.night` since release 3. People see what they had before that, or its first value. What is in `app.night` stays on the phone, and a later release finds it",
            "`app.me` has another name since release 3. People see what they had before that, or its first value. What is under that one stays on the phone, and a later release finds it",
        ]
    );
    assert!(!saved.contains_key("app.me") && saved.contains_key("app.dark"));
    // Gone, because the developer said so.
    let (lines, _) = said(&both, &|it| {
        it.gone.insert("app.me".into());
    })
    .unwrap();
    assert_eq!(
        lines,
        [
            "`app.me` could go since release 3, because it's in `release/gone`. Where a phone has removed it, it begins with its first value"
        ]
    );

    // Another type under the same name stops it. `drip release` never makes one.
    let why = said(&both, &me(profile(&[("name", Type::Int, false)]))).unwrap_err();
    assert_eq!(
        why,
        [
            "saved app.me: app.Profile.name has another type between release 2 and release 3, so the old code can't read what people have\n  Fix: repair it in a new release, with `drip release`"
        ]
    );
}

#[test]
fn a_date_is_right_around_leap_days() {
    for (seconds, shown) in [
        (0, "1970-01-01 00:00 UTC"),
        (951_782_399, "2000-02-28 23:59 UTC"),
        (951_782_400, "2000-02-29 00:00 UTC"),
        (951_868_800, "2000-03-01 00:00 UTC"),
        (1_704_067_199, "2023-12-31 23:59 UTC"),
        (1_798_212_600, "2026-12-25 15:30 UTC"),
        (4_107_542_400, "2100-03-01 00:00 UTC"),
    ] {
        assert_eq!(when(seconds), shown);
    }
}

#[test]
fn a_slip_is_read_in_one_way_only() {
    let name = |it: u8| Name([it; 32]);
    let slip = Slip {
        app: "in.example".into(),
        number: 9,
        version: "42.7".into(),
        at: NOW,
        by: "Ann B".into(),
        after: Some(name(1)),
        back_to: Some(BackTo::Release(7)),
        preview: None,
        refresh_of: None,
        lists: vec![
            Listed {
                list: name(2),
                went: Went::Air(name(3)),
            },
            Listed {
                list: name(4),
                went: Went::Inside,
            },
            Listed {
                list: name(5),
                went: Went::Past,
            },
        ],
        build: Some((42, name(6), name(7))),
        ways_back: vec![(name(8), name(9))],
    };
    let text = slip.encode();
    assert_eq!(Slip::decode(text.as_bytes()), Some(slip.clone()));
    assert_eq!(slip.papers().len(), 6);
    for (from, to) in [
        ("number 9", "number 09"),
        ("number 9", "number +9"),
        ("by Ann B", "by "),
        ("by Ann B", "by Ann\tB"),
        ("by Ann B\n", "by Ann B\r\n"),
        ("by Ann B\n", "by Ann B\nby Ben\n"),
        ("back to 7", "back to 7 "),
        ("app in.example\n", ""),
        ("drip slip 1", "drip slip 2"),
        ("build 42", "build 42 1"),
        ("0101", "01AB"),
    ] {
        let other = text.replacen(from, to, 1);
        assert_ne!(other, text);
        assert_eq!(Slip::decode(other.as_bytes()), None, "{to}");
    }
    // Nobody can take the signature of one thing for that of another.
    assert_eq!(Slip::decode(permission("in.example", NOW).as_bytes()), None);
    assert!(List::decode(text.as_bytes()).is_err());

    assert_eq!(called("  Ann\nB \u{7} "), "AnnB");
    assert_eq!(called("\n"), "somebody");
    assert_eq!(called(&"a".repeat(100)).len(), 60);
}

#[test]
fn removed_builds_never_reuse_a_build_number_or_go_backwards() {
    let make_mod = |n| {
        move |_: &List, _: &str| {
            Ok(Made {
                list: http(0).list,
                modules: vec![module(n)],
                ..Made::default()
            })
        }
    };
    let history = |entries: &[(u64, &str, Option<u64>)]| {
        History::new(
            entries
                .iter()
                .map(|&(n, v, back)| {
                    (
                        n,
                        Sent {
                            version: v.into(),
                            back_to: back.map(BackTo::Release),
                            preview: None,
                            refresh_of: None,
                        },
                    )
                })
                .collect(),
        )
    };

    // Only build (1) removed from `release/builds`, with OTA and rollback in history.
    let first = super::plan(
        &[],
        &http(0),
        &[],
        &History::default(),
        NOW,
        &About::default(),
        make_mod(1),
    )
    .unwrap();
    let first_list = first.store.as_ref().unwrap().inside.list.clone();
    let hist = history(&[(1, "1.0", None), (2, "1.1", None), (3, "1.2", Some(1))]);
    let mut r3 = first_list.clone();
    r3.number = 3;
    let past_all = vec![first_list, r3];
    let after_empty = super::plan(
        &[],
        &http(0),
        &past_all,
        &hist,
        NOW,
        &About::default(),
        make_mod(4),
    )
    .unwrap();
    assert_eq!(after_empty.number, 4);
    assert_eq!(after_empty.version, "2.0");
    assert_eq!(after_empty.store.as_ref().unwrap().build, 2);

    // Newest of two builds (build 2) removed, leaving build 1.
    let b1 = build(1, http(1));
    let hist2 = history(&[(1, "1.0", None), (2, "2.0", None), (3, "2.1", Some(1))]);
    let mut past2 = vec![b1.app.list.clone()];
    let mut r2 = with_camera(http(2)).list;
    r2.made_for = r2.short_name();
    let mut r3 = b1.app.list.clone();
    r3.number = 3;
    r3.made_for = b1.app.list.short_name();
    past2.push(r2);
    past2.push(r3);

    // Store build gets build 3 (3.0), not build 2 again.
    let next_store = super::plan(
        std::slice::from_ref(&b1),
        &with_camera(http(0)),
        &past2,
        &hist2,
        NOW,
        &About::default(),
        make_mod(9),
    )
    .unwrap();
    assert_eq!(next_store.number, 4);
    assert_eq!(next_store.version, "3.0");
    assert_eq!(next_store.store.as_ref().unwrap().build, 3);

    // OTA update for remaining build 1 gets 2.2 (does not go backwards to 1.x).
    let next_ota = super::plan(
        std::slice::from_ref(&b1),
        &http(0),
        &past2,
        &hist2,
        NOW,
        &About::default(),
        make_mod(10),
    )
    .unwrap();
    assert_eq!(next_ota.number, 4);
    assert_eq!(next_ota.version, "2.2");
    assert!(next_ota.store.is_none());

    // Rollback after newest build removed also gets 2.2 (not 1.x).
    let mods: BTreeMap<Name, Vec<u8>> = [module(1), module(2)]
        .into_iter()
        .map(|m| (sha256(&m), m))
        .collect();
    let mut past_rb = vec![b1.app.list.clone()];
    let mut r2_air = b1.app.list.clone();
    r2_air.number = 2;
    r2_air.made_for = b1.app.list.short_name();
    let m9 = module(99);
    r2_air.files = vec![File {
        name: sha256(&m9),
        size: m9.len() as u32,
    }];
    past_rb.push(r2_air);
    let hist_rb = history(&[(1, "1.0", None), (2, "2.0", None)]);
    let moved = BTreeMap::new();
    let before = Before {
        past: &past_rb,
        history: &hist_rb,
        moved: &moved,
    };
    let rb = back(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before,
        1,
        NOW,
        &About::default(),
        |name| mods.get(&name).cloned().ok_or_else(|| "missing".into()),
    )
    .unwrap();
    assert_eq!(rb.plan.number, 3);
    assert_eq!(rb.plan.version, "2.1");
}

#[test]
fn rollback_to_app_warns_about_saved_changes_and_stays_under_1kb() {
    let me = |shape: Shape| {
        move |it: &mut List| {
            it.types.insert("app.Profile".into(), shape.clone());
            it.saved
                .insert("app.me".into(), Type::Opt(named("app.Profile").into()));
        }
    };
    let name = ("name", Type::Text, false);
    let both = me(profile(&[name.clone(), ("pinned", Type::Bool, true)]));

    let mut app = http(1);
    both(&mut app.list);
    app.list.saved.insert("app.old".into(), Type::Int);
    app.list.made_for = app.list.short_name();
    let builds = [build(1, app.clone())];
    let past = [
        kept(1, &app, |_| ()),
        kept(2, &app, |it| {
            // Release 2 drops `Profile.name` (no default), adds `app.extra`, and marks `app.old` gone.
            me(profile(&[("pinned", Type::Bool, true)]))(it);
            it.saved.insert("app.extra".into(), Type::Text);
            it.saved.remove("app.old");
            it.gone.insert("app.old".into());
        }),
    ];
    let hist = history(2, &[]);
    let moved = BTreeMap::new();
    let before = Before {
        past: &past,
        history: &hist,
        moved: &moved,
    };
    let done = back_to_app(
        &builds,
        &key(0, b"first"),
        &before,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap();
    assert_eq!(done.to, BackTo::App);
    let list = the_list(&done);
    assert!(list.to_app);
    assert_eq!(list.number, 3);
    assert!(list.files.is_empty());
    assert!(list.gone.is_empty());
    // `app.me` had a field without default dropped in release 2, so it is omitted from `list.saved`.
    assert!(!list.saved.contains_key("app.me"));
    assert!(list.saved.contains_key("app.old"));
    // Encoded list + 72-byte signature ceiling stays well under 1 KB.
    let encoded = list.encode().unwrap();
    assert!(encoded.len() + 76 < 1024, "size was {}", encoded.len());
    every_phone_takes(&builds[0], &past, &done);

    let text = done.to_string();
    assert!(
        text.contains("Over the air to build 1: back to the app, no download"),
        "{text}"
    );
    assert!(
        text.contains("`app.me` begins with its first value"),
        "{text}"
    );
    assert!(text.contains("`app.extra` came with release 2"), "{text}");
    assert!(
        text.contains("`app.old` could go since release 2"),
        "{text}"
    );

    // Unreadable saved type change stops before signing and names the value and why.
    let bad_past = [
        kept(1, &app, |_| ()),
        kept(2, &app, |it| {
            it.saved.insert("app.old".into(), Type::Text);
        }),
    ];
    let bad_before = Before {
        past: &bad_past,
        history: &hist,
        moved: &moved,
    };
    let why = back_to_app(
        &builds,
        &key(0, b"first"),
        &bad_before,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap_err();
    assert!(
        why.iter()
            .any(|it| it.contains("app.old") && it.contains("another type")),
        "{why:?}"
    );

    // Multi-build app: each build group gets a `to_app` list for ITS own inside release,
    // and a build already running its inside release gets `Way::Nothing`.
    let b1 = http(1);
    let b2 = with_camera(http(3));
    let mut b3 = with_camera(http(4));
    b3.list
        .permissions
        .insert("android.permission.CAMERA".into());
    b3.list.made_for = b3.list.short_name();
    let multi_builds = [
        build(1, b1.clone()),
        build(2, b2.clone()),
        build(3, b3.clone()),
    ];
    let multi_past = [
        kept(1, &b1, |_| ()),
        kept(2, &b1, |_| ()),
        kept(3, &b2, |_| ()),
        kept(4, &b3, |_| ()),
        kept(5, &b1, |_| ()),
        kept(5, &b2, |_| ()),
    ];
    let multi_hist = history(5, &[]);
    let multi_before = Before {
        past: &multi_past,
        history: &multi_hist,
        moved: &moved,
    };
    let multi = back_to_app(
        &multi_builds,
        &key(0, b"first"),
        &multi_before,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap();
    assert_eq!(multi.plan.groups.len(), 3);
    // Build 1 and build 2 each get their own `to_app` list; build 3 never got an OTA so Nothing.
    match &multi.plan.groups[0].way {
        Way::Air(rel) => {
            assert!(rel.list.to_app);
            assert_eq!(rel.list.made_for, b1.list.short_name());
        }
        other => panic!("build 1: {other:?}"),
    }
    match &multi.plan.groups[1].way {
        Way::Air(rel) => {
            assert!(rel.list.to_app);
            assert_eq!(rel.list.made_for, b2.list.short_name());
        }
        other => panic!("build 2: {other:?}"),
    }
    assert_eq!(multi.plan.groups[2].way, Way::Nothing);
}

#[test]
fn history_and_slip_back_to_app() {
    let entries = BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            2,
            Sent {
                version: "1.1".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            3,
            Sent {
                version: "1.2".into(),
                back_to: Some(BackTo::App),
                preview: None,
                refresh_of: None,
            },
        ),
        (
            4,
            Sent {
                version: "1.3".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
    ]);
    let at_three = History::new(entries.range(..=3).map(|(k, v)| (*k, v.clone())).collect());
    assert_eq!(at_three.find("@"), Ok(3));
    assert!(at_three.find("@-1").is_err());
    assert!(at_three.went_back(3));
    assert_eq!(at_three.back_to(3), Some(BackTo::App));

    let at_four = History::new(entries);
    assert_eq!(at_four.find("@"), Ok(4));
    assert_eq!(at_four.find("@-1"), Ok(3));
    assert!(at_four.find("@-2").is_err());

    // Slip round-trip for `back to app`, and hostile rejections for `back to 0` and mismatched slips.
    let name = |it: u8| Name([it; 32]);
    let slip = Slip {
        app: "in.example".into(),
        number: 3,
        version: "1.2".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(name(1)),
        back_to: Some(BackTo::App),
        preview: None,
        refresh_of: None,
        lists: vec![Listed {
            list: name(2),
            went: Went::Air(name(3)),
        }],
        build: None,
        ways_back: vec![],
    };
    let text = slip.encode();
    assert!(text.contains("back to app\n"), "{text}");
    assert_eq!(Slip::decode(text.as_bytes()), Some(slip));
    for bad in ["back to 0", "back to app ", "back to  app", "back to -1"] {
        let altered = text.replacen("back to app", bad, 1);
        assert_eq!(Slip::decode(altered.as_bytes()), None, "{bad}");
    }

    // Hostile `slip::take` consistency checks.
    let verify: Box<Verify> = Box::new(|k, _, sig| sig == k);
    let sign = |k: &[u8], bytes: &[u8]| join(k, bytes);
    let k0 = key(0, b"first");
    let mut build_list = http(1).list;
    build_list.made_for = build_list.short_name();
    let build_bytes = build_list.encode().unwrap();
    let build_name = sha256(&build_bytes);
    let native = b"engine\n".to_vec();
    let native_name = sha256(&native);
    let slip1 = Slip {
        app: build_list.app.clone(),
        number: 1,
        version: "1.0".into(),
        at: NOW,
        by: "Ann".into(),
        after: None,
        back_to: None,
        preview: None,
        refresh_of: None,
        lists: vec![Listed {
            list: build_name,
            went: Went::Inside,
        }],
        build: Some((1, build_name, native_name)),
        ways_back: vec![],
    };
    let signed_slip1 = sign(b"first", slip1.encode().as_bytes());
    let slips = BTreeMap::from([(1, (sha256(&signed_slip1), slip1))]);
    let known = Known {
        app: &build_list.app,
        key: &k0,
        second: b"second",
        slips: &slips,
        taken_back: &BTreeSet::new(),
    };

    let mut to_app_list = build_list.clone();
    to_app_list.number = 2;
    to_app_list.to_app = true;
    to_app_list.files.clear();
    to_app_list.gone.clear();
    let to_app_bytes = to_app_list.encode().unwrap();
    let to_app_signed = sign(b"first", &to_app_bytes);
    let to_app_name = sha256(&to_app_bytes);
    let to_app_signed_name = sha256(&to_app_signed);

    let mut normal_list = build_list.clone();
    normal_list.number = 2;
    let normal_bytes = normal_list.encode().unwrap();
    let normal_signed = sign(b"first", &normal_bytes);
    let normal_name = sha256(&normal_bytes);
    let normal_signed_name = sha256(&normal_signed);

    let papers = BTreeMap::from([
        (build_name, build_bytes),
        (native_name, native),
        (to_app_signed_name, to_app_signed),
        (normal_signed_name, normal_signed),
    ]);
    let paper = |n: Name| papers.get(&n).cloned().ok_or_else(|| "missing".to_string());
    let file = |_: Name| Err::<Vec<u8>, _>("no files expected".to_string());

    // Valid `back to app` slip succeeds with 0 room and never asks for any module file.
    let good_slip = Slip {
        app: build_list.app.clone(),
        number: 2,
        version: "1.1".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(sha256(&signed_slip1)),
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
    let took = take(
        &known,
        &sign(b"first", good_slip.encode().as_bytes()),
        &*verify,
        paper,
        file,
    )
    .unwrap()
    .unwrap();
    assert_eq!(took.room, 0);
    assert_eq!(took.air.len(), 1);

    // Hostile: `back to app` slip with a non-`to_app` list is refused.
    let bad1 = Slip {
        lists: vec![Listed {
            list: normal_name,
            went: Went::Air(normal_signed_name),
        }],
        ..good_slip.clone()
    };
    assert!(
        take(
            &known,
            &sign(b"first", bad1.encode().as_bytes()),
            &*verify,
            paper,
            file
        )
        .is_err()
    );

    // Hostile: normal slip (no `back to app`) carrying a `to_app` list is refused.
    let bad2 = Slip {
        back_to: None,
        ..good_slip
    };
    assert!(
        take(
            &known,
            &sign(b"first", bad2.encode().as_bytes()),
            &*verify,
            paper,
            file
        )
        .is_err()
    );
}

#[test]
fn back_to_app_respects_recorded_insides_and_same_short_name_builds() {
    let app = http(1);
    let mut b1 = build(1, app.clone());
    b1.insides = vec![2];
    let past = [
        kept(1, &app, |_| ()),
        kept(2, &app, |it| {
            it.saved.insert("app.only_two".into(), Type::Int);
        }),
        kept(3, &app, |it| {
            it.saved.insert("app.only_two".into(), Type::Int);
            it.saved.insert("app.only_three".into(), Type::Text);
        }),
    ];
    let moved = BTreeMap::new();

    // While on release 2 (which was put inside build 1 with `--inside`), `--to-app` stops before signing.
    let hist2 = history(2, &[]);
    let before2 = Before {
        past: &past[..2],
        history: &hist2,
        moved: &moved,
    };
    let why = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before2,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap_err();
    assert!(
        why.iter()
            .any(|it| it.contains("Release 2") && it.contains("without `--to-app`")),
        "{why:?}"
    );

    // On release 3, `--to-app` succeeds, warns for saved changes against release 2, and names `--inside`.
    let hist3 = history(3, &[]);
    let before3 = Before {
        past: &past,
        history: &hist3,
        moved: &moved,
    };
    let done = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before3,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap();
    let text = done.to_string();
    assert!(
        text.contains("  Build 1 goes back to release 1\n"),
        "{text}"
    );
    assert!(
        text.contains("  Apps made with `--inside` go back to release 2\n"),
        "{text}"
    );
    assert!(
        text.contains("`app.only_three` came with release 3"),
        "{text}"
    );

    // Unreadable saved change against `--inside` release 2 alone (not in release 1) stops `--to-app`.
    let bad_past = [
        past[0].clone(),
        past[1].clone(),
        kept(3, &app, |it| {
            it.saved.insert("app.only_two".into(), Type::Text);
        }),
    ];
    let bad_before = Before {
        past: &bad_past,
        history: &hist3,
        moved: &moved,
    };
    let why = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &bad_before,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap_err();
    assert!(
        why.iter()
            .any(|it| it.contains("app.only_two") && it.contains("another type")),
        "{why:?}"
    );

    // After release 4 (`to_app`), `plan()` and `back(..., to = 1)` must NOT treat build 1 as
    // already having release 1's code, because `--inside` phones are running release 2!
    let r4_list = the_list(&done).clone();
    let past_with_r4 = [past[0].clone(), past[1].clone(), past[2].clone(), r4_list];
    let hist4 = History::new(BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            2,
            Sent {
                version: "1.1".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            3,
            Sent {
                version: "1.2".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            4,
            Sent {
                version: "1.3".into(),
                back_to: Some(BackTo::App),
                preview: None,
                refresh_of: None,
            },
        ),
    ]));
    let planned = super::plan(
        std::slice::from_ref(&b1),
        &app,
        &past_with_r4,
        &hist4,
        NOW,
        &About::default(),
        |_, _| {
            Ok(Made {
                list: past[0].clone(),
                modules: vec![module(1)],
                ..Made::default()
            })
        },
    )
    .unwrap();
    assert!(
        matches!(planned.groups[0].way, Way::Air(_)),
        "plan must send release 1 to --inside phones still on release 2: {planned}"
    );
    let back1 = go_back(std::slice::from_ref(&b1), &past_with_r4, &hist4, 1).unwrap();
    assert!(
        matches!(back1.plan.groups[0].way, Way::Air(_)),
        "rollback to 1 must send to --inside phones still on release 2: {back1}"
    );

    // Two builds sharing the SAME `short_name`: build 1 (release 1) and build 2 (release 3).
    let b1_plain = build(1, http(1));
    let mut b2_app = http(3);
    b2_app.list.files = kept(3, &b2_app, |_| ()).files;
    let b2_plain = build(2, b2_app.clone());
    assert_eq!(
        b1_plain.app.list.short_name(),
        b2_plain.app.list.short_name()
    );
    let same_short_past = [
        kept(1, &b1_plain.app, |_| ()),
        kept(2, &b1_plain.app, |_| ()),
        kept(3, &b2_app, |_| ()),
        kept(4, &b2_app, |_| ()),
    ];
    // Leaving release 3 stops because release 3 is inside build 2.
    let before_same_3 = Before {
        past: &same_short_past[..3],
        history: &hist3,
        moved: &moved,
    };
    let why = back_to_app(
        &[b1_plain.clone(), b2_plain.clone()],
        &key(0, b"first"),
        &before_same_3,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap_err();
    assert!(
        why.iter().any(|it| it.contains("Release 3")
            && it.contains("build 2")
            && it.contains("without `--to-app`")),
        "{why:?}"
    );
    // Leaving release 4 succeeds and names both builds' target releases.
    let hist_same_4 = history(4, &[]);
    let before_same_4 = Before {
        past: &same_short_past,
        history: &hist_same_4,
        moved: &moved,
    };
    let both = back_to_app(
        &[b1_plain, b2_plain],
        &key(0, b"first"),
        &before_same_4,
        NOW,
        &About::default(),
        |_| Err("missing".into()),
    )
    .unwrap();
    let text = both.to_string();
    assert!(
        text.contains("  Build 1 goes back to release 1\n"),
        "{text}"
    );
    assert!(
        text.contains("  Build 2 goes back to release 3\n"),
        "{text}"
    );
}

#[test]
fn code_for_after_back_to_app_terminates_when_inside_list_is_missing() {
    let app = http(4);
    let mut b2 = build(2, app.clone());
    b2.app.list.files = kept(4, &app, |_| ()).files;
    b2.app.list.made_for = b2.app.list.short_name();
    // `past` has release 3 (`BackTo::App`) and release 5 (OTA), but is missing release 4 (`can.number`).
    let mut r3 = kept(3, &app, |_| ());
    r3.to_app = true;
    r3.files.clear();
    r3.gone.clear();
    let r5 = kept(5, &app, |_| ());
    let past = [r3, r5];
    let hist = History::new(BTreeMap::from([
        (
            3,
            Sent {
                version: "1.2".into(),
                back_to: Some(BackTo::App),
                preview: None,
                refresh_of: None,
            },
        ),
        (
            5,
            Sent {
                version: "2.1".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
    ]));
    // Going back to release 3 must not infinitely recurse when release 4 (`can.number`) is absent from `past`.
    let done = go_back(std::slice::from_ref(&b2), &past, &hist, 3).unwrap();
    assert_eq!(the_list(&done).files, b2.app.list.files);
}

#[test]
fn preview_slip_roundtrips_and_refuses_bad_slugs_or_back_to() {
    let name = |it: u8| Name([it; 32]);
    let slip = Slip {
        app: "in.example".into(),
        number: 3,
        version: "1.2".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(name(1)),
        back_to: None,
        preview: Some("login-fix".into()),
        refresh_of: None,
        lists: vec![Listed {
            list: name(2),
            went: Went::Air(name(3)),
        }],
        build: None,
        ways_back: vec![],
    };
    let text = slip.encode();
    assert!(text.contains("preview login-fix\n"), "{text}");
    assert_eq!(Slip::decode(text.as_bytes()), Some(slip));
    // Mutual exclusion with `back to`.
    let both = text.replacen("preview login-fix\n", "back to 1\npreview login-fix\n", 1);
    assert_eq!(Slip::decode(both.as_bytes()), None);
    // Bad slugs refused.
    for bad in [
        "preview ",
        "preview -a",
        "preview Login",
        "preview a/b",
        "preview a%20b",
        &format!("preview {}", "a".repeat(31)),
    ] {
        let altered = text.replacen("preview login-fix", bad, 1);
        assert_eq!(Slip::decode(altered.as_bytes()), None, "{bad}");
    }
}

#[test]
fn history_runs_plan_and_back_leave_previews_out_while_numbers_count_up() {
    let app = http(1);
    let b1 = build(1, app.clone());
    let r1 = kept(1, &app, |_| ());
    let r2_preview = kept(2, &app, |_| ());
    let past = [r1.clone(), r2_preview.clone()];
    let hist = History::new(BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            2,
            Sent {
                version: "1.1".into(),
                back_to: None,
                preview: Some("login-fix".into()),
                refresh_of: None,
            },
        ),
    ]));
    // History::good excludes previews.
    assert_eq!(hist.find("@"), Ok(1));
    assert!(hist.find("@-1").is_err());
    assert!(hist.is_preview(2));
    assert!(!hist.is_preview(1));
    // `runs` leaves previews out, so build 1 still runs release 1.
    assert_eq!(runs(&b1, &past, &hist).number, 1);
    // `plan` with the EXACT SAME code as preview 2 still ships release 3 over the air (never "nothing to do")!
    let planned = super::plan(
        std::slice::from_ref(&b1),
        &app,
        &past,
        &hist,
        NOW,
        &About::default(),
        |_, _| {
            Ok(Made {
                list: r2_preview.clone(),
                modules: vec![module(2)],
                ..Made::default()
            })
        },
    )
    .unwrap();
    assert_eq!(planned.number, 3);
    assert!(matches!(planned.groups[0].way, Way::Air(_)), "{planned}");
    // `back` refuses going back to a preview release.
    let err = go_back(std::slice::from_ref(&b1), &past, &hist, 2).unwrap_err();
    assert!(
        err.iter()
            .any(|it| it.contains("preview") && it.contains("login-fix")),
        "{err:?}"
    );
}

#[test]
fn plan_preview_stops_on_new_changed_or_gone_saved_values() {
    let mut app = http(1);
    app.list.saved.insert("app.count".into(), Type::Int);
    app.list.types.insert(
        "app.Item".into(),
        Shape::Record(vec![Field {
            name: "a".into(),
            ty: Type::Int,
            default: false,
        }]),
    );
    app.list
        .saved
        .insert("app.item".into(), Type::Named("app.Item".into()));
    let b1 = build(1, app.clone());
    let r1 = kept(1, &app, |l| {
        l.saved.clone_from(&app.list.saved);
        l.types.clone_from(&app.list.types);
    });
    let hist = history(1, &[]);
    let run_preview = |change: &dyn Fn(&mut List)| {
        let mut src = r1.clone();
        change(&mut src);
        super::plan_preview(
            std::slice::from_ref(&b1),
            &app,
            std::slice::from_ref(&r1),
            &hist,
            &src,
            "login-fix",
            NOW,
            &About::default(),
            |_, _| {
                Ok(Made {
                    list: src.clone(),
                    modules: vec![module(2)],
                    ..Made::default()
                })
            },
        )
        .unwrap()
    };

    // Unchanged saved values -> empty saved_changes.
    let same = run_preview(&|_| {});
    assert_eq!(same.plan.number, 2);
    assert!(same.saved_changes.is_empty(), "{:?}", same.saved_changes);

    // New saved value -> reported.
    let added = run_preview(&|l| {
        l.saved.insert("app.draft".into(), Type::Text);
    });
    assert!(
        added
            .saved_changes
            .iter()
            .any(|it| it.contains("app.draft") && it.contains("new")),
        "{:?}",
        added.saved_changes
    );

    // Compatible field addition with default -> still reported for a preview!
    let extra_field = run_preview(&|l| {
        l.types.insert(
            "app.Item".into(),
            Shape::Record(vec![
                Field {
                    name: "a".into(),
                    ty: Type::Int,
                    default: false,
                },
                Field {
                    name: "b".into(),
                    ty: Type::Int,
                    default: true,
                },
            ]),
        );
    });
    assert!(
        extra_field
            .saved_changes
            .iter()
            .any(|it| it.contains("app.item") && it.contains("differs")),
        "{:?}",
        extra_field.saved_changes
    );

    // Marking a saved value gone -> reported.
    let with_gone = run_preview(&|l| {
        l.gone.insert("app.count".into());
    });
    assert!(
        with_gone
            .saved_changes
            .iter()
            .any(|it| it.contains("app.count") && it.contains("gone")),
        "{:?}",
        with_gone.saved_changes
    );
}

#[test]
fn air_assets_affect_same_content_back_to_app_and_slip_take() {
    use drip_engine::release::AirAsset;

    let pic_a = b"picture-bytes-a".to_vec();
    let pic_b = b"picture-bytes-b-longer".to_vec();
    let pic_c = b"picture-bytes-c".to_vec();
    let asset = |bytes: &[u8]| AirAsset {
        name: sha256(bytes),
        size: bytes.len() as u32,
        width: 320,
        height: 240,
    };
    let air_feature = Feature {
        kind: Kind::Engine,
        name: "air_assets".into(),
    };

    let mut app = http(1);
    app.list.features.insert(air_feature.clone(), Look::empty());
    app.list
        .air_assets
        .insert("pictures/a.webp".into(), asset(&pic_a));
    app.list.made_for = app.list.short_name();
    let mut b1 = build(1, app.clone());

    let mut past = vec![kept(1, &app, |it| {
        it.features.insert(air_feature.clone(), Look::empty());
        it.air_assets
            .insert("pictures/a.webp".into(), asset(&pic_a));
    })];

    // 1. Same bytecode + same air_assets => Way::Nothing.
    let same = plan(std::slice::from_ref(&b1), &app, &past, |_| {
        Ok(Made {
            list: past[0].clone(),
            modules: vec![module(1), module(2)],
            air_assets: BTreeMap::from([(sha256(&pic_a), pic_a.clone())]),
            ..Made::default()
        })
    })
    .unwrap();
    assert_eq!(same.groups[0].way, Way::Nothing);

    // 2. Same bytecode + changed air_assets => Way::Air, showing picture size before "Send it?".
    let mut r2_list = past[0].clone();
    r2_list
        .air_assets
        .insert("pictures/a.webp".into(), asset(&pic_b));
    let changed = plan(std::slice::from_ref(&b1), &app, &past, |_| {
        Ok(Made {
            list: r2_list.clone(),
            modules: vec![module(1), module(2)],
            air_assets: BTreeMap::from([(sha256(&pic_b), pic_b.clone())]),
            ..Made::default()
        })
    })
    .unwrap();
    let Way::Air(rel2) = &changed.groups[0].way else {
        panic!("expected Way::Air, got {changed}");
    };
    assert!(
        changed
            .to_string()
            .contains(&format!("plus 1 picture on demand, {} bytes", pic_b.len())),
        "{changed}"
    );
    assert_eq!(rel2.air_assets.get(&sha256(&pic_b)), Some(&pic_b));
    past.push(rel2.list.clone());

    // 3. `back()` brings back older release's air_assets, and stops when a picture is missing.
    let hist2 = history(2, &[]);
    let moved = BTreeMap::new();
    let before2 = Before {
        past: &past,
        history: &hist2,
        moved: &moved,
    };
    let missing_pic = back(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before2,
        1,
        NOW,
        &About::default(),
        |name| {
            if name == sha256(&module(1)) {
                Ok(module(1))
            } else if name == sha256(&module(2)) {
                Ok(module(2))
            } else {
                Err("picture missing".into())
            }
        },
    )
    .unwrap_err();
    assert!(
        missing_pic.iter().any(|it| it.contains("picture missing")),
        "{missing_pic:?}"
    );

    let files_map = BTreeMap::from([
        (sha256(&module(1)), module(1)),
        (sha256(&module(2)), module(2)),
        (sha256(&pic_a), pic_a.clone()),
        (sha256(&pic_b), pic_b.clone()),
        (sha256(&pic_c), pic_c.clone()),
    ]);
    let back1 = back(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before2,
        1,
        NOW,
        &About::default(),
        |name| files_map.get(&name).cloned().ok_or("missing".into()),
    )
    .unwrap();
    assert_eq!(
        the_list(&back1).air_assets.get("pictures/a.webp"),
        Some(&asset(&pic_a))
    );

    // 4. `back_to_app()` carries inside release's `air_assets`, merges `Build::insides`, and stops on conflict.
    let to_app_one = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before2,
        NOW,
        &About::default(),
        |name| files_map.get(&name).cloned().ok_or("missing".into()),
    )
    .unwrap();
    let list_to_app = the_list(&to_app_one);
    assert!(list_to_app.to_app);
    assert!(list_to_app.files.is_empty());
    assert!(list_to_app.gone.is_empty());
    assert_eq!(
        list_to_app.air_assets.get("pictures/a.webp"),
        Some(&asset(&pic_a))
    );
    assert!(
        to_app_one.to_string().contains(&format!(
            "back to the app, plus 1 picture on demand, {} bytes",
            pic_a.len()
        )),
        "{to_app_one}"
    );

    // Merge non-conflicting `Build::insides` (`pictures/a.webp` in r1, `pictures/c.webp` in r2-inside).
    let mut r2_extra = kept(2, &app, |it| {
        it.features.insert(air_feature.clone(), Look::empty());
        it.air_assets
            .insert("pictures/a.webp".into(), asset(&pic_a));
        it.air_assets
            .insert("pictures/c.webp".into(), asset(&pic_c));
    });
    r2_extra.number = 2;
    let r3_ota = kept(3, &app, |it| {
        it.features.insert(air_feature.clone(), Look::empty());
        it.air_assets
            .insert("pictures/a.webp".into(), asset(&pic_b));
    });
    b1.insides = vec![2];
    let past_merge = [past[0].clone(), r2_extra, r3_ota.clone()];
    let hist3 = history(3, &[]);
    let before_merge = Before {
        past: &past_merge,
        history: &hist3,
        moved: &moved,
    };
    let merged = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before_merge,
        NOW,
        &About::default(),
        |name| files_map.get(&name).cloned().ok_or("missing".into()),
    )
    .unwrap();
    let merged_list = the_list(&merged);
    assert_eq!(merged_list.air_assets.len(), 2);
    assert_eq!(
        merged_list.air_assets.get("pictures/a.webp"),
        Some(&asset(&pic_a))
    );
    assert_eq!(
        merged_list.air_assets.get("pictures/c.webp"),
        Some(&asset(&pic_c))
    );

    // Conflicting picture under same path between `Build::insides` (r1 has pic_a, r2 has pic_b) stops before signing!
    let past_conflict = [past[0].clone(), past[1].clone(), r3_ota];
    let before_conflict = Before {
        past: &past_conflict,
        history: &hist3,
        moved: &moved,
    };
    let conflict = back_to_app(
        std::slice::from_ref(&b1),
        &key(0, b"first"),
        &before_conflict,
        NOW,
        &About::default(),
        |name| files_map.get(&name).cloned().ok_or("missing".into()),
    )
    .unwrap_err();
    assert!(
        conflict
            .iter()
            .any(|it| it.contains("pictures/a.webp") && it.contains("different pictures")),
        "{conflict:?}"
    );
}

#[test]
fn keys_make_encrypts_pem_and_writes_release_der() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    let project = Folder::new("keys-encrypted");
    let first_pass = Secret::new_checked("first-pass-1234".into()).unwrap();
    let second_pass = Secret::new_checked("second-pass-5678".into()).unwrap();
    let keys = Keys::new(&project.0);
    let said = keys.make_protected(&first_pass, &second_pass).unwrap();
    assert!(said.contains("protected with a passphrase"), "{said}");
    assert!(said.contains("password manager"), "{said}");
    assert!(!said.contains("first-pass-1234"), "{said}");
    assert!(!said.contains("second-pass-5678"), "{said}");

    let folder = project.0.join(".keys");
    let first_pem = folder.join("release.pem");
    let second_pem = folder.join("second.pem");
    assert_eq!(
        fs::metadata(&folder).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&first_pem).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&second_pem).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(is_encrypted(&first_pem).unwrap());
    assert!(is_encrypted(&second_pem).unwrap());
    assert!(folder.join("release.der").is_file());
    assert!(folder.join("second.der").is_file());

    // `first_public()` reads `release.der` without ever prompting.
    let prompts = Arc::new(AtomicUsize::new(0));
    let count = prompts.clone();
    let session = Keys::new(&project.0).with_prompter(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok("first-pass-1234".into())
    });
    let pub_key = session.first_public().unwrap();
    assert_eq!(prompts.load(Ordering::SeqCst), 0);

    // Signing asks once and caches the unlocked passphrase across multiple calls.
    let sig1 = session.signed(None, b"payload one").unwrap();
    let sig2 = session.signed(None, b"payload two").unwrap();
    assert_eq!(prompts.load(Ordering::SeqCst), 1);
    let len1 = u32::from_le_bytes(sig1[..4].try_into().unwrap()) as usize;
    assert!(verify(&pub_key, b"payload one", &sig1[4..4 + len1]));
    let len2 = u32::from_le_bytes(sig2[..4].try_into().unwrap()) as usize;
    assert!(verify(&pub_key, b"payload two", &sig2[4..4 + len2]));
}

/// Generate a fresh key with the flags shared with LibreSSL. Never keep a private key in git.
#[test]
fn a_key_with_the_libressl_options_opens_and_signs() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let project = Folder::new("libressl-interop");
    let dir = project.0.join(".keys");
    let keys = Keys::new(&project.0);
    keys.make_unprotected().unwrap();
    let expected = keys.first_public().unwrap();
    fs::remove_file(dir.join("release.der")).unwrap();
    let mut child = Command::new("openssl")
        .args([
            "pkcs8",
            "-topk8",
            "-v2",
            "aes-256-cbc",
            "-passout",
            "stdin",
            "-in",
        ])
        .arg(dir.join("release.pem"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"test-passphrase-1234\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    fs::write(dir.join("release.pem"), output.stdout).unwrap();
    assert!(is_encrypted(&dir.join("release.pem")).unwrap());

    let keys = Keys::new(&project.0).with_prompter(|_| Ok("test-passphrase-1234".into()));
    let signed = keys.signed(None, b"cross-platform check").unwrap();
    let len = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
    assert!(verify(
        &expected,
        b"cross-platform check",
        &signed[4..4 + len]
    ));
    // Opening an older key without `.der` also writes `.keys/release.der`.
    assert_eq!(fs::read(dir.join("release.der")).unwrap(), expected);
}

#[test]
fn passphrase_validation_wrong_tries_and_no_terminal() {
    assert!(
        Secret::new_checked(String::new())
            .err()
            .unwrap()
            .contains("empty")
    );
    assert!(
        Secret::new_checked("only-eleven".into())
            .err()
            .unwrap()
            .contains("12 characters")
    );
    assert!(Secret::new_checked("line1\nline2".into()).is_err());

    let project = Folder::new("pass-tries");
    // Mismatching confirmation stops without writing any key.
    let mut answers = vec!["good-pass-1234", "other-pass-5678"].into_iter();
    let bad = Keys::new(&project.0)
        .with_prompter(move |_| Ok(answers.next().unwrap().into()))
        .make_missing(true)
        .unwrap_err();
    assert!(bad.contains("don't match"), "{bad}");
    assert!(!project.0.join(".keys/release.pem").exists());

    // Create a protected key, then test wrong passphrases (3 tries, no openssl output).
    let pass = Secret::new_checked("right-pass-9999".into()).unwrap();
    let second = Secret::new_checked("second-pass-9999".into()).unwrap();
    Keys::new(&project.0)
        .make_protected(&pass, &second)
        .unwrap();

    let mut wrong_three = vec!["wrong-1111", "wrong-2222", "wrong-3333"].into_iter();
    let err = Keys::new(&project.0)
        .with_prompter(move |_| Ok(wrong_three.next().unwrap().into()))
        .signed(None, b"hello")
        .unwrap_err();
    assert_eq!(err, "that isn't the passphrase");
    assert!(!err.contains("openssl") && !err.contains("bad decrypt"));

    // Succeeding on the 3rd try works cleanly.
    let mut third_works = vec!["wrong-1111", "wrong-2222", "right-pass-9999"].into_iter();
    let ok = Keys::new(&project.0)
        .with_prompter(move |_| Ok(third_works.next().unwrap().into()))
        .signed(None, b"hello");
    assert!(ok.is_ok(), "{ok:?}");

    // Without a terminal (headless test runner), stops immediately with a helpful fix.
    if !crate::prompt::has_tty() {
        let err = Keys::new(&project.0).signed(None, b"hello").unwrap_err();
        assert!(
            err.contains("No terminal") && err.contains("DRIP_SIGN_CMD"),
            "{err}"
        );
    }
}

#[test]
fn mismatched_der_stops_before_signing_and_older_project_gets_der() {
    let project = Folder::new("der-check");
    let other = Folder::new("der-other");
    let keys = Keys::new(&project.0);
    keys.make_unprotected().unwrap();
    let other_keys = Keys::new(&other.0);
    other_keys.make_unprotected().unwrap();

    // Remove `release.der` to simulate an older project: opening writes it back.
    let der = project.0.join(".keys/release.der");
    let expected = fs::read(&der).unwrap();
    fs::remove_file(&der).unwrap();
    assert!(!der.exists());
    assert_eq!(keys.first_public().unwrap(), expected);
    assert_eq!(fs::read(&der).unwrap(), expected);

    // Replace `release.der` with another key's public key: signing must refuse before signing.
    fs::write(&der, other_keys.first_public().unwrap()).unwrap();
    let err = keys.signed(None, b"test").unwrap_err();
    assert!(err.contains("don't belong together"), "{err}");
}

#[test]
fn protect_power_loss_at_every_step_and_rekey() {
    use std::os::unix::fs::PermissionsExt;

    let all_steps = [
        ProtectStep::CreatedTemp,
        ProtectStep::WrittenTemp,
        ProtectStep::VerifiedTemp,
        ProtectStep::SyncedTemp,
        ProtectStep::Renamed,
    ];
    for cut in all_steps {
        let project = Folder::new(&format!("protect-cut-{cut:?}"));
        let keys = Keys::new(&project.0);
        keys.make_unprotected().unwrap();
        let orig_first = keys.first_public().unwrap();
        let orig_second = keys.second_public().unwrap();

        let mut inputs = vec![
            "protect-pass-1111",
            "protect-pass-1111",
            "protect-pass-2222",
            "protect-pass-2222",
        ]
        .into_iter();
        let cut_keys =
            Keys::new(&project.0).with_prompter(move |_| Ok(inputs.next().unwrap().into()));
        let err = cut_keys
            .protect_with_hook(|_, step| {
                if step == cut {
                    Err("power gone".into())
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert_eq!(err, "power gone");

        // After power loss at `cut`, `release.pem` MUST still exist with mode 0600 and work!
        let pem = project.0.join(".keys/release.pem");
        assert_eq!(
            fs::metadata(&pem).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let check = Keys::new(&project.0).with_prompter(|_| Ok("protect-pass-1111".into()));
        let signed = check.signed(None, b"still works").unwrap();
        let len = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
        assert!(verify(&orig_first, b"still works", &signed[4..4 + len]));

        // Re-running `--protect` after a cut finishes cleanly and preserves both public keys.
        let finish_inputs: Vec<&str> = if cut == ProtectStep::Renamed {
            vec![
                "protect-pass-1111",
                "final-pass-1111",
                "final-pass-1111",
                "final-pass-2222",
                "final-pass-2222",
            ]
        } else {
            vec![
                "final-pass-1111",
                "final-pass-1111",
                "final-pass-2222",
                "final-pass-2222",
            ]
        };
        let mut iter = finish_inputs.into_iter();
        let done = Keys::new(&project.0)
            .with_prompter(move |_| Ok(iter.next().unwrap().into()))
            .protect()
            .unwrap();
        assert!(done.contains("backups stay unprotected"), "{done}");
        assert!(is_encrypted(&pem).unwrap());
        assert!(is_encrypted(&project.0.join(".keys/second.pem")).unwrap());
        let final_keys = Keys::new(&project.0).with_prompter(|_| Ok("final-pass-1111".into()));
        assert_eq!(final_keys.first_public().unwrap(), orig_first);
        assert_eq!(final_keys.second_public().unwrap(), orig_second);
        let signed = final_keys.signed(None, b"after protect").unwrap();
        let len = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
        assert!(verify(&orig_first, b"after protect", &signed[4..4 + len]));
    }

    // Rekeying an already protected key changes its passphrase while keeping the same public key.
    let project = Folder::new("protect-rekey");
    let p1 = Secret::new_checked("old-first-1111".into()).unwrap();
    let p2 = Secret::new_checked("old-second-2222".into()).unwrap();
    Keys::new(&project.0).make_protected(&p1, &p2).unwrap();
    let orig_first = Keys::new(&project.0).first_public().unwrap();
    let mut rekey_inputs = vec![
        "old-first-1111",
        "new-first-3333",
        "new-first-3333",
        "old-second-2222",
        "new-second-4444",
        "new-second-4444",
    ]
    .into_iter();
    let msg = Keys::new(&project.0)
        .with_prompter(move |_| Ok(rekey_inputs.next().unwrap().into()))
        .protect()
        .unwrap();
    assert!(msg.contains("Changed the passphrase"), "{msg}");
    // Old passphrase is now refused; new passphrase works with the exact same public key.
    let mut old_tries = vec!["old-first-1111", "old-first-1111", "old-first-1111"].into_iter();
    assert_eq!(
        Keys::new(&project.0)
            .with_prompter(move |_| Ok(old_tries.next().unwrap().into()))
            .signed(None, b"x")
            .unwrap_err(),
        "that isn't the passphrase"
    );
    let new_keys = Keys::new(&project.0).with_prompter(|_| Ok("new-first-3333".into()));
    let signed = new_keys.signed(None, b"rekeyed").unwrap();
    let len = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
    assert!(verify(&orig_first, b"rekeyed", &signed[4..4 + len]));
}

#[test]
fn external_sign_cmd_signs_list_and_passes_env_and_sha256() {
    use std::time::Duration;

    let project = Folder::new("ext-sign");
    let keys = Keys::new(&project.0);
    keys.make_unprotected().unwrap();
    let first_pub = keys.first_public().unwrap();
    let second_pub = keys.second_public().unwrap();

    // Move private keys away from `.keys/` so only `.der` stays in the project.
    let external_first = project.0.join("hsm-first.pem");
    let external_second = project.0.join("hsm-second.pem");
    fs::rename(project.0.join(".keys/release.pem"), &external_first).unwrap();
    fs::rename(project.0.join(".keys/second.pem"), &external_second).unwrap();
    assert!(!keys.has_first());

    let log_file = project.0.join("env.log");
    let cmd = format!(
        "printf '%s|%s|%s|%s\\n' \"$DRIP_SIGN_KIND\" \"$DRIP_SIGN_APP\" \"$DRIP_SIGN_KEY\" \"$DRIP_SIGN_SHA256\" >> '{}'; openssl dgst -sha256 -sign '{}'",
        log_file.display(),
        external_first.display()
    );
    let second_cmd = format!(
        "printf '%s|%s|%s|%s\\n' \"$DRIP_SIGN_KIND\" \"$DRIP_SIGN_APP\" \"$DRIP_SIGN_KEY\" \"$DRIP_SIGN_SHA256\" >> '{}'; openssl dgst -sha256 -sign '{}'",
        log_file.display(),
        external_second.display()
    );
    let ext = Keys::new(&project.0).with_signer(SignerConfig {
        first_cmd: Some(cmd),
        second_cmd: Some(second_cmd),
        second_explicit: false,
        wait_notice_after: Some(Duration::from_millis(50)),
    });
    assert!(ext.can_sign_first());

    // Sign a list, slip, and permission with the first key command.
    let payload = b"sample list bytes";
    let signed = ext
        .signed_for(
            SignKind::List,
            "in.example",
            SignKey::First,
            None,
            &first_pub,
            payload,
        )
        .unwrap();
    let len = u32::from_le_bytes(signed[..4].try_into().unwrap()) as usize;
    assert!(verify(&first_pub, payload, &signed[4..4 + len]));

    let second_signed = ext
        .signed_for(
            SignKind::Slip,
            "in.example",
            SignKey::Second,
            None,
            &second_pub,
            b"slip bytes",
        )
        .unwrap();
    let len2 = u32::from_le_bytes(second_signed[..4].try_into().unwrap()) as usize;
    assert!(verify(
        &second_pub,
        b"slip bytes",
        &second_signed[4..4 + len2]
    ));

    let logged = fs::read_to_string(&log_file).unwrap();
    let expected_sha = sha256(payload).to_string();
    let expected_slip_sha = sha256(b"slip bytes").to_string();
    assert!(
        logged.contains(&format!("list|in.example|first|{expected_sha}\n")),
        "{logged}"
    );
    assert!(
        logged.contains(&format!("slip|in.example|second|{expected_slip_sha}\n")),
        "{logged}"
    );

    // Slow command waits cleanly without timing out and still succeeds.
    let slow_cmd = format!(
        "sleep 0.15; openssl dgst -sha256 -sign '{}'",
        external_first.display()
    );
    let slow = Keys::new(&project.0).with_signer(SignerConfig {
        first_cmd: Some(slow_cmd),
        second_cmd: None,
        second_explicit: false,
        wait_notice_after: Some(Duration::from_millis(50)),
    });
    assert!(
        slow.signed_for(
            SignKind::Permission,
            "in.example",
            SignKey::First,
            None,
            &first_pub,
            b"perm"
        )
        .is_ok()
    );
}

#[test]
fn external_sign_cmd_wrong_key_raw_rs_empty_flood_and_escape_stderr_are_refused() {
    let project = Folder::new("ext-hostile");
    let keys = Keys::new(&project.0);
    keys.make_unprotected().unwrap();
    let first_pub = keys.first_public().unwrap();
    fs::remove_file(project.0.join(".keys/release.pem")).unwrap();

    let rogue = Folder::new("ext-rogue");
    let rogue_keys = Keys::new(&rogue.0);
    rogue_keys.make_unprotected().unwrap();
    let rogue_pem = rogue.0.join(".keys/release.pem");

    let run_cmd = |cmd: &str, expected: &[u8]| {
        Keys::new(&project.0)
            .with_signer(SignerConfig {
                first_cmd: Some(cmd.into()),
                ..SignerConfig::default()
            })
            .signed_for(
                SignKind::List,
                "in.example",
                SignKey::First,
                None,
                expected,
                b"important bytes",
            )
    };

    // 1. Another key's valid DER signature is refused.
    let wrong_key = run_cmd(
        &format!("openssl dgst -sha256 -sign '{}'", rogue_pem.display()),
        &first_pub,
    )
    .unwrap_err();
    assert!(wrong_key.contains("signature is wrong"), "{wrong_key}");

    // 2. Raw 64-byte output (not ASN.1 DER) is refused with a clear hint.
    let raw_64 = run_cmd("head -c 64 /dev/zero", &first_pub).unwrap_err();
    assert!(raw_64.contains("64 raw bytes"), "{raw_64}");

    // 3. Empty stdout is refused.
    let empty = run_cmd("true", &first_pub).unwrap_err();
    assert!(empty.contains("wrote no signature"), "{empty}");

    // 4. 10 MB stdout flood is stopped immediately without buffering 10 MB.
    let flood = run_cmd(
        "dd if=/dev/zero bs=1048576 count=10 2>/dev/null",
        &first_pub,
    )
    .unwrap_err();
    assert!(flood.contains("more than 72 bytes"), "{flood}");

    // 5. Non-zero exit with ANSI escape sequences and control characters in stderr is sanitized.
    let escaped = run_cmd(
        "printf '  \\033[31mboom\\033[0m\\033]0;evil\\007\\007\\r\\nsecond\\tline\\000  ' >&2; exit 7",
        &first_pub,
    )
    .unwrap_err();
    assert!(escaped.contains("boom second line"), "{escaped}");
    assert!(
        !escaped.chars().any(char::is_control),
        "control char leaked: {escaped:?}"
    );
    assert!(!escaped.contains('\x1b'), "escape leaked: {escaped:?}");

    // 6. Swapping `.keys/release.der` to match the rogue key is STILL refused when phones have `first_pub`.
    let rogue_pub = rogue_keys.first_public().unwrap();
    fs::write(project.0.join(".keys/release.der"), &rogue_pub).unwrap();
    let swapped = run_cmd(
        &format!("openssl dgst -sha256 -sign '{}'", rogue_pem.display()),
        &first_pub,
    )
    .unwrap_err();
    assert!(
        swapped.contains("doesn't match the public key that phones already have"),
        "{swapped}"
    );
}

#[test]
fn refresh_reuses_exact_hashes_updates_date_keeps_to_app_and_skips_in_history() {
    let app = http(1);
    let b1 = build(1, app.clone());
    let mut r1 = kept(1, &app, |_| ());
    r1.made_at = 1_000;
    let mut r2 = kept(2, &app, |l| {
        l.notes.insert("en".into(), "Keep me".into());
        l.important_at = 2;
    });
    r2.made_at = 2_000;
    let mut r3_preview = kept(3, &app, |l| {
        l.notes.insert("en".into(), "Preview note".into());
    });
    r3_preview.made_at = 3_000;

    let hist = History::new(BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            2,
            Sent {
                version: "1.1".into(),
                back_to: None,
                preview: None,
                refresh_of: None,
            },
        ),
        (
            3,
            Sent {
                version: "1.2".into(),
                back_to: None,
                preview: Some("exp".into()),
                refresh_of: None,
            },
        ),
    ]));
    let past = [r1.clone(), r2.clone(), r3_preview.clone()];

    // Refresh ignores preview 3 and refreshes release 2 as release 4, keeping notes/weight/hashes.
    let done = super::refresh(
        std::slice::from_ref(&b1),
        &r2.key,
        &past,
        &hist,
        9_000,
        |_| Ok(module(2)),
    )
    .unwrap();
    assert_eq!(done.of, 2);
    assert_eq!(done.plan.number, 4);
    let Way::Air(ref r4) = done.plan.groups[0].way else {
        panic!("expected Air");
    };
    assert_eq!(r4.list.number, 4);
    assert_eq!(r4.list.made_at, 9_000);
    assert_eq!(r4.list.files, r2.files);
    assert_eq!(r4.list.notes, r2.notes);
    assert_eq!(r4.list.important_at, 2);
    assert!(!r4.list.to_app);

    // History sees through refreshes: `@` is 4, `@-1` is 1 (skips 2 and preview 3), `code_of(4) == 2`.
    let hist4 = History::new(BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                ..Sent::default()
            },
        ),
        (
            2,
            Sent {
                version: "1.1".into(),
                ..Sent::default()
            },
        ),
        (
            3,
            Sent {
                version: "1.2".into(),
                preview: Some("exp".into()),
                ..Sent::default()
            },
        ),
        (
            4,
            Sent {
                version: "1.3".into(),
                refresh_of: Some(2),
                ..Sent::default()
            },
        ),
    ]));
    assert_eq!(hist4.find("@"), Ok(4));
    assert_eq!(hist4.find("@-1"), Ok(1));
    assert_eq!(hist4.code_of(4), 2);

    // Refreshing a `back to app` release keeps `to_app = true` and needs 0 modules.
    let mut r5_to_app = r2.clone();
    r5_to_app.number = 5;
    r5_to_app.to_app = true;
    r5_to_app.files.clear();
    r5_to_app.gone.clear();
    let hist5 = History::new(BTreeMap::from([
        (
            1,
            Sent {
                version: "1.0".into(),
                ..Sent::default()
            },
        ),
        (
            5,
            Sent {
                version: "1.4".into(),
                back_to: Some(BackTo::App),
                ..Sent::default()
            },
        ),
    ]));
    let done_to_app = super::refresh(
        std::slice::from_ref(&b1),
        &r2.key,
        &[r1, r5_to_app],
        &hist5,
        10_000,
        |_| Err("no module should be read for to_app refresh".into()),
    )
    .unwrap();
    assert_eq!(done_to_app.of, 5);
    let Way::Air(ref r6) = done_to_app.plan.groups[0].way else {
        panic!("expected Air");
    };
    assert!(r6.list.to_app);
    assert!(r6.list.files.is_empty());

    // Slip roundtrip and mutual exclusion with `back to` and `preview`.
    let name = |it: u8| Name([it; 32]);
    let slip = Slip {
        app: "in.example".into(),
        number: 4,
        version: "1.3".into(),
        at: 9_000,
        by: "Ann".into(),
        after: Some(name(1)),
        back_to: None,
        preview: None,
        refresh_of: Some(2),
        lists: vec![Listed {
            list: name(2),
            went: Went::Air(name(3)),
        }],
        build: None,
        ways_back: vec![],
    };
    let text = slip.encode();
    assert!(text.contains("refresh of 2\n"), "{text}");
    assert_eq!(Slip::decode(text.as_bytes()), Some(slip));
    assert_eq!(
        Slip::decode(text.replacen("refresh of 2", "refresh of 0", 1).as_bytes()),
        None
    );
    assert_eq!(
        Slip::decode(
            text.replacen("refresh of 2\n", "back to 1\nrefresh of 2\n", 1)
                .as_bytes()
        ),
        None
    );
}
