use super::*;
use drip_code::exports::{Constant, Export};

fn flag(name: &str, value: Constant) -> Export {
    Export {
        plugin: "switches".into(),
        name: name.into(),
        maker: "of".into(),
        value,
    }
}

fn release(k: &Keeper, n: u64, exports: Vec<Export>) {
    let dev = quick_dev("Ann");
    let parcel = dev.changed(&state(k), n, 1, |list| list.exports = exports, |_| {});
    assert_eq!(dev.send(k, &parcel).unwrap().late, None);
}

fn public(k: &Keeper) -> Vec<u8> {
    k.store.read("ext/switches/in.example").unwrap().unwrap()
}

fn set(plan: &str) -> String {
    format!("switch new_list set 01010001 {}", hex(plan.as_bytes()))
}

#[test]
fn switches_follow_the_log_even_after_a_stop_or_lost_file() {
    let temp = Temp::new("switches");
    let k = with_releases(&temp.0, 0);
    assert_eq!(public(&k), b"DSW1\0\0");
    assert!(ask(&k, "channel switches").is_err());
    release(&k, 1, vec![flag("new_list", Constant::Bool(false))]);
    let plan = set("10, 50 after 1m | for android 12..");
    let change = Change::decode(&format!("{plan}\n")).unwrap();
    assert_eq!(shown_ask(2, &change), format!("seen 2\n{plan}"));
    assert_eq!(
        read_ask(shown_ask(2, &change).as_bytes()),
        Some((2, change.clone()))
    );
    let done = k.ask(APP, 2, &change, "Ann").unwrap();
    assert_eq!(done.late, None);
    assert!(matches!(
        keeper(&temp.0).ask(APP, 2, &change, "Ben"),
        Err(Trouble::Changed(_))
    ));
    let mut bytes = b"DSW1\x01\0\x08new_list\x0a\x0c\0android 12..\x01\x01\0\x01".to_vec();
    assert_eq!(public(&k), bytes);
    assert!(crate::switches::valid_file(&bytes));
    for i in 0..bytes.len() {
        assert!(!crate::switches::valid_file(&bytes[..i]));
    }
    k.store.remove("ext/switches/in.example").unwrap();
    k.store.remove("apps/in.example/state").unwrap();
    let mut other = keeper(&temp.0);
    other.begin().unwrap();
    assert_eq!(public(&other), bytes);
    let later = set(&format!("80 | at {}", NOW + 120));
    ask(&other, &later).unwrap();
    ask(&other, "switch new_list cancel - -").unwrap();
    assert!(ask(&other, "switch new_list cancel - -").is_err());
    assert_eq!(public(&k), bytes);
    other.now = Box::new(|| NOW + 60);
    other.tick().unwrap();
    bytes[15] = 50;
    assert_eq!(public(&k), bytes);
    ask(&other, &later).unwrap();
    other.now = Box::new(|| NOW + 120);
    other.tick().unwrap();
    assert_eq!(public(&k), b"DSW1\x01\0\x08new_listP\0\0\x01\x01\0\x01");
    ask(&other, &set(&format!("20 | at {}", NOW + 180))).unwrap();
    release(&other, 2, vec![]);
    assert!(ask(&other, &plan).is_err());
    ask(&other, "switch new_list stop - -").unwrap();
    other.now = Box::new(|| NOW + 240);
    other.tick().unwrap();
    assert_eq!(public(&k), b"DSW1\0\0");
    assert_eq!(
        Book::read(&other.book(APP).unwrap().bytes()).unwrap(),
        other.book(APP).unwrap()
    );
}

