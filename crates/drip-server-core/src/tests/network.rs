use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
};

fn start(builder: Builder) -> Running {
    builder.start("127.0.0.1:0").unwrap()
}

pub(super) struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

fn raw(address: SocketAddr, bytes: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(bytes).unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let at = raw.windows(4).position(|s| s == b"\r\n\r\n").unwrap();
    let head = str::from_utf8(&raw[..at]).unwrap().to_owned();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    Reply {
        status,
        head,
        body: raw.split_off(at + 4),
    }
}

pub(super) fn request(address: SocketAddr, path: &str, headers: &str, body: &[u8]) -> Reply {
    let mut bytes = format!(
        "{path} HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    bytes.extend(body);
    let reply = raw(address, &bytes);
    if path.ends_with("/look") && reply.status == 200 {
        let read = drip_engine::release::answer::Answer::read(&reply.body);
        assert!(read.is_some(), "a phone can't read this answer to a look");
    }
    reply
}

fn build() -> String {
    can(&developer("").key).short_name()
}

#[test]
fn phones_read_whole_lists_and_resume_both_forms_of_a_module() {
    let temp = Temp::new("phone-files");
    let keeper = with_releases(&temp.0, 2);
    ask(&keeper, "new main 10").unwrap();
    let dev = developer("Ann");
    let bytes = vec![7; 10000];
    let name = sha256(&bytes);
    keeper.put(APP, Part::File(name), &bytes).unwrap();
    dev.send(&keeper, &dev.release(&state(&keeper), 3, 3))
        .unwrap();
    let server = start(Builder::new(Core { keeper }));
    let get =
        |path: &str, headers: &str| request(server.address, &format!("GET /{path}"), headers, b"");
    let path = format!("{APP}/main/{}/0", build());
    let list = get(&format!("{path}.list"), "");
    assert_eq!(list.status, 200);
    assert_eq!(
        List::decode(unsigned(&list.body).unwrap()).unwrap().number,
        2
    );
    let tag = format!("\"{}\"", sha256(&list.body));
    assert!(list.head.contains(&format!("ETag: {tag}")));
    let condition = format!("If-None-Match: W/{tag}\r\n");
    let same = get(&format!("{path}.list"), &condition);
    assert_eq!(same.status, 304);
    assert!(same.body.is_empty());
    let next = get(&format!("{path}.next"), &condition);
    assert!(!next.head.contains("ETag:"));
    let (share, _, signed) = decode_next(&next.body).unwrap();
    assert_eq!(share, 10);
    assert_eq!(List::decode(unsigned(signed).unwrap()).unwrap().number, 3);
    let file = format!("files/{name}");
    let gzip = "Accept-Encoding: gzip\r\n";
    let packed = get(&file, gzip);
    assert!(packed.head.contains("Content-Encoding: gzip"));
    assert_eq!(pack::gunzip(&packed.body, bytes.len()).unwrap(), bytes);
    for (path, body) in [(&file, &bytes), (&format!("{file}.gz"), &packed.body)] {
        let plain = get(path, "");
        assert_eq!(&plain.body, body);
        assert!(plain.head.contains("immutable"));
        assert!(!plain.head.contains("Content-Encoding"));
        let part = get(path, &format!("{gzip}Range: bytes=7-\r\n"));
        assert_eq!(part.status, 206);
        assert_eq!(part.body, body[7..]);
        assert_eq!(get(path, "Range: bytes=10000-\r\n").status, 416);
        let head = request(server.address, &format!("HEAD /{path}"), "", b"");
        assert!(head.body.is_empty());
        assert!(
            head.head
                .contains(&format!("Content-Length: {}", body.len()))
        );
    }
}

#[test]
fn sockets_hear_when_repair_replaces_a_missing_list_and_ends_a_preview() {
    let temp = Temp::new("phone-watch");
    let mut keeper = with_releases(&temp.0, 2);
    let time = Arc::new(AtomicU64::new(NOW));
    let now = time.clone();
    keeper.now = Box::new(move || now.load(Ordering::SeqCst));
    let parcel = developer("Ann").preview_release(&state(&keeper), 3, 3, "fix");
    for (part, bytes) in parcel.parts {
        keeper.put(APP, part, &bytes).unwrap();
    }
    keeper.take_preview(APP, &parcel.signed, 3600).unwrap();
    let server = start(Builder::new(Core { keeper }));
    let get =
        |path: &str, headers: &str| request(server.address, &format!("GET /{path}"), headers, b"");
    let list = format!("{APP}/preview/fix/{}/0.list", build());
    let answer = get(&list, "");
    assert_eq!(answer.status, 200);
    let condition = format!("If-None-Match: \"{}\"\r\n", sha256(&answer.body));
    assert_eq!(get(&list, &condition).status, 304);
    assert_eq!(get("in.example/watch", "").status, 404);
    let mut socket = TcpStream::connect(server.address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket.write_all(b"GET /in.example/watch HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").unwrap();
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
    assert_eq!(revision(), 4);
    let main = format!("{APP}/main/{}/0.list", build());
    std::fs::remove_file(temp.0.join(&main)).unwrap();
    time.store(NOW + 3601, Ordering::SeqCst);
    assert_eq!(revision(), 5);
    assert_eq!(get(&list, &condition).status, 410);
    assert_eq!(get(&main, "").status, 200);
    assert_eq!(get(&list.replace("fix", "never"), "").status, 404);
}

#[test]
fn long_or_ambiguous_requests_and_private_paths_are_refused() {
    let temp = Temp::new("phone-limits");
    let server = start(Builder::new(Core {
        keeper: with_releases(&temp.0, 0),
    }));
    let send = |bytes: &[u8]| raw(server.address, bytes).status;
    assert_eq!(
        send(format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "x".repeat(8192)).as_bytes()),
        431
    );
    assert_eq!(send(b"GET / HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n"), 400);
    assert_eq!(
        send(b"GET / HTTP/1.1\r\nContent-Length: 5000000\r\n\r\n"),
        413
    );
    for path in [
        "/../logins",
        "/files/../../logins",
        "/files/..%2f..%2flogins",
        "/files/secret",
        "/apps/in.example/state",
        "//etc/passwd",
        "/in.example/main/../../apps/in.example/state",
        "/files/",
        "/in.example/main/x/0.list",
        "/api/../apps",
        "/in.example/apps/0000000000000000/0.list",
    ] {
        assert!(matches!(
            request(server.address, &format!("GET {path}"), "", b"").status,
            400 | 404
        ));
    }
}

const BINARY: &str = "Content-Type: application/octet-stream\r\n";
fn look(address: SocketAddr, optional: &str, data: &str) -> Reply {
    let body = format!(
        "drip look 1\nbuild {}\nturn 0\nown main\nruns 7\nready 9\n{optional}data {}\n{data}",
        build(),
        data.len()
    );
    request(address, "POST /in.example/look", BINARY, body.as_bytes())
}

fn channels() -> Channels {
    Channels {
        default: "beta".into(),
        allowed: vec!["test".into(), "beta".into()],
    }
}

#[test]
fn picks_keep_order_and_the_digest_covers_each_of_the_four_files() {
    let temp = Temp::new("picks");
    let keeper = keeper(&temp.0);
    let put = |keeper: &Keeper, channel: &str, suffix: &str, text: &str| {
        keeper
            .store
            .replace(
                &format!("{APP}/{channel}/{}/0.{suffix}", build()),
                text.as_bytes(),
            )
            .unwrap()
    };
    for (channel, list, next) in [("main", "a", "bb"), ("beta", "ccc", "dddd")] {
        put(&keeper, channel, "list", list);
        put(&keeper, channel, "next", next);
    }
    let server = start(Builder::new(Core { keeper }).look(|q| {
        if q.app != APP || q.data != "ä\n" || q.own != MAIN || (q.runs, q.ready) != (7, 9) {
            return Err(Failed);
        }
        Ok(channels())
    }));
    for (optional, pick, channel, tail) in [
        ("", "none", "beta", "cccddddabb"),
        ("join\n", "none", "beta", "cccddddabb"),
        ("channel beta\njoin\n", "allowed", "beta", "cccddddabb"),
        ("channel main\n", "allowed", "main", "abb"),
        ("channel staff\n", "refused", "beta", "cccddddabb"),
        ("channel staff\njoin\n", "refused", "main", "abb"),
        ("channel test\n", "allowed", "test", "abb"),
    ] {
        let got = look(server.address, optional, "ä\n");
        assert_eq!(got.status, 200);
        assert!(got.head.contains("Cache-Control: no-store"));
        let text = String::from_utf8(got.body).unwrap();
        let head =
            format!("drip look 1\npick {pick}\nchannels test beta main\nchannel {channel}\nsame ");
        let (same, body) = text.strip_prefix(&head).unwrap().split_once('\n').unwrap();
        assert!(Name::read(same).is_some());
        let lengths = match channel {
            "main" => "list 1\nnext 2\nown_list 0\nown_next 0\n",
            "test" => "list 0\nnext 0\nown_list 1\nown_next 2\n",
            _ => "list 3\nnext 4\nown_list 1\nown_next 2\n",
        };
        assert_eq!(body, format!("{lengths}{tail}"));
        let repeat = look(server.address, &format!("{optional}seen {same}\n"), "ä\n");
        assert_eq!(
            repeat.body,
            format!("{head}{same}\nunchanged\nlist 0\nnext 0\nown_list 0\nown_next 0\n").as_bytes()
        );
    }

    for (channel, suffix) in [
        ("main", "list"),
        ("main", "next"),
        ("beta", "list"),
        ("beta", "next"),
    ] {
        let answer = look(server.address, "", "ä\n");
        let text = str::from_utf8(&answer.body).unwrap();
        assert!(!text.contains("unchanged"));
        let prior = format!(
            "seen {}\n",
            text.split("same ").nth(1).unwrap().lines().next().unwrap()
        );
        std::fs::write(
            temp.0
                .join(format!("{APP}/{channel}/{}/0.{suffix}", build())),
            b"x",
        )
        .unwrap();
        assert!(
            !str::from_utf8(&look(server.address, &prior, "ä\n").body)
                .unwrap()
                .contains("unchanged")
        );
    }
}

#[test]
fn only_a_live_preview_link_allows_the_pick_with_or_without_a_function() {
    let temp = Temp::new("preview-link");
    let writer = with_releases(&temp.0, 2);
    let parcel = developer("Ann").preview_release(&state(&writer), 3, 3, "fix");
    for (part, bytes) in parcel.parts {
        writer.put(APP, part, &bytes).unwrap();
    }
    writer.take_preview(APP, &parcel.signed, 3600).unwrap();
    let time = Arc::new(AtomicU64::new(NOW));
    let make = || {
        let mut keeper = keeper(&temp.0);
        let clock = time.clone();
        keeper.now = Box::new(move || clock.load(Ordering::SeqCst));
        Builder::new(Core { keeper })
    };
    let plain = start(make());
    let restricted = start(make().look(|_| {
        Ok(Channels {
            default: "beta".into(),
            allowed: vec!["beta".into(), "preview/never".into()],
        })
    }));
    let check = |slug: &str, active: bool| {
        for (address, names, default) in [
            (plain.address, "", MAIN),
            (
                restricted.address,
                "channels beta preview/never main\n",
                "beta",
            ),
        ] {
            for join in ["", "join\n"] {
                let channel = format!("preview/{slug}");
                let got = look(address, &format!("channel {channel}\n{join}"), "");
                assert_eq!(got.status, 200);
                let (pick, selected) = if active {
                    ("allowed", channel.as_str())
                } else {
                    ("refused", if join.is_empty() { default } else { MAIN })
                };
                let head = format!("drip look 1\npick {pick}\n{names}channel {selected}\nsame ");
                assert!(
                    got.body.starts_with(head.as_bytes()),
                    "{slug} expected {head}"
                );
            }
        }
    };
    check("fix", true);
    check("never", false);
    // The channel is live even before the first list for this build.
    let context = Core { keeper: writer };
    let caller = context
        .context("Ann", &[APP], &["*"], &[Action::Preview])
        .unwrap();
    let created = caller
        .change(APP, 4, "preview/empty", Command::Preview(3600), "")
        .unwrap();
    check("empty", true);
    caller
        .change(APP, created.seen, "preview/empty", Command::Expire, "")
        .unwrap();
    check("empty", false);
    time.store(NOW + 3600, Ordering::SeqCst);
    check("fix", false);
}

#[test]
fn without_a_function_regular_picks_are_open_and_damaged_questions_are_refused() {
    let temp = Temp::new("bad-looks");
    let server = start(
        Builder::new(Core {
            keeper: keeper(&temp.0),
        })
        .max_data(5),
    );
    let result = look(server.address, "channel beta\njoin\n", "12345");
    let text = str::from_utf8(&result.body).unwrap();
    assert!(text.starts_with("drip look 1\npick allowed\nchannel beta\nsame "));
    assert_eq!(look(server.address, "", "123456").status, 413);
    let valid = "drip look 1\nbuild 0123456789abcdef\nturn 0\nown beta\nruns 0\nready 0\nchannel main\njoin\ndata 5\nhello";
    let send = |data: &[u8]| request(server.address, "POST /in.example/look", BINARY, data);
    for n in 0..valid.len() {
        assert_eq!(send(&valid.as_bytes()[..n]).status, 400, "{n}")
    }
    for (from, to) in [
        ("1\n", "2\n"),
        ("abcdef", "abcdeg"),
        ("0\n", "00\n"),
        ("0\n", "+1\n"),
        ("beta", ".."),
        ("channel main", "channel a/b"),
        ("join", "join\njoin"),
        ("data", "seen 01\ndata"),
        ("data 5", "data 4"),
        ("ready 0", "ready 18446744073709551616"),
    ] {
        let reply = send(valid.replace(from, to).as_bytes());
        assert_eq!(reply.status, 400, "{to}");
        assert!(!String::from_utf8_lossy(&reply.body).contains("hello"));
    }
    let mut bad = valid.as_bytes().to_vec();
    *bad.last_mut().unwrap() = 255;
    assert_eq!(send(&bad).status, 400);
    assert_eq!(
        request(
            server.address,
            "POST /in.example/look",
            "",
            valid.as_bytes()
        )
        .status,
        400
    );
    assert_eq!(raw(server.address,b"POST /in.example/look HTTP/1.1\r\nContent-Type: application/octet-stream\r\nContent-Length: 20\r\n\r\nshort").status,400);
}

fn reader() -> Actor {
    Actor::new("Ann", &[APP], &["*"], &[Action::State])
}

#[test]
fn failed_and_panicking_hooks_never_print_the_question_or_credentials() {
    const CHILD: &str = "DRIP_HOOK_TEST";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["failed_and_panicking_hooks", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        for bytes in [out.stdout, out.stderr] {
            assert!(!String::from_utf8_lossy(&bytes).contains("private-test-value"))
        }
        return;
    }
    let temp = Temp::new("failed-hooks");
    let runs = Arc::new(AtomicU64::new(0));
    let count = runs.clone();
    let server = start(
        Builder::new(Core {
            keeper: with_releases(&temp.0, 0),
        })
        .auth(|token| match token {
            "bad" => Err(Failed),
            "known" => Ok(Some(reader())),
            _ => panic!("{token}"),
        })
        .look(|q| {
            if q.data == "bad" {
                Err(Failed)
            } else {
                panic!("{}", q.data)
            }
        })
        .route("/ext/test", |question, context| {
            if let Some(context) = context {
                context.state(Query::App(APP)).map_err(|_| Failed)?;
                return Ok(Response::new(200, "text/plain", "yes"));
            }
            match question.body.as_slice() {
                b"bad" => Err(Failed),
                b"inject" => Ok(Response::new(200, "text/plain\r\nSet-Cookie: a", "x")),
                b"large" => Ok(Response::new(200, "text/plain", vec![0; (1 << 20) + 1])),
                bytes => panic!("{}", String::from_utf8_lossy(bytes)),
            }
        })
        .every(
            Duration::from_millis(20),
            reader(),
            move |context| match count.fetch_add(1, Ordering::SeqCst) {
                0 => panic!("private-test-value"),
                1 => Err(Failed),
                _ => context
                    .state(Query::App(APP))
                    .map(|_| ())
                    .map_err(|_| Failed),
            },
        ),
    );
    for value in ["bad", "private-test-value"] {
        let ordinary = look(server.address, "channel beta\n", value);
        assert_eq!(ordinary.status, 200);
        assert!(
            str::from_utf8(&ordinary.body)
                .unwrap()
                .starts_with("drip look 1\npick unknown\nchannel main\n")
        );
        let join = look(server.address, "join\n", value);
        assert_eq!(join.status, 503);
        let auth = request(
            server.address,
            "GET /ext/test",
            &format!("Authorization: Bearer {value}\r\n"),
            b"",
        );
        assert_eq!(auth.status, 503);
        let route = request(server.address, "POST /ext/test/foo", "", value.as_bytes());
        assert_eq!(route.status, 500);
        for reply in [ordinary, join, auth, route] {
            assert!(!String::from_utf8_lossy(&reply.body).contains(value))
        }
    }
    for value in ["inject", "large"] {
        let reply = request(server.address, "POST /ext/test", "", value.as_bytes());
        assert_eq!(reply.status, 500);
        assert!(!reply.head.contains("Set-Cookie"));
    }
    assert_eq!(
        request(
            server.address,
            "POST /ext/test",
            "",
            &vec![0; (1 << 20) + 1]
        )
        .status,
        413
    );
    assert_eq!(
        request(
            server.address,
            "GET /ext/test",
            "Authorization: Bearer known\r\n",
            b""
        )
        .body,
        b"yes"
    );
    for _ in 0..100 {
        if runs.load(Ordering::SeqCst) >= 3 {
            return;
        }
        thread::sleep(Duration::from_millis(10))
    }
    panic!("job never retried")
}

#[test]
fn hung_and_late_callbacks_keep_their_places_and_phones_keep_downloading() {
    use std::sync::mpsc;
    let temp = Temp::new("blocked-hooks");
    let (send, receive) = mpsc::channel();
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let block = {
        let gate = gate.clone();
        move || {
            send.send(()).unwrap();
            drop(
                gate.1
                    .wait_while(gate.0.lock().unwrap(), |done| !*done)
                    .unwrap(),
            );
        }
    };
    let auth = block.clone();
    let decide = block.clone();
    let route = block.clone();
    let (late, check) = mpsc::channel();
    let server = start(
        Builder::new(Core {
            keeper: with_releases(&temp.0, 2),
        })
        .auth(move |token| {
            if token == "hang" {
                auth()
            }
            Ok(Some(reader()))
        })
        .look(move |_| {
            decide();
            Ok(channels())
        })
        .route("/status", move |_, context| {
            route();
            late.send(context.unwrap().state(Query::App(APP)).is_err())
                .unwrap();
            Ok(Response::new(200, "text/plain", "late"))
        })
        .every(Duration::from_millis(10), reader(), move |_| {
            block();
            Ok(())
        }),
    );
    let address = server.address;
    let status = |token: &str| {
        request(
            address,
            "GET /status",
            &format!("Authorization: Bearer {token}\r\n"),
            b"",
        )
        .status
    };
    let download = || {
        for path in [
            format!("GET /{APP}/main/{}/0.list", build()),
            format!("GET /files/{}", sha256(&module(2))),
        ] {
            assert_eq!(request(address, &path, "", b"").status, 200);
        }
    };
    thread::scope(|scope| {
        let mut jobs = vec![];
        for _ in 0..16 {
            jobs.push(scope.spawn(|| status("ok")));
        }
        for _ in 0..17 {
            receive.recv_timeout(Duration::from_secs(3)).unwrap()
        }
        for _ in 0..16 {
            jobs.push(scope.spawn(|| status("hang")));
            jobs.push(scope.spawn(|| look(address, "join\n", "key").status));
        }
        for _ in 0..32 {
            receive.recv_timeout(Duration::from_secs(3)).unwrap()
        }
        download();
        let extra = scope.spawn(|| look(address, "join\n", "key").status);
        let ordinary = scope.spawn(|| look(address, "", "key"));
        let login = scope.spawn(|| status("hang"));
        assert_eq!(extra.join().unwrap(), 503);
        assert_eq!(login.join().unwrap(), 503);
        let reply = ordinary.join().unwrap();
        assert_eq!(reply.status, 200);
        assert!(
            reply
                .body
                .starts_with(b"drip look 1\npick unknown\nchannel main\n")
        );
        for job in jobs {
            assert_eq!(job.join().unwrap(), 503)
        }
        download();
        assert_eq!(look(address, "join\n", "key").status, 503);
        assert_eq!(status("ok"), 503);
        assert!(receive.try_recv().is_err());
    });
    server.stop();
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    for _ in 0..16 {
        assert!(check.recv_timeout(Duration::from_secs(2)).unwrap())
    }
}

#[test]
fn registration_never_shadows_a_phone_or_a_core_operation() {
    let temp = Temp::new("reserved");
    for path in [
        "/ext",
        "/v1/state",
        "/files/test",
        "/in.example/look",
        "/in.example/watch",
        "/in.example/main/0123456789abcdef/0.list",
        "/../x",
        "relative",
    ] {
        assert!(
            Builder::new(Core {
                keeper: keeper(&temp.0)
            })
            .route(path, |_, _| Err(Failed))
            .start("127.0.0.1:0")
            .is_err()
        );
    }
}

#[test]
fn data_stays_charged_after_timeout_and_small_ordinary_looks_can_fall_back() {
    let temp = Temp::new("look-memory");
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let locked = gate.clone();
    let server = start(
        Builder::new(Core {
            keeper: keeper(&temp.0),
        })
        .max_data(8 << 20)
        .look(move |question| {
            if question.data.len() == 8 << 20 {
                drop(
                    locked
                        .1
                        .wait_while(locked.0.lock().unwrap(), |done| !*done)
                        .unwrap(),
                );
            }
            Ok(channels())
        }),
    );
    let address = server.address;
    assert_eq!(look(address, "join\n", &"a".repeat(8 << 20)).status, 503);
    let more = "💧".repeat(1024);
    let mut invalid = format!(
        "drip look 1\nbuild {}\nturn 0\nown main\nruns 0\nready 0\ndata 4096\n{more}",
        build()
    )
    .into_bytes();
    *invalid.last_mut().unwrap() = 255;
    assert_eq!(
        request(address, "POST /in.example/look", BINARY, &invalid).status,
        400
    );
    assert_eq!(look(address, "join\n", &more).status, 503);
    let reply = look(address, "", &more);
    assert_eq!(reply.status, 200);
    assert!(
        str::from_utf8(&reply.body)
            .unwrap()
            .contains("pick unknown\nchannel main\n")
    );
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    for _ in 0..100 {
        if look(address, "join\n", &more).status == 200 {
            return;
        }
        thread::sleep(Duration::from_millis(10))
    }
    panic!("memory wasn't returned")
}

#[test]
fn the_engine_checks_a_signed_download_and_keeps_the_larger_share() {
    use drip_engine::release::{Channels, Download, Next, Releases, is_in};
    let temp = Temp::new("engine-phone");
    let path = temp.0.join("store");
    let keeper = with_releases(&path, 2);
    let dev = developer("Ann");
    ask(&keeper, "new main 50").unwrap();
    dev.send(&keeper, &dev.release(&state(&keeper), 3, 3))
        .unwrap();
    let server = start(Builder::new(Core { keeper }));
    let check = |phone: &mut Releases, channels: &Channels| {
        let (mut download, mut want) = Download::new(phone, Some(channels));
        loop {
            let got = request(server.address, &format!("GET /{}", want.path), "", b"");
            let next = if got.status == 404 {
                download.missing(phone)
            } else {
                assert_eq!(got.status, 200);
                let bytes = if want.path.ends_with(".gz") {
                    pack::gunzip(&got.body, MAX_FILE as usize).unwrap()
                } else {
                    got.body
                };
                download.piece(phone, 0, &bytes).unwrap();
                download.ended(phone, None)
            };
            match next.unwrap() {
                Next::Get(another) => want = another,
                _ => return phone.ready().unwrap().number,
            }
        }
    };
    let mut phones = vec![];
    for n in 0..10 {
        let channels = Channels {
            own: MAIN.into(),
            chance: vec![n],
            ..Default::default()
        };
        let (mut phone, _) = Releases::start(
            &temp.0.join(format!("phone-{n}")),
            can(&dev.key),
            dev.second.clone(),
            Box::new(drip_release::verify),
        )
        .unwrap();
        let gets = if is_in(&channels.chance, 3, 50) { 3 } else { 2 };
        assert_eq!(check(&mut phone, &channels), gets);
        phones.push((phone, channels, gets));
    }
    ask(&super::keeper(&path), "share main 10").unwrap();
    for (mut phone, channels, gets) in phones {
        assert_eq!(check(&mut phone, &channels), gets)
    }
}

#[test]
fn slow_clients_fill_only_their_own_places_and_release_them() {
    let temp = Temp::new("spare-places");
    let server = start(
        Builder::new(Core {
            keeper: with_releases(&temp.0, 2),
        })
        .route("/ext/slow", |_, _| Err(Failed)),
    );
    let mut waiting = vec![];
    for _ in 0..48 {
        let mut stream = TcpStream::connect(server.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(
                b"POST /ext/slow HTTP/1.1\r\nContent-Length: 50\r\nExpect: 100-continue\r\n\r\n",
            )
            .unwrap();
        let mut head = [0; 25];
        stream.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"HTTP/1.1 100 Continue\r\n\r\n");
        waiting.push(stream);
    }
    assert_eq!(
        request(server.address, "GET /ext/slow", "", b"").status,
        503
    );
    assert_eq!(
        request(
            server.address,
            &format!("GET /files/{}", sha256(&module(2))),
            "",
            b""
        )
        .status,
        200
    );
    drop(waiting);
    for _ in 0..100 {
        if request(server.address, "GET /ext/slow", "", b"").status == 500 {
            return;
        }
        thread::sleep(Duration::from_millis(10))
    }
    panic!("connections stayed busy")
}

#[test]
fn a_claimed_build_channel_and_direct_downloads_do_not_open_private_lists() {
    let temp = Temp::new("private-lists");
    let keeper = keeper(&temp.0);
    let build = build();
    for channel in ["main", "beta", "preview/open"] {
        for suffix in ["list", "next"] {
            keeper
                .store
                .replace(
                    &format!("{APP}/{channel}/{build}/0.{suffix}"),
                    channel.as_bytes(),
                )
                .unwrap();
        }
    }
    let server = start(Builder::new(Core { keeper }).look(|q| {
        if q.own != "beta" || q.data == "fail" {
            return Err(Failed);
        }
        Ok(Channels {
            default: MAIN.into(),
            allowed: vec![],
        })
    }));
    for (channel, status) in [("main", 200), ("preview/open", 200), ("beta", 404)] {
        for suffix in ["list", "next"] {
            for method in ["GET", "HEAD"] {
                let got = request(
                    server.address,
                    &format!("{method} /{APP}/{channel}/{build}/0.{suffix}"),
                    "",
                    b"",
                );
                assert_eq!(got.status, status, "{method} {channel} {suffix}");
            }
        }
    }
    for (optional, data, pick) in [
        ("", "", "none"),
        ("channel beta\n", "", "refused"),
        ("channel beta\njoin\n", "", "refused"),
        ("channel beta\n", "fail", "unknown"),
        ("", "fail", "unknown"),
    ] {
        let body = format!(
            "drip look 1\nbuild {build}\nturn 0\nown beta\nruns 1\nready 0\n{optional}data {}\n{data}",
            data.len()
        );
        let got = request(
            server.address,
            "POST /in.example/look",
            BINARY,
            body.as_bytes(),
        );
        let text = str::from_utf8(&got.body).unwrap();
        let channels = if pick == "unknown" {
            ""
        } else {
            "channels main\n"
        };
        assert!(
            text.starts_with(&format!(
                "drip look 1\npick {pick}\n{channels}channel main\nsame "
            )),
            "{text}"
        );
        assert!(text.ends_with("list 4\nnext 4\nown_list 0\nown_next 0\nmainmain"));
    }
}

#[test]
fn the_seventeenth_call_waits_for_a_place_in_each_hook() {
    use std::sync::mpsc;
    let temp = Temp::new("wait-places");
    let (entered, waiting) = mpsc::channel();
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let pause = {
        let gate = gate.clone();
        move || {
            entered.send(()).unwrap();
            drop(
                gate.1
                    .wait_while(gate.0.lock().unwrap(), |done| !*done)
                    .unwrap(),
            );
        }
    };
    let auth = pause.clone();
    let decide = pause.clone();
    let server = start(
        Builder::new(Core {
            keeper: keeper(&temp.0),
        })
        .auth(move |_| {
            auth();
            Ok(Some(reader()))
        })
        .look(move |_| {
            decide();
            Ok(channels())
        })
        .route("/status", move |_, caller| {
            if caller.is_none() {
                pause()
            }
            Ok(Response::new(200, "text/plain", "ok"))
        }),
    );
    let body = format!(
        "drip look 1\nbuild {}\nturn 0\nown main\nruns 0\nready 0\njoin\ndata 0\n",
        build()
    );
    for (path, headers, bytes) in [
        ("GET /status", "", ""),
        ("GET /status", "Authorization: Bearer read\r\n", ""),
        ("POST /in.example/look", BINARY, &body),
    ] {
        *gate.0.lock().unwrap() = false;
        thread::scope(|scope| {
            let send = || request(server.address, path, headers, bytes.as_bytes()).status;
            let jobs: Vec<_> = (0..16).map(|_| scope.spawn(send)).collect();
            let full = (0..16).all(|_| waiting.recv_timeout(Duration::from_secs(1)).is_ok());
            let last = scope.spawn(send);
            thread::sleep(Duration::from_millis(100));
            let queued = !last.is_finished() && waiting.try_recv().is_err();
            *gate.0.lock().unwrap() = true;
            gate.1.notify_all();
            assert!(full && queued, "{path}");
            assert_eq!(last.join().unwrap(), 200);
            waiting.recv_timeout(Duration::from_secs(1)).unwrap();
            for job in jobs {
                assert_eq!(job.join().unwrap(), 200)
            }
        })
    }
}

#[test]
fn a_route_can_redirect_set_cookies_and_serve_downloads_without_seeing_the_token() {
    let temp = Temp::new("dashboard");
    let server = start(
        Builder::new(Core {
            keeper: keeper(&temp.0),
        })
        .auth(|_| Ok(Some(reader())))
        .route("/ext/page", |request, caller| {
            if caller.is_none()
                || request.header("aUThorization").is_some()
                || request.header("COOKIE") != Some("theme=dark")
                || request.header("Origin") != Some("https://localhost")
                || request.header("x!custom") != Some("value")
                || request.header("host") != Some("localhost")
                || request.query != "file=a%2Fb&filter=one+two?x"
            {
                return Err(Failed);
            }
            let status = request.path.last().unwrap().parse().unwrap();
            let mut reply = Response::new(status, "text/plain", "download");
            reply.headers = vec![
                ("Set-Cookie".into(), "theme=light; Secure".into()),
                ("Set-Cookie".into(), "size=large; Secure".into()),
                ("location".into(), "/ext/page/200".into()),
                (
                    "Access-Control-Allow-Origin".into(),
                    "https://localhost".into(),
                ),
                ("Content-Disposition".into(), "attachment".into()),
                ("cache-control".into(), "private".into()),
            ];
            Ok(reply)
        }),
    );
    for status in [200, 204, 206, 302, 304, 418, 599] {
        let reply = request(
            server.address,
            &format!("GET /ext/page/{status}?file=a%2Fb&filter=one+two?x"),
            "Authorization: Bearer private\r\nCookie: theme=dark\r\nOrigin: https://localhost\r\nX!Custom: value\r\n",
            b"",
        );
        assert_eq!(reply.status, status);
        assert_eq!(reply.head.matches("Set-Cookie:").count(), 2);
        assert!(reply.head.contains("cache-control: private"));
        assert!(!reply.head.contains("no-store"));
        assert!(reply.head.contains("location: /ext/page/200"));
        assert!(reply.head.contains("Content-Disposition: attachment"));
        assert!(!reply.head.contains("Content-Range"));
        if matches!(status, 204 | 304) {
            assert!(reply.body.is_empty());
            assert!(!reply.head.contains("Content-Length:"))
        } else {
            assert_eq!(reply.body, b"download")
        }
    }
    for path in [
        "/ext/page/200?x#fragment",
        "/ext/page/200?x\tbad",
        &format!("/ext/page/200?{}", "x".repeat(2049)),
    ] {
        assert_eq!(
            request(server.address, &format!("GET {path}"), "", b"").status,
            400
        );
    }
}

#[test]
fn routes_cannot_frame_a_response_or_split_a_header() {
    let temp = Temp::new("framing");
    let server = start(
        Builder::new(Core {
            keeper: keeper(&temp.0),
        })
        .route("/respond", |request, _| {
            let value = str::from_utf8(&request.body).unwrap();
            let mut reply = Response::new(value.parse().unwrap_or(200), "text/plain", "ok");
            reply.headers = match value {
                "value" => vec![("X".into(), "a\r\nInjected: yes".into())],
                "newline" => vec![("X".into(), "a\n".into())],
                "many" => vec![("X".into(), "ok".into()); 33],
                "limit" => vec![("X".into(), "ok".into()); 32],
                _ => vec![(value.into(), "test".into())],
            };
            Ok(reply)
        }),
    );
    for name in [
        "199",
        "600",
        "Content-Length",
        "tRansfer-Encoding",
        "Connection",
        "Date",
        "UPGRADE",
        "bad name",
        "bad:",
        "bad\r\nname",
        "value",
        "newline",
        "many",
    ] {
        let got = request(server.address, "POST /respond", "", name.as_bytes());
        assert_eq!(got.status, 500, "{name}");
        assert!(!got.head.contains("Injected"));
    }
    let good = request(server.address, "POST /respond", "", b"limit");
    assert_eq!(good.status, 200);
    assert!(good.head.contains("Cache-Control: no-store"));
}

fn watch_open(address: SocketAddr) -> BufReader<TcpStream> {
    let mut socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(8)))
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
        .take_while(|s| !s.is_empty())
        .collect();
    assert!(headers[0].starts_with("HTTP/1.1 101"));
    reader
}

