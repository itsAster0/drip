use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use drip_code::{Module, encode};
use drip_engine::release::{Error, Feature, Field, Kind, Look, Releases, Shape, Type};
use drip_fuzz::Rng;

use super::*;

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
            features: BTreeMap::from([(effect("Http.get"), gives(Type::Text))]),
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
        .insert(effect("Camera.scan"), gives(Type::Text));
    app.list.permissions.insert("CAMERA".into());
    app.native.insert("camera".into(), sha256(b"camera"));
    app
}

fn build(number: u32, app: App) -> Build {
    Build { number, app }
}

/// Stands for the compiler: `if has Camera.scan { .. } else { .. }` in the second of three modules.
fn scanner(can: &List) -> Result<Made, String> {
    let mut list = http(0).list;
    let has = can.features.contains_key(&effect("Camera.scan"));
    if has {
        list.features
            .insert(effect("Camera.scan"), gives(Type::Text));
        list.permissions.insert("CAMERA".into());
    }
    Ok(Made {
        list,
        modules: vec![module(1), module(if has { 10 } else { 11 }), module(3)],
    })
}

/// The scripts that are inside `http` already.
fn unchanged(_: &List) -> Result<Made, String> {
    Ok(Made {
        list: http(0).list,
        modules: vec![module(1), module(2)],
    })
}