#[test]
fn switches_bound_the_whole_file_including_waiting_values() {
    let temp = Temp::new("switch-size");
    let k = with_releases(&temp.0, 0);
    release(
        &k,
        1,
        (0..128)
            .map(|i| flag(&format!("a{i:03}"), Constant::Text(String::new())))
            .collect(),
    );
    let mut st = state(&k);
    let put = |st: &mut State, i: usize, n: usize, at: bool| {
        let mut bytes = vec![4];
        bytes.extend((n as u16).to_le_bytes());
        bytes.resize(3 + n, b'x');
        let plan = if at {
            format!("100 | at {}", NOW + 60)
        } else {
            "100".into()
        };
        let line = format!(
            "switch a{i:03} set {} {}\n",
            hex(&bytes),
            hex(plan.as_bytes())
        );
        st.apply(&Change::decode(&line).unwrap(), NOW)
    };
    for i in 0..63 {
        put(&mut st, i, 1024, i % 2 == 0).unwrap();
    }
    let left = 65536 - 6 - 63 * (1024 + 11) - 11;
    let before = st.clone();
    assert!(put(&mut st, 63, left + 1, false).is_err());
    assert_eq!(st, before);
    put(&mut st, 63, left, false).unwrap();
    for i in 0..128 {
        put(&mut st, i, 0, false).unwrap();
    }
    release(&k, 2, vec![flag("a128", Constant::Text(String::new()))]);
    st.slips = state(&k).slips;
    st.switches.declarations = state(&k).switches.declarations;
    assert!(put(&mut st, 128, 0, true).is_err());
}

#[test]
fn switches_refuse_wrong_types_cuts_and_garbage() {
    let temp = Temp::new("switch-bad");
    let k = with_releases(&temp.0, 0);
    release(&k, 1, vec![flag("new_list", Constant::Bool(false))]);
    let good = shown_ask(2, &Change::decode(&format!("{}\n", set("100"))).unwrap());
    for i in 0..good.len() {
        // "1" and "10" are complete plans too. HTTP checks Content-Length.
        let prefix = &good[..i];
        if let Some((n, c)) = read_ask(prefix.as_bytes()) {
            assert_eq!(shown_ask(n, &c), prefix);
            assert!(prefix.ends_with(" 31") || prefix.ends_with(" 3130"));
        }
    }
    for val in [
        "01010002",
        "01020001",
        "040000",
        "030800000000000000f07f",
        "0502000000",
        "00",
        "0A",
    ] {
        let bad = good.replace("01010001", val);
        if let Some((n, c)) = read_ask(bad.as_bytes()) {
            assert!(k.ask(APP, n, &c, "Ann").is_err());
        }
    }
    let mut seed = 42u32;
    for n in 0..1024 {
        let bytes: Vec<_> = (0..n % 200)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        let _ = read_ask(format!("seen 2\nswitch new_list set {} 313030", hex(&bytes)).as_bytes());
        let _ = Book::read(&bytes);
        let _ = crate::switches::valid_file(&bytes);
        let _ = crate::switches::valid_file(&[b"DSW1\x01\0\x01x".as_slice(), &bytes].concat());
    }
    assert_eq!(k.book(APP).unwrap().count(), 2);
}

#[test]
fn switches_need_login_and_only_one_concurrent_edit_wins() {
    let real = real("switch-race", |_| {});
    real.add();
    let parcel = real.dev.changed(
        &real.state(),
        1,
        1,
        |list| list.exports.push(flag("new_list", Constant::Bool(false))),
        |_| {},
    );
    assert_eq!(real.send(&parcel).0, 200);
    let edit = |plan: &str, auth: &str| {
        real.ask(
            "POST /api/in.example/changes",
            auth,
            format!("seen 2\n{}", set(plan)).as_bytes(),
        )
        .0
    };
    assert_ne!(edit("10", &real.key()), 200);
    let mut results = thread::scope(|scope| {
        let a = scope.spawn(|| edit("10", &real.owner()));
        let b = scope.spawn(|| edit("20", &real.owner()));
        [a.join().unwrap(), b.join().unwrap()]
    });
    results.sort();
    assert_eq!(results, [200, 409]);
    assert_eq!(real.book().count(), 3);
    assert_eq!(
        real.ask("GET /ext/switches/in.example", "", b""),
        (200, real.state().switches.file())
    );
}

#[test]
fn switches_follow_hours_even_after_downtime_and_begin_only_once() {
    use crate::time::civil_to_unix;
    let temp = Temp::new("switch-hours");
    let mut k = with_releases(&temp.0, 0);
    release(&k, 1, vec![flag("new_list", Constant::Bool(false))]);
    let friday = civil_to_unix(2026, 12, 25, 18, 0).unwrap();
    let monday = civil_to_unix(2026, 12, 28, 9, 0).unwrap();
    k.now = Box::new(move || friday - 60);
    let plan = set(&format!(
        "10, 50 after 1m, 100 after 1h | steps mon-fri 9-17 UTC | at {friday}"
    ));
    ask(&k, &plan).unwrap();
    assert!(ask(&k, "switch new_list begin - -").is_err());
    for (time, share) in [
        (friday, 10),
        (friday + 86400, 10),
        (monday, 50),
        (monday + 3599, 50),
        (monday + 3600, 100),
    ] {
        k.now = Box::new(move || time);
        let mut other = keeper(&temp.0);
        other.now = Box::new(move || time);
        thread::scope(|scope| {
            scope.spawn(|| other.tick().unwrap());
            k.tick().unwrap();
        });
        assert_eq!(public(&k)[15], share);
    }
    assert_eq!(k.book(APP).unwrap().count(), 6);
}