fn watch_next(reader: &mut BufReader<TcpStream>) -> u64 {
    let mut frame = [0; 10];
    reader.read_exact(&mut frame).unwrap();
    assert_eq!(&frame[..2], &[0x82, 8]);
    u64::from_be_bytes(frame[2..].try_into().unwrap())
}

fn published(core: &Core) -> (u64, u64) {
    let read = core
        .context("part", &[APP], &["*"], &[Action::State])
        .unwrap();
    match read.state(Query::App(APP)).unwrap() {
        View::App {
            seen, published, ..
        } => (seen, published.unwrap_or(0)),
        _ => unreachable!(),
    }
}

fn send_release(core: &Core, number: u64) {
    let dev = developer("Ann");
    let parcel = dev.release(&state(&core.keeper), number, number as i64);
    let done = dev.send(&core.keeper, &parcel).unwrap();
    assert_eq!(done.late, None);
}

#[test]
fn a_damaged_notice_count_never_keeps_phones_from_hearing_of_a_release() {
    let most = u64::MAX.to_string();
    for damaged in ["", "a count", &"9".repeat(40), &most] {
        let temp = Temp::new("damaged-notice");
        let core = Arc::new(Core {
            keeper: with_releases(&temp.0, 1),
        });
        std::fs::write(temp.0.join("apps").join(APP).join("live"), damaged).unwrap();
        let server = start(Builder::new(core.clone()));
        let mut watch = watch_open(server.address);
        let first = watch_next(&mut watch);
        if damaged == most {
            assert!(core.notify(APP).is_err());
            continue;
        }
        send_release(&core, 2);
        assert_eq!(watch_next(&mut watch), first + 1, "{damaged}");
        core.notify(APP).unwrap();
        assert_eq!(watch_next(&mut watch), first + 2, "{damaged}");
    }
}

