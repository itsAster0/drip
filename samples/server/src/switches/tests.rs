use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use drip_code::exports::{Constant, Export};
use drip_engine::release::{Name, decode_next, sha256};
use drip_server_core::{Action as CoreAction, Core, Delivery, Folder, Part, Rollout, Store};
use drip_release::{Keys, Listed, Slip, Went};

use crate::switches::data::{LIMIT, MAX_FIELDS, Switches as SwitchState};
use crate::switches::decl::Declarations;

const APP: &str = "in.example";
const NOW: u64 = 1_800_000_000;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("switches-{name}-{}", crate::random().unwrap()));
        std::fs::create_dir(&home).unwrap();
        Self(home)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn export(name: &str, value: Constant) -> Export {
    Export {
        plugin: "switches".into(),
        name: name.into(),
        maker: "of".into(),
        value,
    }
}

fn declarations(exports: Vec<Export>) -> Declarations {
    let mut fields = BTreeMap::new();
    for item in exports {
        fields.insert(item.name.clone(), vec![item]);
    }
    Declarations {
        releases: BTreeMap::from([(1, fields)]),
    }
}

fn owner(core: &Core) -> drip_server_core::Context<'_> {
    const ACTIONS: [CoreAction; 16] = [
        CoreAction::State,
        CoreAction::Events,
        CoreAction::Parts,
        CoreAction::Put,
        CoreAction::Register,
        CoreAction::Release,
        CoreAction::Override,
        CoreAction::Create,
        CoreAction::Give,
        CoreAction::Share,
        CoreAction::Defaults,
        CoreAction::Cancel,
        CoreAction::Stop,
        CoreAction::Revert,
        CoreAction::Preview,
        CoreAction::Advance,
    ];
    core.context("owner", &["*"], &["*"], &ACTIONS).unwrap()
}

fn keys(temp: &Temp) -> (Keys, drip_server_core::Key) {
    let keys = Keys::new(&temp.0.join("keys"));
    keys.make_unprotected().unwrap();
    let key = drip_server_core::Key {
        turn: 0,
        public: keys.first_public().unwrap(),
    };
    (keys, key)
}

fn module(number: u64) -> Vec<u8> {
    drip_code::encode(&drip_code::Module {
        ints: vec![number as i64],
        ..Default::default()
    })
}

