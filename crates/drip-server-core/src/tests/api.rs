use super::network::{Reply, request};
use super::*;
use crate::{json::Json, state::hex};
use std::net::SocketAddr;

fn open(path: &Path) -> Running {
    Builder::new(Core {
        keeper: keeper(path),
    })
    .auth(|token| {
        Ok(match token {
            "owner" | "a ! é" => Some(Actor::new(
                "Ann",
                &[APP],
                &["*"],
                &[
                    Action::State,
                    Action::Events,
                    Action::Parts,
                    Action::Put,
                    Action::Register,
                    Action::Release,
                    Action::Create,
                ],
            )),
            "weak" => Some(Actor::new("Joe", &[APP], &["main"], &[Action::Stop])),
            "reader" => Some(Actor::new("Bo", &[APP], &["main"], &[Action::State])),
            _ => None,
        })
    })
    .start("127.0.0.1:0")
    .unwrap()
}

fn call(address: SocketAddr, path: &str, token: &str, body: &[u8]) -> Reply {
    let mut headers = if path.contains("/put/") || path.contains("/release/") {
        "Content-Type: application/octet-stream\r\n".to_owned()
    } else {
        "Content-Type: application/json\r\n".to_owned()
    };
    if !token.is_empty() {
        headers += &format!("Authorization: Bearer {token}\r\n")
    }
    request(address, path, &headers, body)
}