#[test]
fn notices_and_releases_each_change_the_watch_number_and_survive_a_reopen() {
    let temp = Temp::new("live-notice");
    let last = {
        let core = Arc::new(Core {
            keeper: with_releases(&temp.0, 0),
        });
        let server = start(Builder::new(core.clone()));
        let mut watch = watch_open(server.address);
        let mut last = watch_next(&mut watch);
        assert_eq!(last, 1);
        assert_eq!(published(&core), (1, 1));
        let changed = |watch: &mut BufReader<TcpStream>, last: &mut u64, expect: u64| {
            let next = watch_next(watch);
            assert_eq!(next, expect);
            assert_ne!(next, *last);
            *last = next;
        };
        // Notify, then a release.
        core.notify(APP).unwrap();
        assert_eq!(published(&core), (1, 1));
        changed(&mut watch, &mut last, 2);
        send_release(&core, 1);
        assert_eq!(published(&core), (2, 2));
        changed(&mut watch, &mut last, 3);
        // A release, then notify.
        send_release(&core, 2);
        assert_eq!(published(&core), (3, 3));
        changed(&mut watch, &mut last, 4);
        core.notify(APP).unwrap();
        assert_eq!(published(&core), (3, 3));
        changed(&mut watch, &mut last, 5);
        // Several of each.
        core.notify(APP).unwrap();
        changed(&mut watch, &mut last, 6);
        core.notify(APP).unwrap();
        changed(&mut watch, &mut last, 7);
        send_release(&core, 3);
        assert_eq!(published(&core), (4, 4));
        changed(&mut watch, &mut last, 8);
        send_release(&core, 4);
        assert_eq!(published(&core), (5, 5));
        changed(&mut watch, &mut last, 9);
        last
    };
    // The core opens again on the same folder: the first number is not lower.
    let reopened = Arc::new(Core::open(Box::new(Folder::new(&temp.0).unwrap())).unwrap());
    let server = start(Builder::new(reopened.clone()));
    let mut watch = watch_open(server.address);
    let first = watch_next(&mut watch);
    assert_eq!(first, last);
    reopened.notify(APP).unwrap();
    assert_eq!(published(&reopened), (5, 5));
    let after = watch_next(&mut watch);
    assert_eq!(after, last + 1);
    send_release(&reopened, 5);
    assert_eq!(published(&reopened), (6, 6));
    assert_eq!(watch_next(&mut watch), last + 2);
}