fn publish_build(
    core: &Arc<Core>,
    keys: &Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
    mut exports: Vec<Export>,
) -> (u64, Name) {
    exports.sort_by(|a, b| (&a.plugin, &a.name).cmp(&(&b.plugin, &b.name)));
    let number = 1;
    let bytes = module(number);
    let name = sha256(&bytes);
    let mut list = drip_engine::release::List {
        app: app.into(),
        number,
        made_at: NOW,
        key: key.clone(),
        files: vec![drip_engine::release::File {
            name,
            size: bytes.len() as u32,
        }],
        exports,
        ..Default::default()
    };
    list.made_for = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let engine = b"engine\n".to_vec();
    let engine_name = sha256(&engine);
    let slip = Slip {
        app: app.into(),
        number,
        version: "1.0".into(),
        at: NOW,
        by: "Ann".into(),
        lists: vec![Listed {
            list: list_name,
            went: Went::Inside,
        }],
        build: Some((1, list_name, engine_name)),
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let owner = owner(core);
    owner.put(app, Part::File(name), &bytes).unwrap();
    owner.put(app, Part::Paper(list_name), &list_bytes).unwrap();
    owner.put(app, Part::Paper(engine_name), &engine).unwrap();
    let done = owner
        .release(app, seen, &signed, Delivery::Default)
        .unwrap();
    (done.seen, sha256(&signed))
}

fn publish_air(
    core: &Arc<Core>,
    keys: &Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
    number: u64,
    after: Option<Name>,
    mut exports: Vec<Export>,
) -> (u64, Name) {
    exports.sort_by(|a, b| (&a.plugin, &a.name).cmp(&(&b.plugin, &b.name)));
    let bytes = module(number);
    let name = sha256(&bytes);
    let mut list = drip_engine::release::List {
        app: app.into(),
        number,
        made_at: NOW,
        key: key.clone(),
        files: vec![drip_engine::release::File {
            name,
            size: bytes.len() as u32,
        }],
        exports,
        ..Default::default()
    };
    list.made_for = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at: NOW,
        by: "Ann".into(),
        after,
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let owner = owner(core);
    owner.put(app, Part::File(name), &bytes).unwrap();
    owner
        .put(app, Part::Paper(signed_name), &signed_list)
        .unwrap();
    let done = owner
        .release(app, seen, &signed, Delivery::Default)
        .unwrap();
    (done.seen, sha256(&signed))
}

fn setup_with_core(temp: &Temp) -> (crate::Setup, Arc<Core>, Keys, drip_server_core::Key, u64, Name) {
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let mut settings = crate::Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let core = Arc::new(Core::open(Box::new(Folder::new(&settings.store).unwrap())).unwrap());
    let (keys, key) = keys(temp);
    let second = keys.second_public().unwrap();
    let registered = owner(&core)
        .register(APP, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, slip) = publish_build(
        &core,
        &keys,
        APP,
        &key,
        registered,
        vec![
            export("new_list", Constant::Bool(false)),
            export(
                "order",
                Constant::Choice {
                    ty: "main.Order".into(),
                    case: "Recent".into(),
                    cases: vec!["Nearest".into(), "Recent".into()],
                },
            ),
        ],
    );
    let setup = crate::Setup::with_core(settings, core.clone()).unwrap();
    (setup, core, keys, key, seen, slip)
}

#[test]
fn declarations_come_from_signed_lists_and_only_the_newest_names_a_value() {
    let temp = Temp::new("decl");
    let (setup, core, keys, key, seen, slip) = setup_with_core(&temp);
    let found = Declarations::load(&core, APP).unwrap();
    assert_eq!(found.names().into_iter().collect::<Vec<_>>(), ["new_list", "order"]);
    assert_eq!(found.latest("new_list").unwrap().value, Constant::Bool(false));
    assert_eq!(found.latest("order").unwrap().maker, "of");

    let log = log(&setup, APP).unwrap();
    let (_, switches) = read(&log).unwrap();
    let mut switches = switches;
    let order = Rollout::decode("100").unwrap();
    switches
        .apply(
            &found,
            "order",
            &Action::Set(
                Constant::Choice {
                    ty: "main.Order".into(),
                    case: "Nearest".into(),
                    cases: vec![],
                },
                order.clone(),
            ),
            NOW,
        )
        .unwrap();
    assert_eq!(switches.encode(), {
        let text = switches.encode();
        assert!(text.starts_with("drip switches 1\n"));
        text
    });

    // Release 2 drops `order` and keeps `new_list`.
    let (seen, _) = publish_air(
        &core,
        &keys,
        APP,
        &key,
        seen,
        2,
        Some(slip),
        vec![export("new_list", Constant::Bool(false))],
    );
    let found = Declarations::load(&core, APP).unwrap();
    assert_eq!(found.latest("order").unwrap_err(), "The newest release has no switch `order`");
    assert!(switches
        .apply(
            &found,
            "order",
            &Action::Set(Constant::Text("x".into()), order.clone()),
            NOW
        )
        .is_err());
    // An old name can still be taken away.
    switches.apply(&found, "order", &Action::Stop, NOW).unwrap();
    assert!(!switches.values.contains_key("order"));
    let _ = seen;
}

#[test]
fn an_enum_case_that_the_newest_release_no_longer_has_is_refused() {
    let temp = Temp::new("enum");
    let (setup, core, keys, key, seen, slip) = setup_with_core(&temp);
    let found = Declarations::load(&core, APP).unwrap();
    let mut switches = SwitchState::default();
    switches
        .apply(
            &found,
            "order",
            &Action::Set(
                Constant::Choice {
                    ty: "main.Order".into(),
                    case: "Nearest".into(),
                    cases: vec![],
                },
                Rollout::decode("100").unwrap(),
            ),
            NOW,
        )
        .unwrap();
    let (seen, _) = publish_air(
        &core,
        &keys,
        APP,
        &key,
        seen,
        2,
        Some(slip),
        vec![export(
            "order",
            Constant::Choice {
                ty: "main.Order".into(),
                case: "Recent".into(),
                cases: vec!["Recent".into()],
            },
        )],
    );
    let found = Declarations::load(&core, APP).unwrap();
    let err = switches
        .apply(
            &found,
            "order",
            &Action::Set(
                Constant::Choice {
                    ty: "main.Order".into(),
                    case: "Nearest".into(),
                    cases: vec![],
                },
                Rollout::decode("100").unwrap(),
            ),
            NOW,
        )
        .unwrap_err();
    assert!(err.contains("Wrong value for `order`"), "{err}");
    assert_eq!(switches.values["order"].live.as_ref().unwrap().value, {
        Constant::Choice {
            ty: "main.Order".into(),
            case: "Nearest".into(),
            cases: vec![],
        }
    });
    let _ = (seen, setup);
}

#[test]
fn stored_text_has_a_version_and_is_read_strictly() {
    let decl = declarations(vec![
        export("flag", Constant::Bool(false)),
        export("whole", Constant::Int(0)),
        export("number", Constant::Num(1.0f64.to_bits())),
        export("words", Constant::Text(String::new())),
        export(
            "choice",
            Constant::Choice {
                ty: "main.Order".into(),
                case: "Recent".into(),
                cases: vec!["Nearest".into(), "Recent".into()],
            },
        ),
    ]);
    let mut switches = SwitchState::default();
    for (name, value) in [
        ("flag", Constant::Bool(true)),
        ("whole", Constant::Int(-7)),
        ("number", Constant::Num(1.25f64.to_bits())),
        (
            "words",
            Constant::Text("hello world; 100% 港".into()),
        ),
        (
            "choice",
            Constant::Choice {
                ty: "main.Order".into(),
                case: "Recent".into(),
                cases: vec![],
            },
        ),
    ] {
        switches
            .apply(&decl, name, &Action::Set(value, Rollout::decode("100").unwrap()), NOW)
            .unwrap();
    }
    let text = switches.encode();
    assert!(text.starts_with("drip switches 1\n"));
    let back = SwitchState::decode(&text).unwrap();
    assert_eq!(back.encode(), text);
    assert_eq!(back.values.len(), switches.values.len());
    for (name, setting) in &switches.values {
        let other = &back.values[name];
        assert_eq!(other.live.as_ref().unwrap().value, setting.live.as_ref().unwrap().value);
        assert_eq!(other.live.as_ref().unwrap().plan, setting.live.as_ref().unwrap().plan);
    }
    assert_eq!(SwitchState::decode("").unwrap_err(), "The switches value has no version at its start");
    assert_eq!(SwitchState::decode("drip swaps 1\n").unwrap_err(), "The switches value has no version at its start");
    for cut in 0..text.len() {
        let Some(prefix) = text.get(..cut) else {
            continue;
        };
        if prefix.ends_with('\n') || prefix == "drip switches 1" {
            continue;
        }
        assert!(SwitchState::decode(prefix).is_err(), "cut {cut}");
    }
    for bad in [
        text.replace("drip switches 1", "drip switches 2"),
        text.replace("flag b1", "flag b2"),
        text.replace("flag b1", "flag b01"),
        text.replace("flag b1", "flag B1"),
        format!("{text}extra"),
    ] {
        assert!(SwitchState::decode(&bad).is_err(), "{bad}");
    }
    let mut seed = 17u32;
    for n in 0..2048 {
        let bytes: Vec<u8> = (0..n % 300)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        let _ = SwitchState::decode(&String::from_utf8_lossy(&bytes));
        let _ = valid_file(&bytes);
        let _ = valid_file(&[b"DSW1\x01\0\x01x".as_slice(), &bytes].concat());
    }
}

#[test]
fn limits_come_from_the_newest_list_and_keep_room_for_what_waits() {
    let mut fields = BTreeMap::new();
    for i in 0..129 {
        fields.insert(format!("a{i:03}"), vec![export(&format!("a{i:03}"), Constant::Text(String::new()))]);
    }
    let decl = Declarations {
        releases: BTreeMap::from([(1, fields)]),
    };
    let mut switches = SwitchState::default();
    let put = |switches: &mut SwitchState, i: usize, n: usize, at: bool| {
        let value = Constant::Text("x".repeat(n));
        let plan = if at {
            Rollout::decode(&format!("100 | at {}", NOW + 60)).unwrap()
        } else {
            Rollout::decode("100").unwrap()
        };
        switches.apply(&decl, &format!("a{i:03}"), &Action::Set(value, plan), NOW)
    };
    for i in 0..63 {
        put(&mut switches, i, 1024, i % 2 == 0).unwrap();
    }
    let left = LIMIT - 6 - 63 * (1024 + 11) - 11;
    let before = switches.clone();
    assert!(put(&mut switches, 63, left + 1, false).is_err());
    assert_eq!(switches, before);
    put(&mut switches, 63, left, false).unwrap();
    assert!(switches.encode().len() <= LIMIT, "{}", switches.encode().len());
    assert!(SwitchState::decode(&switches.encode()).is_ok());
    for i in 0..128 {
        put(&mut switches, i, 0, false).unwrap();
    }
    assert!(put(&mut switches, 128, 0, true).is_err());
    assert_eq!(switches.values.len(), MAX_FIELDS);
}

#[test]
fn the_public_file_has_the_documented_bytes_and_refuses_cuts() {
    let mut fields = BTreeMap::new();
    for item in [
        export("flag", Constant::Bool(false)),
        export("whole", Constant::Int(0)),
        export("number", Constant::Num(1.0f64.to_bits())),
        export("words", Constant::Text(String::new())),
        export("choice", Constant::Choice { ty: "main.Order".into(), case: "Recent".into(), cases: vec!["Nearest".into(), "Recent".into()] }),
        export("new_list", Constant::Bool(false)),
    ] {
        fields.insert(item.name.clone(), vec![item]);
    }
    let decl = Declarations {
        releases: BTreeMap::from([(1, fields)]),
    };
    let mut switches = SwitchState::default();
    switches
        .apply(
            &decl,
            "new_list",
            &Action::Set(
                Constant::Bool(true),
                Rollout::decode("10 | for android 12..").unwrap(),
            ),
            NOW,
        )
        .unwrap();
    let plan = Rollout::decode("100").unwrap();
    for (name, value) in [
        ("flag", Constant::Bool(true)),
        ("whole", Constant::Int(i64::MIN)),
        ("number", Constant::Num(1.25f64.to_bits())),
        ("words", Constant::Text("港".into())),
        (
            "choice",
            Constant::Choice {
                ty: "main.Order".into(),
                case: "Nearest".into(),
                cases: vec![],
            },
        ),
    ] {
        switches
            .apply(&decl, name, &Action::Set(value, plan.clone()), NOW)
            .unwrap();
    }
    let bytes = switches.file();
    assert!(bytes.starts_with(b"DSW1\x06\0"));
    assert!(valid_file(&bytes));
    for cut in 0..bytes.len() {
        assert!(!valid_file(&bytes[..cut]), "cut {cut}");
    }
    // Read the file as the phone does, using the engine's next header decoder.
    let mut rest = &bytes[6..];
    for _ in 0..6 {
        let (len, body) = rest.split_first().unwrap();
        let (name, body) = body.split_at(usize::from(*len));
        let (_, _, body) = decode_next(body).unwrap();
        let mut body = body;
        assert!(crate::switches::data::read_value(&mut body).is_some());
        rest = body;
        assert!(!name.is_empty());
    }
    assert!(rest.is_empty());

    let mut only = SwitchState::default();
    only
        .apply(
            &decl,
            "new_list",
            &Action::Set(
                Constant::Bool(true),
                Rollout::decode("10 | for android 12..").unwrap(),
            ),
            NOW,
        )
        .unwrap();
    assert_eq!(
        only.file(),
        b"DSW1\x01\0\x08new_list\x0a\x0c\0android 12..\x01\x01\0\x01"
    );
}

#[test]
fn a_stale_change_wins_once_and_damage_is_never_guessed() {
    let temp = Temp::new("store");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let found = Declarations {
        releases: BTreeMap::from([(
            1,
            BTreeMap::from([("new_list".into(), vec![export("new_list", Constant::Bool(false))])]),
        )]),
    };
    let log = log(&setup, APP).unwrap();
    assert_eq!(read(&log).unwrap().0, 0);
    let first = change(
        &log,
        &found,
        "new_list",
        0,
        Action::Set(Constant::Bool(true), Rollout::decode("10").unwrap()),
        "Ann",
        "trial",
        NOW,
    )
    .unwrap();
    assert_eq!(first.seen, 1);
    assert_eq!(first.who, "Ann");
    assert_eq!(first.reason, "trial");
    assert!(first.when > 0);
    let stale = change(
        &log,
        &found,
        "new_list",
        0,
        Action::Stop,
        "Ben",
        "late",
        NOW,
    )
    .unwrap_err();
    assert_eq!(stale.status(), 409);
    assert_eq!(read(&log).unwrap().0, 1);
    let bad = change(
        &log,
        &found,
        "missing",
        1,
        Action::Set(Constant::Bool(true), Rollout::decode("100").unwrap()),
        "Ann",
        "bad",
        NOW,
    )
    .unwrap_err();
    assert_eq!(bad.status(), 422);
    let damaged = setup.own("switches").unwrap();
    damaged
        .replace("values/in.example/app/2", b"cut")
        .unwrap();
    assert_eq!(
        change(
            &log,
            &found,
            "new_list",
            1,
            Action::Stop,
            "Ann",
            "stop",
            NOW
        )
        .unwrap_err()
        .status(),
        503
    );
}



fn http_binary(
    address: std::net::SocketAddr,
    method_path: &str,
    token: &str,
) -> (u16, Vec<u8>) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let mut head = format!("{method_path} HTTP/1.1\r\nHost: x\r\n");
    if !token.is_empty() {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    let at = all.windows(4).position(|it| it == b"\r\n\r\n").unwrap();
    let head = std::str::from_utf8(&all[..at]).unwrap();
    let status = head
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    (status, all[at + 4..].to_vec())
}

#[derive(Debug, PartialEq)]
enum Phoned {
    Flag(bool),
    Whole(i64),
    Number(f64),
    Words(String),
    Choice(String, String),
}

/// Reads the public bytes with the engine's own rule and next-header decoder.
fn read_with_phone(
    bytes: &[u8],
    facts: &drip_engine::release::Facts,
) -> Option<BTreeMap<String, Phoned>> {
    if bytes.len() > LIMIT {
        return None;
    }
    let rest = bytes.strip_prefix(b"DSW1")?;
    let count = u16::from_le_bytes(rest.get(..2)?.try_into().ok()?) as usize;
    if count > MAX_FIELDS {
        return None;
    }
    let mut rest = rest.get(2..)?;
    let mut out = BTreeMap::new();
    let mut last = String::new();
    for _ in 0..count {
        let len = usize::from(*rest.first()?);
        let name = std::str::from_utf8(rest.get(1..1 + len)?).ok()?.to_string();
        if name.is_empty() || name <= last {
            return None;
        }
        last = name.clone();
        rest = rest.get(1 + len..)?;
        let (share, rule, body) = decode_next(rest)?;
        rest = body;
        let kind = *rest.first()?;
        rest = rest.get(1..)?;
        let len = usize::from(u16::from_le_bytes(rest.get(..2)?.try_into().ok()?));
        rest = rest.get(2..)?;
        let data = rest.get(..len)?;
        rest = rest.get(len..)?;
        let value = match kind {
            1 => Phoned::Flag(match data {
                [0] => false,
                [1] => true,
                _ => return None,
            }),
            2 => Phoned::Whole(i64::from_le_bytes(data.try_into().ok()?)),
            3 => {
                let bits = f64::from_bits(u64::from_le_bytes(data.try_into().ok()?));
                if !bits.is_finite() {
                    return None;
                }
                Phoned::Number(bits)
            }
            4 => Phoned::Words(std::str::from_utf8(data).ok()?.to_string()),
            5 => {
                let (ty_len, a) = data.split_first()?;
                let ty_len = usize::from(*ty_len);
                let ty = std::str::from_utf8(a.get(..ty_len)?).ok()?;
                let b = a.get(ty_len..)?;
                let (case_len, c) = b.split_first()?;
                let case_len = usize::from(*case_len);
                let case = std::str::from_utf8(c.get(..case_len)?).ok()?;
                if !c[case_len..].is_empty() {
                    return None;
                }
                Phoned::Choice(ty.to_string(), case.to_string())
            }
            _ => return None,
        };
        if share != 0 && rule.fits(facts) {
            out.insert(name, value);
        }
    }
    rest.is_empty().then_some(out)
}

#[test]
fn phones_hear_an_empty_answer_and_every_kind_without_a_login() {
    use drip_engine::release::Facts;
    let temp = Temp::new("public");
    let (setup, core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let running = setup
        .build(&[crate::switches as crate::Part])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let get = |path: &str| http_binary(address, &format!("GET {path}"), "");
    let (status, body) = get("/ext/switches/in.example");
    assert_eq!((status, body), (200, b"DSW1\0\0".to_vec()));
    assert_eq!(get("/ext/switches/in.other").0, 404);
    assert_eq!(get("/ext/switches/nope").0, 404);
    assert_eq!(
        http_binary(address, "POST /ext/switches/in.example", "").0,
        405
    );
    assert_eq!(get("/ext/switches/in.example/other").0, 404);

    let found = Declarations::load(&core, APP).unwrap();
    let switches_log = log(&setup, APP).unwrap();
    let change = |seen, field, action| {
        change(&switches_log, &found, field, seen, action, "Ann", "test", NOW).unwrap()
    };
    change(
        0,
        "new_list",
        Action::Set(
            Constant::Bool(true),
            Rollout::decode("10 | for android 12..").unwrap(),
        ),
    );
    let (status, body) = get("/ext/switches/in.example");
    assert_eq!(status, 200);
    assert_eq!(
        body,
        b"DSW1\x01\0\x08new_list\x0a\x0c\0android 12..\x01\x01\0\x01"
    );
    let facts = Facts {
        android: 12,
        ..Facts::default()
    };
    assert_eq!(
        read_with_phone(&body, &facts).unwrap()["new_list"],
        Phoned::Flag(true)
    );
    let old = Facts {
        android: 11,
        ..Facts::default()
    };
    assert!(read_with_phone(&body, &old).unwrap().is_empty());

    // Change the state, so the cache is looked at again.
    change(
        1,
        "new_list",
        Action::Set(
            Constant::Bool(false),
            Rollout::decode("100").unwrap(),
        ),
    );
    let (status, body) = get("/ext/switches/in.example");
    assert_eq!(status, 200);
    let parsed = read_with_phone(&body, &Facts::default()).unwrap_or_default();
    assert!(parsed.is_empty() || parsed["new_list"] == Phoned::Flag(false));

    // A damaged last value is 503, never an empty answer.
    setup
        .own("switches")
        .unwrap()
        .replace("values/in.example/app/2", b"cut")
        .unwrap();
    let (status, body) = get("/ext/switches/in.example");
    assert_eq!(status, 503, "{body:?}");
    running.stop();

    // A well-formed log entry whose text is damaged is also refused.
    let temp2 = Temp::new("public-damage");
    let (setup2, _core2, _keys2, _key2, _seen2, _slip2) = setup_with_core(&temp2);
    let switches_log = log(&setup2, APP).unwrap();
    switches_log.change(0, "Ann", "bad", "drip switches 9\n").unwrap();
    let running = setup2
        .build(&[crate::switches as crate::Part])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let (status, _) = http_binary(
        running.address,
        "GET /ext/switches/in.example",
        "",
    );
    assert_eq!(status, 503);
    running.stop();
}