#[test]
fn every_operation_refuses_missing_unknown_and_insufficient_tokens() {
    let temp = Temp::new("tokens");
    let server = open(&temp.0);
    for (path, body) in [
        ("GET /v1/state/in.example", ""),
        ("POST /v1/events/in.example", r#"{"limit":1}"#),
        ("POST /v1/parts/in.example", r#"{"read":[]}"#),
        (
            &format!("PUT /v1/put/in.example/file/{}", sha256(b"x")),
            "x",
        ),
        (
            "POST /v1/register/in.example",
            r#"{"turn":0,"first":"","second":""}"#,
        ),
        ("POST /v1/release/in.example/1", "slip"),
        (
            "POST /v1/change/in.example",
            r#"{"seen":1,"channel":"beta","command":"create"}"#,
        ),
    ] {
        for (token, status) in [("", 401), ("unknown", 401), ("weak", 403)] {
            let reply = call(server.address, path, token, body.as_bytes());
            assert_eq!(reply.status, status, "{path}");
            assert!(reply.head.contains("Content-Type: application/json"));
            assert!(
                matches!(Json::read(&reply.body), Some(Json::Object(fields)) if !fields.contains_key("why"))
            );
        }
    }
    assert!(keeper(&temp.0).apps().unwrap().is_empty());
}

#[test]
fn a_signed_release_crosses_http_and_only_one_change_at_its_revision_wins() {
    let temp = Temp::new("operations");
    let server = open(&temp.0);
    let send = |path: &str, body: &[u8]| call(server.address, path, "owner", body);
    let run = |path: &str, body: &[u8]| {
        let got = send(path, body);
        assert_eq!(
            got.status,
            200,
            "{path} {:?}",
            String::from_utf8_lossy(&got.body)
        );
        got.body
    };
    let dev = developer("Ann");
    let keys = format!(
        r#"{{"turn":0,"first":"{}","second":"{}"}}"#,
        hex(&dev.key.public),
        hex(&dev.second)
    );
    assert_eq!(
        run("POST /v1/register/in.example", keys.as_bytes()),
        br#"{"late":false,"seen":1}"#
    );
    assert_eq!(run("GET /v1/state", b""), br#"{"apps":["in.example"]}"#);
    let events = "POST /v1/events/in.example";
    let Some(Json::Object(mut page)) = Json::read(&run(events, br#"{"limit":10}"#)) else {
        panic!()
    };
    let Some(Json::Text(next)) = page.remove("next") else {
        panic!()
    };
    for n in 1..=2 {
        let parcel = dev.release(&state(&keeper(&temp.0)), n, n as i64);
        for (part, bytes) in parcel.parts {
            let name = match part {
                Part::File(name) => format!("file/{name}"),
                Part::Paper(name) => format!("paper/{name}"),
            };
            let path = "POST /v1/parts/in.example";
            let probe = format!(r#"{{"missing":["{name}"]}}"#);
            assert_eq!(run(path, probe.as_bytes()), br#"{"missing":[true]}"#);
            run(&format!("PUT /v1/put/in.example/{name}"), &bytes);
            assert_eq!(run(path, probe.as_bytes()), br#"{"missing":[false]}"#);
            let read = format!(r#"{{"read":["{name}","file/{}"]}}"#, sha256(b"missing"));
            let got = run(path, read.as_bytes());
            let mut expected = format!("[{},null]\n", bytes.len()).into_bytes();
            expected.extend(bytes);
            assert_eq!(got, expected);
        }
        let release = format!("POST /v1/release/in.example/{n}");
        let override_header = "Authorization: Bearer owner\r\nContent-Type: application/octet-stream\r\nDrip-Delivery: {\"rollout\":\"10\"}\r\n";
        assert_eq!(
            request(server.address, &release, override_header, &parcel.signed).status,
            403
        );
        run(&release, &parcel.signed);
        let reply = call(server.address, "GET /v1/state/in.example", "a ! é", b"");
        let size = u32::from_le_bytes(parcel.signed[..4].try_into().unwrap()) as usize;
        let signature = hex(&parcel.signed[4..4 + size]);
        assert!(
            str::from_utf8(&reply.body)
                .unwrap()
                .contains(&format!(r#""signature":"{signature}""#))
        );
    }
    let change = "POST /v1/change/in.example";
    for body in [
        r#"{"seen":3,"channel":"beta","command":"create","extra":1}"#,
        r#"{"seen":3,"channel":"beta","command":"create","command":"create"}"#,
        r#"{"seen":3,"channel":"beta","command":"step"}"#,
    ] {
        assert_eq!(send(change, body.as_bytes()).status, 400)
    }
    let mut results = thread::scope(|scope| {
        let jobs = ["beta", "test"].map(|name| {
            scope.spawn(move || {
                let body = format!(
                    r#"{{"seen":3,"channel":"{name}","command":"create","reason":"try \"it\""}}"#
                );
                send(change, body.as_bytes()).status
            })
        });
        jobs.map(|job| job.join().unwrap())
    });
    results.sort();
    assert_eq!(results, [200, 409]);
    let app = run("GET /v1/state/in.example", b"");
    let Some(Json::Object(mut fields)) = Json::read(&app) else {
        panic!()
    };
    assert_eq!(fields.remove("seen"), Some(Json::Number(4)));
    assert!(fields.contains_key("state"));
    let page = run(
        events,
        format!(r#"{{"after":"{next}","limit":10}}"#).as_bytes(),
    );
    let text = str::from_utf8(&page).unwrap();
    assert!(text.contains(r#""kind":"released""#));
    assert!(text.contains(r#""reason":"try \"it\"""#));
    assert!(Json::read(&page).is_some());
    let start = run(events, br#"{"after":"","limit":10}"#);
    let text = str::from_utf8(&start).unwrap();
    assert!(text.contains(r#""kind":"released""#), "{text}");
    assert!(text.contains(r#""release":1"#), "{text}");
    let page = run(events, br#"{"before":null,"limit":2}"#);
    let Some(Json::Object(fields)) = Json::read(&page) else {
        panic!()
    };
    assert_eq!(fields.get("next"), Some(&Json::Number(3)));
    let Some(Json::Array(items)) = fields.get("items") else {
        panic!()
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(field(&items[0], "kind"), Some(Json::Text(text)) if text == "created"));
    assert_eq!(
        field(&items[0], "reason"),
        Some(&Json::Text("try \"it\"".into()))
    );
    assert!(matches!(field(&items[1], "kind"), Some(Json::Text(text)) if text == "released"));
    let page = run(events, br#"{"before":3,"limit":10}"#);
    let Some(Json::Object(fields)) = Json::read(&page) else {
        panic!()
    };
    assert_eq!(fields.get("next"), Some(&Json::Null));
    let Some(Json::Array(items)) = fields.get("items") else {
        panic!()
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(field(&items[0], "number"), Some(Json::Number(2))));
    assert!(matches!(field(&items[1], "kind"), Some(Json::Text(text)) if text == "added"));
    assert_eq!(
        send(events, br#"{"after":"x","before":null,"limit":2}"#).status,
        400
    );
    let narrow = call(
        server.address,
        "GET /v1/state/in.example/main",
        "reader",
        b"",
    );
    assert_eq!(narrow.status, 200);
    assert!(!str::from_utf8(&narrow.body).unwrap().contains("slips"));
    assert_eq!(
        call(server.address, "GET /v1/state/in.example", "reader", b"").status,
        403
    );
    assert_eq!(send(change, &vec![b' '; 65537]).status, 413);
}

fn field<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    match value {
        Json::Object(fields) => fields.get(key),
        _ => None,
    }
}

fn why(reply: Reply, status: u16) -> String {
    assert_eq!(reply.status, status);
    let Some(Json::Object(mut fields)) = Json::read(&reply.body) else {
        panic!()
    };
    let Some(Json::Text(why)) = fields.remove("why") else {
        panic!("missing reason for {status}")
    };
    assert!(!why.is_empty());
    why
}

#[test]
fn state_json_round_trips_through_the_same_reader() {
    let temp = Temp::new("state-json");
    let keep = with_releases(&temp.0, 2);
    let original = state(&keep);
    let json = original.json();
    let parsed = State::from_json(&json).expect("the state reads back");
    assert_eq!(parsed, original);
    assert_eq!(parsed.json(), json);
    assert!(parsed.newest_signed().is_some());
    let mut broken = json;
    let Json::Object(fields) = &mut broken else {
        unreachable!()
    };
    let Some(Json::Object(slips)) = fields.get_mut("slips") else {
        panic!("missing slips")
    };
    let Some(Json::Object(first)) = slips.values_mut().next() else {
        panic!("missing slip")
    };
    let Some(Json::Text(signature)) = first.get_mut("signature") else {
        panic!("missing signature")
    };
    signature.replace_range(
        ..2,
        if signature.starts_with("00") {
            "ff"
        } else {
            "00"
        },
    );
    assert!(State::from_json(&broken).is_none());
}

#[test]
fn callers_can_correct_a_bad_request_without_seeing_credentials_or_disk_paths() {
    let temp = Temp::new("why");
    let keep = with_releases(&temp.0, 1);
    let server = open(&temp.0);
    let send = |path: &str, bytes: &[u8]| call(server.address, path, "owner", bytes);
    let change = "POST /v1/change/in.example";
    let message = why(
        send(change, br#"{"command":"create","channel":"beta","seen":1}"#),
        409,
    );
    assert_eq!(message, "The app has changed. Look again");
    let message = why(
        send(
            change,
            br#"{"channel":"beta","command":"create","seen":"private"}"#,
        ),
        400,
    );
    assert!(message.contains("seen") && !message.contains("private"));
    let message = why(send(change, b"{"), 400);
    assert!(message.contains("JSON"));
    let name = sha256(b"right");
    let message = why(
        send(&format!("PUT /v1/put/in.example/file/{name}"), b"private"),
        422,
    );
    assert_eq!(message, format!("These bytes aren't {name}"));
    let parcel = developer("Ann").release(&state(&keep), 2, 2);
    let message = why(send("POST /v1/release/in.example/2", &parcel.signed), 422);
    assert!(
        !message.contains("apps/") && !message.contains("files/") && !message.contains("owner")
    );
    let broken = sha256(b"whole");
    keep.store
        .replace(&format!("files/{broken}"), b"bad")
        .unwrap();
    let read = format!(r#"{{"read":["file/{broken}"]}}"#);
    let reply = send("POST /v1/parts/in.example", read.as_bytes());
    assert_eq!(reply.status, 500);
    assert_eq!(reply.body, br#"{"error":"Server Error"}"#);
}

#[test]
fn change_try_answers_like_state_and_refuses_like_change_without_writing() {
    let temp = Temp::new("try-change");
    let server = open(&temp.0);
    // A fresh app: register it so state has a revision.
    let dev = developer("Ann");
    let keys = format!(
        r#"{{"turn":0,"first":"{}","second":"{}"}}"#,
        hex(&dev.key.public),
        hex(&dev.second)
    );
    let call = |path: &str, body: &[u8]| call(server.address, path, "owner", body);
    assert_eq!(
        call("POST /v1/register/in.example", keys.as_bytes()).status,
        200
    );
    let state = call("GET /v1/state/in.example", b"");
    assert_eq!(state.status, 200);
    let state_json = Json::read(&state.body).unwrap();
    let Some(Json::Number(seen)) = field(&state_json, "seen") else {
        panic!()
    };
    let seen = *seen;
    let before = state.body.clone();
    let log_before = keeper(&temp.0).book(APP).unwrap().count();
    let change = "POST /v1/change/in.example";
    let body = format!(r#"{{"seen":{seen},"channel":"beta","command":"create","try":true}}"#);
    let reply = call(change, body.as_bytes());
    assert_eq!(reply.status, 200);
    let Some(Json::Object(fields)) = Json::read(&reply.body) else {
        panic!()
    };
    assert_eq!(fields.get("seen"), Some(&Json::Number(seen)));
    assert_eq!(fields.get("now"), field(&state_json, "now"));
    assert_eq!(fields.get("published"), field(&state_json, "published"));
    assert!(
        matches!(fields.get("state"), Some(Json::Object(state)) if state.get("channels").is_some_and(|it| matches!(it, Json::Object(channels) if channels.contains_key("beta"))))
    );
    assert_eq!(call("GET /v1/state/in.example", b"").body, before);
    assert_eq!(keeper(&temp.0).book(APP).unwrap().count(), log_before);

    // The same refusals with and without try, and no log entry either way.
    for body in [
        format!(r#"{{"seen":{seen},"channel":"main","command":"create"}}"#),
        format!(r#"{{"seen":{seen},"channel":"main","command":"create","try":true}}"#),
    ] {
        let reply = call(change, body.as_bytes());
        assert_eq!(reply.status, 422);
        assert_eq!(why(reply, 422), "There is a channel `main` already");
    }
    let stale = seen - 1;
    let plain = why(
        call(
            change,
            format!(r#"{{"seen":{stale},"channel":"beta","command":"create"}}"#).as_bytes(),
        ),
        409,
    );
    let trying = why(
        call(
            change,
            format!(r#"{{"seen":{stale},"channel":"beta","command":"create","try":true}}"#)
                .as_bytes(),
        ),
        409,
    );
    assert_eq!(plain, trying);
    for value in ["null", "\"yes\"", "1", "[]", "{}"] {
        let body =
            format!(r#"{{"seen":{seen},"channel":"beta","command":"create","try":{value}}}"#);
        let reply = call(change, body.as_bytes());
        assert_eq!(reply.status, 400, "{value}");
        assert!(why(reply, 400).contains("try"), "{value}");
    }
    let body =
        format!(r#"{{"seen":{seen},"channel":"beta","command":"create","try":true,"extra":1}}"#);
    assert_eq!(call(change, body.as_bytes()).status, 400);
    assert_eq!(keeper(&temp.0).book(APP).unwrap().count(), log_before);
    assert_eq!(call("GET /v1/state/in.example", b"").body, before);

    // Without try it writes once and gives a receipt.
    let body = format!(r#"{{"seen":{seen},"channel":"beta","command":"create","try":false}}"#);
    let reply = call(change, body.as_bytes());
    assert_eq!(reply.status, 200);
    let Some(Json::Object(fields)) = Json::read(&reply.body) else {
        panic!()
    };
    assert_eq!(fields.get("seen"), Some(&Json::Number(seen + 1)));
    assert_eq!(fields.get("late"), Some(&Json::Bool(false)));
    assert_eq!(keeper(&temp.0).book(APP).unwrap().count(), log_before + 1);
}

#[test]
fn retrying_the_exact_slip_after_a_lost_answer_identifies_the_accepted_release() {
    let temp = Temp::new("lost-answer");
    let keep = with_releases(&temp.0, 1);
    let parcel = developer("Ann").release(&state(&keep), 2, 2);
    for (part, bytes) in parcel.parts {
        keep.put(APP, part, &bytes).unwrap()
    }
    let server = open(&temp.0);
    let send = |seen, bytes: &[u8]| {
        call(
            server.address,
            &format!("POST /v1/release/{APP}/{seen}"),
            "owner",
            bytes,
        )
    };
    let missing = call(
        server.address,
        "POST /v1/release/in.example",
        "owner",
        &parcel.signed,
    );
    assert!(why(missing, 400).contains("seen"));
    assert_eq!(send(2, &parcel.signed).status, 200);
    ask(&keep, "channel beta").unwrap();
    for seen in [0, 2] {
        let message = why(send(seen, &parcel.signed), 409);
        assert_eq!(message, "Release 2 is already here");
    }
    let mut altered = parcel.signed;
    altered[5] ^= 1;
    assert_eq!(
        why(send(2, &altered), 409),
        "The app has changed. Look again"
    );
    assert_eq!(keep.book(APP).unwrap().count(), 4);
}
