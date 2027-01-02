use super::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use drip_code::exports::{Constant, Export};
use drip_engine::release::{Name, decode_next, sha256};
use drip_release::{Keys, Listed, Slip, Went};
use drip_server_core::{Action as CoreAction, Core, Delivery, Folder, Part, Rollout, Store};

use super::Part as SwitchesPart;
use crate::switches::data::{LIMIT, MAX_FIELDS, Switches as SwitchState, valid_file};
use crate::switches::decl::Declarations;
use crate::switches::json::Json;

const APP: &str = "in.example";
const NOW: u64 = 1_800_000_000;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("switches-{name}-{}", crate::random().unwrap()));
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

#[allow(clippy::too_many_arguments)]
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

fn setup_with_core(
    temp: &Temp,
) -> (
    crate::Setup,
    Arc<Core>,
    Keys,
    drip_server_core::Key,
    u64,
    Name,
) {
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let mut settings = crate::Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&settings.store).unwrap()), || NOW).unwrap(),
    );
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
    assert_eq!(
        found.names().into_iter().collect::<Vec<_>>(),
        ["new_list", "order"]
    );
    assert_eq!(
        found.latest("new_list").unwrap().value,
        Constant::Bool(false)
    );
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
    assert_eq!(
        found.latest("order").unwrap_err(),
        "The newest release has no switch `order`"
    );
    assert!(
        switches
            .apply(
                &found,
                "order",
                &Action::Set(Constant::Text("x".into()), order.clone()),
                NOW
            )
            .is_err()
    );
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
        ("words", Constant::Text("hello world; 100% 港".into())),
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
            .apply(
                &decl,
                name,
                &Action::Set(value, Rollout::decode("100").unwrap()),
                NOW,
            )
            .unwrap();
    }
    let text = switches.encode();
    assert!(text.starts_with("drip switches 1\n"));
    let back = SwitchState::decode(&text).unwrap();
    assert_eq!(back.encode(), text);
    assert_eq!(back.values.len(), switches.values.len());
    for (name, setting) in &switches.values {
        let other = &back.values[name];
        assert_eq!(
            other.live.as_ref().unwrap().value,
            setting.live.as_ref().unwrap().value
        );
        assert_eq!(
            other.live.as_ref().unwrap().plan,
            setting.live.as_ref().unwrap().plan
        );
    }
    assert_eq!(
        SwitchState::decode("").unwrap_err(),
        "The switches value has no version at its start"
    );
    assert_eq!(
        SwitchState::decode("drip swaps 1\n").unwrap_err(),
        "The switches value has no version at its start"
    );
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
        fields.insert(
            format!("a{i:03}"),
            vec![export(&format!("a{i:03}"), Constant::Text(String::new()))],
        );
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
    assert!(
        switches.encode().len() <= LIMIT,
        "{}",
        switches.encode().len()
    );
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
        export(
            "choice",
            Constant::Choice {
                ty: "main.Order".into(),
                case: "Recent".into(),
                cases: vec!["Nearest".into(), "Recent".into()],
            },
        ),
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
    only.apply(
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
            BTreeMap::from([(
                "new_list".into(),
                vec![export("new_list", Constant::Bool(false))],
            )]),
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
    damaged.replace("values/in.example/app/2", b"cut").unwrap();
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

fn http_binary(address: std::net::SocketAddr, method_path: &str, token: &str) -> (u16, Vec<u8>) {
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
        .build(&[&crate::switches])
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
        change(
            &switches_log,
            &found,
            field,
            seen,
            action,
            "Ann",
            "test",
            NOW,
        )
        .unwrap()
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
        Action::Set(Constant::Bool(false), Rollout::decode("100").unwrap()),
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
    switches_log
        .change(0, "Ann", "bad", "drip switches 9\n")
        .unwrap();
    let running = setup2
        .build(&[&crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let (status, _) = http_binary(running.address, "GET /ext/switches/in.example", "");
    assert_eq!(status, 503);
    running.stop();
}

#[test]
fn conflicting_newest_declarations_refuse_writes_and_show_every_release() {
    let mut first = BTreeMap::new();
    first.insert(
        "new_list".to_string(),
        vec![export("new_list", Constant::Int(1))],
    );
    let mut second = BTreeMap::new();
    second.insert(
        "new_list".to_string(),
        vec![
            export("new_list", Constant::Bool(false)),
            export("new_list", Constant::Int(2)),
        ],
    );
    let declarations = Declarations {
        releases: BTreeMap::from([(1, first.clone()), (2, second.clone())]),
    };
    assert_eq!(
        declarations.latest("new_list").unwrap_err(),
        "The newest builds disagree about `new_list` or use an unknown timing"
    );
    let mut switches = SwitchState::default();
    let err = switches
        .apply(
            &declarations,
            "new_list",
            &Action::Set(Constant::Bool(true), Rollout::decode("100").unwrap()),
            NOW,
        )
        .unwrap_err();
    assert!(err.contains("disagree"), "{err}");
    // A release with two different lists that agree is not a conflict.
    let mut both = BTreeMap::new();
    both.insert(
        "new_list".to_string(),
        vec![export("new_list", Constant::Bool(false))],
    );
    let ok = Declarations {
        releases: BTreeMap::from([(1, first), (2, both)]),
    };
    assert_eq!(ok.latest("new_list").unwrap().value, Constant::Bool(false));
    assert_eq!(declarations.has("new_list"), [1, 2]);
}

fn request(
    address: std::net::SocketAddr,
    method: &str,
    path: &str,
    token: &str,
    body: &str,
) -> (u16, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: x\r\n");
    if !token.is_empty() {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if !body.is_empty() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    head.push_str(body);
    stream.write_all(head.as_bytes()).unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    let at = all.find("\r\n\r\n").unwrap();
    let head = &all[..at];
    let status = head
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    (status, all[at + 4..].to_string())
}

fn json_switch(response: &str) -> Json {
    Json::read(response.as_bytes()).unwrap()
}

fn object_at<'a>(json: &'a Json, key: &str) -> &'a Json {
    let Json::Object(fields) = json else {
        panic!("not an object: {json:?}");
    };
    fields.get(key).unwrap_or_else(|| panic!("missing {key}"))
}

fn item_at<'a>(json: &'a Json, name: &str) -> &'a Json {
    match object_at(json, "switches") {
        Json::Array(items) => items
            .iter()
            .find(|item| text_at(item, "name") == name)
            .unwrap(),
        _ => unreachable!(),
    }
}