fn sent(plan: &Plan) -> Vec<Past> {
    let groups = plan.groups.iter().filter_map(|group| match &group.way {
        Way::Air(release) => Some(Past {
            made_for: group.short_name.clone(),
            list: release.list.clone(),
        }),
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
        "Release 4\n\
         Over the air to builds 40, 41: 3 files, 120 bytes\n\
         Over the air to build 42: 3 files, 120 bytes\n\
         No new web addresses\n"
    );
    // The release for 42 is refused by 41, and the other one has no trace of the camera.
    let [Way::Air(small), Way::Air(large)] = [&plan.groups[0].way, &plan.groups[1].way] else {
        panic!("{plan}");
    };
    let old = &builds[1].app.list;
    assert_eq!(accept(old, old, &small.list), Ok(()));
    assert!(matches!(accept(old, old, &large.list), Err(Error::Lacks(lacks)) if lacks.len() == 2));
    assert!(!small.list.permissions.contains("CAMERA"));

    // Once that is sent, nothing is left to do.
    let past = sent(&plan);
    let again = super::plan(&builds, &now, &past, scanner).unwrap();
    assert_eq!(
        again.to_string(),
        "Nothing has changed since the last release\n"
    );
    // A new build with the camera, which holds the last release, changes nothing for the older ones.
    let mut newest = with_camera(http(4));
    newest.list.files.clone_from(&large.list.files);
    let builds = [&builds[..], &[build(43, newest)]].concat();
    let again = super::plan(&builds, &now, &past, scanner).unwrap();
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
        "Release 3\n\
         Over the air to builds 40, 41: 3 files, 120 bytes\n\
         No new web addresses\n"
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
        "Release 3\n\
         Nothing new for builds 40, 41\n\
         The store needs build 42:\n  \
           the native half of http changed\n\
         No new web addresses\n"
    );
    let mut engine = http(0);
    engine.native.insert("engine".into(), sha256(b"newer"));
    assert!(message(&engine, unchanged).contains("  the engine changed\n"));
    // Both at once.
    assert_eq!(
        message(&with_camera(http(0)), scanner),
        "Release 3\n\
         Over the air to builds 40, 41: 3 files, 120 bytes\n\
         The store needs build 42:\n  \
           the native half of camera is new\n  \
           the effect Camera.scan is new\n  \
           the permission CAMERA is new\n\
         No new web addresses\n"
    );
    // A native function with another look, and one that is gone.
    let mut changed = http(0);
    changed
        .list
        .features
        .insert(effect("Http.get"), gives(Type::Int));
    changed.list.permissions.clear();
    let why = differences(&http(0), &changed);
    let gone = "the permission INTERNET is gone";
    assert_eq!(why, ["the effect Http.get looks different", gone]);
    // The first build of all.
    let first = plan(&[], &http(0), &[], unchanged).unwrap();
    assert_eq!(
        first.to_string(),
        "Release 1\n\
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
        "Release 3\n\
         Only with an app from the store for build 41:\n  \
           the permission CONTACTS is missing\n\
         The store needs build 42:\n  \
           the permission CONTACTS is new\n\
         No new web addresses\n"
    );
    // Scripts that need it, in an app that doesn't ask for it.
    let refused = super::plan(&builds, &http(0), &[], make).unwrap();
    assert!(refused.store.is_none());
    assert!(matches!(refused.groups[0].way, Way::Store(_)));
    let mut engine = http(0);
    engine.native.clear();
    assert_eq!(
        super::plan(&builds, &engine, &[], make),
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
    let why =
        "saved app.dark: it has another type, unlike in release 2. Give the new value a new name";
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
    for name in ["Http.get", "Http.post", "Camera.scan", "Clock.wait"] {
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
    let verify = |list: &[u8], signature: &[u8]| pretend_sign(list) == signature;
    Releases::start(&folder.0, inside.clone(), Box::new(verify))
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
        };
        let agree = |past: &[Past], running: &List, made: Made, phone: Option<&mut Releases>| {
            let number = past.last().map_or(1, |past| past.list.number) + 1;
            let release = Release::new(made.clone(), &app.list.app, number).unwrap();
            let plan = plan(&builds, &app, past, |_| Ok(made.clone()));
            let computer =
                matches!(&plan, Ok(plan) if plan.groups[0].way == Way::Air(release.clone()));
            let answer = match phone {
                Some(phone) => offer(phone, &release),
                None => accept(&app.list, running, &release.list),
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
            phone.as_mut().unwrap().finish().unwrap();
            phone = Some(on_phone(folder, &app.list));
            phone.as_mut().unwrap().shown().unwrap();
        }
        let past = [Past {
            made_for: app.list.short_name(),
            list: first.list.clone(),
        }];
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

#[test]
fn a_signature_by_openssl_is_right_and_one_changed_bit_is_not() {
    let project = Folder::new("sign");
    let keys = Keys::new(&project.0);
    assert!(keys.public().is_err());
    keys.make().unwrap();
    assert!(keys.make().is_err(), "it replaced a key");
    assert!(project.0.join(".keys/release.pem").exists());
    let public = keys.public().unwrap();

    let builds = [build(40, http(1)), build(42, with_camera(http(3)))];
    let plan = plan(&builds, &with_camera(http(0)), &[], scanner).unwrap();
    let signed = plan.sign(&keys, &public, &builds).unwrap();
    assert_eq!(signed.len(), 2);
    let phone = Folder::new("phone");
    let key = public.clone();
    let verify = move |list: &[u8], signature: &[u8]| sign::verify(&key, list, signature);
    let started = Releases::start(&phone.0, builds[0].app.list.clone(), Box::new(verify));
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
    thread::scope(|scope| {
        for bits in bits.chunks(bits.len().div_ceil(4)) {
            let key = public.clone();
            scope.spawn(move || {
                let verify: Box<Verify> = Box::new(move |list, sig| sign::verify(&key, list, sig));
                assert!(open(bytes, &*verify).is_ok());
                for bit in bits {
                    let mut bad = bytes.clone();
                    bad[bit / 8] ^= 1 << (bit % 8);
                    assert_eq!(open(&bad, &*verify), Err(Error::Signature), "bit {bit}");
                }
            });
        }
    });

    // Signed with a key that the apps in the store don't have.
    let other = Folder::new("other");
    let others = Keys::new(&other.0);
    others.make().unwrap();
    let wrong = plan.sign(&others, &public, &builds);
    assert_eq!(wrong.unwrap_err(), "the signature is wrong");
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