#[test]
fn switches_show_incompatible_releases_and_conflicting_builds() {
    use crate::switches::{Action, Switches, defaults};
    let mut s = Switches::default();
    let a = vec![flag("new_list", Constant::Int(1))];
    let b = vec![flag("new_list", Constant::Bool(false))];
    let sets = defaults(vec![a.clone(), b.clone()]);
    for bytes in &sets {
        for i in 0..bytes.len() {
            assert!(s.record(1, &[bytes[..i].to_vec()], 1).is_err());
        }
    }
    s.record(1, &defaults(vec![a]), 1).unwrap();
    s.record(2, &defaults(vec![b.clone(), b]), 2).unwrap();
    let action = Action::Set(Constant::Bool(true), Rollout::decode("100").unwrap());
    s.apply("new_list", &action, NOW).unwrap();
    assert!(s.status("new_list", None).contains("default in release 1"));
    s.record(3, &sets, 2).unwrap();
    assert!(s.details("new_list").contains("disagree"));
    assert!(s.apply("new_list", &action, NOW).is_err());
    s.apply("new_list", &Action::Stop, NOW).unwrap();
}

#[test]
fn switches_say_equal_releases_in_one_line() {
    use crate::switches::{Action, Switches, defaults};
    let mut s = Switches::default();
    let on = |b| defaults(vec![vec![flag("new_list", Constant::Bool(b))]]);
    let int = defaults(vec![vec![flag("new_list", Constant::Int(1))]]);
    for n in 1..=9 {
        let sets = match n {
            1 | 2 => int.clone(),
            5 => vec![],
            9 => on(true),
            _ => on(false),
        };
        s.record(n, &sets, 1).unwrap();
    }
    assert_eq!(
        s.details("new_list"),
        "  release 9: bool, default on, next start\n  releases 6 to 8: bool, default off, next start\n\
         \x20 releases 3 to 4: bool, default off, next start\n  releases 1 to 2: int, default 1, next start\n"
    );
    let action = Action::Set(Constant::Bool(true), Rollout::decode("100").unwrap());
    s.apply("new_list", &action, NOW).unwrap();
    let status = s.status("new_list", None);
    assert!(
        status.contains("the default in releases 1 to 2)"),
        "{status}"
    );
}

#[test]
fn watch_follows_published_releases_and_switches() {
    use std::io::{BufRead, BufReader};
    let real = real("watch", |_| {});
    real.add();
    let request = b"GET /in.example/watch HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    assert_ne!(real.ask("GET /in.example/watch", "", b"").0, 101);
    let mut socket = TcpStream::connect(real.running.address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket.write_all(request).unwrap();
    let mut reader = BufReader::new(socket);
    let headers: Vec<_> = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|s| !s.is_empty())
        .collect();
    assert!(headers[0].starts_with("HTTP/1.1 101"));
    assert!(
        headers
            .iter()
            .any(|s| s == "Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
    );
    let mut revision = || {
        let mut frame = [0; 10];
        reader.read_exact(&mut frame).unwrap();
        assert_eq!(&frame[..2], &[0x82, 8]);
        u64::from_be_bytes(frame[2..].try_into().unwrap())
    };
    assert_eq!(revision(), 1);
    let parcel = real.dev.changed(
        &real.state(),
        1,
        1,
        |list| list.exports.push(flag("new_list", Constant::Bool(false))),
        |_| {},
    );
    assert_eq!(real.send(&parcel).0, 200);
    assert_eq!(revision(), 2);
    assert_eq!(
        real.ask(
            "POST /api/in.example/changes",
            &real.owner(),
            format!("seen 2\n{}", set("100")).as_bytes()
        )
        .0,
        200
    );
    assert_eq!(revision(), 3);
}