fn text_at<'a>(json: &'a Json, key: &str) -> &'a str {
    let Json::Text(text) = object_at(json, key) else {
        panic!("{key} isn't text");
    };
    text
}

fn future_at(seconds: u64) -> String {
    let iso = crate::time::format_iso_utc(seconds);
    format!("{} {} UTC", &iso[..10], &iso[11..16])
}

#[test]
fn edit_needs_a_login_its_whole_app_rights_and_unknown_apps_are_missing() {
    let temp = Temp::new("edit-auth");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let narrow = crate::logins::make_login(
        &home,
        "cy",
        &[
            "--app",
            APP,
            "--channel",
            "main",
            "--may",
            "state,share,stop",
        ],
    )
    .unwrap();
    let no_share =
        crate::logins::make_login(&home, "ben", &["--app", APP, "--may", "state,stop"]).unwrap();
    let other =
        crate::logins::make_login(&home, "dip", &["--app", "in.other", "--may", "state,share"])
            .unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let get = |path: &str, token: &str| request(address, "GET", path, token, "");
    let post = |path: &str, token: &str, body: &str| request(address, "POST", path, token, body);
    let edit = format!("/ext/switches/{APP}/edit");
    assert_eq!(get(&edit, "").0, 401);
    assert_eq!(get(&edit, &narrow).0, 403);
    assert_eq!(get(&edit, &no_share).0, 200);
    assert_eq!(get(&edit, &other).0, 403);
    assert_eq!(get("/ext/switches/in.other/edit", &ann).0, 404);
    assert_eq!(post(&edit, "", "{}").0, 401);
    assert_eq!(post(&edit, &narrow, "{}").0, 403);
    assert_eq!(post(&edit, &no_share, "{}").0, 403);
    let (status, body) = get(&edit, &ann);
    assert_eq!(status, 200, "{body}");
    let json = json_switch(&body);
    assert_eq!(object_at(&json, "seen").unsigned(), Some(0));
    let names: Vec<&str> = match object_at(&json, "switches") {
        Json::Array(items) => items.iter().map(|item| text_at(item, "name")).collect(),
        _ => panic!("switches isn't a list"),
    };
    assert_eq!(names, ["new_list", "order"]);
    let first = match object_at(&json, "switches") {
        Json::Array(items) => &items[0],
        _ => unreachable!(),
    };
    assert_eq!(text_at(first, "type"), "bool");
    assert_eq!(text_at(first, "timing"), "of");
    assert!(matches!(object_at(first, "default"), Json::Bool(false)));
    let Json::Array(releases) = object_at(first, "releases") else {
        unreachable!()
    };
    assert_eq!(releases.len(), 1);
    assert_eq!(object_at(&releases[0], "release").unsigned(), Some(1));
    running.stop();
}