#[test]
fn another_server_hears_a_notice_within_five_seconds() {
    let temp = Temp::new("live-other");
    drop(with_releases(&temp.0, 0));
    let writer = Core::open(Box::new(Folder::new(&temp.0).unwrap())).unwrap();
    let reader_core = Core::open(Box::new(Folder::new(&temp.0).unwrap())).unwrap();
    let server = start(Builder::new(reader_core));
    let mut watch = watch_open(server.address);
    let first = watch_next(&mut watch);
    assert_eq!(first, 1);
    writer.notify(APP).unwrap();
    let began = std::time::Instant::now();
    let next = watch_next(&mut watch);
    assert_eq!(next, 2);
    assert!(began.elapsed() < Duration::from_secs(7));
    // The published view does not move through a notice.
    assert_eq!(published(&writer), (1, 1));
}

struct ProbeStats {
    reads: std::sync::atomic::AtomicUsize,
    paths: Mutex<Vec<String>>,
    delay: Mutex<Duration>,
}

struct Probe {
    inner: Folder,
    stats: Arc<ProbeStats>,
}

impl Probe {
    fn new(folder: Folder, delay: Duration) -> (Self, Arc<ProbeStats>) {
        let stats = Arc::new(ProbeStats {
            reads: std::sync::atomic::AtomicUsize::new(0),
            paths: Mutex::new(vec![]),
            delay: Mutex::new(delay),
        });
        (
            Self {
                inner: folder,
                stats: stats.clone(),
            },
            stats,
        )
    }

