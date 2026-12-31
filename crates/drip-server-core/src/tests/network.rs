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
    raw(address, &bytes)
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