#[test]
fn edit_sets_keeps_rules_and_hours_resets_on_change_and_cancels_or_stops() {
    let temp = Temp::new("edit-flow");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let edit = format!("/ext/switches/{APP}/edit");
    let get = || {
        let (status, body) = request(address, "GET", &edit, &ann, "");
        assert_eq!(status, 200, "{body}");
        json_switch(&body)
    };
    let post = |body: &str| request(address, "POST", &edit, &ann, body);
    let seen = object_at(&get(), "seen").unsigned().unwrap();
    let at = future_at(NOW + 3600);
    let body = format!(
        r#"{{"seen":{seen},"name":"new_list","action":"set","value":true,"share":"10, 50 after 1h","for":"android 12..","steps":"mon-fri 9-17 UTC","reason":"rollout"}}"#
    );
    let (status, reply) = post(&body);
    assert_eq!(status, 200, "{reply}");
    assert_eq!(object_at(&json_switch(&reply), "seen").unsigned(), Some(1));
    let stored = log(&setup, APP).unwrap().latest().unwrap().unwrap();
    assert_eq!(stored.who, "ann");
    assert_eq!(stored.reason, "rollout");
    let json = get();
    assert_eq!(object_at(&json, "seen").unsigned(), Some(1));
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    let item = &items[0];
    let value = object_at(item, "value");
    assert!(matches!(object_at(value, "value"), Json::Bool(true)));
    assert_eq!(object_at(value, "share").unsigned(), Some(10));
    assert_eq!(text_at(value, "plan"), "10, 50 after 1h");
    assert_eq!(text_at(value, "rule"), "android 12..");
    assert_eq!(text_at(value, "hours"), "mon-fri 9-17 UTC");
    assert!(matches!(object_at(item, "waiting"), Json::Null));

    // Same value keeps its rule and hours; a new share only changes the share.
    let body = r#"{"seen":1,"name":"new_list","action":"set","share":"50"}"#;
    assert_eq!(post(body).0, 200);
    let json = get();
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    let value = object_at(&items[0], "value");
    assert_eq!(object_at(value, "share").unsigned(), Some(50));
    assert_eq!(text_at(value, "rule"), "android 12..");
    assert_eq!(text_at(value, "hours"), "mon-fri 9-17 UTC");

    // A different value starts fresh.
    let body = r#"{"seen":2,"name":"new_list","action":"set","value":false}"#;
    assert_eq!(post(body).0, 200);
    let json = get();
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    let value = object_at(&items[0], "value");
    assert!(matches!(object_at(value, "value"), Json::Bool(false)));
    assert_eq!(object_at(value, "share").unsigned(), Some(100));
    assert_eq!(text_at(value, "rule"), "");
    assert!(matches!(object_at(value, "hours"), Json::Null));

    // A scheduled change waits; cancel takes only it away; stop clears everything.
    let body = format!(
        r#"{{"seen":3,"name":"new_list","action":"set","value":true,"at":"{at}","reason":"later"}}"#
    );
    assert_eq!(post(&body).0, 200);
    let json = get();
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    assert!(matches!(object_at(&items[0], "value"), Json::Object(_)));
    let waiting = object_at(&items[0], "waiting");
    assert!(matches!(object_at(waiting, "value"), Json::Bool(true)));
    assert!(object_at(waiting, "at").unsigned().unwrap() > NOW);
    assert_eq!(
        post(r#"{"seen":4,"name":"new_list","action":"cancel"}"#).0,
        200
    );
    let json = get();
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    assert!(matches!(object_at(&items[0], "waiting"), Json::Null));
    assert_eq!(
        post(r#"{"seen":5,"name":"new_list","action":"stop"}"#).0,
        200
    );
    let json = get();
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    assert!(matches!(object_at(&items[0], "value"), Json::Null));
    assert_eq!(object_at(&json, "seen").unsigned(), Some(6));
    running.stop();
}

#[test]
fn edit_try_answers_with_the_listing_and_writes_nothing() {
    let temp = Temp::new("edit-try");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let edit = format!("/ext/switches/{APP}/edit");
    let get = || {
        let (status, body) = request(address, "GET", &edit, &ann, "");
        assert_eq!(status, 200, "{body}");
        json_switch(&body)
    };
    let post = |body: &str| request(address, "POST", &edit, &ann, body);

    let (status, reply) =
        post(r#"{"seen":0,"name":"new_list","action":"set","value":true,"share":"10","try":true}"#);
    assert_eq!(status, 200, "{reply}");
    let json = json_switch(&reply);
    assert_eq!(object_at(&json, "seen").unsigned(), Some(0));
    let value = object_at(item_at(&json, "new_list"), "value");
    assert!(matches!(object_at(value, "value"), Json::Bool(true)));
    assert_eq!(object_at(value, "share").unsigned(), Some(10));
    assert_eq!(text_at(item_at(&json, "new_list"), "name"), "new_list");
    // Nothing was written: the real listing still has no override and seen 0.
    let real = get();
    assert_eq!(object_at(&real, "seen").unsigned(), Some(0));
    assert!(matches!(
        object_at(item_at(&real, "new_list"), "value"),
        Json::Null
    ));
    assert!(log(&setup, APP).unwrap().latest().unwrap().is_none());

    // A waiting change and a stop show in the listing without writing it.
    let at = future_at(NOW + 3600);
    let body = format!(
        r#"{{"seen":0,"name":"new_list","action":"set","value":true,"at":"{at}","try":true}}"#
    );
    let (status, reply) = post(&body);
    assert_eq!(status, 200, "{reply}");
    let json = json_switch(&reply);
    assert!(matches!(
        object_at(item_at(&json, "new_list"), "waiting"),
        Json::Object(_)
    ));
    assert!(matches!(
        object_at(item_at(&get(), "new_list"), "waiting"),
        Json::Null
    ));

    // Bad requests and stale revisions refuse the same way with try.
    let (plain, trying) = (
        post(r#"{"seen":0,"name":"new_list","action":"set","value":"yes"}"#),
        post(r#"{"seen":0,"name":"new_list","action":"set","value":"yes","try":true}"#),
    );
    assert_eq!((plain.0, trying.0), (422, 422));
    assert_eq!(
        text_at(&json_switch(&plain.1), "why"),
        text_at(&json_switch(&trying.1), "why")
    );
    let (plain, trying) = (
        post(r#"{"seen":9,"name":"new_list","action":"stop"}"#),
        post(r#"{"seen":9,"name":"new_list","action":"stop","try":true}"#),
    );
    assert_eq!((plain.0, trying.0), (409, 409));
    assert_eq!(
        text_at(&json_switch(&plain.1), "why"),
        text_at(&json_switch(&trying.1), "why")
    );
    let (plain, trying) = (
        post(r#"{"seen":0,"name":"new_list","action":"stop"}"#),
        post(r#"{"seen":0,"name":"new_list","action":"stop","try":true}"#),
    );
    assert_eq!((plain.0, trying.0), (422, 422));
    for value in ["null", "\"yes\"", "1", "[]", "{}"] {
        let body =
            format!(r#"{{"seen":0,"name":"new_list","action":"set","value":true,"try":{value}}}"#);
        let (status, reply) = post(&body);
        assert_eq!(status, 400, "{value}: {reply}");
        assert!(text_at(&json_switch(&reply), "why").contains("try"));
    }
    assert!(log(&setup, APP).unwrap().latest().unwrap().is_none());
    running.stop();
}

#[test]
fn edit_refuses_bad_requests_stale_changes_and_a_race_has_one_winner() {
    let temp = Temp::new("edit-bad");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let edit = format!("/ext/switches/{APP}/edit");
    let post = |body: &str| request(address, "POST", &edit, &ann, body);
    assert_eq!(post("not json").0, 400);
    assert_eq!(post("{}").0, 400);
    assert_eq!(
        post(r#"{"seen":0,"name":"new_list","action":"dance"}"#).0,
        400
    );
    assert_eq!(
        post(r#"{"seen":0,"name":"new_list","action":"stop","share":"10"}"#).0,
        400
    );
    assert_eq!(
        post(r#"{"seen":0,"name":"new_list","action":"set","value":true,"extra":1}"#).0,
        400
    );
    let bad = |body: &str| {
        let (status, reply) = post(body);
        if status != 422 {
            panic!("expected 422, got {status}: {reply}");
        }
        let json = json_switch(&reply);
        assert!(!text_at(&json, "why").is_empty());
    };
    bad(r#"{"seen":0,"name":"missing","action":"set","value":true}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"set","value":"yes"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"set","value":true,"at":"2020-01-01 00:00 UTC"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"set","value":true,"share":"200"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"set","value":true,"for":"dance 12"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"set","value":true,"steps":"mon 9-8"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"stop"}"#);
    bad(r#"{"seen":0,"name":"new_list","action":"cancel"}"#);
    // A stale change after one that won is 409 and has a why.
    let first = post(r#"{"seen":0,"name":"new_list","action":"set","value":true}"#);
    assert_eq!(first.0, 200);
    let (status, reply) = post(r#"{"seen":0,"name":"new_list","action":"stop"}"#);
    assert_eq!(status, 409);
    assert!(text_at(&json_switch(&reply), "why").contains("changed"));
    // Two writers at one revision: one wins, the other is 409.
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let spawn = |body: &'static str| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                post(body).0
            })
        };
        let a = spawn(r#"{"seen":1,"name":"new_list","action":"set","value":false,"share":"10"}"#);
        let b = spawn(r#"{"seen":1,"name":"new_list","action":"set","value":false,"share":"20"}"#);
        [a.join().unwrap(), b.join().unwrap()]
    });
    let mut results = results;
    results.sort();
    assert_eq!(results, [200, 409]);
    assert_eq!(log(&setup, APP).unwrap().latest().unwrap().unwrap().seen, 2);
    running.stop();
}

#[test]
fn edit_reads_numbers_text_and_enums() {
    let temp = Temp::new("edit-kinds");
    let (setup, core, keys, key, seen, slip) = setup_with_core(&temp);
    publish_air(
        &core,
        &keys,
        APP,
        &key,
        seen,
        2,
        Some(slip),
        vec![
            export("new_list", Constant::Bool(false)),
            export("rows", Constant::Int(12)),
            export("scale", Constant::Num(1.0f64.to_bits())),
            export("heading", Constant::Text("Stops".into())),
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
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let edit = format!("/ext/switches/{APP}/edit");
    let post = |body: &str| request(address, "POST", &edit, &ann, body);
    assert_eq!(
        post(r#"{"seen":0,"name":"rows","action":"set","value":-7}"#).0,
        200
    );
    assert_eq!(
        post(r#"{"seen":1,"name":"scale","action":"set","value":1.25}"#).0,
        200
    );
    assert_eq!(
        post(r#"{"seen":2,"name":"heading","action":"set","value":"Harbour"}"#).0,
        200
    );
    assert_eq!(
        post(r#"{"seen":3,"name":"order","action":"set","value":"Nearest"}"#).0,
        200
    );
    let (status, reply) = post(r#"{"seen":4,"name":"order","action":"set","value":"Gone"}"#);
    assert_eq!(status, 422);
    assert!(text_at(&json_switch(&reply), "why").contains("Recent"));
    let (status, body) = request(address, "GET", &edit, &ann, "");
    assert_eq!(status, 200);
    let json = json_switch(&body);
    let Json::Array(items) = object_at(&json, "switches") else {
        unreachable!()
    };
    let find = |name: &str| {
        items
            .iter()
            .find(|item| text_at(item, "name") == name)
            .unwrap()
    };
    let rows = object_at(find("rows"), "value");
    assert_eq!(object_at(rows, "value").unsigned(), None);
    assert_eq!(text_at(rows, "type"), "int");
    let scale = object_at(find("scale"), "value");
    assert_eq!(text_at(scale, "type"), "num");
    let heading = object_at(find("heading"), "value");
    assert_eq!(text_at(heading, "value"), "Harbour");
    let order = find("order");
    assert_eq!(text_at(order, "type"), "main.Order");
    let cases: Vec<&str> = match object_at(order, "cases") {
        Json::Array(cases) => cases
            .iter()
            .map(|case| match case {
                Json::Text(text) => text.as_str(),
                _ => panic!("case isn't text"),
            })
            .collect(),
        _ => panic!("cases"),
    };
    assert_eq!(cases, ["Nearest", "Recent"]);
    running.stop();
}

fn controlled(
    temp: &Temp,
    start: u64,
) -> (
    crate::Setup,
    Arc<Core>,
    Arc<AtomicU64>,
    Keys,
    drip_server_core::Key,
    u64,
    Name,
) {
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let mut settings = crate::Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let clock = Arc::new(AtomicU64::new(start));
    let tick = clock.clone();
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&settings.store).unwrap()), move || {
            tick.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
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
            export("other", Constant::Bool(false)),
        ],
    );
    let setup = crate::Setup::with_core(settings, core.clone()).unwrap();
    (setup, core, clock, keys, key, seen, slip)
}

fn second_setup(setup: &crate::Setup, clock: &Arc<AtomicU64>) -> (crate::Setup, Arc<Core>) {
    let tick = clock.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&setup.settings.store).unwrap()),
            move || tick.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let other = crate::Setup::with_core(setup.settings.clone(), core.clone()).unwrap();
    (other, core)
}

fn job_tick(parts: &[(&SwitchesPart, &Core)], clock: &AtomicU64, time: u64) {
    clock.store(time, Ordering::SeqCst);
    let barrier = std::sync::Barrier::new(parts.len());
    std::thread::scope(|scope| {
        for (part, core) in parts {
            let barrier = &barrier;
            scope.spawn(move || {
                let caller = core
                    .context("clock", &["*"], &["*"], &[CoreAction::State])
                    .unwrap();
                barrier.wait();
                part.advance_due(&caller);
            });
        }
    });
}

#[test]
fn switch_plans_follow_hours_after_downtime_and_two_servers_do_each_step_once() {
    use crate::time::civil_to_unix;
    let temp = Temp::new("clock-hours");
    let friday = civil_to_unix(2027, 1, 15, 18, 0).unwrap();
    let monday = civil_to_unix(2027, 1, 18, 9, 0).unwrap();
    let (setup, core, clock, _keys, _key, _seen, _slip) = controlled(&temp, friday - 3600);
    let (setup2, core2) = second_setup(&setup, &clock);
    let part1 = SwitchesPart::new(&setup).unwrap();
    let part2 = SwitchesPart::new(&setup2).unwrap();
    let parts = [(&part1, &*core), (&part2, &*core2)];
    let declarations = Declarations::load(&core, APP).unwrap();
    let switches_log = super::log(&setup, APP).unwrap();
    let plan = Rollout::decode(&format!(
        "10, 50 after 1m, 100 after 1h | steps mon-fri 9-17 UTC | at {friday}"
    ))
    .unwrap();
    clock.store(friday - 60, Ordering::SeqCst);
    change(
        &switches_log,
        &declarations,
        "new_list",
        0,
        Action::Set(Constant::Bool(true), plan),
        "Ann",
        "test",
        friday - 60,
    )
    .unwrap();
    let state = || read(&switches_log).unwrap();
    assert_eq!(state().0, 1);
    job_tick(&parts, &clock, friday - 60);
    assert_eq!(state().0, 1);
    job_tick(&parts, &clock, friday);
    let (seen, switches) = state();
    assert_eq!(seen, 2);
    let live = switches.values["new_list"].live.as_ref().unwrap();
    assert_eq!(live.plan.shares.now, 10);
    assert_eq!(live.since, friday);
    assert!(switches.values["new_list"].waiting.is_none());
    // Saturday is outside the hours.
    job_tick(&parts, &clock, friday + 86400);
    assert_eq!(state().0, 2);
    job_tick(&parts, &clock, monday);
    let (seen, switches) = state();
    assert_eq!(seen, 3);
    let live = switches.values["new_list"].live.as_ref().unwrap();
    assert_eq!(live.plan.shares.now, 50);
    assert_eq!(live.since, monday);
    job_tick(&parts, &clock, monday + 3599);
    assert_eq!(state().0, 3);
    job_tick(&parts, &clock, monday + 3600);
    let (seen, switches) = state();
    assert_eq!(seen, 4);
    let live = switches.values["new_list"].live.as_ref().unwrap();
    assert_eq!(live.plan.shares.now, 100);
    assert!(live.plan.shares.then.is_empty());
}

#[test]
fn a_server_back_after_an_outage_runs_one_step_and_waits_from_now() {
    use crate::time::civil_to_unix;
    let temp = Temp::new("clock-away");
    let friday = civil_to_unix(2027, 1, 15, 18, 0).unwrap();
    let (setup, core, clock, _keys, _key, _seen, _slip) = controlled(&temp, friday - 3600);
    let part = SwitchesPart::new(&setup).unwrap();
    let declarations = Declarations::load(&core, APP).unwrap();
    let switches_log = super::log(&setup, APP).unwrap();
    let plan = Rollout::decode(&format!("10, 50 after 1m | at {friday}")).unwrap();
    clock.store(friday - 60, Ordering::SeqCst);
    change(
        &switches_log,
        &declarations,
        "new_list",
        0,
        Action::Set(Constant::Bool(true), plan),
        "Ann",
        "test",
        friday - 60,
    )
    .unwrap();
    let later = friday + 3 * 86400 + 7200;
    job_tick(&[(&part, &*core)], &clock, later);
    let (seen, switches) = read(&switches_log).unwrap();
    assert_eq!(seen, 2);
    let live = switches.values["new_list"].live.as_ref().unwrap();
    assert_eq!(live.plan.shares.now, 10);
    assert_eq!(live.since, later);
    // The next step waits its full minute from when it began.
    job_tick(&[(&part, &*core)], &clock, later);
    assert_eq!(read(&switches_log).unwrap().0, 2);
    job_tick(&[(&part, &*core)], &clock, later + 60);
    assert_eq!(read(&switches_log).unwrap().0, 3);
}

#[test]
fn two_servers_advance_two_due_switches_once_each() {
    let base = NOW;
    let temp = Temp::new("clock-two");
    let (setup, core, clock, _keys, _key, _seen, _slip) = controlled(&temp, base);
    let (setup2, core2) = second_setup(&setup, &clock);
    let part1 = SwitchesPart::new(&setup).unwrap();
    let part2 = SwitchesPart::new(&setup2).unwrap();
    let declarations = Declarations::load(&core, APP).unwrap();
    let switches_log = super::log(&setup, APP).unwrap();
    clock.store(base, Ordering::SeqCst);
    for (at, name) in [(0u64, "new_list"), (1u64, "other")] {
        change(
            &switches_log,
            &declarations,
            name,
            at,
            Action::Set(
                Constant::Bool(true),
                Rollout::decode("10, 50 after 1m").unwrap(),
            ),
            "Ann",
            "test",
            base,
        )
        .unwrap();
    }
    assert_eq!(read(&switches_log).unwrap().0, 2);
    job_tick(&[(&part1, &*core), (&part2, &*core2)], &clock, base + 60);
    let (seen, switches) = read(&switches_log).unwrap();
    assert_eq!(seen, 4);
    for name in ["new_list", "other"] {
        assert_eq!(
            switches.values[name].live.as_ref().unwrap().plan.shares.now,
            50,
            "{name}"
        );
    }
    // Another turn at the same moment does nothing.
    job_tick(&[(&part1, &*core), (&part2, &*core2)], &clock, base + 60);
    assert_eq!(read(&switches_log).unwrap().0, 4);
}

#[test]
fn a_switch_change_tells_watching_phones_without_moving_the_app_seen() {
    use drip_server_core::{Query, View};
    use std::io::{BufRead, BufReader, Read, Write};
    let temp = Temp::new("live");
    let (setup, core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let mut socket = std::net::TcpStream::connect(running.address).unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    socket
        .write_all(
            b"GET /in.example/watch HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        )
        .unwrap();
    let mut reader = BufReader::new(socket);
    let headers: Vec<_> = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|line| !line.is_empty())
        .collect();
    assert!(headers[0].starts_with("HTTP/1.1 101"));
    let mut revision = || {
        let mut frame = [0; 10];
        reader.read_exact(&mut frame).unwrap();
        assert_eq!(&frame[..2], &[0x82, 8]);
        u64::from_be_bytes(frame[2..].try_into().unwrap())
    };
    let start = revision();
    let reader_ctx = owner(&core);
    let (seen_before, published_before) = match reader_ctx.state(Query::App(APP)).unwrap() {
        View::App {
            seen, published, ..
        } => (seen, published),
        _ => unreachable!(),
    };
    let (status, _) = request(
        running.address,
        "POST",
        &format!("/ext/switches/{APP}/edit"),
        &ann,
        r#"{"seen":0,"name":"new_list","action":"set","value":true}"#,
    );
    assert_eq!(status, 200);
    assert!(revision() > start);
    let (seen_after, published_after) = match reader_ctx.state(Query::App(APP)).unwrap() {
        View::App {
            seen, published, ..
        } => (seen, published),
        _ => unreachable!(),
    };
    assert_eq!(seen_before, seen_after);
    assert_eq!(published_before, published_after);
    assert_eq!(log(&setup, APP).unwrap().latest().unwrap().unwrap().seen, 1);
    running.stop();
}

#[test]
fn leaving_out_switches_leaves_the_other_parts_working() {
    let temp = Temp::new("leave-out");
    let (setup, _core, _keys, _key, _seen, _slip) = setup_with_core(&temp);
    let home = temp.0.join("home");
    let ann = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let running = setup
        .build(&[&crate::logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    assert_eq!(
        request(running.address, "GET", "/ext/switches/in.example", "", "").0,
        404
    );
    assert_eq!(
        request(
            running.address,
            "GET",
            &format!("/ext/switches/{APP}/edit"),
            &ann,
            ""
        )
        .0,
        404
    );
    assert_eq!(
        request(running.address, "GET", "/v1/state", &ann, "").0,
        200
    );
    running.stop();

    let running = setup
        .build(&[&crate::logins, &crate::switches])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    assert_eq!(
        request(running.address, "GET", "/ext/switches/in.example", "", "").0,
        200
    );
    assert_eq!(
        request(
            running.address,
            "GET",
            &format!("/ext/switches/{APP}/edit"),
            &ann,
            ""
        )
        .0,
        200
    );
    running.stop();
}

#[test]
fn switches_say_equal_releases_in_one_line() {
    use crate::switches::{Action, Switches, details, status};
    let mut declarations = Declarations::default();
    for n in 1..=9 {
        let mut fields = BTreeMap::new();
        let value = match n {
            1 | 2 => Some(Constant::Int(1)),
            5 => None,
            9 => Some(Constant::Bool(true)),
            _ => Some(Constant::Bool(false)),
        };
        if let Some(value) = value {
            fields.insert("new_list".to_string(), vec![export("new_list", value)]);
        }
        declarations.releases.insert(n, fields);
    }
    assert_eq!(
        details(&declarations, "new_list"),
        "  release 9: bool, default on, next start\n  releases 6 to 8: bool, default off, next start\n\
         \x20 releases 3 to 4: bool, default off, next start\n  releases 1 to 2: int, default 1, next start\n"
    );
    let mut switches = Switches::default();
    let action = Action::Set(Constant::Bool(true), Rollout::decode("100").unwrap());
    switches
        .apply(&declarations, "new_list", &action, NOW)
        .unwrap();
    let status = status(&switches, &declarations, "new_list");
    assert!(
        status.contains("the default in releases 1 to 2)"),
        "{status}"
    );
}