    fn is_live(path: &str) -> bool {
        path.starts_with("apps/") && path.ends_with("/live")
    }
}

impl Store for Probe {
    fn read(&self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        if Self::is_live(path) {
            self.stats.reads.fetch_add(1, Ordering::SeqCst);
            self.stats.paths.lock().unwrap().push(path.into());
            let delay = *self.stats.delay.lock().unwrap();
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
        self.inner.read(path, limit)
    }
    fn create(&self, path: &str, bytes: &[u8]) -> io::Result<bool> {
        self.inner.create(path, bytes)
    }
    fn replace(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.replace(path, bytes)
    }
    fn remove(&self, path: &str) -> io::Result<()> {
        self.inner.remove(path)
    }
    fn list(&self, folder: &str) -> io::Result<Vec<String>> {
        self.inner.list(folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<Meta>> {
        self.inner.meta(path)
    }
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.touch(path, bytes)
    }
}

#[test]
fn notices_are_read_every_five_seconds_once_per_watched_app_and_never_hold_watches() {
    let temp = Temp::new("live-count");
    drop(with_releases(&temp.0, 0));
    let (probe, stats) = Probe::new(Folder::new(&temp.0).unwrap(), Duration::ZERO);
    let core = Arc::new(Core::open(Box::new(probe)).unwrap());
    let server = start(Builder::new(core.clone()));
    let mut one = watch_open(server.address);
    let mut two = watch_open(server.address);
    assert_eq!(watch_next(&mut one), 1);
    assert_eq!(watch_next(&mut two), 1);
    std::thread::sleep(Duration::from_millis(200));
    *stats.delay.lock().unwrap() = Duration::from_millis(1500);
    stats.reads.store(0, Ordering::SeqCst);
    stats.paths.lock().unwrap().clear();
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(stats.reads.load(Ordering::SeqCst), 0);
    // The next periodic turn sleeps 1.5 seconds in the store.
    std::thread::sleep(Duration::from_millis(4500));
    assert_eq!(stats.reads.load(Ordering::SeqCst), 1);
    assert_eq!(
        stats.paths.lock().unwrap().as_slice(),
        ["apps/in.example/live"]
    );
    // While that slow read is going on, a new watch and its first number are not held up.
    let began = std::time::Instant::now();
    let mut three = watch_open(server.address);
    assert!(began.elapsed() < Duration::from_millis(500));
    let number = watch_next(&mut three);
    assert_eq!(number, 1);
    assert!(began.elapsed() < Duration::from_millis(900));
}
